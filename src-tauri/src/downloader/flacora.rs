//! Flacora-compatible extension runner.
//!
//! Discovers locally installed Flacora extensions, runs them as subprocesses
//! with `FLACORA_EVENTS=1`, and parses their `@flacora` protocol events.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

// ── Protocol events ──

const PREFIX: &str = "@flacora ";

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Track {
        title: String,
        artist: String,
        album: String,
        cover: Option<String>,
    },
    Quality {
        text: String,
    },
    Stage {
        text: String,
    },
    Progress {
        value: f32,
    },
    Saved {
        path: String,
    },
    Error {
        code: String,
        message: String,
    },
}

pub fn parse_event(line: &str) -> Option<Event> {
    let json: serde_json::Value = serde_json::from_str(line.strip_prefix(PREFIX)?).ok()?;
    let text = |key: &str| json[key].as_str().unwrap_or("").trim().to_owned();
    let non_empty = |key: &str| {
        let v = text(key);
        (!v.is_empty()).then_some(v)
    };
    Some(match json["event"].as_str()? {
        "track" => Event::Track {
            title: text("title"),
            artist: text("artist"),
            album: text("album"),
            cover: json["cover"]
                .as_str()
                .filter(|u| u.starts_with("https://"))
                .map(str::to_owned),
        },
        "quality" => Event::Quality {
            text: non_empty("text")?,
        },
        "stage" => Event::Stage {
            text: non_empty("text")?,
        },
        "progress" => Event::Progress {
            value: (json["value"].as_f64()?.clamp(0.0, 1.0)) as f32,
        },
        "saved" => Event::Saved {
            path: non_empty("path")?,
        },
        "error" => Event::Error {
            code: non_empty("code").unwrap_or_else(|| "unknown".into()),
            message: non_empty("message")?,
        },
        _ => return None,
    })
}

pub fn saved_line(line: &str) -> Option<String> {
    let rest = line.strip_prefix("Saved ")?.trim();
    let path = if rest.ends_with(')') {
        rest.rsplit_once(" (").map_or(rest, |(p, _)| p).trim()
    } else {
        rest
    };
    (!path.is_empty()).then(|| path.to_owned())
}

// ── Extension manifest ──

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub kind: ExtKind,
    #[serde(default)]
    pub services: Vec<String>,
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub executable: BTreeMap<String, String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub options: Vec<ExtOption>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub browser: bool,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub status: Vec<String>,
    #[serde(default)]
    pub sha256: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub package_format: u32,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExtKind {
    #[default]
    Downloader,
    Resolver,
    Lyrics,
    Metadata,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ExtOption {
    pub key: String,
    pub label: String,
    pub choices: Vec<ExtChoice>,
    #[serde(default)]
    pub default: Option<String>,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ExtChoice {
    pub value: String,
    pub label: String,
    #[serde(default)]
    pub audio_quality: Option<String>,
}

impl ExtOption {
    fn default_index(&self) -> usize {
        self.default
            .as_ref()
            .and_then(|v| self.choices.iter().position(|c| &c.value == v))
            .unwrap_or(0)
    }
}

#[derive(Clone, Debug)]
pub struct Installed {
    pub manifest: Manifest,
    pub dir: PathBuf,
}

impl Installed {
    pub fn executable(&self) -> Option<PathBuf> {
        if self.manifest.package_format < 3 {
            return None;
        }
        let rel = self.manifest.executable.get(platform())?;
        Some(self.dir.join(rel))
    }
}

// ── Platform detection ──

fn platform() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "aarch64") => "macos-arm64",
        ("macos", "x86_64") => "macos-x64",
        _ => "unsupported",
    }
}

// ── Discover Flacora data directory ──

