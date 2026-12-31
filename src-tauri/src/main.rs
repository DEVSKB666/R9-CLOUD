#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod assistant_history;
mod assistant_picture;
mod downloader;
mod music_info;
mod listen_source;
mod stream_player;
mod appearance;
mod artwork;
mod accounts;
mod waveform_store;
mod catalog_transfer;
mod drive;
mod security;
#[cfg(all(dev, debug_assertions))]
mod dev_session;
mod google_login;
mod playback;
mod preview_cache;
mod playback_issue;
mod presets;
mod legacy;
mod updates;
mod diagnose;
mod logs;
mod remote;
mod chords;
mod fl_devices;
mod fl_link;
mod project_match;
#[cfg(target_os = "windows")]
mod fl_process;
mod fl_windows;
mod stems;
mod chord_ai;
mod project_bridge;
use r9_cloud_library::{
    audio, Library, LibraryConfig, LibraryStats, PreparedSample, SearchQuery,
    SearchResult, Settings,
};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tauri::{Emitter, Manager};
#[derive(Clone)]
pub struct State {
    pub library: Library,
    pub player: playback::Player,
    pub http: reqwest::Client,
    pub preview_gate: Arc<tokio::sync::RwLock<()>>,
    pub download_gate: Arc<tokio::sync::Mutex<()>>,
    pub catalog_gate: Arc<tokio::sync::Mutex<()>>,
    pub drag: Arc<Mutex<Option<(String, bool)>>>,
}
static PLAY_REQUEST:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
static CLIENT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static CLIENT_SEEK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PLAY_COMMIT: Mutex<()> = Mutex::new(());
type Response<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Response<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(err)?
        .map_err(err)
}
#[tauri::command]
async fn library_search(
    state: tauri::State<'_, State>,
    query: SearchQuery,
) -> Response<SearchResult> {
    let lib = state.library.clone();
    let result = blocking(move || lib.search(&query)).await?;
    // Look up the previews of the rows on screen in the background, so a click on
    // any of them goes straight to the CDN (no per-play API round trip).
    let cloud: Vec<String> = result.samples.iter().filter(|s| s.source == "cloud").map(|s| s.id.clone()).collect();
    if !cloud.is_empty() {
        let state = state.inner().clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = preview_cache::lookup(&state, cloud).await {
                tracing::debug!(%error, "Preview lookup skipped");
            }
        });
    }
    Ok(result)
}
/// Look up catalog sounds by id (e.g. "find similar" results), in the given order.
#[tauri::command]
async fn samples_by_ids(state: tauri::State<'_, State>, ids: Vec<String>) -> Response<Vec<r9_cloud_library::Sample>> {
    let lib = state.library.clone();
    blocking(move || {
        Ok(ids.iter().take(100).filter_map(|id| lib.record(id).ok().map(|r| r.sample)).collect())
    }).await
}
#[tauri::command]
async fn library_stats(state: tauri::State<'_, State>) -> Response<LibraryStats> {
    let lib = state.library.clone();
    blocking(move || lib.stats()).await
}
#[tauri::command]
async fn list_packs(state: tauri::State<'_, State>) -> Response<Value> {
    let library = state.library.clone();
    blocking(move || {
    let db = library.connect()?;
    let demo = library.settings()?.show_demo_sounds;
    let mut st = db.prepare(r9_cloud_library::library::PACK_LIST_SQL)?;
    let packs = st.query_map([demo], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, Option<String>>(5)?,
        ))
    })?.collect::<Result<Vec<_>, _>>()?;
    // One pass for every pack's folder list instead of one query + JSON parse per pack.
    let mut folders_by_pack: std::collections::HashMap<String, std::collections::BTreeSet<String>> = Default::default();
    let mut folders = db.prepare("SELECT DISTINCT COALESCE(NULLIF(json_extract(payload,'$.packId'),''),json_extract(payload,'$.pack')),json_extract(payload,'$.folderPath') FROM samples WHERE json_type(payload,'$.folderPath')='text' AND json_extract(payload,'$.folderPath')!='' AND COALESCE(json_extract(payload,'$.ownerHidden'),0)=0 AND NOT(json_extract(payload,'$.cloudState')='removed' AND vault_path IS NULL) AND (?1 OR json_extract(payload,'$.source')!='demo')")?;
    for row in folders.query_map([demo], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?)))? {
        let (pack, path) = row?;
        if let Some(pack) = pack {
            folders_by_pack.entry(pack).or_default().insert(path);
        }
    }
    // Pack label inferred from its sounds (automatic for new packs): genres, else
    // the series' genre, else the main instrument. A real catalog genre set by the
    // owner (not a placeholder like "Electronic") wins.
    let profiles = library.pack_profiles().unwrap_or_default();
    let names: std::collections::HashMap<String, String> = packs.iter().map(|p| (p.0.clone(), p.1.clone())).collect();
    let mut values = Vec::with_capacity(packs.len());
    for (id, name, color, count, genre, cover) in packs {
        let placeholder = ["", "uncategorized", "electronic", "unknown", "other"].contains(&genre.trim().to_lowercase().as_str());
        let genre = if placeholder { r9_cloud_library::library::pack_label(&id, &name, &profiles, &names) } else { genre };
        let folders = folders_by_pack.remove(&id).unwrap_or_default();
        values.push(json!({"id":id,"name":name,"color":color,"count":count,"genre":genre,"coverAssetId":cover,"folders":folders.into_iter().collect::<Vec<_>>() }));
    }
    Ok(json!(values))
    }).await
}
#[tauri::command]
async fn library_facets(state: tauri::State<'_, State>, query: Option<SearchQuery>) -> Response<Value> {
    let library = state.library.clone();
    blocking(move|| {
        // Splice-style facets for the current filters (instrument → sound types,
        // genres, tag cloud), classified automatically for every sound.
        let started = std::time::Instant::now();
        let smart = library.smart_facets(&query.unwrap_or_default())?;
        tracing::debug!(ms = started.elapsed().as_millis() as u64, "Smart facets");
        Ok(json!({ "smart": smart }))
    }).await.inspect_err(|error| tracing::warn!(%error, "Category filters could not be read"))
}
#[tauri::command(async)]
fn toggle_favorite(state: tauri::State<'_, State>, id: String) -> Response<bool> {
    state.library.favorite(&id).map_err(err)
}
#[tauri::command]
async fn refresh_catalog(app: tauri::AppHandle, state: tauri::State<'_, State>, full: Option<bool>) -> Response<Value> {
    let result = drive::sync_catalog(&state, Some(&app), full.unwrap_or(false)).await.map_err(|error| {
        let status = drive::catalog_failure_status(&error);
        let _ = app.emit("catalog-status", json!({ "status": status }));
        err(error)
    })?;
    drive::after_sync(&app, &state.library, &result).await;
    let _ = app.emit("library-changed", ());
    tauri::async_runtime::spawn(drive::complete_library(Some(app.clone()), state.inner().clone()));
    Ok(result)
}
#[tauri::command(async)]
fn notifications(state: tauri::State<'_, State>, mark_read: bool) -> Response<Value> {
    r9_cloud_library::cloud::Catalog::new(state.library.clone())
        .map_err(err)?
        .notifications(mark_read)
        .map_err(err)
}
#[tauri::command]
async fn prepare_sample(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    id: String,
) -> Response<PreparedSample> {
    drive::prepare_original(&app, &state, &id).await.map_err(err)
}
/// Fetches the selected sound's original ahead of a drag (see drive::warm_original).
#[tauri::command]
async fn warm_sample(state: tauri::State<'_, State>, id: String) -> Response<()> {
    drive::warm_original(&state, &id).await.map_err(err)
}
#[tauri::command]
fn cancel_sample_drag(state: tauri::State<'_, State>, gesture_id: String) {
    if let Ok(mut intent) = state.drag.lock() {
        if let Some((id, cancelled)) = intent.as_mut() {
            if id == &gesture_id {
                *cancelled = true;
            }
        }
    }
}
#[tauri::command]
async fn start_sample_drag(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, State>,
    id: String,
    gesture_id: String,
) -> Response<Value> {
    if uuid::Uuid::parse_str(&gesture_id).is_err() {
        return Err("Invalid drag gesture".into());
    }
    *state.drag.lock().map_err(err)? = Some((gesture_id.clone(), false));
    let prepared = drive::prepare_original(&app, &state, &id).await.map_err(err)?;
    let path = PathBuf::from(&prepared.path);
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
            let _ = tx.send(Ok(
                json!({"status":"prepared","path":path.to_string_lossy()}),
            ));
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
        .map(|_| json!({"status":"started"}))
        .map_err(err);
        let _ = tx.send(result);
    })
    .map_err(err)?;
    rx.await.map_err(err)?
}
#[tauri::command]
async fn play_sample(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    id: String,
    request_id: Option<u64>,
) -> Response<Value> {
    use playback_issue::PlaybackIssue;
    use std::sync::atomic::Ordering;
    let request = {
        let _guard = PLAY_COMMIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let client = request_id.unwrap_or(0);
        if client > 0 && client <= CLIENT_REQUEST.load(Ordering::SeqCst) { return Ok(json!({"superseded":true})); }
        if client > 0 { CLIENT_REQUEST.store(client, Ordering::SeqCst); }
        state.player.control("stop", None).map_err(err)?;
        state.player.begin_selection(id.clone());
        state.player.mark_requested();
        PLAY_REQUEST.fetch_add(1,Ordering::SeqCst)+1
    };
    let result = async {
        let sample = state.library.record(&id).map_err(|_| PlaybackIssue::Media)?.sample;
        if sample.source == "cloud" {
            let _guard = PLAY_COMMIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if PLAY_REQUEST.load(Ordering::SeqCst) != request {
                return Ok(json!({"superseded":true}));
            }
            state.player.control("stop", None).map_err(|_| PlaybackIssue::Unknown)?;
            tauri::async_runtime::spawn(start_cloud(state.inner().clone(), id.clone(), request));
            return Ok(json!({"id":id,"state":"connecting"}));
        }
        let source = match state.library.resolve_audio(&id) {
            Ok(path) => path,
            Err(_) => drive::preview(&app, &state, &id).await
                .map_err(|error| PlaybackIssue::classify(&error, PlaybackIssue::Media))?,
        };
        let decoded = blocking(move || audio::decode(&source)).await.map_err(|_| PlaybackIssue::Media)?;
        let _guard = PLAY_COMMIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if PLAY_REQUEST.load(Ordering::SeqCst) != request {
            return Ok(json!({"superseded":true}));
        }
        state.player.load(decoded, id.clone()).map_err(|error| PlaybackIssue::classify(&error, PlaybackIssue::Unknown))?;
        Ok(json!({"playing":true,"id":id}))
    }.await;
    if let Err(issue) = result {
        let _guard = PLAY_COMMIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if PLAY_REQUEST.load(Ordering::SeqCst) == request && !state.player.streaming.active() {
            state.player.fail_selection(id, issue);
        }
    }
    result.map_err(err)
}
#[tauri::command]
async fn listen_full(state: tauri::State<'_, State>, id: String, request_id: Option<u64>) -> Response<Value> {
    use std::sync::atomic::Ordering;
    let _guard = PLAY_COMMIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let client = request_id.unwrap_or(0);
    if client > 0 && client <= CLIENT_REQUEST.load(Ordering::SeqCst) { return Ok(json!({"superseded":true})); }
    if client > 0 { CLIENT_REQUEST.store(client, Ordering::SeqCst); }
    let request = PLAY_REQUEST.fetch_add(1, Ordering::SeqCst) + 1;
    state.player.control("stop", None).map_err(err)?;
    state.player.begin_selection(id.clone());
    state.player.mark_requested();
    tauri::async_runtime::spawn(start_cloud(state.inner().clone(), id.clone(), request));
    Ok(json!({"id":id,"requestId":client,"state":"connecting"}))
}

