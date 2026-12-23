//! "Check this computer": what R9 CLOUD found and where it stopped, for FL
//! Studio, the AI models and the connection. The same list goes with a problem
//! report, so support sees the cause without a log file on the user's disk.

use crate::{err, Response, State};
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Serialize)]
pub struct Check {
    /// The page has the title for each id.
    id: &'static str,
    /// None = for information only.
    ok: Option<bool>,
    detail: String,
}

fn check(id: &'static str, ok: impl Into<Option<bool>>, detail: impl Into<String>) -> Check {
    Check { id, ok: ok.into(), detail: crate::logs::scrub(&detail.into()) }
}

async fn run(app: &tauri::AppHandle, state: &State) -> Vec<Check> {
    let mut out = vec![check("app", None, format!("{} · {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH))];
    let link = {
        let (app, state) = (app.clone(), state.clone());
        tauri::async_runtime::spawn_blocking(move || {
            let mut out = Vec::new();
            let path = crate::chords::fl_studio_path(&app);
            out.push(check("fl-app", path.is_some(), path.map_or("Not found".into(), |p| p.display().to_string())));
            let data = crate::chords::fl_user_data(&app);
            out.push(check("fl-data", data.is_some(), data.map_or("Not found".into(), |p| p.display().to_string())));
            #[cfg(target_os = "windows")]
            {
                let running = crate::fl_windows::fl_running();
                let versions = crate::fl_windows::fl_versions();
                out.push(check("fl-versions", !versions.is_empty(), format!("{} · running: {running}", if versions.is_empty() { "none".into() } else { versions.join(", ") })));
                out.push(check(
                    "midi-driver",
                    None,
                    format!("Windows MIDI Services: {} · loopMIDI: {}", crate::fl_windows::midi_services_available(), crate::fl_windows::loopmidi_exe().is_some()),
                ));
            }
            let link = crate::fl_link::status(&app, &state);
            out.push(check("midi-ports", link.port_ready, link.port_error.clone().unwrap_or_else(|| "R9 Chords, R9 Chords Reply".into())));
            out.push(check("fl-script", link.script_up_to_date, format!("installed: {} · current: {}", link.script_installed, link.script_up_to_date)));
            out.push(check("fl-reply", link.fl.is_some(), link.seen_ago.map_or("No reply yet".into(), |s| format!("{} s ago", s.round()))));
            out
        })
        .await
    };
    out.extend(link.unwrap_or_default());

    match crate::stems::assets::reachable().await {
        Ok(ms) => out.push(check("model-download", true, format!("GitHub · {ms} ms"))),
        Err(error) => out.push(check("model-download", false, format!("{error:#}"))),
    }
    let free = state.library.stats().ok().map(|s| s.free_bytes);
    out.push(check("disk", None, free.map_or("Unknown".into(), |b| format!("{:.1} GB", b as f64 / 1e9))));
    let engine = {
        let state = state.clone();
        tauri::async_runtime::spawn_blocking(move || crate::stems::assets::engine_check(&state)).await
    };
    out.push(match engine {
        Ok(Ok(Some(()))) => check("ai-engine", true, "Starts"),
        Ok(Ok(None)) => check("ai-engine", None, "Not downloaded"),
        Ok(Err(error)) => check("ai-engine", false, format!("{error:#}")),
        Err(error) => check("ai-engine", false, error.to_string()),
    });
    for c in &out {
        tracing::info!(id = c.id, ok = ?c.ok, detail = %c.detail, "System check");
    }
    out
}

#[tauri::command]
pub async fn system_diagnose(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<Vec<Check>> {
    Ok(run(&app, &state).await)
}

/// Sent only when the user presses the button. Works without an account.
#[tauri::command]
pub async fn send_problem_report(app: tauri::AppHandle, state: tauri::State<'_, State>, note: String) -> Response<()> {
    let checks = run(&app, &state).await;
    let settings = state.library.settings().map_err(err)?;
    let url = crate::remote::api_url(&settings, "/v1/support/reports").map_err(err)?;
    let body: Value = json!({
        "note": crate::logs::scrub(&note.chars().take(1000).collect::<String>()),
        "checks": checks.iter().map(|c| format!("{} {}: {}", match c.ok { Some(true) => "ok", Some(false) => "FAIL", None => "-" }, c.id, c.detail)).collect::<Vec<_>>(),
        "log": crate::logs::recent(150),
    });
    let response = state.http.post(url).timeout(Duration::from_secs(20)).json(&body).send().await.map_err(err)?;
    crate::remote::response(response).await.map_err(err)?;
    Ok(())
}