pub fn flacora_home() -> PathBuf {
    if let Some(home) = std::env::var_os("FLACORA_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home);
    }
    if cfg!(target_os = "macos") {
        if let Some(home) = dirs::home_dir() {
            return home.join("Library/Application Support/Flacora");
        }
    }
    if cfg!(windows) {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("Flacora");
        }
    }
    if let Some(data) = dirs::data_dir() {
        return data.join("flacora");
    }
    PathBuf::from("flacora-data")
}

pub fn extensions_dir() -> PathBuf {
    flacora_home().join("extensions")
}

pub fn data_dir(id: &str) -> PathBuf {
    flacora_home().join("data").join(id)
}

pub fn browser_dir() -> PathBuf {
    flacora_home().join("cloakbrowser")
}

// ── R9-CLOUD's own extension directory (extensions installed through R9-CLOUD) ──

pub fn r9_extensions_dir(app_data: &Path) -> PathBuf {
    app_data.join("flacora-extensions")
}

// ── Load installed extensions ──

pub fn load_installed(dir: &Path) -> Vec<Installed> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut installed: Vec<Installed> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().contains('.'))
        .filter_map(|e| {
            let json = std::fs::read_to_string(e.path().join("extension.json")).ok()?;
            let manifest: Manifest = serde_json::from_str(&json).ok()?;
            if manifest.id != e.file_name().to_string_lossy().as_ref() {
                return None;
            }
            Some(Installed {
                manifest,
                dir: e.path(),
            })
        })
        .collect();
    installed.sort_by_key(|i| i.manifest.name.to_lowercase());
    installed
}

pub fn discover_extensions(app_data: &Path) -> Vec<Installed> {
    let mut all = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // R9-CLOUD's own extensions first
    for ext in load_installed(&r9_extensions_dir(app_data)) {
        seen.insert(ext.manifest.id.clone());
        all.push(ext);
    }

    // Then Flacora's extensions (if Flacora is installed)
    let flacora_ext_dir = extensions_dir();
    if flacora_ext_dir.is_dir() {
        for ext in load_installed(&flacora_ext_dir) {
            if !seen.contains(&ext.manifest.id) {
                seen.insert(ext.manifest.id.clone());
                all.push(ext);
            }
        }
    }

    all
}

// ── URL host matching ──

pub fn url_host(input: &str) -> Option<String> {
    let url = url::Url::parse(input.trim()).ok()?;
    if !matches!(url.scheme(), "https" | "http") {
        return None;
    }
    let host = url.host_str()?.trim_end_matches('.');
    (!host.is_empty() && host.contains('.')).then(|| host.to_ascii_lowercase())
}

fn host_matches(hosts: &[String], host: &str) -> bool {
    hosts.iter().any(|h| {
        host.eq_ignore_ascii_case(h)
            || (host.len() > h.len()
                && host.as_bytes()[host.len() - h.len() - 1] == b'.'
                && host[host.len() - h.len()..].eq_ignore_ascii_case(h))
    })
}

pub fn find_downloader<'a>(extensions: &'a [Installed], link: &str) -> Option<&'a Installed> {
    let host = url_host(link)?;
    extensions.iter().find(|ext| {
        ext.manifest.kind == ExtKind::Downloader
            && ext.manifest.package_format >= 3
            && host_matches(&ext.manifest.hosts, &host)
            && ext.executable().is_some()
    })
}

pub fn find_resolver<'a>(extensions: &'a [Installed]) -> Option<&'a Installed> {
    extensions.iter().find(|ext| {
        ext.manifest.kind == ExtKind::Resolver
            && ext.manifest.package_format >= 3
            && ext.executable().is_some()
    })
}

pub fn handles_service(extensions: &[Installed], link: &str) -> bool {
    find_downloader(extensions, link).is_some()
}

// ── Build command args ──

