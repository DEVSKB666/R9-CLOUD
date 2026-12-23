//! Runs yt-dlp: looks songs up, downloads them, and keeps the programs it needs
//! (yt-dlp, ffmpeg, a JavaScript runtime) in the app's own folder.

use crate::downloader::links;
use crate::downloader::types::{Quality, SearchResult, Service};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

/// The error of a download the user stopped.
pub const CANCELLED: &str = "CANCELLED";
/// yt-dlp said nothing for this long: it is stuck.
const STALLED: Duration = Duration::from_secs(600);
/// Sites change often; an older yt-dlp stops working with them.
const YTDLP_MAX_AGE: Duration = Duration::from_secs(3 * 24 * 3600);

/// Where we store the programs.
fn bin_dir(app_data: &Path) -> PathBuf {
    app_data.join("bin")
}

fn exe(name: &str) -> String {
    if cfg!(target_os = "windows") { format!("{name}.exe") } else { name.into() }
}

/// Whether every program is already installed. Never downloads anything.
pub async fn installed(app_data: &Path) -> bool {
    let dir = bin_dir(app_data);
    let ffmpeg = dir.join(exe("ffmpeg")).exists() && dir.join(exe("ffprobe")).exists();
    dir.join(exe("yt-dlp")).exists()
        && (ffmpeg || (runs(Path::new("ffmpeg"), "-version").await && runs(Path::new("ffprobe"), "-version").await))
}

/// yt-dlp, downloaded when missing.
pub async fn ensure_ytdlp(app_data: &Path) -> Result<PathBuf> {
    let program = bin_dir(app_data).join(exe("yt-dlp"));
    if !program.exists() {
        install_ytdlp(app_data).await?;
    }
    Ok(program)
}

/// Replaces an old yt-dlp with the newest one. `force` ignores its age.
pub async fn refresh_ytdlp(app_data: &Path, force: bool) -> Result<()> {
    // One at a time: failed downloads may all ask for it at once.
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    let program = bin_dir(app_data).join(exe("yt-dlp"));
    let age = tokio::fs::metadata(&program).await?.modified()?.elapsed().unwrap_or_default();
    if (force && age > Duration::from_secs(3600)) || age > YTDLP_MAX_AGE {
        install_ytdlp(app_data).await?;
    }
    Ok(())
}

async fn install_ytdlp(app_data: &Path) -> Result<()> {
    let dir = bin_dir(app_data);
    tokio::fs::create_dir_all(&dir).await?;
    let new = dir.join(exe("yt-dlp-new"));
    fetch(&ytdlp_download_url(), &new).await.context("Failed to download yt-dlp")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).await?;
    }
    anyhow::ensure!(runs(&new, "--version").await, "The downloaded yt-dlp does not run on this computer");
    tokio::fs::rename(&new, dir.join(exe("yt-dlp"))).await?;
    Ok(())
}

/// A program run in the background (no console window flashing up on Windows).
fn command(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    #[cfg(target_os = "windows")]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    command
}

async fn runs(program: &Path, version_flag: &str) -> bool {
    command(program).arg(version_flag).output().await.is_ok_and(|output| output.status.success())
}

/// The JavaScript runtime yt-dlp solves YouTube's challenges with, as the value
/// of `--js-runtimes`. Without one YouTube answers many songs with 403. Uses the
/// computer's own Node when it is recent, else a Deno of our own.
pub async fn ensure_js_runtime(app_data: &Path) -> Result<String> {
    let deno = bin_dir(app_data).join(exe("deno"));
    let ours = format!("deno:{}", deno.display());
    if deno.exists() {
        return Ok(ours);
    }
    if let Ok(output) = command(Path::new("node")).arg("--version").output().await {
        if node_is_recent(&String::from_utf8_lossy(&output.stdout)) {
            return Ok("node".into());
        }
    }
    install_deno(app_data).await?;
    Ok(ours)
}

async fn install_deno(app_data: &Path) -> Result<()> {
    let deno = bin_dir(app_data).join(exe("deno"));
    let archive = bin_dir(app_data).join("deno.zip.part");
    tokio::fs::create_dir_all(bin_dir(app_data)).await?;
    fetch(deno_download_url(), &archive).await.context("Failed to download Deno")?;
    let (from, to) = (archive.clone(), bin_dir(app_data));
    tokio::task::spawn_blocking(move || unzip_programs(&from, &to, &[&exe("deno")])).await??;
    tokio::fs::remove_file(&archive).await.ok();
    anyhow::ensure!(runs(&deno, "--version").await, "The downloaded Deno does not run on this computer");
    Ok(())
}

