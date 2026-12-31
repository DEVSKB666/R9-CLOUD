//! The assistant's past conversations, kept on this computer only.
//!
//! One JSON file per conversation, in a folder per account (the account id
//! the app is signed in with, or "guest"), readable by this user only. At most
//! 30 are kept; the oldest go first. Nothing here is sent anywhere, and only
//! the user deletes them (the assistant has no skill that can).
use crate::{assistant_picture::is_picture, blocking, err, Response};
use anyhow::{ensure, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tauri::Manager;

const KEEP: usize = 30;
const MAX_FILE: usize = 2 * 1024 * 1024;

/// An account id or conversation id safe to use as a file name.
pub(crate) fn safe(id: &str) -> Result<&str> {
    ensure!((1..=80).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && !id.starts_with('.'), "Unknown conversation");
    Ok(id)
}

pub(crate) fn folder(app: &tauri::AppHandle, account: &str) -> Result<PathBuf> {
    let dir = app.path().app_data_dir()?.join("assistant").join(safe(account)?);
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = path.with_extension("part");
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&temp, path)?;
    Ok(())
}

/// Take one conversation away, with the pictures made in it.
pub(crate) fn remove(dir: &Path, id: &str) -> Result<()> {
    for entry in std::fs::read_dir(dir)?.filter_map(|e| e.ok()) {
        let (path, name) = (entry.path(), entry.file_name());
        let Some(rest) = name.to_str().and_then(|n| n.strip_prefix(id)) else { continue };
        if rest == ".json" || (rest.starts_with('-') && is_picture(&path)) {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn list_in(dir: &Path) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)?.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
        out.push(json!({ "id": v["id"], "title": v["title"], "updated": v["updated"], "turns": v["turns"].as_array().map_or(0, Vec::len) }));
    }
    out.sort_by(|a, b| b["updated"].as_i64().cmp(&a["updated"].as_i64()));
    Ok(out)
}

/// The account's conversations, newest first: id, title, time, number of questions.
#[tauri::command]
pub async fn assistant_history_list(app: tauri::AppHandle, account: String) -> Response<Vec<Value>> {
    let dir = folder(&app, &account).map_err(err)?;
    blocking(move || list_in(&dir)).await
}

#[tauri::command]
pub async fn assistant_history_open(app: tauri::AppHandle, account: String, id: String) -> Response<Value> {
    let dir = folder(&app, &account).map_err(err)?;
    let path = dir.join(format!("{}.json", safe(&id).map_err(err)?));
    blocking(move || Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)).await
}

/// Save one conversation (it replaces the file of the same id), then keep the newest 30.
#[tauri::command]
pub async fn assistant_history_save(app: tauri::AppHandle, account: String, conversation: Value) -> Response<()> {
    let dir = folder(&app, &account).map_err(err)?;
    blocking(move || {
        let id = conversation["id"].as_str().unwrap_or_default();
        safe(id)?;
        ensure!(conversation["turns"].is_array(), "A conversation holds turns");
        let bytes = serde_json::to_vec(&conversation)?;
        ensure!(bytes.len() <= MAX_FILE, "This conversation is too long to keep");
        write_private(&dir.join(format!("{id}.json")), &bytes)?;
        for old in list_in(&dir)?.iter().skip(KEEP) {
            if let Some(old) = old["id"].as_str().and_then(|o| safe(o).ok()) {
                let _ = remove(&dir, old);
            }
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn assistant_history_delete(app: tauri::AppHandle, account: String, id: String) -> Response<()> {
    let dir = folder(&app, &account).map_err(err)?;
    blocking(move || remove(&dir, safe(&id)?)).await
}

/// Delete every conversation of this account.
#[tauri::command]
pub async fn assistant_history_clear(app: tauri::AppHandle, account: String) -> Response<()> {
    let dir = folder(&app, &account).map_err(err)?;
    blocking(move || {
        for entry in std::fs::read_dir(&dir)?.filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") || is_picture(&path) {
                std::fs::remove_file(path)?;
            }
        }
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_cannot_leave_the_folder() {
        for bad in ["", "..", "../other", "a/b", "a\\b", ".hidden", "x y", &"a".repeat(81)] {
            assert!(safe(bad).is_err(), "{bad}");
        }
        assert!(safe("guest").is_ok() && safe("108234-abc_DEF.1").is_ok());
    }

    #[test]
    fn the_newest_are_listed_first_and_files_are_private() {
        let dir = std::env::temp_dir().join(format!("r9-assistant-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (id, at) in [("a", 1), ("b", 3), ("c", 2)] {
            write_private(&dir.join(format!("{id}.json")), json!({"id": id, "title": id, "updated": at, "turns": [1]}).to_string().as_bytes()).unwrap();
        }
        let ids: Vec<_> = list_in(&dir).unwrap().iter().map(|v| v["id"].as_str().unwrap().to_owned()).collect();
        assert_eq!(ids, ["b", "c", "a"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(dir.join("a.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