fn fill_in(template: &str, url: &str, output: &str, data: &str, browser: &str, value: Option<&str>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(end) = tail.find('}') else {
            out.push_str(tail);
            return out;
        };
        let replacement = match &tail[1..end] {
            "url" => Some(url),
            "output" => Some(output),
            "data" => Some(data),
            "browser" => Some(browser),
            "value" => value,
            _ => None,
        };
        match replacement {
            Some(text) => out.push_str(text),
            None => out.push_str(&tail[..=end]),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

fn build_args(manifest: &Manifest, url: &str, output: &str, data: &str, browser: &str) -> Vec<String> {
    let mut args: Vec<String> = manifest
        .args
        .iter()
        .map(|a| fill_in(a, url, output, data, browser, None))
        .collect();
    for option in &manifest.options {
        let idx = option.default_index();
        let value = option.choices.get(idx).map(|c| c.value.as_str());
        args.extend(option.args.iter().map(|a| fill_in(a, url, output, data, browser, value)));
    }
    args
}

fn build_env(manifest: &Manifest, data: &str, browser: &str) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = manifest
        .env
        .iter()
        .map(|(k, v)| (k.clone(), fill_in(v, "", "", data, browser, None)))
        .collect();
    if manifest.browser {
        env.push(("CLOAKBROWSER_HOME".into(), browser.into()));
    }
    env
}

// ── Run an extension ──

#[derive(Clone, Debug)]
pub struct DownloadProgress {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub cover: Option<String>,
    pub quality: Option<String>,
    pub stage: Option<String>,
    pub progress: f32,
    pub saved_path: Option<String>,
    pub error: Option<String>,
}

pub async fn run_extension(
    ext: &Installed,
    link: &str,
    output_dir: &Path,
    stop: &CancellationToken,
    on_progress: impl Fn(&DownloadProgress) + Send + 'static,
) -> Result<PathBuf> {
    let program = ext
        .executable()
        .context("No executable for this platform")?;
    if !program.is_file() {
        bail!("Extension executable not found: {}", program.display());
    }

    let data = data_dir(&ext.manifest.id);
    let browser = browser_dir();
    let data_str = data.to_string_lossy().into_owned();
    let browser_str = browser.to_string_lossy().into_owned();
    let output_str = output_dir.to_string_lossy().into_owned();

    std::fs::create_dir_all(&data).ok();
    std::fs::create_dir_all(output_dir).ok();

    let args = build_args(&ext.manifest, link, &output_str, &data_str, &browser_str);
    let env_vars = build_env(&ext.manifest, &data_str, &browser_str);

    let mut cmd = Command::new(&program);
    cmd.args(&args)
        .env("FLACORA_EVENTS", "1")
        .envs(env_vars.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .current_dir(&data)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let mut child = cmd.spawn().context("Failed to start extension")?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();

    let mut state = DownloadProgress {
        title: None,
        artist: None,
        album: None,
        cover: None,
        quality: None,
        stage: None,
        progress: 0.0,
        saved_path: None,
        error: None,
    };

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    let tx_out = tx.clone();
    tokio::spawn(async move {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
            let trimmed = line.trim_end().to_owned();
            if !trimmed.is_empty() {
                let _ = tx_out.send(trimmed);
            }
            line.clear();
        }
    });

    let tx_err = tx.clone();
    tokio::spawn(async move {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
            let trimmed = line.trim_end().to_owned();
            if !trimmed.is_empty() {
                let _ = tx_err.send(trimmed);
            }
            line.clear();
        }
    });

    drop(tx);

    let mut last_saved: Option<String> = None;

    loop {
        tokio::select! {
            _ = stop.cancelled() => {
                let _ = child.kill().await;
                bail!("cancelled");
            }
            line = rx.recv() => {
                match line {
                    Some(text) => {
                        if let Some(evt) = parse_event(&text) {
                            match evt {
                                Event::Track { title, artist, album, cover } => {
                                    state.title = Some(title);
                                    state.artist = Some(artist);
                                    state.album = Some(album);
                                    state.cover = cover;
                                }
                                Event::Quality { text } => state.quality = Some(text),
                                Event::Stage { text } => state.stage = Some(text),
                                Event::Progress { value } => state.progress = value,
                                Event::Saved { path } => {
                                    last_saved = Some(path.clone());
                                    state.saved_path = Some(path);
                                }
                                Event::Error { message, .. } => {
                                    state.error = Some(message);
                                }
                            }
                            on_progress(&state);
                        } else if let Some(path) = saved_line(&text) {
                            last_saved = Some(path.clone());
                            state.saved_path = Some(path);
                            on_progress(&state);
                        }
                    }
                    None => break,
                }
            }
        }
    }

    let status = child.wait().await.context("Extension process error")?;

    if let Some(err) = &state.error {
        if !status.success() {
            bail!("{}", err);
        }
    }

    if !status.success() {
        bail!(
            "Extension {} exited with code {}",
            ext.manifest.name,
            status.code().unwrap_or(-1)
        );
    }

    if let Some(saved) = last_saved {
        let path = PathBuf::from(&saved);
        if path.is_file() {
            return Ok(path);
        }
        let in_output = output_dir.join(&saved);
        if in_output.is_file() {
            return Ok(in_output);
        }
    }

    find_newest_file(output_dir)
        .await
        .context("Extension finished but no output file found")
}

