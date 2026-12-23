//! Stem separation: optional-feature install, background jobs, results in the
//! vault (`<vault>/Stems/<song>/`), drag/export, and the multitrack player.

pub(crate) mod assets;
pub(crate) mod player;

use crate::{err, Response, State};
use anyhow::{ensure, Context, Result};
use r9_cloud_library::{
    audio::{decode_long, waveform, write_wav},
    stems::{planned_segments, separate, Options, Stage},
    stems_torch::TorchModel,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
};
use tauri::Emitter;

const PEAK_BINS: usize = 900;
const AUDIO_EXTENSIONS: [&str; 9] = ["wav", "mp3", "flac", "aif", "aiff", "m4a", "ogg", "aac", "wv"];

fn player() -> &'static player::StemPlayer {
    static PLAYER: OnceLock<player::StemPlayer> = OnceLock::new();
    PLAYER.get_or_init(Default::default)
}

/// How long the loaded networks stay after the last job. Loading again costs a
/// few seconds; keeping them costs hundreds of MB.
const KEEP_MODELS: std::time::Duration = std::time::Duration::from_secs(120);

/// Counts jobs that started or ended, so an old timer knows it is out of date.
static USES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Held while a job uses the networks; frees them a while after the last one.
pub(crate) struct UsingModels;
impl UsingModels {
    pub(crate) fn begin() -> Self {
        USES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self
    }
}
impl Drop for UsingModels {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering;
        let mine = USES.fetch_add(1, Ordering::SeqCst) + 1;
        std::thread::spawn(move || {
            std::thread::sleep(KEEP_MODELS);
            if USES.load(Ordering::SeqCst) != mine {
                return;
            }
            // Busy again right now: that job sets its own timer when it ends.
            if let Ok(mut model) = model_cache().try_lock() {
                *model = None;
            }
            crate::chord_ai::release_models();
            tracing::info!("AI models released");
        });
    }
}

/// The loaded network, kept between jobs that follow each other.
pub(crate) fn model_cache() -> &'static Mutex<Option<TorchModel>> {
    static MODEL: OnceLock<Mutex<Option<TorchModel>>> = OnceLock::new();
    MODEL.get_or_init(|| Mutex::new(None))
}

fn job() -> &'static Mutex<Option<(String, Arc<AtomicBool>)>> {
    static JOB: OnceLock<Mutex<Option<(String, Arc<AtomicBool>)>>> = OnceLock::new();
    JOB.get_or_init(|| Mutex::new(None))
}

fn stems_root(state: &State) -> PathBuf {
    state
        .library
        .vault_root()
        .unwrap_or_else(|_| state.library.config.music_dir.clone())
        .join("Stems")
}

/// Only paths inside `<vault>/Stems` may be played, dragged or exported.
fn guard(state: &State, path: &Path) -> Result<PathBuf> {
    let root = stems_root(state);
    std::fs::create_dir_all(&root)?;
    let root = root.canonicalize()?;
    let path = path.canonicalize().context("Stem file not found")?;
    ensure!(path.starts_with(&root), "This file is outside the stems folder");
    Ok(path)
}

fn file_label(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    let mut out: String = cleaned.chars().take(80).collect();
    if out.is_empty() {
        out = "Song".into();
    }
    out
}

fn unique_folder(root: &Path, base: &str) -> PathBuf {
    let mut candidate = root.join(base);
    let mut n = 2;
    while candidate.exists() {
        candidate = root.join(format!("{base} ({n})"));
        n += 1;
    }
    candidate
}

#[derive(Serialize, Clone)]
pub struct StemFile {
    pub name: String,
    pub path: String,
    pub peaks: Vec<f32>,
    pub duration: f64,
}

#[derive(Serialize, Clone)]
pub struct StemSet {
    pub folder: String,
    pub title: String,
    pub stems: Vec<StemFile>,
    pub created: Option<String>,
    pub hq: bool,
}

const ORDER: [&str; 5] = ["drums", "bass", "instruments", "vocals", "residual"];