fn node_is_recent(version: &str) -> bool {
    version.trim().trim_start_matches('v').split('.').next().and_then(|v| v.parse::<u32>().ok()).is_some_and(|v| v >= 22)
}

fn deno_download_url() -> &'static str {
    if cfg!(target_os = "windows") {
        "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "https://github.com/denoland/deno/releases/latest/download/deno-aarch64-apple-darwin.zip"
    } else if cfg!(target_os = "macos") {
        "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-apple-darwin.zip"
    } else {
        "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip"
    }
}

/// Downloads `url` to `path`, piece by piece (the archives are large).
async fn fetch(url: &str, path: &Path) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()?;
    let mut response = client.get(url).send().await?.error_for_status()?;
    let mut file = tokio::fs::File::create(path).await?;
    while let Some(chunk) = response.chunk().await? {
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(())
}

/// Takes the programs `names` out of a zip, whatever folder they are in there.
fn unzip_programs(archive: &Path, dir: &Path, names: &[&str]) -> Result<()> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.name().rsplit('/').next().unwrap_or("").to_string();
        if !entry.is_file() || !names.contains(&name.as_str()) {
            continue;
        }
        let part = dir.join(format!("{name}.part"));
        std::io::copy(&mut entry, &mut std::fs::File::create(&part)?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))?;
        }
        std::fs::rename(&part, dir.join(name))?;
    }
    Ok(())
}

/// Ensure ffmpeg and ffprobe exist (yt-dlp needs both to convert audio).
/// Returns the path to ffmpeg.
pub async fn ensure_ffmpeg(app_data: &Path) -> Result<PathBuf> {
    let dir = bin_dir(app_data);
    tokio::fs::create_dir_all(&dir).await?;
    let names = if cfg!(target_os = "windows") { ["ffmpeg.exe", "ffprobe.exe"] } else { ["ffmpeg", "ffprobe"] };
    let (ffmpeg, ffprobe) = (dir.join(names[0]), dir.join(names[1]));

    if runs(&ffmpeg, "-version").await && runs(&ffprobe, "-version").await {
        return Ok(ffmpeg);
    }
    if runs(Path::new("ffmpeg"), "-version").await && runs(Path::new("ffprobe"), "-version").await {
        return Ok(PathBuf::from("ffmpeg"));
    }

    tracing::info!("Downloading ffmpeg…");
    let archive = dir.join("ffmpeg.zip.part");
    for url in ffmpeg_download_urls() {
        fetch(url, &archive).await.context("Failed to download ffmpeg")?;
        let (from, to) = (archive.clone(), dir.clone());
        tokio::task::spawn_blocking(move || unzip_programs(&from, &to, &names)).await??;
    }
    tokio::fs::remove_file(&archive).await.ok();
    anyhow::ensure!(runs(&ffmpeg, "-version").await && runs(&ffprobe, "-version").await, "The downloaded ffmpeg does not run on this computer");
    tracing::info!(?ffmpeg, "ffmpeg installed");
    Ok(ffmpeg)
}

fn ytdlp_download_url() -> String {
    let name = if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else {
        "yt-dlp_linux"
    };
    format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{name}")
}

fn ffmpeg_download_urls() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip"]
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        &[
            "https://ffmpeg.martin-riedl.de/redirect/latest/macos/arm64/release/ffmpeg.zip",
            "https://ffmpeg.martin-riedl.de/redirect/latest/macos/arm64/release/ffprobe.zip",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "https://ffmpeg.martin-riedl.de/redirect/latest/macos/amd64/release/ffmpeg.zip",
            "https://ffmpeg.martin-riedl.de/redirect/latest/macos/amd64/release/ffprobe.zip",
        ]
    } else {
        &[] // Linux: the system's own ffmpeg
    }
}

/// The programs one yt-dlp run needs.
#[derive(Debug, Clone)]
pub struct Tools {
    pub ytdlp: PathBuf,
    pub ffmpeg: PathBuf,
    /// Missing when it could not be installed; many sites work without it.
    pub js_runtime: Option<String>,
}