async fn find_newest_file(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(PathBuf, std::time::SystemTime)> = None;
    let mut entries = tokio::fs::read_dir(dir).await.ok()?;
    while let Ok(Some(entry)) = entries.next_entry().await {
        let meta = entry.metadata().await.ok()?;
        if !meta.is_file() {
            continue;
        }
        let ext = entry
            .path()
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase());
        let is_audio = matches!(
            ext.as_deref(),
            Some("flac" | "mp3" | "m4a" | "ogg" | "opus" | "wav" | "aac")
        );
        if !is_audio {
            continue;
        }
        let modified = meta.modified().ok()?;
        if best.as_ref().map_or(true, |(_, t)| modified > *t) {
            best = Some((entry.path(), modified));
        }
    }
    best.map(|(p, _)| p)
}

// ── Install .fext packages ──

const FEXT_HEADER: &[u8; 5] = b"FEXT\x01";
const FEXT_KEY: &[u8; 32] = b"Flacora extension package key v1";

fn is_valid_extension_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn is_safe_relative_path(value: &str) -> bool {
    if value.is_empty() || value.starts_with('/') || value.starts_with('\\') || value.contains(':') || value.contains('\0') {
        return false;
    }
    let mut components = Path::new(value).components();
    let Some(first) = components.next() else { return false };
    matches!(first, std::path::Component::Normal(_))
        && components.all(|c| matches!(c, std::path::Component::Normal(_)))
}

const MAX_UNPACK_BYTES: u64 = 256 * 1024 * 1024;

pub fn install_fext(package_path: &Path, target_dir: &Path) -> Result<Installed> {
    std::fs::create_dir_all(target_dir)
        .context("Failed to create extensions directory")?;

    let staging = tempfile::Builder::new()
        .prefix(".import-")
        .tempdir_in(target_dir)
        .context("Failed to create staging directory")?;

    unpack_fext(package_path, staging.path())?;

    let manifest_path = staging.path().join("extension.json");
    let json = std::fs::read_to_string(&manifest_path)
        .context("Package has no extension.json")?;
    let manifest: Manifest =
        serde_json::from_str(&json).context("Invalid extension.json")?;

    if !is_valid_extension_id(&manifest.id) {
        bail!("Invalid extension id: must be lowercase alphanumeric, hyphens, underscores only");
    }

    let exe_rel = manifest
        .executable
        .get(platform())
        .context("No build for this platform")?;
    if !is_safe_relative_path(exe_rel) {
        bail!("Extension executable path must stay inside the extension");
    }
    let exe_path = staging.path().join(exe_rel);
    let staging_root = staging.path().canonicalize().context("Failed to resolve staging dir")?;
    if !exe_path.is_file() || !exe_path.canonicalize().map_or(false, |p| p.starts_with(&staging_root)) {
        bail!("Extension executable missing or escapes package: {}", exe_rel);
    }

    if let Some(checksums) = &manifest.sha256 {
        verify_checksums(staging.path(), &staging_root, checksums, exe_rel)?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&exe_path) {
            let mode = meta.permissions().mode() | 0o700;
            let _ = std::fs::set_permissions(&exe_path, std::fs::Permissions::from_mode(mode));
        }
    }

    let dest = target_dir.join(&manifest.id);
    if dest.exists() {
        std::fs::remove_dir_all(&dest).ok();
    }
    std::fs::rename(staging.path(), &dest)
        .context("Failed to install extension")?;
    let _ = staging.into_path();

    Ok(Installed { manifest, dir: dest })
}

