//! "Chords from a song": the optional chord/beat models (on the stems
//! runtime), background transcription jobs, and the saved chord charts in
//! `<vault>/Chords/<song>.json`.

use crate::stems::assets::{self as stem_assets, Asset};
use crate::{err, Response, State};
use anyhow::{ensure, Context, Result};
use r9_cloud_library::{
    chord_ai::{self as ai, Key, Models, Transcript, MODEL_FILES},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
};
use tauri::{Emitter, Manager};

/// `R9_CHORDS_MANIFEST` overrides it (an http(s) URL or a local path).
const MANIFEST_URL: &str =
    "https://github.com/DEVSKB666/R9-CLOUD-releases/releases/download/chords-v1/chords-manifest.json";
const AUDIO_EXTENSIONS: [&str; 9] = ["wav", "mp3", "flac", "aif", "aiff", "m4a", "ogg", "aac", "wv"];

#[derive(Deserialize)]
struct Manifest {
    version: u32,
    /// Keyed by file name, see [`MODEL_FILES`].
    files: HashMap<String, Asset>,
}

#[derive(Default, Deserialize, Serialize)]
struct Installed {
    files: HashMap<String, String>,
}

fn root(state: &State) -> PathBuf {
    state.library.config.data_dir.join("optional-features").join("chords")
}

fn model_dir(state: &State) -> PathBuf {
    root(state).join("model")
}

#[derive(Serialize)]
pub struct Status {
    pub installed: bool,
    pub runtime: bool,
    pub model: bool,
    pub supported: bool,
}

fn status(state: &State) -> Status {
    let stems = stem_assets::status(state);
    let runtime = stems.runtime;
    // The song's notes come from its separated parts: the stem model too.
    let model = MODEL_FILES.iter().all(|f| model_dir(state).join(f).is_file()) && stems.model;
    Status { installed: runtime && model, runtime, model, supported: stems.supported }
}

async fn manifest() -> Result<Manifest> {
    let source = std::env::var("R9_CHORDS_MANIFEST").unwrap_or_else(|_| MANIFEST_URL.into());
    let text = if source.starts_with("http://") || source.starts_with("https://") {
        stem_assets::download_client()
            .get(&source)
            .send()
            .await
            .context("Cannot reach the download server")?
            .error_for_status()
            .context("Chords from a song is not available for download yet")?
            .text()
            .await?
    } else {
        tokio::fs::read_to_string(&source).await?
    };
    let manifest: Manifest = serde_json::from_str(&text).context("Download manifest is damaged")?;
    ensure!(manifest.version == 1, "Please update R9-CLOUD to install this feature");
    for name in MODEL_FILES {
        ensure!(manifest.files.contains_key(name), "Download manifest is missing {name}");
    }
    Ok(manifest)
}

async fn install(app: Option<&tauri::AppHandle>, state: &State) -> Result<Status> {
    let manifest = manifest().await?;
    let path = root(state).join("installed.json");
    let mut installed: Installed = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    tokio::fs::create_dir_all(model_dir(state)).await?;
    for name in MODEL_FILES {
        let asset = &manifest.files[name];
        let target = model_dir(state).join(name);
        if target.is_file() && installed.files.get(name) == Some(&asset.sha256) {
            continue;
        }
        stem_assets::fetch(app, state, "chords-model", asset, &target).await?;
        installed.files.insert(name.to_string(), asset.sha256.clone());
        std::fs::write(&path, serde_json::to_vec(&installed)?)?;
    }
    // A new model replaces the loaded one on the next job.
    *models().lock().unwrap_or_else(|e| e.into_inner()) = None;
    // The runtime, and the stem model that separates a song's parts for its notes.
    stem_assets::install(app, state).await?;
    Ok(status(state))
}

/// Frees the loaded networks unless a job is using them.
pub(crate) fn release_models() {
    if let Ok(mut loaded) = models().try_lock() {
        *loaded = None;
    }
}

fn models() -> &'static Mutex<Option<Models>> {
    static MODELS: OnceLock<Mutex<Option<Models>>> = OnceLock::new();
    MODELS.get_or_init(|| Mutex::new(None))
}

