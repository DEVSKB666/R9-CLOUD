//! Detailed waveforms kept on the user's computer. The server derives them
//! once per sound and they never change for a sound (its id is the audio's
//! hash), so a waveform fetched once is shown from disk from then on, also
//! offline, instead of being downloaded again on every launch.

use crate::{err, Response, State};
use std::path::PathBuf;

/// Largest waveform kept; a bigger answer is not stored.
const MAX_WAVEFORM: usize = 4 * 1024 * 1024;
/// The folder is trimmed to this, least recently used first.
const LIMIT: u64 = 200 * 1024 * 1024;

/// `<data>/waveforms/<id>.<kind>.json`, for the known kinds and sound ids only.
fn path(state: &State, kind: &str, id: &str) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(matches!(kind, "v4" | "detail"), "Unknown waveform kind");
    anyhow::ensure!(id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()), "Invalid sound id");
    let dir = state.library.waveform_dir();
    std::fs::create_dir_all(&dir)?;
    anyhow::ensure!(!dir.is_symlink(), "Unsafe waveform folder");
    Ok(dir.join(format!("{}.{kind}.json", id.to_ascii_lowercase())))
}

/// The kept waveform, or nothing when this sound's was never fetched.
#[tauri::command]
pub async fn waveform_load(state: tauri::State<'_, State>, kind: String, id: String) -> Response<Option<String>> {
    let path = path(&state, &kind, &id).map_err(err)?;
    if !path.is_file() || path.is_symlink() {
        return Ok(None);
    }
    match tokio::fs::read_to_string(&path).await {
        Ok(data) => {
            crate::artwork::touch(&path);
            Ok(Some(data))
        }
        Err(_) => Ok(None),
    }
}

/// Keeps a waveform the server finished deriving.
#[tauri::command]
pub async fn waveform_save(state: tauri::State<'_, State>, kind: String, id: String, data: String) -> Response<()> {
    if data.len() > MAX_WAVEFORM {
        return Ok(());
    }
    serde_json::from_str::<serde_json::Value>(&data).map_err(|_| "Waveform is not JSON".to_string())?;
    let path = path(&state, &kind, &id).map_err(err)?;
    let temp = path.with_extension(format!("{}.part", uuid::Uuid::new_v4()));
    tokio::fs::write(&temp, data).await.map_err(err)?;
    if let Err(e) = tokio::fs::rename(&temp, &path).await {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(err(e));
    }
    if let Some(dir) = path.parent() {
        crate::artwork::trim(dir, LIMIT, &path);
    }
    Ok(())
}