/// Cloud play: lossless preview from the disk cache (no network) or the CDN, played
/// from memory so seek and scrub are instant. Falls back to streaming the original
/// when the server has not derived a preview yet.
async fn start_cloud(state: State, id: String, request: u64) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let current = || PLAY_REQUEST.load(Ordering::SeqCst) == request;
    // 1. Disk cache: no network at all.
    if let Some((path, _)) = preview_cache::cached(&state, &id) {
        if let Ok(Ok(audio)) = tauri::async_runtime::spawn_blocking(move || preview_cache::decode(&path)).await {
            let _guard = PLAY_COMMIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !current() || state.player.load(audio, id.clone()).is_ok() {
                return;
            }
        }
        if !current() {
            return;
        }
    }

    // 2. CDN: play while downloading.
    struct PlayerSink {
        state: State,
        id: String,
        request: u64,
        abandoned: AtomicBool,
        started: AtomicBool,
    }
    impl preview_cache::Sink for PlayerSink {
        fn start(&self, audio: r9_cloud_library::audio::Audio, total: f64) -> Option<u64> {
            let _guard = PLAY_COMMIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !self.wanted() {
                return None;
            }
            let generation = self.state.player.load_partial(audio, self.id.clone(), total).ok()?;
            self.started.store(true, Ordering::Release);
            Some(generation)
        }
        fn extend(&self, generation: u64, audio: r9_cloud_library::audio::Audio, complete: bool) {
            self.state.player.extend(generation, audio, complete);
        }
        fn wanted(&self) -> bool {
            PLAY_REQUEST.load(Ordering::SeqCst) == self.request && !self.abandoned.load(Ordering::Acquire)
        }
    }
    let sink = std::sync::Arc::new(PlayerSink {
        state: state.clone(),
        id: id.clone(),
        request,
        abandoned: AtomicBool::new(false),
        started: AtomicBool::new(false),
    });
    let streamed = tokio::time::timeout(
        std::time::Duration::from_secs(4),
        preview_cache::stream_and_play(&state, &id, sink.clone()),
    )
    .await;
    match streamed {
        Ok(Ok(preview_cache::Streamed::Playing | preview_cache::Streamed::Superseded)) => return,
        Ok(Ok(preview_cache::Streamed::NoPreview)) => {}
        Ok(Err(error)) => tracing::warn!(%error, "Preview stream failed; streaming the original"),
        Err(_) => tracing::warn!("Preview stream too slow; streaming the original"),
    }

    // 3. No preview yet (or the CDN failed): stream the original.
    let _guard = PLAY_COMMIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    sink.abandoned.store(true, Ordering::Release);
    if current() && !sink.started.load(Ordering::Acquire) {
        if let Err(error) = state.player.streaming.start(state.clone(), id.clone(), 0.) {
            tracing::warn!(%error, "Streaming fallback could not start");
        }
    }
}

