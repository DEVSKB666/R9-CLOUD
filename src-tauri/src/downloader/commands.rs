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
