//! Tauri commands exposed to the frontend.

use crate::downloader::manager::DownloadManager;
use crate::downloader::types::*;
use std::sync::Arc;

type Res<T> = Result<T, String>;
fn err(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

/// Search for tracks across streaming services.
#[tauri::command]
pub async fn downloader_search(
    state: tauri::State<'_, Arc<DownloadManager>>,
    query: String,
    service: Option<Service>,
    max_results: Option<usize>,
) -> Res<Vec<SearchResult>> {
    let service = service.unwrap_or(Service::Youtube);
    let max = max_results.unwrap_or(20).min(50);
    state.search(&query, service, max).await.map_err(err)
}

/// What a pasted link leads to.
#[tauri::command]
pub async fn downloader_search_url(
    state: tauri::State<'_, Arc<DownloadManager>>,
    url: String,
) -> Res<Vec<SearchResult>> {
    state.open_link(url.trim()).await.map_err(err)
}

/// Enqueue a download.
#[tauri::command]
pub async fn downloader_enqueue(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<DownloadManager>>,
    result: SearchResult,
    quality: Option<Quality>,
) -> Res<String> {
    let quality = quality.unwrap_or_default();
    let id = state.enqueue(&result, quality).await;
    state.inner().pump(app);
    Ok(id)
}

/// List all download jobs.
#[tauri::command]
pub async fn downloader_list_jobs(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<Vec<DownloadJob>> {
    Ok(state.list_jobs().await)
}

/// Clear finished (done/failed) jobs.
#[tauri::command]
pub async fn downloader_clear_finished(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<()> {
    state.clear_finished().await;
    Ok(())
}

/// Stop a download, or take a finished one off the list.
#[tauri::command]
pub async fn downloader_cancel(
    state: tauri::State<'_, Arc<DownloadManager>>,
    job_id: String,
) -> Res<()> {
    state.cancel_job(&job_id).await;
    Ok(())
}

/// Get the current download directory.
#[tauri::command]
pub async fn downloader_get_dir(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<String> {
    Ok(state
        .download_dir
        .read()
        .await
        .to_string_lossy()
        .to_string())
}

/// Set a new download directory.
#[tauri::command]
pub async fn downloader_set_dir(
    state: tauri::State<'_, Arc<DownloadManager>>,
    dir: String,
) -> Res<()> {
    let path = std::path::PathBuf::from(dir);
    if !path.exists() {
        tokio::fs::create_dir_all(&path)
            .await
            .map_err(|e| format!("Cannot create directory: {e}"))?;
    }
    state.set_download_dir(path).await.map_err(err)
}

/// Whether the programs downloads need are installed. Installs nothing.
#[tauri::command]
pub async fn downloader_status(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<serde_json::Value> {
    Ok(serde_json::json!({ "ready": state.ready().await }))
}

/// Install the programs downloads need.
#[tauri::command]
pub async fn downloader_init(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<()> {
    state.tools().await.map(|_| ()).map_err(err)
}

/// Open a native folder picker and set the download directory.
#[tauri::command]
pub async fn downloader_choose_dir(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<Option<String>> {
    let current = state.download_dir.read().await.clone();
    let folder = rfd::AsyncFileDialog::new()
        .set_title("Choose download folder")
        .set_directory(&current)
        .pick_folder()
        .await;
    match folder {
        Some(f) => {
            let path = f.path().to_path_buf();
            state.set_download_dir(path.clone()).await.map_err(err)?;
            Ok(Some(path.to_string_lossy().to_string()))
        }
        None => Ok(None),
    }
}

/// Reveal a downloaded file in the system file manager.
#[tauri::command]
pub async fn downloader_reveal(path: String) -> Res<()> {
    let p = std::path::Path::new(&path);
    if p.exists() {
        // Open the parent directory (or the file itself with the system handler).
        if let Some(parent) = p.parent() {
            open::that(parent).map_err(err)?;
        }
    }
    Ok(())
}

/// Retry a failed download by re-enqueuing it.
#[tauri::command]
pub async fn downloader_retry(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<DownloadManager>>,
    job_id: String,
) -> Res<Option<String>> {
    let new_id = state.retry_job(&job_id).await;
    if new_id.is_some() {
        state.inner().pump(app);
    }
    Ok(new_id)
}

/// Get download history (stored locally on user's machine).
#[tauri::command]
pub async fn downloader_history(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<Vec<HistoryEntry>> {
    Ok(state.load_history().await)
}

/// Clear all download history.
#[tauri::command]
pub async fn downloader_clear_history(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<()> {
    state.clear_history().await.map_err(err)
}

/// Delete a single history entry.
#[tauri::command]
pub async fn downloader_delete_history(
    state: tauri::State<'_, Arc<DownloadManager>>,
    entry_id: String,
) -> Res<()> {
    state.delete_history_entry(&entry_id).await.map_err(err)
}

/// Get storage info for the download directory.
#[tauri::command]
pub async fn downloader_storage_info(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<StorageInfo> {
    Ok(state.storage_info().await)
}

/// Get quality capabilities per streaming service.
/// Shows what quality is available based on current credentials and anonymous paths.
#[tauri::command]
pub async fn downloader_quality_info(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<serde_json::Value> {
    let creds = state.get_credentials().await;
    let extensions = crate::downloader::flacora::discover_extensions(&state.app_data());
    let ext_services = crate::downloader::flacora::available_services(&extensions);

    let service_info = |service: &str, max_quality: &str, formats: &[&str], source: &str| {
        serde_json::json!({
            "service": service,
            "max_quality": max_quality,
            "formats": formats,
            "source": source,
            "available": true,
        })
    };

    let mut services = Vec::new();

    // Deezer
    if creds.has_deezer() {
        services.push(service_info("deezer", "FLAC 16-bit 44.1kHz", &["flac", "mp3"], "native (ARL)"));
    } else {
        services.push(serde_json::json!({
            "service": "deezer",
            "max_quality": "FLAC / MP3 320kbps",
            "formats": ["flac", "mp3"],
            "source": "anonymous CDN",
            "available": true,
            "note": "FLAC available on most tracks via legacy CDN",
        }));
    }

    // Qobuz
    if creds.has_qobuz() {
        services.push(service_info("qobuz", "Hi-Res FLAC 24-bit 192kHz", &["flac"], "native (token)"));
    } else {
        services.push(serde_json::json!({
            "service": "qobuz",
            "max_quality": "Hi-Res FLAC 24-bit 192kHz",
            "formats": ["flac"],
            "source": "requires credentials",
            "available": false,
            "setup": "qobuz_token",
        }));
    }

    // Tidal
    if creds.has_tidal() {
        services.push(service_info("tidal", "FLAC / Dolby Atmos / Sony 360RA", &["flac", "m4a", "mp4"], "native (OAuth)"));
    } else {
        services.push(serde_json::json!({
            "service": "tidal",
            "max_quality": "FLAC / Dolby Atmos",
            "formats": ["flac", "m4a"],
            "source": "requires login",
            "available": false,
            "setup": "tidal_oauth",
        }));
    }

    // Spotify → resolved to Deezer
    services.push(serde_json::json!({
        "service": "spotify",
        "max_quality": if creds.has_deezer() { "FLAC via Deezer" } else { "FLAC / MP3 320 via Deezer" },
        "formats": ["flac", "mp3"],
        "source": "Odesli → Deezer",
        "available": true,
        "note": "Spotify links resolved to Deezer tracks",
    }));

    // Apple Music → resolved to Deezer
    services.push(serde_json::json!({
        "service": "apple_music",
        "max_quality": if creds.has_deezer() { "FLAC via Deezer" } else { "FLAC / MP3 320 via Deezer" },
        "formats": ["flac", "mp3"],
        "source": "Odesli → Deezer",
        "available": true,
        "note": "Apple Music links resolved to Deezer tracks",
    }));

    // Flacora extension services
    for svc in &ext_services {
        let svc_lower = svc.to_lowercase();
        if !["deezer", "qobuz", "tidal", "spotify", "apple_music"].contains(&svc_lower.as_str()) {
            services.push(service_info(svc, "FLAC (via extension)", &["flac", "mp3"], "Flacora extension"));
        }
    }

    // YouTube / SoundCloud / Bandcamp — via yt-dlp
    for (svc, max_q) in [("youtube", "OPUS 251kbps / AAC 256kbps"), ("soundcloud", "MP3 128kbps"), ("bandcamp", "FLAC lossless")] {
        services.push(service_info(svc, max_q, &["opus", "mp3", "flac"], "yt-dlp"));
    }

    Ok(serde_json::json!({
        "services": services,
        "credentials": {
            "deezer": creds.has_deezer(),
            "tidal": creds.has_tidal(),
            "qobuz": creds.has_qobuz(),
        },
    }))
}

// ── Streaming Credentials ──

/// Get current streaming service credential status (which services are configured).
#[tauri::command]
pub async fn downloader_creds_status(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<serde_json::Value> {
    let creds = state.get_credentials().await;
    Ok(serde_json::json!({
        "deezer": creds.has_deezer(),
        "tidal": creds.has_tidal(),
        "qobuz": creds.has_qobuz(),
    }))
}

/// Set Deezer ARL cookie.
#[tauri::command]
pub async fn downloader_set_deezer_arl(
    state: tauri::State<'_, Arc<DownloadManager>>,
    arl: String,
) -> Res<()> {
    let mut creds = state.get_credentials().await;
    creds.deezer_arl = arl;
    state.set_credentials(creds).await.map_err(err)
}

/// Set Qobuz credentials.
#[tauri::command]
pub async fn downloader_set_qobuz(
    state: tauri::State<'_, Arc<DownloadManager>>,
    token: String,
    app_id: String,
) -> Res<()> {
    let mut creds = state.get_credentials().await;
    creds.qobuz_token = token;
    creds.qobuz_app_id = app_id;
    state.set_credentials(creds).await.map_err(err)
}

/// Start Tidal OAuth device login flow.
#[tauri::command]
pub async fn downloader_tidal_start_login() -> Res<serde_json::Value> {
    let (device_code, user_code, uri) =
        crate::downloader::tidal::start_device_login().await.map_err(err)?;
    Ok(serde_json::json!({
        "device_code": device_code,
        "user_code": user_code,
        "verification_uri": uri,
    }))
}

/// Poll Tidal OAuth for token (after user has authorized).
#[tauri::command]
pub async fn downloader_tidal_poll(
    state: tauri::State<'_, Arc<DownloadManager>>,
    device_code: String,
) -> Res<bool> {
    match crate::downloader::tidal::poll_for_token(&device_code).await {
        Ok((access, refresh, uid, cc, expiry)) => {
            let mut creds = state.get_credentials().await;
            creds.tidal_access_token = access;
            creds.tidal_refresh_token = refresh;
            creds.tidal_user_id = uid;
            creds.tidal_country_code = cc;
            creds.tidal_token_expiry = expiry;
            state.set_credentials(creds).await.map_err(err)?;
            Ok(true)
        }
        Err(_) => Ok(false),
    }
}

/// Remove credentials for a streaming service.
#[tauri::command]
pub async fn downloader_remove_creds(
    state: tauri::State<'_, Arc<DownloadManager>>,
    service: String,
) -> Res<()> {
    let mut creds = state.get_credentials().await;
    match service.as_str() {
        "deezer" => creds.deezer_arl.clear(),
        "tidal" => {
            creds.tidal_access_token.clear();
            creds.tidal_refresh_token.clear();
            creds.tidal_user_id.clear();
            creds.tidal_country_code.clear();
            creds.tidal_token_expiry = 0;
        }
        "qobuz" => {
            creds.qobuz_token.clear();
            creds.qobuz_app_id.clear();
        }
        _ => return Err(format!("Unknown service: {service}")),
    }
    state.set_credentials(creds).await.map_err(err)
}

// ── Lucida ──

/// Automatically obtain Cloudflare clearance for Lucida by opening a hidden
/// webview that navigates to lucida.to.  The webview's browser engine solves
/// the Cloudflare challenge natively; we then extract the cf_clearance cookie
/// and store it for all subsequent Lucida API calls.
#[tauri::command]
pub async fn downloader_lucida_auth(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<bool> {

    let state_arc = state.inner().clone();

    // Already have a valid cf_clearance? Skip.
    if state.cf_clearance.read().await.is_some() {
        return Ok(true);
    }

    let window = tauri::WebviewWindowBuilder::new(
        &app,
        "lucida-auth",
        tauri::WebviewUrl::External("https://lucida.to/".parse().unwrap()),
    )
    .title("Connecting to Lucida…")
    .inner_size(1.0, 1.0)
    .visible(false)
    .build()
    .map_err(|e| format!("cannot open auth window: {e}"))?;

    // Inject a script that polls document.cookie for cf_clearance and emits
    // the value back via a Tauri event the Rust side listens for.
    let poll_js = r#"
        (function() {
            var iv = setInterval(function() {
                var m = document.cookie.match(/cf_clearance=([^;]+)/);
                if (m) {
                    clearInterval(iv);
                    window.__TAURI_INTERNALS__.invoke('downloader_set_cf_clearance', { cfClearance: m[1] });
                }
            }, 1000);
            setTimeout(function() { clearInterval(iv); }, 30000);
        })();
    "#;

    let win = window.clone();
    // Inject the polling script after the page loads
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        let _ = win.eval(poll_js);
    });

    // Wait up to 35 seconds for cf_clearance to be set
    for _ in 0..35 {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        if state_arc.cf_clearance.read().await.is_some() {
            let _ = window.close();
            return Ok(true);
        }
    }
    let _ = window.close();
    Ok(false)
}

/// Set Cloudflare clearance cookie for Lucida (obtained via webview).
#[tauri::command]
pub async fn downloader_set_cf_clearance(
    state: tauri::State<'_, Arc<DownloadManager>>,
    cf_clearance: Option<String>,
) -> Res<()> {
    *state.cf_clearance.write().await = cf_clearance.filter(|s| !s.is_empty());
    Ok(())
}

// ── Flacora Extensions ──

/// List installed Flacora extensions and their supported services.
#[tauri::command]
pub async fn downloader_list_extensions(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<serde_json::Value> {
    let extensions = crate::downloader::flacora::discover_extensions(&state.app_data());
    let list: Vec<serde_json::Value> = extensions
        .iter()
        .filter(|e| e.manifest.package_format >= 3)
        .map(|ext| {
            serde_json::json!({
                "id": ext.manifest.id,
                "name": ext.manifest.name,
                "version": ext.manifest.version,
                "kind": format!("{:?}", ext.manifest.kind),
                "services": ext.manifest.services,
                "has_executable": ext.executable().is_some(),
            })
        })
        .collect();
    let services = crate::downloader::flacora::available_services(&extensions);
    Ok(serde_json::json!({
        "extensions": list,
        "services": services,
        "flacora_home": crate::downloader::flacora::flacora_home().to_string_lossy(),
    }))
}

/// Install a .fext extension package.
#[tauri::command]
pub async fn downloader_install_extension(
    state: tauri::State<'_, Arc<DownloadManager>>,
    path: String,
) -> Res<serde_json::Value> {
    let package = std::path::PathBuf::from(&path);
    let target = crate::downloader::flacora::r9_extensions_dir(&state.app_data());
    let installed = tokio::task::spawn_blocking(move || {
        crate::downloader::flacora::install_fext(&package, &target)
    })
    .await
    .map_err(err)?
    .map_err(err)?;
    Ok(serde_json::json!({
        "id": installed.manifest.id,
        "name": installed.manifest.name,
        "version": installed.manifest.version,
        "services": installed.manifest.services,
    }))
}

/// Pick and install a .fext extension via file dialog.
#[tauri::command]
pub async fn downloader_install_extension_dialog(
    state: tauri::State<'_, Arc<DownloadManager>>,
) -> Res<Option<serde_json::Value>> {
    let file = rfd::AsyncFileDialog::new()
        .set_title("Install extension package")
        .add_filter("Flacora Extension", &["fext", "zip"])
        .pick_file()
        .await;
    match file {
        Some(f) => {
            let package = f.path().to_path_buf();
            let target = crate::downloader::flacora::r9_extensions_dir(&state.app_data());
            let installed = tokio::task::spawn_blocking(move || {
                crate::downloader::flacora::install_fext(&package, &target)
            })
            .await
            .map_err(err)?
            .map_err(err)?;
            Ok(Some(serde_json::json!({
                "id": installed.manifest.id,
                "name": installed.manifest.name,
                "version": installed.manifest.version,
                "services": installed.manifest.services,
            })))
        }
        None => Ok(None),
    }
}