#[cfg(test)]
#[test]
fn every_registered_ipc_command_has_a_manifest_and_main_window_permission() {
    // Compilation alone does not catch a handler omitted from AppManifest:
    // Tauri then reports "not allowed / command not found" at runtime.
    let source = include_str!("main.rs");
    let handlers = source
        .rsplit_once(".invoke_handler(tauri::generate_handler![")
        .expect("typed IPC registration")
        .1
        .split_once("])")
        .unwrap()
        .0;
    let manifest = include_str!("../build.rs");
    let capability: Value = serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
    let permissions = capability["permissions"].as_array().unwrap();
    for command in handlers.split(',').map(str::trim).filter(|c| !c.is_empty()) {
        let command = command.rsplit("::").next().unwrap();
        assert!(manifest.contains(&format!("\"{command}\"")), "{command} missing from AppManifest");
        let permission = format!("allow-{}", command.replace('_', "-"));
        assert!(permissions.iter().any(|p| p.as_str() == Some(permission.as_str())), "{command} denied to main window");
    }
}
/// Tempo and key of a song the user chose, read on this computer from the
/// middle of the track. The file is not uploaded anywhere.
#[tauri::command]
async fn analyze_track(path: String) -> Response<Value> {
    blocking(move || {
        let path = std::path::PathBuf::from(path);
        anyhow::ensure!(path.is_file(), "Choose an audio file");
        let audio = r9_cloud_library::audio::decode_long(&path)?;
        let duration = audio.duration();
        let found = r9_cloud_library::audio::analyze(&audio.middle(30.0));
        Ok(json!({
            "bpm": found.bpm.map(|b| (b * 10.0).round() / 10.0),
            "key": found.key,
            "duration": duration,
            "name": path.file_stem().map(|n| n.to_string_lossy().into_owned()),
        }))
    })
    .await
}
#[tauri::command]
async fn warm_preview(_app: tauri::AppHandle,state: tauri::State<'_,State>,id:String)->Response<()> {
    let prefetch = state.inner().clone();
    let sample = id.clone();
    // Hover prefetch of the lossless preview; play then starts from disk.
    tauri::async_runtime::spawn(async move { let _ = preview_cache::fetch(&prefetch, &sample).await; });
    // Warming the original stream costs a playback grant per hovered sound (the
    // server allows 60/min per user); only do it when there is no preview to play.
    if !preview_cache::has_preview(state.inner(), &id) {
        listen_source::warm(state.inner().clone(), id).await;
    }
    Ok(())
}
#[tauri::command]
fn playback_control(
    state: tauri::State<'_, State>,
    action: String,
    value: Option<f64>,
    request_id: Option<u64>,
    seek_id: Option<u64>,
) -> Response<()> {
    let _guard = PLAY_COMMIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if request_id.is_some_and(|id| id > 0 && id != CLIENT_REQUEST.load(std::sync::atomic::Ordering::SeqCst)) {
        return Ok(());
    }
    if action == "seek" && seek_id.is_some_and(|id| {
        id <= CLIENT_SEEK.fetch_max(id, std::sync::atomic::Ordering::SeqCst)
    }) {
        return Ok(());
    }
    if action=="stop" {PLAY_REQUEST.fetch_add(1,std::sync::atomic::Ordering::SeqCst);}
    state.player.control(&action, value).map_err(err)
}
#[tauri::command(async)]
fn playback_status(state: tauri::State<'_, State>) -> Response<playback::Status> {
    let _guard = PLAY_COMMIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut status = state.player.status();
    status.request_id = CLIENT_REQUEST.load(std::sync::atomic::Ordering::SeqCst);
    Ok(status)
}
#[tauri::command]
async fn clear_preview_cache(state: tauri::State<'_, State>) -> Response<u64> {
    let _lock = state.preview_gate.write().await;
    let lib = state.library.clone();
    blocking(move || lib.clear_cache()).await
}
#[tauri::command(async)]
fn get_settings(state: tauri::State<'_, State>) -> Response<Settings> {
    let mut s = state.library.settings().map_err(err)?;
    s.drive_client_secret.clear();
    Ok(s)
}
#[tauri::command]
async fn save_settings(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    mut settings: Settings,
) -> Response<()> {
    remote::api_url(&settings, "/v1/catalog").map_err(err)?;
    if !settings.supabase_url.is_empty() {
        let url = url::Url::parse(&settings.supabase_url).map_err(err)?;
        if url.scheme() != "https" || url.username() != "" || url.password().is_some() {
            return Err("Supabase must use HTTPS without embedded credentials".into());
        }
    }
    // Only a change of server has to wait for a running catalog sync (its
    // cursor is reset). Preferences (theme, language, cache size) save at
    // once: waiting here held "Start listening" and every Settings control
    // for as long as a sync took.
    let old = state.library.settings().map_err(err)?;
    let server_changed = old.api_url != settings.api_url || old.supabase_url != settings.supabase_url;
    let _lock = if server_changed { Some(state.catalog_gate.lock().await) } else { None };
    if server_changed {
        remote::sign_out(&state).await.map_err(err)?;
        state
            .library
            .connect()
            .map_err(err)?
            .execute("DELETE FROM settings WHERE key IN('remote_catalog_cursor','catalog_full_cursor','catalog_full_counts','catalog_snapshot','catalog_waveforms_after')", [])
            .map_err(err)?;
    }
    settings.vps_auth_issuer = if old.api_url == settings.api_url {
        old.vps_auth_issuer
    } else {
        String::new()
    };
    settings.drive_client_id.clear();
    settings.drive_client_secret.clear();
    state.library.save_settings(&settings).map_err(err)?;
    if let Some(window) = app.get_webview_window("main") {
        appearance::apply(&window, &settings).map_err(err)?;
    }
    Ok(())
}
#[tauri::command]
async fn choose_vault_folder(state: tauri::State<'_, State>) -> Response<Option<String>> {
    let folder = rfd::AsyncFileDialog::new()
        .set_title("Storage for future DAW files. Existing files stay in place.")
        .pick_folder()
        .await;
    folder
        .map(|f| state.library.choose_vault(f.path()).map_err(err))
        .transpose()
}
/// The owner's management console lives on the web; open it in the system browser.
#[tauri::command]
fn open_admin_web() -> Response<()> {
    open::that("https://admin.r9clubradio.com").map_err(err)
}
/// Pages the readiness check links to. Only these open: the page never passes a URL.
fn help_link(name: &str) -> Option<&'static str> {
    match name {
        "loopmidi" => Some("https://www.tobias-erichsen.de/software/loopmidi.html"),
        "fl-studio" => Some("https://www.image-line.com/fl-studio-download/"),
        _ => None,
    }
}
#[tauri::command]
fn open_help_link(name: String) -> Response<()> {
    open::that(help_link(&name).ok_or("Unknown link")?).map_err(err)
}
#[tauri::command]
fn reveal_sample(state: tauri::State<'_, State>, id: String) -> Response<()> {
    let p = state.library.resolve_audio(&id).map_err(err)?;
    open::that(p.parent().ok_or("Invalid sample folder")?).map_err(err)
}
#[tauri::command]
async fn export_sample(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    id: String,
) -> Response<Option<String>> {
    let prepared = drive::prepare_original(&app, &state, &id).await.map_err(err)?;
    let name = Path::new(&prepared.path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let Some(target) = rfd::AsyncFileDialog::new()
        .set_title("Export sample")
        .set_file_name(&name)
        .save_file()
        .await
    else {
        return Ok(None);
    };
    let destination = target.path().to_path_buf();
    let output = destination.to_string_lossy().into_owned();
    blocking(move || {
        std::fs::copy(&prepared.path, &destination)?;
        Ok(())
    })
    .await?;
    Ok(Some(output))
}
#[tauri::command]
async fn backup_library(state: tauri::State<'_, State>) -> Response<String> {
    let lib = state.library.clone();
    blocking(move || Ok(lib.backup()?.to_string_lossy().into_owned())).await
}
#[tauri::command]
async fn remote_request(
    state: tauri::State<'_, State>,
    method: String,
    path: String,
    body: Option<Value>,
) -> Response<Value> {
    remote::request(&state, &method, &path, body)
        .await
        .map_err(err)
}
#[tauri::command]
async fn sign_out(state: tauri::State<'_, State>) -> Response<()> {
    remote::sign_out(&state).await.map_err(err)
}
#[tauri::command]
async fn get_session(state: tauri::State<'_, State>) -> Response<Value> {
    let session = remote::session(&state).await.map_err(err)?;
    remember_account(&state, &session);
    Ok(session)
}
/// Keep the one-tap sign-in list current whenever a session is confirmed. The
/// write is small; a failure only means the list misses this sign-in.
fn remember_account(state: &tauri::State<'_, State>, session: &Value) {
    let library = state.library.clone();
    let snapshot = session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = accounts::remember(&library, &snapshot) {
            tracing::debug!(%error, "Could not record the signed-in account");
        }
    });
}
/// The accounts this computer has signed in with, newest first (sign-in screen).
#[tauri::command]
async fn known_accounts(state: tauri::State<'_, State>) -> Response<Value> {
    let library = state.library.clone();
    blocking(move || Ok(Value::Array(accounts::list(&library)))).await
}
/// Remove one account from the one-tap sign-in list.
#[tauri::command]
async fn forget_account(state: tauri::State<'_, State>, email: String) -> Response<()> {
    let library = state.library.clone();
    blocking(move || accounts::forget(&library, &email)).await
}
#[tauri::command]
async fn sign_in_google(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, State>,
) -> Response<Value> {
    let result = google_login::sign_in(&state).await.map_err(err);
    let _ = window.set_focus();
    if let Ok(session) = &result {
        remember_account(&state, session);
        // Refresh download credentials with new session token.
        if let Some(dm) = window.try_state::<std::sync::Arc<downloader::manager::DownloadManager>>() {
            let dm = dm.inner().clone();
            if let Ok(settings) = state.library.settings() {
                let http = state.http.clone();
                tauri::async_runtime::spawn(async move {
                    if let Ok(Some(token)) = remote::access_token(&settings, &http).await {
                        dm.set_access_token(Some(token)).await;
                    }
                    dm.init_shared_creds().await;
                });
            }
        }
    }
    result
}
#[tauri::command]
fn cancel_google_sign_in() {
    google_login::cancel();
}

