//! Checking for and installing app updates. The R9 CLOUD server picks the
//! release for the user's channel; GitHub's stable `latest.json` is the
//! fallback when the server cannot be reached. Every download is verified
//! against the minisign key in tauri.conf.json before it is installed.

use crate::{err, Response, State};
use serde::Serialize;
use tauri::Emitter;
use tauri_plugin_updater::UpdaterExt;

const FALLBACK: &str = "https://github.com/DEVSKB666/R9-CLOUD-releases/releases/latest/download/latest.json";

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Available {
    pub version: String,
    pub current: String,
    pub notes: String,
    pub date: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Progress {
    downloaded: u64,
    total: Option<u64>,
    done: bool,
}

/// The updater endpoints for a channel, server first.
pub fn endpoints(api: &str, channel: &str) -> Vec<url::Url> {
    let channel = if channel == "beta" { "beta" } else { "stable" };
    let api = api.trim_end_matches('/');
    let mut list = Vec::new();
    // Tauri fills in {{target}}, {{arch}} and {{current_version}}.
    if api.starts_with("https://") || cfg!(debug_assertions) {
        if let Ok(url) = url::Url::parse(&format!("{api}/v1/desktop/update/{{{{target}}}}/{{{{arch}}}}/{{{{current_version}}}}?channel={channel}")) {
            list.push(url);
        }
    }
    list.push(url::Url::parse(FALLBACK).expect("fallback updater URL"));
    list
}

fn updater(app: &tauri::AppHandle, state: &State, channel: &str) -> anyhow::Result<tauri_plugin_updater::Updater> {
    let api = state.library.settings()?.api_url;
    Ok(app.updater_builder().endpoints(endpoints(&api, channel))?.timeout(std::time::Duration::from_secs(20)).build()?)
}

/// Whether a newer version exists for `channel`.
#[tauri::command]
pub async fn update_check(app: tauri::AppHandle, state: tauri::State<'_, State>, channel: String) -> Response<Option<Available>> {
    let update = updater(&app, &state, &channel).map_err(err)?.check().await.map_err(err)?;
    Ok(update.map(|u| Available {
        version: u.version.clone(),
        current: u.current_version.clone(),
        notes: u.body.clone().unwrap_or_default(),
        date: u.date.map(|d| d.to_string()),
    }))
}

/// Downloads, verifies and installs the newest version for `channel`,
/// reporting `update-progress`. The app restarts only after this succeeds;
/// on any failure the installed version is untouched.
#[tauri::command]
pub async fn update_install(app: tauri::AppHandle, state: tauri::State<'_, State>, channel: String) -> Response<bool> {
    let Some(update) = updater(&app, &state, &channel).map_err(err)?.check().await.map_err(err)? else {
        return Ok(false);
    };
    let emitter = app.clone();
    let mut downloaded = 0u64;
    update
        .download_and_install(
            |chunk, total| {
                downloaded += chunk as u64;
                let _ = emitter.emit("update-progress", Progress { downloaded, total, done: false });
            },
            || {
                let _ = app.emit("update-progress", Progress { downloaded: 0, total: None, done: true });
            },
        )
        .await
        .map_err(err)?;
    Ok(true)
}

/// A system notification (a toast on Windows, Notification Center on macOS)
/// that a new version is ready. The page sends the text in the user's language.
#[tauri::command]
pub fn update_notify(app: tauri::AppHandle, title: String, body: String) -> Response<()> {
    use tauri_plugin_notification::NotificationExt;
    let clip = |s: String, n: usize| s.chars().take(n).collect::<String>();
    app.notification().builder().title(clip(title, 80)).body(clip(body, 200)).show().map_err(err)
}

/// Restarts into the installed update.
#[tauri::command]
pub fn update_restart(app: tauri::AppHandle) {
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_is_asked_first_for_the_channel() {
        let list = endpoints("https://api.example.invalid/", "beta");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].as_str(), "https://api.example.invalid/v1/desktop/update/%7B%7Btarget%7D%7D/%7B%7Barch%7D%7D/%7B%7Bcurrent_version%7D%7D?channel=beta");
        assert_eq!(list[1].as_str(), FALLBACK);
        assert!(endpoints("https://api.example.invalid", "nightly")[0].as_str().ends_with("channel=stable"));
    }
}
