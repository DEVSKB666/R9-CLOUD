//! Problem reports the user chose to send from the app. They reach the team as
//! an admin notification; the app has already left out names and tokens.
use crate::{error::{ApiError, ApiResult}, rbac::Perm, routes::now, AppState};
use axum::{extract::State, http::StatusCode, Json};
use serde::Deserialize;
use serde_json::{json, Value};

/// For the whole service, so a script cannot fill the team's inbox.
const REPORTS_PER_DAY: i64 = 200;
const BODY_CHARS: usize = 12_000;

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Report {
    note: String,
    checks: Vec<String>,
    log: Vec<String>,
}

fn body(report: &Report) -> String {
    let note: String = report.note.trim().chars().take(1000).collect();
    let mut out = format!("{}\n\n{}", if note.is_empty() { "-" } else { &note }, report.checks.join("\n"));
    out = out.chars().take(BODY_CHARS / 2).collect();
    // The newest lines say most: keep those when there is not room for all.
    let mut room = BODY_CHARS - out.chars().count();
    let mut lines = Vec::new();
    for line in report.log.iter().rev() {
        let length = line.chars().count() + 1;
        if length > room {
            break;
        }
        room -= length;
        lines.push(line.as_str());
    }
    lines.reverse();
    if !lines.is_empty() {
        out.push_str("\n\n");
        out.push_str(&lines.join("\n"));
    }
    out.replace('\0', "")
}

/// `POST /v1/support/reports`
pub async fn report(State(s): State<AppState>, _: crate::full_stream::Guest, Json(input): Json<Report>) -> ApiResult<Json<Value>> {
    if input.note.trim().is_empty() && input.checks.is_empty() && input.log.is_empty() {
        return Err(ApiError::bad("The report is empty"));
    }
    let today: i64 = sqlx::query_scalar("SELECT count(*) FROM admin_notifications WHERE kind='support.report' AND created_at>=$1")
        .bind(now() - 24 * 3600 * 1000).fetch_one(&s.db).await?;
    if today >= REPORTS_PER_DAY {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "RATE_LIMITED", "Too many requests. Try again shortly.".into()));
    }
    let reference = uuid::Uuid::new_v4().to_string();
    crate::admin_modules::raise(&s, "support.report", "info", "รายงานปัญหาจากแอป", &body(&input), ("support_report", &reference), Perm::Read, "").await?;
    Ok(Json(json!({"ok": true})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_log_keeps_its_newest_lines() {
        let report = Report { note: "FL not found".into(), checks: vec!["FAIL fl-app: Not found".into()], log: (0..5000).map(|i| format!("line {i}")).collect() };
        let text = body(&report);
        assert!(text.starts_with("FL not found\n\nFAIL fl-app") && text.ends_with("line 4999"));
        assert!(text.chars().count() <= BODY_CHARS + 2 && !text.contains("line 1\n"));
    }
}