fn main() {
    logs::init();
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        fl_link::on_shortcut(app);
                    }
                })
                .build(),
        )
        .on_page_load(|_webview, _payload| {
            #[cfg(dev)]
            tracing::info!(window=_webview.label(), origin=%_payload.url().origin().ascii_serialization(), event=?_payload.event(), "Development page navigation");
        })
        .setup(|app| {
            // The first launch after the SampleVault -> R9 CLOUD rename moves the
            // old app data and ~/Music folders to their new names (legacy.rs).
            let (mut data, moved_data) = legacy::adopt_data_dir(&app.path().app_data_dir()?);
            if remote::owner_pilot() {
                data = data.join("owner-pilot");
            }
            // ~/Music on macOS, %USERPROFILE%\Music on Windows.
            let (music, moved_music) = legacy::adopt_music_dir(
                &app.path()
                    .audio_dir()
                    .or_else(|_| app.path().home_dir().map(|home| home.join("Music")))
                    .unwrap_or_else(|_| PathBuf::from(".")),
            );
            let library = Library::open(LibraryConfig {
                data_dir: data.clone(),
                music_dir: music,
                min_free_bytes: 10 * 1024 * 1024 * 1024,
            })?.with_background_facets();
            for moved in [moved_data, moved_music].into_iter().flatten() {
                match library.relocate(&moved.from, &moved.to) {
                    Ok(paths) => tracing::info!(paths, from=%moved.from.display(), to=%moved.to.display(), "Moved a SampleVault folder to its R9 CLOUD name"),
                    Err(error) => tracing::warn!(%error, "Stored paths could not follow a moved folder"),
                }
            }
            if let Err(error) = library.adopt_vault_name() {
                tracing::warn!(%error, "The DAW folder keeps its SampleVault name");
            }
            if remote::owner_pilot() {
                let mut settings = library.settings()?;
                settings.api_url = "http://127.0.0.1:18787".into();
                library.save_settings(&settings)?;
            }
            remote::migrate_release_api_url(&library)?;
            // Cache cleanup touches the disk only; keep it off the launch path.
            let cleanup = library.clone();
            let (home, data_dir) = (app.path().home_dir().ok(), data.clone());
            std::thread::spawn(move || {
                if let Some(home) = home {
                    let removed = legacy::retire_old_leftovers(&home, &data_dir);
                    if removed > 0 {
                        tracing::info!(removed, "Removed SampleVault leftovers");
                    }
                }
                match drive::retire_legacy_previews(&cleanup){Ok(bytes) if bytes>0=>tracing::info!(bytes,"Retired legacy cloud listening cache"),Err(_)=>tracing::warn!("Legacy listening cache cleanup deferred"),_=>{}}
            });
            // Written once, not on every launch.
            let drag_icon = data.join("drag-icon.png");
            let drag_png: &[u8] = include_bytes!("../icons/drag.png");
            if std::fs::metadata(&drag_icon).map(|m| m.len() != drag_png.len() as u64).unwrap_or(true) {
                std::fs::write(&drag_icon, drag_png)?;
            }
            let state = State {
                library: library.clone(),
                player: playback::Player::new(),
                http: remote::client(),
                preview_gate: Arc::new(tokio::sync::RwLock::new(())),
                download_gate: Arc::new(tokio::sync::Mutex::new(())),
                catalog_gate: Arc::new(tokio::sync::Mutex::new(())),
                drag: Arc::new(Mutex::new(None)),
            };
            
            let security_monitor = security::init(app);
            tauri::async_runtime::spawn(listen_source::warm_connection(state.http.clone()));
            {
                let player = state.player.clone();
                std::thread::spawn(move || player.prewarm());
            }
            {
                let warm = state.clone();
                tauri::async_runtime::spawn(async move { preview_cache::preconnect(&warm).await });
            }
            app.manage(state.clone());
            app.manage(security_monitor);
            // Music downloader manager — yt-dlp + ffmpeg bundled in app data.
            let dl_folder = app.path().audio_dir().map(|m| m.join("R9 CLOUD")).unwrap_or_else(|_| data.join("downloads"));
            let dl_manager = std::sync::Arc::new(
                downloader::manager::DownloadManager::new(data.clone(), dl_folder),
            );
            app.manage(dl_manager.clone());
            {
                let dm = dl_manager.clone();
                let settings = library.settings().ok();
                let http = state.http.clone();
                tauri::async_runtime::spawn(async move {
                    if let Some(s) = settings {
                        if let Ok(Some(token)) = remote::access_token(&s, &http).await {
                            dm.set_access_token(Some(token)).await;
                        }
                    }
                    dm.init_shared_creds().await;
                });
            }
            fl_link::start(app.handle(), &state);
            if let Some(window) = app.get_webview_window("main") {
                appearance::apply(&window, &library.settings()?)?;
                if remote::owner_pilot() {
                    window.set_title("R9-CLOUD Owner Pilot")?;
                }
                #[cfg(dev)]
                if let Some(url) = app.config().build.dev_url.as_ref() {
                    // Use the configured live server on every development launch.
                    window.navigate(url.clone())?;
                    window.show()?;
                    window.set_focus()?;
                    tracing::info!(origin=%url.origin().ascii_serialization(), "Opening development UI");
                }
            }
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(drive::resume_requested(handle.clone(), state.clone()));
            tauri::async_runtime::spawn(drive::watch_catalog(handle, state));
            // Cloud listeners keep metadata only. Demo audio is never created on startup.
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            analyze_track,
            updates::update_check,
            updates::update_install,
            updates::update_restart,
            updates::update_notify,
            appearance::mac_memory_gb,
            project_bridge::scan_plugins,
            project_bridge::open_project_in_fl,
            project_bridge::prepare_project,
            project_bridge::project_local_info,
            project_bridge::export_project_zip,
            presets::preset_search,
            presets::sync_presets,
            presets::prepare_preset,
            presets::start_preset_drag,
            presets::export_preset,
            presets::reveal_preset,
            presets::open_google_auth,
            presets::cover_preview,
            artwork::remote_image,
            waveform_store::waveform_load,
            waveform_store::waveform_save,
            library_search,
            samples_by_ids,
            library_stats,
            list_packs,
            library_facets,
            toggle_favorite,
            refresh_catalog,
            notifications,
            prepare_sample,
            known_accounts,
            forget_account,
            warm_sample,
            start_sample_drag,
            cancel_sample_drag,
            play_sample,
            listen_full,
            warm_preview,
            playback_control,
            playback_status,
            clear_preview_cache,
            get_settings,
            save_settings,
            choose_vault_folder,
            reveal_sample,
            open_admin_web,
            export_sample,
            backup_library,
            remote_request,
            sign_in_google,
            cancel_google_sign_in,
            sign_out,
            get_session,
            chord_ai::chord_ai_status,
            chord_ai::chord_ai_install,
            chord_ai::chord_ai_pick_file,
            chord_ai::chord_ai_start,
            chord_ai::chord_ai_cancel,
            chord_ai::chord_ai_job,
            chord_ai::chord_ai_history,
            chord_ai::chord_ai_open,
            chord_ai::chord_ai_save,
            chord_ai::chord_ai_delete,
            chord_ai::chord_ai_rekey,
            chord_ai::chord_ai_fl_project,
            project_match::project_match_open,
            project_match::project_match_recent,
            project_match::project_match_pick,
            project_match::matching_packs,
            chord_ai::chord_ai_play,
            stems::stems_status,
            stems::stems_job,
            stems::stems_install,
            stems::stems_pick_file,
            stems::stems_start,
            stems::stems_cancel,
            stems::stems_open,
            stems::stems_history,
            stems::stems_reveal,
            stems::stems_export,
            stems::stems_delete,
            stems::start_stem_drag,
            chords::chords_fl_icon,
            fl_link::fl_link_status,
            fl_link::fl_link_install,
            fl_link::fl_link_setup,
            open_help_link,
            diagnose::system_diagnose,
            diagnose::send_problem_report,
            chords::fl_choose_path,
            logs::log_client_error,
            fl_link::fl_link_ping,
            fl_link::fl_link_run,
            fl_link::fl_link_import,
            fl_link::chords_save_link_settings,
            fl_link::fl_link_pause_shortcut,
            stems::stem_player_load,
            stems::stem_player_control,
            stems::stem_player_track,
            stems::stem_player_status,
            security::commands::security_check_processes,
            security::commands::security_capture_screenshot,
            security::commands::security_capture_all_screens,
            security::commands::security_get_system_info,
            security::commands::security_get_events,
            security::commands::security_clear_events,
            security::commands::security_perform_full_check,
            downloader::commands::downloader_search,
            music_info::music_find_song,
            music_info::music_song,
            music_info::music_artist,
            music_info::music_similar_artists,
            music_info::music_charts,
            music_info::music_analyze_preview,
            music_info::music_play_preview,
            music_info::music_analyze_file,
            music_info::music_open_link,
            assistant_history::assistant_history_list,
            assistant_history::assistant_history_open,
            assistant_history::assistant_history_save,
            assistant_history::assistant_history_delete,
            assistant_history::assistant_history_clear,
            assistant_picture::assistant_picture_keep,
            assistant_picture::assistant_picture_open,
            assistant_picture::assistant_picture_save,
            downloader::commands::downloader_search_url,
            downloader::commands::downloader_enqueue,
            downloader::commands::downloader_list_jobs,
            downloader::commands::downloader_clear_finished,
            downloader::commands::downloader_cancel,
            downloader::commands::downloader_get_dir,
            downloader::commands::downloader_set_dir,
            downloader::commands::downloader_status,
            downloader::commands::downloader_init,
            downloader::commands::downloader_choose_dir,
            downloader::commands::downloader_reveal,
            downloader::commands::downloader_retry,
            downloader::commands::downloader_history,
            downloader::commands::downloader_clear_history,
            downloader::commands::downloader_delete_history,
            downloader::commands::downloader_storage_info,
            downloader::commands::downloader_creds_status,
            downloader::commands::downloader_quality_info,
            downloader::commands::downloader_set_deezer_arl,
            downloader::commands::downloader_set_qobuz,
            downloader::commands::downloader_tidal_start_login,
            downloader::commands::downloader_tidal_poll,
            downloader::commands::downloader_remove_creds,
            downloader::commands::downloader_set_cf_clearance,
            downloader::commands::downloader_lucida_auth,
            downloader::commands::downloader_list_extensions,
            downloader::commands::downloader_install_extension,
            downloader::commands::downloader_install_extension_dialog,
        ])
        .build(tauri::generate_context!())
        .expect("R9-CLOUD failed to launch")
        .run(|app, event| {
            if let tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::ThemeChanged(_),
                ..
            } = &event
            {
                if label == "main" {
                    if let (Some(window), Ok(settings)) = (
                        app.get_webview_window("main"),
                        app.state::<State>().library.settings(),
                    ) {
                        if settings.theme == "system" {
                            let _ = appearance::refresh_material(&window, &settings);
                        }
                    }
                }
            }
            #[cfg(target_os = "windows")]
            if let tauri::RunEvent::WindowEvent { label, event: tauri::WindowEvent::Resized(_), .. } = &event {
                use std::sync::atomic::{AtomicBool, Ordering};
                static HIDDEN: AtomicBool = AtomicBool::new(false);
                if let Some(window) = app.get_webview_window("main").filter(|_| label == "main") {
                    let hidden = window.is_minimized().unwrap_or(false);
                    if HIDDEN.swap(hidden, Ordering::Relaxed) != hidden {
                        appearance::trim_memory(&window, hidden);
                    }
                }
            }
            // Dock-icon click with no open window: macOS only (`RunEvent::Reopen` does
            // not exist on Windows/Linux, where closing the window quits the app).
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } = event
            {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.set_focus();
                } else {
                    if let Some(config) =
                        app.config().app.windows.iter().find(|w| w.label == "main")
                    {
                        if let Ok(builder) = tauri::WebviewWindowBuilder::from_config(app, config) {
                            if let Ok(window) = builder.build() {
                                if let Ok(settings) = app.state::<State>().library.settings() {
                                    let _ = appearance::apply(&window, &settings);
                                }
                            }
                        }
                    }
                }
            }
        });
}