fn job() -> &'static Mutex<Option<(String, Arc<AtomicBool>)>> {
    static JOB: OnceLock<Mutex<Option<(String, Arc<AtomicBool>)>>> = OnceLock::new();
    JOB.get_or_init(|| Mutex::new(None))
}

fn last_progress() -> &'static Mutex<Option<Value>> {
    static LAST: OnceLock<Mutex<Option<Value>>> = OnceLock::new();
    LAST.get_or_init(|| Mutex::new(None))
}

fn emit(app: &tauri::AppHandle, payload: Value) {
    let terminal = matches!(payload["stage"].as_str(), Some("done" | "error" | "cancelled"));
    if let Ok(mut last) = last_progress().lock() {
        *last = if terminal { None } else { Some(payload.clone()) };
    }
    let _ = app.emit("chord-ai-progress", payload);
}

fn charts_root(state: &State) -> PathBuf {
    state
        .library
        .vault_root()
        .unwrap_or_else(|_| state.library.config.music_dir.clone())
        .join("Chords")
}

/// Only chart files inside `<vault>/Chords` may be opened, saved or deleted.
fn guard(state: &State, path: &Path) -> Result<PathBuf> {
    let root = charts_root(state);
    std::fs::create_dir_all(&root)?;
    let root = root.canonicalize()?;
    let path = path.canonicalize().context("Chord chart not found")?;
    ensure!(
        path.starts_with(&root) && path.extension().is_some_and(|e| e == "json"),
        "This file is outside the chords folder"
    );
    Ok(path)
}

fn file_label(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    let out: String = cleaned.trim().trim_matches('.').chars().take(80).collect();
    if out.is_empty() {
        "Song".into()
    } else {
        out
    }
}

fn unique_file(root: &Path, base: &str) -> PathBuf {
    let mut candidate = root.join(format!("{base}.json"));
    let mut n = 2;
    while candidate.exists() {
        candidate = root.join(format!("{base} ({n}).json"));
        n += 1;
    }
    candidate
}

/// A saved chart: the transcript plus where it came from.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chart {
    pub title: String,
    pub source: String,
    pub created: String,
    /// Set by the app once the user edits chords.
    #[serde(default)]
    pub edited: bool,
    pub transcript: Transcript,
    /// Filled in when read: where the chart lives.
    #[serde(default, skip_deserializing)]
    pub file: String,
}

fn read_chart(path: &Path) -> Result<Chart> {
    let mut chart: Chart =
        serde_json::from_slice(&std::fs::read(path)?).context("This chord chart is damaged")?;
    chart.file = path.to_string_lossy().into_owned();
    chart.transcript.fill_in();
    Ok(chart)
}

/// The chord model's probabilities for a chart, next to it.
fn probs_path(chart: &Path) -> PathBuf {
    chart.with_extension("probs")
}

fn run_job(app: &tauri::AppHandle, state: &State, id: &str, source: &Path, cancel: &AtomicBool) -> Result<Chart> {
    let title = source.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let send = |stage: &str, done: usize, total: usize| {
        emit(app, json!({"jobId": id, "stage": stage, "done": done, "total": total, "title": title}));
    };
    let _using = crate::stems::UsingModels::begin();
    send("decoding", 0, 1);
    let mono = ai::load_mono(source)?;
    ensure!(!cancel.load(Ordering::Relaxed), "Cancelled");
    send("loading", 0, 1);
    let mut guard = models().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = Some(Models::load(&stem_assets::runtime_dir(state), &model_dir(state), true)?);
    }
    let m = guard.as_mut().expect("models loaded");
    let analysis = ai::transcribe(
        &mono,
        &mut m.chords,
        &mut m.beats,
        &m.info,
        &m.vocab,
        &mut |stage, done, total| send(stage, done, total),
        cancel,
    )?;
    let width: usize = m.info.heads.iter().sum();
    drop(guard);
    let mut analysis = analysis;
    // The chords stand on their own: if the notes cannot be had, the chart
    // has none (FL then voices the chords) rather than no chart at all.
    analysis.transcript.played = match played(state, source, &send, cancel) {
        Ok(p) => Some(p),
        Err(_) if cancel.load(Ordering::Relaxed) => anyhow::bail!("Cancelled"),
        Err(e) => {
            eprintln!("[chords] the song's notes: {e:#}");
            None
        }
    };
    let root = charts_root(state);
    std::fs::create_dir_all(&root)?;
    let path = unique_file(&root, &file_label(&title));
    ai::write_probs(&probs_path(&path), &analysis.probs, width)?;
    let transcript = analysis.transcript;
    let chart = Chart {
        title,
        source: source.to_string_lossy().into_owned(),
        created: chrono::Utc::now().to_rfc3339(),
        edited: false,
        transcript,
        file: String::new(),
    };
    std::fs::write(&path, serde_json::to_vec_pretty(&chart)?)?;
    read_chart(&path)
}