fn verify_checksums(dir: &Path, root: &Path, checksums: &BTreeMap<String, String>, exe_rel: &str) -> Result<()> {
    use sha2::{Digest, Sha256};
    let normalized_exe = exe_rel.replace('\\', "/");
    if !checksums.contains_key(&normalized_exe) {
        bail!("The executable has no SHA-256 checksum");
    }
    for (name, expected) in checksums {
        if !is_safe_relative_path(name) {
            bail!("Unsafe path in checksum list");
        }
        let path = dir.join(name);
        if !path.is_file() || !path.canonicalize().map_or(false, |p| p.starts_with(root)) {
            bail!("Missing or unsafe file in checksum list");
        }
        let mut file = std::fs::File::open(&path)?;
        let mut digest = Sha256::new();
        std::io::copy(&mut file, &mut digest)?;
        let actual = format!("{:x}", digest.finalize());
        if !actual.eq_ignore_ascii_case(expected) {
            bail!("SHA-256 mismatch for {name}");
        }
    }
    Ok(())
}

fn unpack_fext(archive: &Path, target: &Path) -> Result<()> {
    let mut file = std::fs::File::open(archive).context("Cannot open package")?;
    let mut magic = [0u8; 4];
    std::io::Read::read_exact(&mut file, &mut magic)
        .context("Not a valid package")?;

    if &magic == b"FEXT" {
        let plain = decrypt_fext(file)?;
        unpack_zip(Cursor::new(plain), target)
    } else {
        std::io::Seek::rewind(&mut file)?;
        unpack_zip(file, target)
    }
}

fn decrypt_fext(mut file: std::fs::File) -> Result<Vec<u8>> {
    use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::AeadInPlace};

    let mut version = [0u8; 1];
    let mut nonce = [0u8; 12];
    std::io::Read::read_exact(&mut file, &mut version)?;
    if version[0] != FEXT_HEADER[4] {
        bail!("Unsupported package format version");
    }
    std::io::Read::read_exact(&mut file, &mut nonce)?;

    let mut payload = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut payload)?;

    Aes256Gcm::new(FEXT_KEY.into())
        .decrypt_in_place(&Nonce::from(nonce), FEXT_HEADER, &mut payload)
        .map_err(|_| anyhow::anyhow!("Could not decrypt package"))?;
    Ok(payload)
}

fn unpack_zip(input: impl Read + Seek, target: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(input)
        .context("Not a valid extension package")?;

    if archive.len() > 256 {
        bail!("Package contains too many files");
    }

    std::fs::create_dir_all(target)?;
    let mut total_bytes = 0u64;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_symlink() {
            bail!("Package contains unsupported symbolic link");
        }
        let Some(relative) = entry.enclosed_name() else {
            bail!("Package contains unsafe path");
        };
        if relative.as_os_str().is_empty() {
            if entry.is_dir() {
                continue;
            }
            bail!("Package contains unsafe path");
        }
        if !relative.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            bail!("Package contains unsafe path");
        }

        let dest = target.join(&relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&dest)?;
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let remaining = MAX_UNPACK_BYTES.saturating_sub(total_bytes);
        if entry.size() > remaining {
            bail!("Package exceeds the maximum allowed size");
        }
        let mut out = std::fs::File::create_new(&dest)?;
        let written = std::io::copy(&mut (&mut entry).take(remaining.saturating_add(1)), &mut out)?;
        if written > remaining {
            bail!("Package exceeds the maximum allowed size");
        }
        total_bytes += written;

        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dest, std::fs::Permissions::from_mode((mode & 0o777) | 0o600))?;
        }
    }
    Ok(())
}