/// Arguments every run shares. Titles are not plain ASCII, and Windows would
/// print them in the computer's own code page, hence the encoding.
fn common_args(js_runtime: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = [
        "--ignore-config", "--no-warnings", "--encoding", "utf-8", "--socket-timeout", "20", "--no-playlist",
    ]
    .map(String::from)
    .into();
    if let Some(runtime) = js_runtime {
        args.extend(["--js-runtimes".into(), runtime.into()]);
    }
    args
}

/// Metadata returned by `yt-dlp --dump-json`.
#[derive(Debug, Deserialize)]
struct YtdlpInfo {
    id: Option<String>,
    title: Option<String>,
    uploader: Option<String>,
    channel: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    duration: Option<f64>,
    thumbnail: Option<String>,
    /// Search results only carry this list.
    #[serde(default)]
    thumbnails: Vec<Thumbnail>,
    webpage_url: Option<String>,
    url: Option<String>,
    live_status: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Thumbnail {
    url: String,
    width: Option<f64>,
}

impl YtdlpInfo {
    fn into_result(self) -> Option<SearchResult> {
        let url = self.webpage_url.or(self.url).filter(|u| u.starts_with("http"))?;
        // The smallest picture that is still sharp on a card, else the largest.
        let mut pictures: Vec<_> = self.thumbnails.into_iter().map(|t| (t.width.unwrap_or(0.0), t.url)).collect();
        pictures.sort_by(|a, b| a.0.total_cmp(&b.0));
        let picture = pictures.iter().find(|p| p.0 >= 300.0).or(pictures.last()).map(|p| p.1.clone());
        Some(SearchResult {
            id: self.id.unwrap_or_default(),
            title: self.title.unwrap_or_else(|| "Unknown".into()),
            artist: self.artist.or(self.uploader).or(self.channel).unwrap_or_default(),
            album: self.album,
            duration_secs: self.duration,
            thumbnail: picture.or(self.thumbnail).map(|u| u.replacen("http://", "https://", 1)),
            service: links::detect_service(&url),
            url,
            live: self.live_status.as_deref() == Some("is_live"),
            matched_from: None,
        })
    }
}

/// Runs yt-dlp for metadata only. `target` is a link or a `ytsearch5:` query.
async fn look_up(tools: &Tools, target: &str) -> Result<Vec<SearchResult>> {
    let output = tokio::time::timeout(
        Duration::from_secs(60),
        command(&tools.ytdlp)
            .args(common_args(tools.js_runtime.as_deref()))
            .args(["--dump-json", "--flat-playlist", "--playlist-items", "1:50", "--", target])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .context("The site did not answer in time")?
    .context("Failed to run yt-dlp")?;
    let results: Vec<SearchResult> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<YtdlpInfo>(line).ok()?.into_result())
        .collect();
    if results.is_empty() && !output.status.success() {
        anyhow::bail!(error_line(&String::from_utf8_lossy(&output.stderr)));
    }
    Ok(results)
}

/// Songs matching some text.
pub async fn search(tools: &Tools, query: &str, service: Service, max_results: usize) -> Result<Vec<SearchResult>> {
    let site = if service == Service::Soundcloud { "scsearch" } else { "ytsearch" };
    look_up(tools, &format!("{site}{max_results}:{query}")).await
}

/// What a link leads to. Links from streaming apps give the closest matches on
/// YouTube, best first.
pub async fn open_link(tools: &Tools, link: &str) -> Result<Vec<SearchResult>> {
    anyhow::ensure!(link.starts_with("https://") || link.starts_with("http://"), "Not a link");
    let service = links::detect_service(link);
    if !links::needs_match(service) {
        return look_up(tools, link).await;
    }
    let track = links::track(link, service).await?;
    let mut found = look_up(tools, &format!("ytsearch6:{} {}", track.artist, track.title)).await?;
    if let Some(length) = track.duration_secs {
        // Stable: equally close ones keep YouTube's own order.
        found.sort_by_key(|r| r.duration_secs.map_or(u32::MAX, |d| (d - length).abs() as u32 / 4));
    }
    for result in &mut found {
        result.matched_from = Some(service);
    }
    Ok(found)
}

/// Build yt-dlp arguments for the desired quality.
fn quality_args(quality: Quality) -> Vec<&'static str> {
    match quality {
        Quality::Lossless => vec!["-f", "bestaudio/best", "-x", "--audio-format", "flac"],
        Quality::High => vec!["-f", "bestaudio/best", "-x", "--audio-format", "mp3", "--audio-quality", "320K"],
        // The site's own AAC, copied without converting it again.
        Quality::Standard => {
            vec!["-f", "bestaudio[ext=m4a]/bestaudio/best", "-x", "--audio-format", "m4a", "--audio-quality", "256K"]
        }
        // Highest resolution first; at the same resolution the codec every
        // player and video editor opens.
        Quality::BestVideo => {
            vec!["-f", "bestvideo*+bestaudio/best", "-S", "res,fps,vcodec:h264,acodec:aac", "--merge-output-format", "mp4"]
        }
        Quality::StandardVideo => {
            vec!["-f", "bestvideo*+bestaudio/best", "-S", "res:720,vcodec:h264,acodec:aac", "--merge-output-format", "mp4"]
        }
    }
}