fn open_set(folder: &Path) -> Result<StemSet> {
    let meta: Value = std::fs::read(folder.join("stems.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    let mut stems = Vec::new();
    for name in ORDER {
        let path = folder.join(format!("{name}.wav"));
        if !path.is_file() {
            continue;
        }
        let audio = decode_long(&path)?;
        stems.push(StemFile {
            name: name.into(),
            path: path.to_string_lossy().into_owned(),
            peaks: waveform(&audio, PEAK_BINS),
            duration: audio.duration(),
        });
    }
    ensure!(!stems.is_empty(), "No stems in this folder");
    Ok(StemSet {
        folder: folder.to_string_lossy().into_owned(),
        title: meta["title"].as_str().map(String::from).unwrap_or_else(|| {
            folder.file_name().unwrap_or_default().to_string_lossy().into_owned()
        }),
        stems,
        created: meta["created"].as_str().map(String::from),
        hq: meta["options"]["hq"].as_bool().unwrap_or(false),
    })
}

/// Last progress of the running job, so a reloaded UI can pick it up again.
fn last_progress() -> &'static Mutex<Option<Value>> {
    static LAST: OnceLock<Mutex<Option<Value>>> = OnceLock::new();
    LAST.get_or_init(|| Mutex::new(None))
}

fn emit(app: &tauri::AppHandle, payload: Value) {
    let terminal = matches!(payload["stage"].as_str(), Some("done" | "error" | "cancelled"));
    if let Ok(mut last) = last_progress().lock() {
        *last = if terminal { None } else { Some(payload.clone()) };
    }
    let _ = app.emit("stems-progress", payload);
}

const THUMB_BINS: usize = 64;

/// Small per-stem peak lines for history cards.
fn thumbs_of<'a>(stems: impl Iterator<Item = (&'a str, &'a r9_cloud_library::audio::Audio)>) -> Value {
    let mut map = serde_json::Map::new();
    for (name, audio) in stems {
        map.insert(name.to_string(), json!(waveform(audio, THUMB_BINS)));
    }
    Value::Object(map)
}

fn run_job(
    app: &tauri::AppHandle,
    state: &State,
    job_id: &str,
    source: &Path,
    options: &Options,
    cancel: &AtomicBool,
) -> Result<StemSet> {
    let song = source
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let progress = |stage: &str, done: usize, total: usize| {
        emit(
            app,
            json!({"jobId": job_id, "stage": stage, "done": done, "total": total, "song": song}),
        );
    };
    let _using = UsingModels::begin();
    progress("decoding", 0, 0);
    let audio = decode_long(source)?;
    let total = planned_segments(&audio, options);

    progress("loading", 0, total);
    let mut cache = model_cache().lock().unwrap_or_else(|e| e.into_inner());
    if cache.is_none() {
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        *cache = Some(TorchModel::load(
            &assets::runtime_dir(state),
            &assets::model_file(state),
            threads,
            true,
        )?);
    }
    let model = cache.as_mut().expect("model loaded");

    let mut first = 0usize;
    let stems = separate(
        model,
        &audio,
        options,
        &mut |stage, done, count| {
            let done = match stage {
                Stage::Separate => {
                    first = count;
                    done
                }
                Stage::Refine => first + done,
            };
            let name = match stage {
                Stage::Separate => "separating",
                Stage::Refine => "refining",
            };
            progress(name, done, total.max(done));
        },
        cancel,
    )?;
    drop(cache);
    ensure!(!cancel.load(Ordering::Relaxed), "Separation cancelled");

    progress("writing", total, total);
    let title = source
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let root = stems_root(state);
    std::fs::create_dir_all(&root)?;
    let bytes: u64 = stems.iter().map(|s| s.audio.samples.len() as u64 * 4).sum();
    state.library.ensure_space(&root, bytes)?;
    let folder = unique_folder(&root, &file_label(&title));
    let staging = folder.with_extension("partial");
    std::fs::create_dir_all(&staging)?;
    let result = (|| -> Result<()> {
        for s in &stems {
            write_wav(&staging.join(format!("{}.wav", s.name)), &s.audio)?;
        }
        std::fs::write(
            staging.join("stems.json"),
            serde_json::to_vec_pretty(&json!({
                "title": title,
                "source": source.to_string_lossy(),
                "created": chrono::Utc::now().to_rfc3339(),
                "options": options,
                "model": "htdemucs",
                "duration": audio.duration(),
                "thumbs": thumbs_of(stems.iter().map(|s| (s.name.as_str(), &s.audio))),
            }))?,
        )?;
        std::fs::rename(&staging, &folder)?;
        Ok(())
    })();
    if let Err(e) = result {
        std::fs::remove_dir_all(&staging).ok();
        return Err(e);
    }
    Ok(StemSet {
        folder: folder.to_string_lossy().into_owned(),
        title,
        created: Some(chrono::Utc::now().to_rfc3339()),
        hq: options.hq,
        stems: stems
            .iter()
            .map(|s| StemFile {
                name: s.name.clone(),
                path: folder.join(format!("{}.wav", s.name)).to_string_lossy().into_owned(),
                peaks: waveform(&s.audio, PEAK_BINS),
                duration: s.audio.duration(),
            })
            .collect(),
    })
}

