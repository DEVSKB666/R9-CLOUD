//! The tempo and key of the user's FL Studio project, so the library can show
//! sounds that fit it. The open project is asked of FL itself (the R9 Link
//! script); its key, which FL does not tell, comes from its last saved file.

use crate::{
    blocking,
    chord_ai::{fl_is_running, modified_ms, project_file, project_name, title_project},
    err, Response, State,
};
use r9_cloud_library::{flp, PackCount, SearchQuery};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
use tauri::Manager;

/// Larger project files are not read: a project holds no audio, so few pass 50 MB.
const MAX_FILE: u64 = 200 * 1024 * 1024;
const RECENT: usize = 5;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub name: String,
    pub bpm: Option<f64>,
    /// Estimated from the project's notes, e.g. "F minor".
    pub key: Option<String>,
    /// Milliseconds since 1970: when the file was saved.
    pub modified: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenProject {
    /// "closed": FL is not open. "connecting": it is, but its R9 Link script does
    /// not answer. "open": `project` is the open one.
    pub status: &'static str,
    pub project: Option<Project>,
    /// The tempo is the one FL has now, not the one last saved.
    pub live: bool,
    /// FL runs an older Link script, which does not tell the tempo; it loads the
    /// new one when it starts again.
    pub restart: bool,
}

type Read = (u64, Option<f64>, Option<String>);

/// Tempo and key of a project file. Asked again and again while the app follows
/// a project, so a file is only read again after it was saved.
fn read_project(path: &Path) -> Option<Project> {
    static READ: OnceLock<Mutex<HashMap<PathBuf, Read>>> = OnceLock::new();
    let cache = READ.get_or_init(Default::default);
    if std::fs::metadata(path).ok()?.len() > MAX_FILE {
        return None;
    }
    let (name, modified) = (project_name(path).0, modified_ms(path));
    let known = cache.lock().ok()?.get(path).filter(|(at, ..)| *at == modified).cloned();
    let (_, bpm, key) = match known {
        Some(known) => known,
        None => {
            let info = flp::analyze(&std::fs::read(path).ok()?).ok()?;
            // Saves of an unlicensed FL scramble their values.
            let read = if info.licensed { (modified, info.bpm, info.key) } else { (modified, None, None) };
            let mut cache = cache.lock().ok()?;
            if cache.len() > 64 {
                cache.clear();
            }
            cache.insert(path.to_path_buf(), read.clone());
            read
        }
    };
    Some(Project { name, bpm, key, modified })
}

fn tempo_in(reply: &serde_json::Value) -> Option<f64> {
    reply["tempo"].as_f64().filter(|v| (10.0..=522.0).contains(v))
}

/// FL's tempo and open project (none for one never saved), as its Link script
/// tells them the moment they change.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct TempoNow {
    pub bpm: f64,
    pub name: String,
}

pub fn tempo_now(message: &serde_json::Value) -> Option<TempoNow> {
    let name = message["title"].as_str().and_then(title_project).unwrap_or_default();
    Some(TempoNow { bpm: tempo_in(message)?, name })
}

/// The open project from what FL answered and its saved file.
fn describe(reply: &serde_json::Value, saved: Option<Project>) -> OpenProject {
    let live = tempo_in(reply);
    let mut project = saved.unwrap_or_default();
    if project.name.is_empty() {
        project.name = reply["title"].as_str().and_then(title_project).unwrap_or_default();
    }
    project.bpm = live.or(project.bpm);
    OpenProject { status: "open", project: Some(project), live: live.is_some(), restart: reply.get("tempo").is_none() }
}

/// `files`: the user asked for the match, so FL's folder may be used: the Link
/// script is brought up to date and the project's saved file read for its key.
/// Without it only FL itself is asked, which macOS needs no permission for.
#[tauri::command]
pub async fn project_match_open(app: tauri::AppHandle, files: bool) -> Response<OpenProject> {
    if files {
        let app = app.clone();
        blocking(move || Ok(crate::fl_link::use_fl_files(&app))).await?;
    }
    let home = app.path().home_dir().map_err(err)?;
    let fl_data = crate::chords::fl_user_data(&app).unwrap_or_else(|| home.join("Documents").join("Image-Line"));
    let reply = crate::fl_link::ask_open_project(&app).await;
    blocking(move || {
        let Some(reply) = reply else {
            let status = if fl_is_running() { "connecting" } else { "closed" };
            return Ok(OpenProject { status, project: None, live: false, restart: false });
        };
        let title = reply["title"].as_str().filter(|_| crate::fl_link::fl_files_open());
        let saved = title.and_then(title_project).and_then(|name| project_file(&home, &fl_data, &name)).and_then(|file| read_project(&file));
        Ok(describe(&reply, saved))
    })
    .await
}