/// Format extension for the given quality.
pub fn format_extension(quality: Quality) -> &'static str {
    match quality {
        Quality::Lossless => "flac",
        Quality::High => "mp3",
        Quality::Standard => "m4a",
        Quality::BestVideo | Quality::StandardVideo => "mp4",
    }
}

/// How far a download is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Progress {
    pub converting: bool,
    /// 0.0 to 1.0, never going back.
    pub fraction: f64,
    /// Bytes per second.
    pub speed: Option<f64>,
    pub eta_secs: Option<f64>,
}

/// Reads yt-dlp's output. A video comes as two files, picture then sound.
#[derive(Default)]
struct Reader {
    now: Progress,
    two_files: bool,
    file: usize,
}

const MARK: &str = "R9>";

impl Reader {
    /// The new state, when the line changed it.
    fn line(&mut self, line: &str) -> Option<Progress> {
        if let Some(formats) = line.split("Downloading 1 format(s): ").nth(1) {
            self.two_files = formats.contains('+');
        } else if line.starts_with("[download] Destination:") {
            self.file += 1;
        } else if ["[ExtractAudio]", "[Merger]", "[Metadata]", "[EmbedThumbnail]"].iter().any(|p| line.starts_with(p)) {
            if self.now.converting {
                return None;
            }
            self.now = Progress { converting: true, fraction: 1.0, ..Progress::default() };
            return Some(self.now);
        } else if let Some(numbers) = line.trim().strip_prefix(MARK) {
            let n: Vec<Option<f64>> = numbers.split('|').map(|v| v.parse().ok()).collect();
            let at = |i: usize| n.get(i).copied().flatten();
            let total = at(1).or(at(2)).filter(|t| *t > 0.0);
            let part = (at(0)? / total?).clamp(0.0, 1.0);
            let whole = match (self.two_files, self.file) {
                (false, _) => part,
                (true, 0 | 1) => part * 0.9,
                (true, _) => 0.9 + part * 0.1,
            };
            self.now.fraction = whole.max(self.now.fraction);
            self.now.speed = at(3);
            self.now.eta_secs = at(4);
            return Some(self.now);
        }
        None
    }
}