/// The notes the song plays: its bass and instruments separated (HTDemucs,
/// without vocals and drums), then Basic Pitch on each.
fn played(state: &State, source: &Path, send: &dyn Fn(&str, usize, usize), cancel: &AtomicBool) -> Result<ai::Played> {
    use r9_cloud_library::stems::{self, Mode, Options, Stage, Stem};
    use r9_cloud_library::{audio, notes_ai};
    let song = audio::decode_long(source)?;
    let options = Options { stems: vec![Stem::Bass, Stem::Instruments], mode: Mode::Standard, ..Options::default() };
    let total = stems::planned_segments(&song, &options);
    send("separating", 0, total);
    let parts = {
        let mut cache = crate::stems::model_cache().lock().unwrap_or_else(|e| e.into_inner());
        if cache.is_none() {
            let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
            *cache = Some(r9_cloud_library::stems_torch::TorchModel::load(
                &stem_assets::runtime_dir(state),
                &stem_assets::model_file(state),
                threads,
                true,
            )?);
        }
        let model = cache.as_mut().expect("stem model loaded");
        stems::separate(
            model,
            &song,
            &options,
            &mut |stage, done, _| {
                if stage == Stage::Separate {
                    send("separating", done, total)
                }
            },
            cancel,
        )?
    };
    ensure!(!cancel.load(Ordering::Relaxed), "Cancelled");
    let mut played = ai::Played::default();
    let count = parts.len();
    for (i, part) in parts.iter().enumerate() {
        let mono = audio::resample_hq(&part.audio.mono(), 1, part.audio.sample_rate, notes_ai::SAMPLE_RATE)?;
        let notes = notes_ai::transcribe(&mono, &mut |done, n| send("notes", i * n + done, count * n), cancel)?;
        match part.stem {
            Some(Stem::Bass) => played.bass = notes_ai::bass_line(notes, 60),
            Some(Stem::Instruments) => played.keys = notes,
            _ => {}
        }
    }
    Ok(played)
}

#[tauri::command(async)]
pub fn chord_ai_status(state: tauri::State<'_, State>) -> Response<Status> {
    Ok(status(&state))
}

#[tauri::command]
pub async fn chord_ai_install(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<Status> {
    install(Some(&app), &state).await.map_err(err)
}

#[tauri::command]
pub async fn chord_ai_pick_file() -> Response<Option<String>> {
    Ok(rfd::AsyncFileDialog::new()
        .set_title("Choose a song")
        .add_filter("Audio", &AUDIO_EXTENSIONS)
        .pick_file()
        .await
        .map(|f| f.path().to_string_lossy().into_owned()))
}

#[tauri::command(async)]
pub fn chord_ai_start(app: tauri::AppHandle, state: tauri::State<'_, State>, path: String) -> Response<String> {
    let source = PathBuf::from(&path);
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !source.is_file() || !AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        return Err("Choose an audio file (WAV, MP3, FLAC, AIFF, M4A, OGG)".into());
    }
    if !status(&state).installed {
        return Err("Install chords from a song first".into());
    }
    let job_id = uuid::Uuid::new_v4().to_string();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut current = job().lock().map_err(err)?;
        if current.is_some() {
            return Err("A song is already being listened to".into());
        }
        *current = Some((job_id.clone(), cancel.clone()));
    }
    let state = state.inner().clone();
    let id = job_id.clone();
    std::thread::Builder::new()
        .name("r9-chord-ai-job".into())
        .spawn(move || {
            let result = run_job(&app, &state, &id, &source, &cancel);
            *job().lock().unwrap_or_else(|e| e.into_inner()) = None;
            match result {
                Ok(chart) => emit(&app, json!({"jobId": id, "stage": "done", "result": chart})),
                Err(_) if cancel.load(Ordering::Relaxed) => emit(&app, json!({"jobId": id, "stage": "cancelled"})),
                Err(e) => emit(&app, json!({"jobId": id, "stage": "error", "error": format!("{e:#}")})),
            }
        })
        .map_err(err)?;
    Ok(job_id)
}