#[tauri::command(async)]
pub fn stems_status(state: tauri::State<'_, State>) -> Response<assets::Status> {
    Ok(assets::status(&state))
}

#[tauri::command]
pub async fn stems_install(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
) -> Response<assets::Status> {
    assets::install(Some(&app), &state).await.map_err(err)
}

#[tauri::command]
pub async fn stems_pick_file() -> Response<Option<String>> {
    Ok(rfd::AsyncFileDialog::new()
        .set_title("Choose a song")
        .add_filter("Audio", &AUDIO_EXTENSIONS)
        .pick_file()
        .await
        .map(|f| f.path().to_string_lossy().into_owned()))
}

#[tauri::command]
pub async fn stems_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    path: String,
    options: Options,
) -> Response<String> {
    let source = PathBuf::from(&path);
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !source.is_file() || !AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        return Err("Choose an audio file (WAV, MP3, FLAC, AIFF, M4A, OGG)".into());
    }
    if !assets::status(&state).installed {
        return Err("Install stem separation first".into());
    }
    let job_id = uuid::Uuid::new_v4().to_string();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut current = job().lock().map_err(err)?;
        if current.is_some() {
            return Err("A song is already being separated".into());
        }
        *current = Some((job_id.clone(), cancel.clone()));
    }
    let state = state.inner().clone();
    let id = job_id.clone();
    std::thread::Builder::new()
        .name("r9-stems-job".into())
        .spawn(move || {
            let result = run_job(&app, &state, &id, &source, &options, &cancel);
            *job().lock().unwrap_or_else(|e| e.into_inner()) = None;
            match result {
                Ok(set) => emit(&app, json!({"jobId": id, "stage": "done", "result": set})),
                Err(e) if cancel.load(Ordering::Relaxed) => {
                    let _ = e;
                    emit(&app, json!({"jobId": id, "stage": "cancelled"}))
                }
                Err(e) => emit(&app, json!({"jobId": id, "stage": "error", "error": format!("{e:#}")})),
            }
        })
        .map_err(err)?;
    Ok(job_id)
}