/// Downloads `url` into `output_dir` and returns the finished file. Unfinished
/// pieces stay in `work_dir`, which the caller removes.
pub async fn download(
    tools: &Tools,
    url: &str,
    output_dir: &Path,
    work_dir: &Path,
    quality: Quality,
    cancel: &CancellationToken,
    mut on_progress: impl FnMut(Progress),
) -> Result<PathBuf> {
    tokio::fs::create_dir_all(output_dir).await?;
    tokio::fs::create_dir_all(work_dir).await?;
    let finished = work_dir.join("finished.txt");

    let mut args = common_args(tools.js_runtime.as_deref());
    args.extend(["--newline", "--progress", "--progress-delta", "0.2", "--progress-template"].map(String::from));
    args.push(format!(
        "download:{MARK}%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s"
    ));
    args.extend(
        [
            "--retries", "5", "--fragment-retries", "5", "--extractor-retries", "3", "--concurrent-fragments", "4",
            "--match-filters", "!is_live", "--no-mtime", "--embed-metadata", "--embed-thumbnail",
            "--convert-thumbnails", "jpg", "--windows-filenames", "--trim-filenames", "140",
        ]
        .map(String::from),
    );
    args.extend(["--paths".into(), format!("home:{}", work_dir.join("done").display())]);
    args.extend(["--paths".into(), format!("temp:{}", work_dir.display())]);
    args.extend(["--output".into(), "%(artist,uploader,channel|Unknown)s - %(title)s.%(ext)s".into()]);
    args.extend([
        "--print-to-file".into(),
        "after_move:filepath".into(),
        finished.to_string_lossy().replace('%', "%%"),
    ]);
    if tools.ffmpeg != Path::new("ffmpeg") {
        let folder = tools.ffmpeg.parent().unwrap_or(Path::new("."));
        args.extend(["--ffmpeg-location".into(), folder.to_string_lossy().into_owned()]);
    }
    args.extend(quality_args(quality).into_iter().map(String::from));
    args.push("--".into()); // what follows is an address, never an option
    args.push(url.into());

    let mut run = command(&tools.ytdlp);
    #[cfg(unix)]
    run.process_group(0); // so stopping it also stops its ffmpeg
    let mut child = run
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("Failed to run yt-dlp")?;

    let mut stderr = child.stderr.take().context("no stderr")?;
    let errors = tokio::spawn(async move {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).await.ok();
        String::from_utf8_lossy(&bytes).into_owned()
    });
    // Read as bytes: a line that is not UTF-8 must not end the reading, or
    // yt-dlp dies writing into a closed pipe.
    let mut lines = BufReader::new(child.stdout.take().context("no stdout")?).split(b'\n');
    let mut reader = Reader::default();
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                stop(&mut child).await;
                anyhow::bail!(CANCELLED);
            }
            line = tokio::time::timeout(STALLED, lines.next_segment()) => match line {
                Err(_) => {
                    stop(&mut child).await;
                    anyhow::bail!("The site stopped answering");
                }
                Ok(Ok(Some(bytes))) => {
                    if let Some(progress) = reader.line(&String::from_utf8_lossy(&bytes)) {
                        on_progress(progress);
                    }
                }
                Ok(_) => break,
            },
        }
    }
    let status = child.wait().await?;
    let errors = errors.await.unwrap_or_default();
    if !status.success() {
        anyhow::bail!(error_line(&errors));
    }
    // Empty when the filter skipped a live stream.
    let file = tokio::fs::read_to_string(&finished).await.context("LIVE_STREAM")?;
    let file = PathBuf::from(file.lines().last().unwrap_or_default().trim_start_matches('\u{feff}'));
    anyhow::ensure!(file.is_file(), "The finished file is missing");
    place(&file, output_dir).await
}

/// Moves a finished file into the user's folder. A file already there is kept:
/// another post or quality can have the same name, so the new one gets a number.
async fn place(file: &Path, folder: &Path) -> Result<PathBuf> {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let name = without_repeated_artist(&name);
    let extension = file.extension().unwrap_or_default().to_string_lossy();
    let mut target = folder.join(format!("{name}.{extension}"));
    let mut number = 2;
    while target.exists() {
        target = folder.join(format!("{name} ({number}).{extension}"));
        number += 1;
    }
    if tokio::fs::rename(file, &target).await.is_err() {
        // Another drive: copy, so that a half-written file never has the real name.
        let part = folder.join(format!("{name}.{extension}.part"));
        if let Err(e) = tokio::fs::copy(file, &part).await {
            tokio::fs::remove_file(&part).await.ok();
            return Err(e).context("Failed to save the file");
        }
        tokio::fs::rename(&part, &target).await?;
    }
    Ok(target)
}

/// Video titles often start with the artist: `A - A - Song` becomes `A - Song`.
fn without_repeated_artist(name: &str) -> &str {
    match name.split_once(" - ") {
        Some((artist, title)) if title.starts_with(&format!("{artist} - ")) => title,
        _ => name,
    }
}

/// Stops yt-dlp and the programs it started.
async fn stop(child: &mut Child) {
    if let Some(id) = child.id() {
        let id = if cfg!(unix) { format!("-{id}") } else { id.to_string() };
        #[cfg(windows)]
        command(Path::new("taskkill")).args(["/T", "/F", "/PID", &id]).output().await.ok();
        #[cfg(unix)]
        command(Path::new("kill")).args(["-KILL", "--", &id]).output().await.ok();
    }
    child.kill().await.ok();
}