#[tauri::command]
pub fn chord_ai_cancel(job_id: String) {
    if let Ok(current) = job().lock() {
        if let Some((id, cancel)) = current.as_ref() {
            if *id == job_id {
                cancel.store(true, Ordering::Relaxed);
            }
        }
    }
}

#[tauri::command]
pub fn chord_ai_job() -> Option<Value> {
    last_progress().lock().ok().and_then(|l| l.clone())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub file: String,
    pub title: String,
    pub created: String,
    pub bpm: f64,
    pub duration: f64,
}

#[tauri::command]
pub async fn chord_ai_history(state: tauri::State<'_, State>) -> Response<Vec<HistoryItem>> {
    let root = charts_root(&state);
    crate::blocking(move || {
        let mut items = Vec::new();
        let Ok(entries) = std::fs::read_dir(&root) else {
            return Ok(items);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            if let Ok(chart) = read_chart(&path) {
                items.push(HistoryItem {
                    file: chart.file,
                    title: chart.title,
                    created: chart.created,
                    bpm: chart.transcript.bpm,
                    duration: chart.transcript.duration,
                });
            }
        }
        items.sort_by(|a, b| b.created.cmp(&a.created));
        Ok(items)
    })
    .await
}

#[tauri::command]
pub async fn chord_ai_open(state: tauri::State<'_, State>, file: String) -> Response<Chart> {
    let path = guard(&state, Path::new(&file)).map_err(err)?;
    crate::blocking(move || read_chart(&path)).await
}

/// Save the user's edits (chords only; the source and beats stay).
#[tauri::command]
pub async fn chord_ai_save(
    state: tauri::State<'_, State>,
    file: String,
    chords: Vec<r9_cloud_library::chord_ai::ChordSpan>,
) -> Response<Chart> {
    let path = guard(&state, Path::new(&file)).map_err(err)?;
    crate::blocking(move || {
        let mut chart = read_chart(&path)?;
        chart.transcript.chords = chords;
        chart.edited = true;
        std::fs::write(&path, serde_json::to_vec_pretty(&chart)?)?;
        read_chart(&path)
    })
    .await
}

/// Decode the chart's chords again, held to another key, from the saved
/// probabilities (no listening again). Edits to chords are replaced.
#[tauri::command]
pub async fn chord_ai_rekey(state: tauri::State<'_, State>, file: String, key: Key) -> Response<Chart> {
    let path = guard(&state, Path::new(&file)).map_err(err)?;
    let models = model_dir(&state);
    crate::blocking(move || {
        let (info, vocab) = ai::load_vocab(&models)?;
        let probs = ai::read_probs(&probs_path(&path), info.heads.iter().sum())?;
        let mut chart = read_chart(&path)?;
        let t = &chart.transcript;
        let grid = t.grid.unwrap_or_else(|| ai::fit_grid(&t.beats, &t.downbeats));
        let beats = ai::chord_beats(&grid, &t.beats, t.duration);
        let (chords, key) = ai::decode_song(&probs, &info.heads, &vocab, Some(key), &beats, grid.per_bar as usize);
        chart.transcript.chords = chords;
        chart.transcript.key = key;
        chart.edited = false;
        std::fs::write(&path, serde_json::to_vec_pretty(&chart)?)?;
        read_chart(&path)
    })
    .await
}