#[tauri::command]
pub fn stems_cancel(job_id: String) {
    if let Ok(current) = job().lock() {
        if let Some((id, flag)) = current.as_ref() {
            if *id == job_id {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }
}

#[tauri::command]
pub async fn stems_open(state: tauri::State<'_, State>, folder: String) -> Response<StemSet> {
    let folder = guard(&state, Path::new(&folder)).map_err(err)?;
    crate::blocking(move || open_set(&folder)).await
}

#[derive(Serialize)]
pub struct HistoryItem {
    folder: String,
    title: String,
    created: Option<String>,
    stems: usize,
    names: Vec<String>,
    duration: Option<f64>,
    hq: bool,
    thumbs: Value,
}

/// Read a split's metadata, filling in thumbnails/duration for older splits
/// (computed once and written back).
fn history_item(path: &Path) -> Option<HistoryItem> {
    let names: Vec<String> = ORDER
        .iter()
        .filter(|n| path.join(format!("{n}.wav")).is_file())
        .map(|n| n.to_string())
        .collect();
    if names.is_empty() {
        return None;
    }
    let meta_path = path.join("stems.json");
    let mut meta: Value = std::fs::read(&meta_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({}));
    if !meta["thumbs"].is_object() {
        let decoded: Vec<(String, r9_cloud_library::audio::Audio)> = names
            .iter()
            .filter_map(|n| decode_long(&path.join(format!("{n}.wav"))).ok().map(|a| (n.clone(), a)))
            .collect();
        if let Some(obj) = meta.as_object_mut() {
            obj.insert("thumbs".into(), thumbs_of(decoded.iter().map(|(n, a)| (n.as_str(), a))));
            if let Some((_, a)) = decoded.first() {
                obj.insert("duration".into(), json!(a.duration()));
            }
            if let Ok(bytes) = serde_json::to_vec_pretty(&meta) {
                std::fs::write(&meta_path, bytes).ok();
            }
        }
    }
    Some(HistoryItem {
        folder: path.to_string_lossy().into_owned(),
        title: meta["title"].as_str().map(String::from).unwrap_or_else(|| {
            path.file_name().unwrap_or_default().to_string_lossy().into_owned()
        }),
        created: meta["created"].as_str().map(String::from),
        stems: names.len(),
        names,
        duration: meta["duration"].as_f64(),
        hq: meta["options"]["hq"].as_bool().unwrap_or(false),
        thumbs: meta["thumbs"].clone(),
    })
}

#[tauri::command]
pub fn stems_job() -> Option<Value> {
    last_progress().lock().ok().and_then(|v| v.clone())
}

#[tauri::command]
pub async fn stems_history(state: tauri::State<'_, State>) -> Response<Vec<HistoryItem>> {
    let root = stems_root(&state);
    crate::blocking(move || {
        let mut items = Vec::new();
        let Ok(entries) = std::fs::read_dir(&root) else {
            return Ok(items);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || path.extension().is_some_and(|e| e == "partial") {
                continue;
            }
            if let Some(item) = history_item(&path) {
                items.push(item);
            }
        }
        items.sort_by(|a, b| b.created.cmp(&a.created));
        Ok(items)
    })
    .await
}

#[tauri::command]
pub fn stems_reveal(state: tauri::State<'_, State>, path: String) -> Response<()> {
    let path = guard(&state, Path::new(&path)).map_err(err)?;
    let target = if path.is_dir() { path.clone() } else { path.parent().unwrap_or(&path).to_path_buf() };
    open::that(target).map_err(err)
}

#[tauri::command]
pub async fn stems_export(state: tauri::State<'_, State>, folder: String) -> Response<Option<String>> {
    let folder = guard(&state, Path::new(&folder)).map_err(err)?;
    let Some(target) = rfd::AsyncFileDialog::new()
        .set_title("Export stems to folder")
        .pick_folder()
        .await
    else {
        return Ok(None);
    };
    let name = folder.file_name().unwrap_or_default().to_owned();
    let destination = unique_folder(target.path(), &name.to_string_lossy());
    let out = destination.to_string_lossy().into_owned();
    crate::blocking(move || {
        std::fs::create_dir_all(&destination)?;
        for entry in std::fs::read_dir(&folder)?.flatten() {
            let p = entry.path();
            if p.extension().is_some_and(|e| e == "wav") {
                std::fs::copy(&p, destination.join(entry.file_name()))?;
            }
        }
        Ok(())
    })
    .await?;
    Ok(Some(out))
}

#[tauri::command]
pub async fn stems_delete(state: tauri::State<'_, State>, folder: String) -> Response<()> {
    let folder = guard(&state, Path::new(&folder)).map_err(err)?;
    ensure_not_root(&state, &folder).map_err(err)?;
    player().control("unload", None).ok();
    crate::blocking(move || Ok(std::fs::remove_dir_all(&folder)?)).await
}

fn ensure_not_root(state: &State, folder: &Path) -> Result<()> {
    let root = stems_root(state).canonicalize()?;
    ensure!(folder != root && folder.parent() == Some(root.as_path()), "Invalid stems folder");
    Ok(())
}

#[tauri::command]
pub async fn start_stem_drag(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, State>,
    path: String,
    gesture_id: String,
) -> Response<Value> {
    if uuid::Uuid::parse_str(&gesture_id).is_err() {
        return Err("Invalid drag gesture".into());
    }
    let path = guard(&state, Path::new(&path)).map_err(err)?;
    *state.drag.lock().map_err(err)? = Some((gesture_id.clone(), false));
    let icon = state.library.config.data_dir.join("drag-icon.png");
    let intent = state.drag.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let active = intent
            .lock()
            .ok()
            .and_then(|v| v.clone())
            .is_some_and(|(g, cancelled)| g == gesture_id && !cancelled);
        #[cfg(target_os = "macos")]
        let pressed = objc2_app_kit::NSEvent::pressedMouseButtons() & 1 == 1;
        #[cfg(not(target_os = "macos"))]
        let pressed = true;
        if !active || !pressed {
            let _ = tx.send(Ok(json!({"status": "prepared"})));
            return;
        }
        let result = drag::start_drag(
            &window,
            drag::DragItem::Files(vec![path]),
            drag::Image::File(icon),
            |_, _| {},
            drag::Options {
                mode: drag::DragMode::Copy,
                ..Default::default()
            },
        )
        .map(|_| json!({"status": "started"}))
        .map_err(err);
        let _ = tx.send(result);
    })
    .map_err(err)?;
    rx.await.map_err(err)?
}