/// The projects FL opened last that say their tempo, newest first.
#[tauri::command]
pub async fn project_match_recent(app: tauri::AppHandle) -> Response<Vec<Project>> {
    let home = app.path().home_dir().map_err(err)?;
    blocking(move || {
        let mut files: Vec<PathBuf> = std::fs::read_to_string(home.join("Library/Preferences/Image-Line/reg.xml"))
            .map(|xml| flp::all_recent_projects(&xml))
            .unwrap_or_default();
        #[cfg(target_os = "windows")]
        files.extend(crate::fl_windows::fl_recent_files().into_iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("flp"))));
        files.retain(|p| p.is_file());
        files.sort_by_key(|p| std::cmp::Reverse(modified_ms(p)));
        let mut found: Vec<Project> = Vec::new();
        for file in files.iter().take(RECENT * 3) {
            let Some(project) = read_project(file).filter(|p| p.bpm.is_some()) else { continue };
            if !found.iter().any(|p| p.name == project.name) {
                found.push(project);
            }
            if found.len() == RECENT {
                break;
            }
        }
        Ok(found)
    })
    .await
}

/// Let the user pick a project file. None when they cancel.
#[tauri::command]
pub async fn project_match_pick() -> Response<Option<Project>> {
    let Some(file) = rfd::AsyncFileDialog::new().set_title("Choose an FL Studio project").add_filter("FL Studio project", &["flp"]).pick_file().await else {
        return Ok(None);
    };
    let path = file.path().to_path_buf();
    blocking(move || {
        let project = read_project(&path).ok_or_else(|| anyhow::anyhow!("This file could not be read as an FL Studio project."))?;
        anyhow::ensure!(project.bpm.is_some(), "This project does not say its tempo. Type the BPM instead.");
        Ok(Some(project))
    })
    .await
}

/// The packs with the most sounds that fit.
#[tauri::command]
pub async fn matching_packs(state: tauri::State<'_, State>, query: SearchQuery) -> Response<Vec<PackCount>> {
    let library = state.library.clone();
    blocking(move || library.matching_packs(&query)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_tempo_fl_has_now_wins_over_the_saved_one() {
        let saved = Project { name: "SKB ID".into(), bpm: Some(120.0), key: Some("F minor".into()), modified: 1 };
        let now = describe(&json!({"title": "SKB ID.flp - FL Studio 2025", "tempo": 140.0}), Some(saved.clone()));
        assert!(now.live && !now.restart);
        assert_eq!(now.project, Some(Project { bpm: Some(140.0), ..saved.clone() }));
        // FL could not tell: the saved tempo. An older script: also say to restart FL.
        let silent = describe(&json!({"title": "SKB ID.flp", "tempo": null}), Some(saved.clone()));
        assert!(!silent.live && !silent.restart);
        assert_eq!(silent.project.unwrap().bpm, Some(120.0));
        assert!(describe(&json!({"title": "SKB ID.flp"}), Some(saved)).restart);
        // A project never saved has no file, but FL still knows its tempo.
        let new = describe(&json!({"title": "FL Studio 2025", "tempo": 98.5}), None);
        assert_eq!(new.project, Some(Project { bpm: Some(98.5), ..Default::default() }));
        // Nor does it need one to tell a change.
        assert_eq!(tempo_now(&json!({"title": "FL Studio 2025", "tempo": 98.5})), Some(TempoNow { bpm: 98.5, name: String::new() }));
        assert_eq!(tempo_now(&json!({"title": "SKB ID.flp", "tempo": null})), None);
    }

    #[test]
    fn a_file_that_is_no_project_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Song.flp");
        std::fs::write(&file, b"not a project").unwrap();
        assert_eq!(read_project(&file), None);
        assert_eq!(read_project(&dir.path().join("missing.flp")), None);
    }
}