#[tauri::command]
pub async fn chord_ai_delete(state: tauri::State<'_, State>, file: String) -> Response<()> {
    let path = guard(&state, Path::new(&file)).map_err(err)?;
    let _ = std::fs::remove_file(probs_path(&path));
    std::fs::remove_file(path).map_err(err)
}

/// Play the chart's song in the multitrack player (controls and position
/// through the stem player commands).
#[tauri::command]
pub async fn chord_ai_play(
    state: tauri::State<'_, State>,
    file: String,
) -> Response<crate::stems::player::Status> {
    let path = guard(&state, Path::new(&file)).map_err(err)?;
    let chart = crate::blocking(move || read_chart(&path)).await?;
    let source = PathBuf::from(&chart.source);
    if !source.is_file() {
        return Err("The song file was moved or deleted".into());
    }
    crate::stems::load_song(&state, source).await
}

/// A recent FL Studio project and the songs in it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlProject {
    pub name: String,
    pub file: String,
    /// Milliseconds since 1970.
    pub modified: u64,
    pub autosave: bool,
    pub songs: Vec<r9_cloud_library::flp::Song>,
}

/// "PROJECT 136 (autosaved on 3-12-26 at 18h12)" -> ("PROJECT 136", true).
pub(crate) fn project_name(path: &Path) -> (String, bool) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    for marker in [" (autosaved", " (overwritten"] {
        if let Some(i) = stem.find(marker) {
            return (stem[..i].to_string(), true);
        }
    }
    (stem, false)
}

pub(crate) fn modified_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

/// What FL Studio has open, asked of FL itself (never guessed).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenProject {
    /// "closed": FL is not open. "connecting": FL is open and its R9 Link
    /// script has not answered yet. "restart": FL runs an older Link script
    /// (it loads the new one when it starts again). "open": `project` is the
    /// open project, its songs from the audio clips in it now.
    pub status: &'static str,
    /// FL's window title, as FL gave it.
    pub title: Option<String>,
    pub project: Option<FlProject>,
}

/// The project name in FL's window title: "Song.flp - FL Studio 2025",
/// "FL Studio 2025 - Song", "Song *" all give "Song"; a title naming no
/// project gives None.
pub(crate) fn title_project(title: &str) -> Option<String> {
    let mut name = title.trim().to_string();
    for sep in [" - ", " – ", " — "] {
        if let Some((a, b)) = name.split_once(sep) {
            let a_is_fl = a.trim_start().starts_with("FL Studio");
            name = if a_is_fl { b.to_string() } else { a.to_string() };
            break;
        }
    }
    let name = name.trim().trim_end_matches('*').trim();
    let name = name.strip_suffix(".flp").or_else(|| name.strip_suffix(".FLP")).unwrap_or(name).trim();
    if name.is_empty() || name.starts_with("FL Studio") || name.eq_ignore_ascii_case("untitled") {
        None
    } else {
        Some(name.to_string())
    }
}

pub(crate) fn fl_is_running() -> bool {
    #[cfg(target_os = "windows")]
    return crate::fl_windows::fl_running();
    #[allow(unreachable_code)]
    std::process::Command::new("/bin/ps")
        .args(["-Axo", "comm="])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.contains("FL Studio")))
        .unwrap_or(false)
}

/// The newest file of the named project among FL's recent projects (every FL
/// version's list) and its autosaves.
pub(crate) fn project_file(home: &Path, fl_data: &Path, name: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(xml) = std::fs::read_to_string(home.join("Library/Preferences/Image-Line/reg.xml")) {
        candidates.extend(r9_cloud_library::flp::all_recent_projects(&xml));
    }
    // Windows: the same lists are in the registry itself.
    #[cfg(target_os = "windows")]
    candidates.extend(crate::fl_windows::fl_recent_files().into_iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("flp"))));
    if let Ok(entries) = std::fs::read_dir(fl_data.join("FL Studio/Projects/Backup")) {
        candidates.extend(entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("flp"))));
    }
    candidates
        .into_iter()
        .filter(|p| project_name(p).0.to_lowercase() == name.to_lowercase() && p.is_file())
        .max_by_key(|p| modified_ms(p))
}