/// Load one song the user chose (not a stem) into the multitrack player;
/// the chords page plays the song under its chord chart.
pub(crate) async fn load_song(state: &State, path: PathBuf) -> Response<player::Status> {
    state.player.control("pause", None).ok();
    crate::blocking(move || player().load(vec![path])).await
}

#[tauri::command]
pub async fn stem_player_load(
    state: tauri::State<'_, State>,
    paths: Vec<String>,
) -> Response<player::Status> {
    let paths = paths
        .iter()
        .map(|p| guard(&state, Path::new(p)))
        .collect::<Result<Vec<_>>>()
        .map_err(err)?;
    // One thing plays at a time: pause the library player.
    state.player.control("pause", None).ok();
    crate::blocking(move || player().load(paths)).await
}

#[tauri::command]
pub fn stem_player_control(
    state: tauri::State<'_, State>,
    action: String,
    value: Option<f64>,
) -> Response<player::Status> {
    if action == "play" || action == "toggle" {
        state.player.control("pause", None).ok();
    }
    player().control(&action, value).map_err(err)?;
    Ok(player().status())
}

#[tauri::command]
pub fn stem_player_track(index: usize, gain: f32, mute: bool, solo: bool) -> Response<()> {
    player().set_track(index, gain, mute, solo).map_err(err)
}

#[tauri::command(async)]
pub fn stem_player_status() -> player::Status {
    player().status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_labels_are_safe() {
        assert_eq!(file_label("My: Song/Mix?"), "My_ Song_Mix_");
        assert_eq!(file_label("  ...  "), "Song");
        assert_eq!(file_label("เพลงไทย"), "เพลงไทย");
        assert_eq!(file_label(&"a".repeat(200)).chars().count(), 80);
    }

    #[test]
    fn history_backfills_thumbnails_for_old_splits() {
        let dir = tempfile::tempdir().unwrap();
        let split = dir.path().join("Old song");
        std::fs::create_dir(&split).unwrap();
        let audio = r9_cloud_library::audio::Audio {
            samples: (0..4410).flat_map(|i| {
                let v = (i as f32 * 0.05).sin() * 0.5;
                [v, v]
            }).collect(),
            sample_rate: 44_100,
            channels: 2,
        };
        write_wav(&split.join("drums.wav"), &audio).unwrap();
        write_wav(&split.join("vocals.wav"), &audio).unwrap();
        std::fs::write(split.join("stems.json"), r#"{"title":"Old song","options":{"hq":true}}"#).unwrap();

        let item = history_item(&split).unwrap();
        assert_eq!(item.names, ["drums", "vocals"]);
        assert!(item.hq);
        assert_eq!(item.thumbs["drums"].as_array().unwrap().len(), THUMB_BINS);
        assert!((item.duration.unwrap() - 0.1).abs() < 1e-6);
        // Written back so the next listing does not decode again.
        let meta: Value = serde_json::from_slice(&std::fs::read(split.join("stems.json")).unwrap()).unwrap();
        assert!(meta["thumbs"]["vocals"].is_array());
        assert!(history_item(&dir.path().join("missing")).is_none());
    }

    #[test]
    fn unique_folder_adds_a_counter() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Song")).unwrap();
        std::fs::create_dir(dir.path().join("Song (2)")).unwrap();
        assert_eq!(unique_folder(dir.path(), "Song"), dir.path().join("Song (3)"));
        assert_eq!(unique_folder(dir.path(), "New"), dir.path().join("New"));
    }
}