// ── List available services from installed extensions ──

pub fn available_services(extensions: &[Installed]) -> Vec<String> {
    let mut services = Vec::new();
    for ext in extensions {
        if ext.manifest.kind == ExtKind::Downloader && ext.manifest.package_format >= 3 {
            for svc in &ext.manifest.services {
                if !services.contains(svc) {
                    services.push(svc.clone());
                }
            }
        }
    }
    services
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_events_parse() {
        let track = r#"@flacora {"event":"track","title":"Song","artist":"Artist","album":"Album","cover":"https://x/1.jpg"}"#;
        assert!(matches!(parse_event(track), Some(Event::Track { .. })));

        let progress = r#"@flacora {"event":"progress","value":0.5}"#;
        assert!(matches!(parse_event(progress), Some(Event::Progress { value }) if (value - 0.5).abs() < 0.01));

        let saved = r#"@flacora {"event":"saved","path":"out/song.flac"}"#;
        assert!(matches!(parse_event(saved), Some(Event::Saved { path }) if path == "out/song.flac"));

        assert!(parse_event("not an event").is_none());
        assert!(parse_event(r#"@flacora {"event":"progress","value":1.7}"#)
            .is_some_and(|e| matches!(e, Event::Progress { value } if (value - 1.0).abs() < 0.01)));
    }

    #[test]
    fn saved_line_fallback() {
        assert_eq!(
            saved_line("Saved out/A - B.flac (12 bytes)").as_deref(),
            Some("out/A - B.flac")
        );
        assert_eq!(saved_line("Saved   "), None);
    }

    #[test]
    fn host_matching_works() {
        let hosts = vec!["tidal.com".to_string()];
        assert!(host_matches(&hosts, "listen.tidal.com"));
        assert!(host_matches(&hosts, "tidal.com"));
        assert!(!host_matches(&hosts, "example.com"));
    }

    #[test]
    fn id_validation_blocks_path_traversal() {
        assert!(is_valid_extension_id("apollo"));
        assert!(is_valid_extension_id("deezer-web"));
        assert!(is_valid_extension_id("my_ext_123"));
        assert!(!is_valid_extension_id(""));
        assert!(!is_valid_extension_id("../etc"));
        assert!(!is_valid_extension_id("/tmp/evil"));
        assert!(!is_valid_extension_id("UPPER"));
        assert!(!is_valid_extension_id("has space"));
        assert!(!is_valid_extension_id("has.dot"));
    }

    #[test]
    fn safe_relative_path_blocks_escapes() {
        assert!(is_safe_relative_path("bin/apollo"));
        assert!(is_safe_relative_path("apollo.exe"));
        assert!(!is_safe_relative_path(""));
        assert!(!is_safe_relative_path("/usr/bin/evil"));
        assert!(!is_safe_relative_path("../escape"));
        assert!(!is_safe_relative_path("bin/../../../etc/passwd"));
        assert!(!is_safe_relative_path("C:\\evil"));
    }

    #[test]
    fn fill_in_replaces_placeholders() {
        assert_eq!(
            fill_in("{url}", "https://x", "/out", "/data", "/browser", None),
            "https://x"
        );
        assert_eq!(
            fill_in("--output={output}", "u", "/out", "/d", "/b", None),
            "--output=/out"
        );
        assert_eq!(
            fill_in("{unknown}", "u", "/o", "/d", "/b", None),
            "{unknown}"
        );
    }
}