/// Where an audio clip's file is: the clip names it (FL names a channel
/// after its file), so it is the file of that name among the saved project's
/// samples, FL's own lists of audio files, or (Spotlight) anywhere on the Mac.
fn clip_file(name: &str, home: &Path, project: Option<&Path>) -> Option<PathBuf> {
    static FOUND: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    let found = FOUND.get_or_init(Default::default);
    let stem = r9_cloud_library::flp::clip_stem(name);
    if let Some(path) = found.lock().ok()?.get(&stem).cloned() {
        if path.is_file() {
            return Some(path);
        }
    }
    let matches = |p: &Path| r9_cloud_library::flp::is_audio(p) && p.file_stem().is_some_and(|s| s.to_string_lossy() == stem.as_str());
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(project) = project {
        if let Ok(bytes) = std::fs::read(project) {
            if let Ok(paths) = r9_cloud_library::flp::sample_paths(&bytes) {
                candidates.extend(paths.iter().map(|p| r9_cloud_library::flp::resolve(p, home)));
            }
        }
        // Moved with its project (another drive or computer): next to the .flp.
        candidates.extend(project.parent().and_then(|dir| std::fs::read_dir(dir).ok()).into_iter().flatten().flatten().map(|e| e.path()));
    }
    #[cfg(target_os = "windows")]
    candidates.extend(crate::fl_windows::fl_recent_files());
    if let Ok(xml) = std::fs::read_to_string(home.join("Library/Preferences/Image-Line/reg.xml")) {
        candidates.extend(r9_cloud_library::flp::audio_paths(&xml));
    }
    let mut path = candidates.into_iter().find(|p| matches(p) && p.is_file());
    if path.is_none() && cfg!(target_os = "macos") {
        let query = format!("kMDItemFSName == \"{}.*\"c", stem.replace('\\', "\\\\").replace('"', "\\\""));
        if let Ok(out) = std::process::Command::new("/usr/bin/mdfind").arg(query).output() {
            let mut hits: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout).lines().map(PathBuf::from).filter(|p| matches(p) && p.is_file()).collect();
            hits.sort_by_key(|p| std::cmp::Reverse(modified_ms(p)));
            path = hits.into_iter().next();
        }
    }
    let path = path?;
    found.lock().ok()?.insert(stem, path.clone());
    Some(path)
}

async fn open_project(app: &tauri::AppHandle, home: PathBuf) -> OpenProject {
    // FL's user data folder may be moved away from ~/Documents.
    let fl_data = crate::chords::fl_user_data(app).unwrap_or_else(|| home.join("Documents").join("Image-Line"));
    let Some(reply) = crate::fl_link::ask_open_project(app).await else {
        let status = if fl_is_running() { "connecting" } else { "closed" };
        return OpenProject { status, title: None, project: None };
    };
    let title = reply["title"].as_str().map(str::to_string);
    let Some(clips) = reply["clips"].as_array().cloned() else {
        // The Link script FL loaded is from before clips; FL loads the new one when it starts again.
        return OpenProject { status: "restart", title, project: None };
    };
    let clips: Vec<String> = clips.iter().filter_map(|c| c.as_str().map(str::to_string)).collect();
    let name = title.as_deref().and_then(title_project);
    let project = crate::blocking(move || {
        let file = name.as_deref().and_then(|n| project_file(&home, &fl_data, n));
        let mut songs: Vec<r9_cloud_library::flp::Song> = Vec::new();
        for clip in &clips {
            let Some(path) = clip_file(clip, &home, file.as_deref()) else { continue };
            if songs.iter().any(|s| Path::new(&s.path) == path) {
                continue;
            }
            let Some(seconds) = r9_cloud_library::flp::audio_seconds(&path) else { continue };
            if seconds >= 30.0 {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                songs.push(r9_cloud_library::flp::Song { path: path.to_string_lossy().into_owned(), name, seconds });
            }
        }
        Ok(FlProject {
            name: name.unwrap_or_else(|| "Untitled".into()),
            file: file.map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(),
            modified: 0,
            autosave: false,
            songs,
        })
    })
    .await
    .ok();
    OpenProject { status: "open", title, project }
}