/// The reason yt-dlp gave, without its advice for command line users.
fn error_line(stderr: &str) -> String {
    let line = stderr.lines().rev().find_map(|l| l.trim().strip_prefix("ERROR:")).unwrap_or("yt-dlp failed");
    let line = line.split(" Use --").next().unwrap_or(line);
    line.trim().chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_taken_out_of_the_archive() {
        use std::io::Write;
        let t = tempfile::tempdir().unwrap();
        let archive = t.path().join("a.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        for name in ["build/bin/ffmpeg", "build/bin/ffprobe", "build/readme.txt"] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(name.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        unzip_programs(&archive, t.path(), &["ffmpeg", "ffprobe"]).unwrap();
        assert_eq!(std::fs::read(t.path().join("ffmpeg")).unwrap(), b"build/bin/ffmpeg");
        assert_eq!(std::fs::read(t.path().join("ffprobe")).unwrap(), b"build/bin/ffprobe");
        assert!(!t.path().join("readme.txt").exists());
    }

    /// The real downloads: `cargo test real_ffmpeg -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn real_ffmpeg_installs_and_runs() {
        let t = tempfile::tempdir().unwrap();
        let ffmpeg = ensure_ffmpeg(t.path()).await.unwrap();
        assert!(runs(&ffmpeg, "-version").await);
    }

    #[test]
    fn progress_covers_both_files_and_never_goes_back() {
        let mut r = Reader::default();
        r.line("[info] abc: Downloading 1 format(s): 401+140");
        r.line("[download] Destination: a.mp4");
        assert_eq!(r.line("R9>50|100|NA|2048.5|3").unwrap(), Progress { converting: false, fraction: 0.45, speed: Some(2048.5), eta_secs: Some(3.0) });
        assert_eq!(r.line("R9>100|NA|100|NA|NA").unwrap().fraction, 0.9);
        r.line("[download] Destination: a.m4a");
        assert_eq!(r.line("R9>0|100|NA|NA|NA").unwrap().fraction, 0.9);
        assert!(r.line("R9>NA|NA|NA|NA|NA").is_none());
        assert!(r.line("[Merger] Merging formats").unwrap().converting);
        assert!(r.line("[Metadata] Adding").is_none());
    }

    #[test]
    fn search_results_keep_a_sharp_picture() {
        let info: YtdlpInfo = serde_json::from_str(
            r#"{"id":"a","title":"T","channel":"C","webpage_url":"https://www.youtube.com/watch?v=a","live_status":"is_live",
                "thumbnails":[{"url":"http://i/s","width":120},{"url":"http://i/m","width":360},{"url":"http://i/l","width":720}]}"#,
        )
        .unwrap();
        let r = info.into_result().unwrap();
        assert_eq!((r.thumbnail.as_deref(), r.artist.as_str(), r.live), (Some("https://i/m"), "C", true));
    }

    #[tokio::test]
    async fn a_file_of_the_same_name_is_kept() {
        let t = tempfile::tempdir().unwrap();
        let (work, out) = (t.path().join("w"), t.path().join("out"));
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let mut names = Vec::new();
        for text in ["one", "two"] {
            let file = work.join("A - A - Song v1.0.mp4");
            std::fs::write(&file, text).unwrap();
            let placed = place(&file, &out).await.unwrap();
            assert_eq!(std::fs::read_to_string(&placed).unwrap(), text);
            names.push(placed.file_name().unwrap().to_string_lossy().into_owned());
        }
        assert_eq!(names, ["A - Song v1.0.mp4", "A - Song v1.0 (2).mp4"]);
    }

    #[test]
    fn reasons_and_versions() {
        assert_eq!(error_line("WARNING: x\nERROR: HTTP Error 403: Forbidden\n"), "HTTP Error 403: Forbidden");
        assert_eq!(error_line("ERROR: Log in. Use --cookies for it"), "Log in.");
        assert_eq!(error_line(""), "yt-dlp failed");
        assert!(node_is_recent("v24.24.0\n") && !node_is_recent("v18.1.0") && !node_is_recent(""));
    }

    /// yt-dlp printing a title in a Windows code page, then finishing.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_line_that_is_not_utf8_does_not_stop_the_download() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let (fake, song, work) = (t.path().join("yt-dlp"), t.path().join("song.flac"), t.path().join("work"));
        let out = t.path().join("out");
        std::fs::write(&song, "x").unwrap();
        std::fs::write(&fake, format!(
            "#!/bin/sh\nset -e\nprintf '[info] \\242\\326\\351\\n'\nsleep 0.2\necho 'R9>1|2|NA|NA|NA'\necho '{}' > '{}/finished.txt'\n",
            song.display(), work.display()
        )).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let tools = Tools { ytdlp: fake, ffmpeg: "ffmpeg".into(), js_runtime: None };
        let mut seen = Vec::new();
        let file = download(&tools, "https://x", &out, &work, Quality::High, &CancellationToken::new(), |p| seen.push(p.fraction)).await.unwrap();
        assert_eq!((file, seen), (out.join("song.flac"), vec![0.5]));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_running_download_can_be_stopped() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let fake = t.path().join("yt-dlp");
        std::fs::write(&fake, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let tools = Tools { ytdlp: fake, ffmpeg: "ffmpeg".into(), js_runtime: None };
        let cancel = CancellationToken::new();
        let soon = cancel.clone();
        tokio::spawn(async move { tokio::time::sleep(Duration::from_millis(200)).await; soon.cancel() });
        let work = t.path().join("w");
        let run = download(&tools, "https://x", t.path(), &work, Quality::High, &cancel, |_| {});
        let error = tokio::time::timeout(Duration::from_secs(5), run).await.unwrap().unwrap_err();
        assert_eq!(error.to_string(), CANCELLED);
    }

    /// Deno fresh from GitHub solves YouTube's challenge on a computer without Node.
    #[tokio::test]
    #[ignore]
    async fn real_deno_downloads_a_song() {
        let t = tempfile::tempdir().unwrap();
        install_deno(t.path()).await.unwrap();
        let tools = Tools {
            ytdlp: ensure_ytdlp(t.path()).await.unwrap(),
            ffmpeg: ensure_ffmpeg(t.path()).await.unwrap(),
            js_runtime: Some(ensure_js_runtime(t.path()).await.unwrap()),
        };
        assert!(tools.js_runtime.as_ref().unwrap().starts_with("deno:"));
        let (out, work) = (t.path().join("out"), t.path().join("w"));
        let song = "https://www.youtube.com/watch?v=vmqE5G5YsW4";
        let file = download(&tools, song, &out, &work, Quality::Standard, &CancellationToken::new(), |_| {}).await.unwrap();
        assert_eq!(file.extension().unwrap(), "m4a");
    }

    /// Real songs with all programs freshly installed: a Thai title, a Spotify
    /// link and a video. `cargo test real_downloads -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn real_downloads_finish() {
        let t = tempfile::tempdir().unwrap();
        let tools = Tools {
            ytdlp: ensure_ytdlp(t.path()).await.unwrap(),
            ffmpeg: ensure_ffmpeg(t.path()).await.unwrap(),
            js_runtime: Some(ensure_js_runtime(t.path()).await.unwrap()),
        };
        let spotify = open_link(&tools, "https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8").await.unwrap();
        assert_eq!(spotify[0].matched_from, Some(Service::Spotify));
        assert!(spotify[0].thumbnail.is_some());
        for (n, (url, quality)) in [
            ("https://www.youtube.com/watch?v=vmqE5G5YsW4", Quality::Lossless),
            (spotify[0].url.as_str(), Quality::High),
            ("https://www.youtube.com/watch?v=C0DPdy98e4c", Quality::BestVideo),
        ]
        .into_iter()
        .enumerate()
        {
            let mut last = Progress::default();
            let (out, work, never) = (t.path().join("out"), t.path().join(format!("w{n}")), CancellationToken::new());
            let file = download(&tools, url, &out, &work, quality, &never, |p| last = p).await.unwrap();
            assert_eq!(file.extension().unwrap(), format_extension(quality), "{}", file.display());
            assert!(last.converting && std::fs::metadata(&file).unwrap().len() > 100_000);
        }
        assert_eq!(std::fs::read_dir(t.path().join("out")).unwrap().count(), 3, "only finished files");
    }
}