#[tauri::command]
pub async fn chord_ai_fl_project(app: tauri::AppHandle) -> Response<OpenProject> {
    let home = app.path().home_dir().map_err(err)?;
    Ok(open_project(&app, home).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// cargo test -p r9-cloud --bin r9-cloud chord_ai::tests::published -- --ignored
    #[test]
    #[ignore]
    fn published_manifest_downloads_through_the_redirect() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let text = rt.block_on(async {
            stem_assets::download_client().get(MANIFEST_URL).send().await.unwrap().error_for_status().unwrap().text().await.unwrap()
        });
        let manifest: Manifest = serde_json::from_str(&text).expect("manifest parses");
        assert_eq!(manifest.version, 1);
        for name in MODEL_FILES {
            assert!(manifest.files.contains_key(name), "{name}");
        }
    }

    /// The whole way a user goes: download, unpack, load, and find the chords and
    /// parts of a song. CI runs it on Windows:
    /// cargo test -p r9-cloud --bin r9-cloud chord_ai::tests::installs -- --ignored
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "downloads about 350 MB"]
    async fn installs_and_runs_the_published_models() {
        let temp = tempfile::tempdir().unwrap();
        let state = crate::drive::transfer_tests::state(&temp, 1);
        let done = install(None, &state).await.unwrap();
        assert!(done.installed && done.supported);
        // Six seconds of a C major chord.
        let song = temp.path().join("song.wav");
        let frames = 44_100 * 6;
        let samples: Vec<f32> = (0..frames)
            .flat_map(|i| {
                let t = i as f32 / 44_100.0;
                let v: f32 = [261.63f32, 329.63, 392.0].iter().map(|f| (std::f32::consts::TAU * f * t).sin() * 0.2).sum();
                [v, v]
            })
            .collect();
        r9_cloud_library::audio::write_wav(&song, &r9_cloud_library::audio::Audio { samples, sample_rate: 44_100, channels: 2 }).unwrap();
        let (runtime, dir, model) = (stem_assets::runtime_dir(&state), model_dir(&state), stem_assets::model_file(&state));
        tokio::task::spawn_blocking(move || {
            let mut chords = Models::load(&runtime, &dir, false).unwrap();
            let found = chords.transcribe_file(&song, &mut |_, _, _| {}, &AtomicBool::new(false)).unwrap();
            assert!(found.transcript.duration > 5.0);
            r9_cloud_library::stems_torch::TorchModel::load(&runtime, &model, 2, false).unwrap();
        })
        .await
        .unwrap();
    }

    #[test]
    fn autosaves_are_named_after_their_project() {
        assert_eq!(project_name(Path::new("/b/PROJECT 136 (autosaved on 3-12-26 at 18h12).flp")), ("PROJECT 136".into(), true));
        assert_eq!(project_name(Path::new("/b/SKB ID (overwritten on 17-11-26 at 10h13).flp")), ("SKB ID".into(), true));
        assert_eq!(project_name(Path::new("/p/SKB ID.flp")), ("SKB ID".into(), false));
    }

    #[test]
    fn the_project_name_comes_from_fl_window_title() {
        assert_eq!(title_project("ขึ้นใจ.flp - FL Studio 2025").as_deref(), Some("ขึ้นใจ"));
        assert_eq!(title_project("FL Studio 2025 - SKB ID").as_deref(), Some("SKB ID"));
        assert_eq!(title_project("PROJECT 136 X EDIT.flp *").as_deref(), Some("PROJECT 136 X EDIT"));
        assert_eq!(title_project("FL Studio 2025"), None);
        assert_eq!(title_project("untitled.flp - FL Studio 2025"), None);
        assert_eq!(title_project(""), None);
    }

    #[test]
    fn labels_are_safe_file_names() {
        assert_eq!(file_label("a/b:c?"), "a_b_c_");
        assert_eq!(file_label("  ..  "), "Song");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Song.json"), "{}").unwrap();
        assert_eq!(unique_file(dir.path(), "Song"), dir.path().join("Song (2).json"));
    }
}
