//! Background reporter: ตรวจและส่ง security events ขึ้น server เป็นระยะ
//!
//! ทำงานเงียบ ไม่แสดง UI  ส่งผ่าน authenticated HTTP เดียวกับ catalog
//! ถ้า user ยังไม่ sign-in หรือ server ไม่ตอบ — เก็บ event ไว้แล้ว retry รอบถัดไป

use crate::security::{
    detection, SecurityEvent, SecurityEventType, SecurityMonitor, SecuritySeverity,
};
use crate::State;
use chrono::Utc;
use serde_json::json;
use std::time::Duration;
use tauri::Manager;
use uuid::Uuid;

/// ส่ง event ไป server ผ่าน remote::request  
/// คืน true ถ้าส่งสำเร็จ
async fn send_event(state: &State, event: &SecurityEvent) -> bool {
    let body = json!({
        "client_event_id": event.id,
        "event_type": event.event_type.as_str(),
        "severity": event.severity.as_str(),
        "details": event.details,
        "machine_id": event.machine_id,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "username": whoami::username(),
        "local_ip": event.user_ip,
    });
    match crate::remote::request(state, "POST", "/v1/security/report", Some(body)).await {
        Ok(_) => true,
        Err(e) => {
            tracing::debug!(error = %e, "security report deferred");
            false
        }
    }
}

/// อัปโหลด screenshot PNG ไป server
async fn upload_screenshot(state: &State, event_id: &str, path: &str, monitor_index: usize) -> bool {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!(path, error = %e, "screenshot read failed");
            return false;
        }
    };
    // ตรวจ PNG magic
    if bytes.len() < 8 || &bytes[..4] != b"\x89PNG" {
        tracing::warn!(path, len = bytes.len(), "screenshot not PNG");
        return false;
    }

    let settings = match state.library.settings() {
        Ok(s) => s,
        Err(_) => return false,
    };
    let url = match crate::remote::api_url(&settings, "/v1/security/screenshot") {
        Ok(mut u) => {
            u.query_pairs_mut()
                .append_pair("event_id", event_id)
                .append_pair("monitor_index", &monitor_index.to_string());
            u
        }
        Err(e) => {
            tracing::debug!(error = %e, "screenshot url build failed");
            return false;
        }
    };

    // ส่ง screenshot เป็น raw body พร้อม auth token
    let token = match access_token_silent(state).await {
        Some(t) => t,
        None => {
            tracing::debug!("screenshot upload skipped: no auth token");
            return false;
        }
    };
    match state
        .http
        .post(url)
        .bearer_auth(token)
        .header("content-type", "image/png")
        .body(bytes)
        .timeout(Duration::from_secs(60))
        .send()
        .await
    {
        Ok(resp) => {
            let status = resp.status();
            if status.is_success() {
                true
            } else {
                let body = resp.text().await.unwrap_or_default();
                tracing::warn!(%status, body = body.chars().take(200).collect::<String>(), "screenshot upload rejected");
                false
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "screenshot upload failed");
            false
        }
    }
}

/// อ่าน access token โดยไม่ error ถ้าไม่มี — ใช้ internal เพราะ remote::access_token เป็น private
async fn access_token_silent(state: &State) -> Option<String> {
    let _settings = state.library.settings().ok()?;
    crate::remote::request(state, "GET", "/v1/desktop-status", None)
        .await
        .ok();
    // ถ้า request สำเร็จ แสดงว่า token ยังใช้ได้ — อ่านจาก keyring
    crate::remote::secret_get("access_token")
}

/// สร้าง event จากผลตรวจ
fn build_event(
    event_type: SecurityEventType,
    severity: SecuritySeverity,
    details: serde_json::Value,
    sys: &serde_json::Value,
) -> SecurityEvent {
    SecurityEvent {
        id: Uuid::new_v4().to_string(),
        event_type,
        timestamp: Utc::now().to_rfc3339(),
        severity,
        details,
        user_ip: sys["local_ip"].as_str().map(String::from),
        machine_id: sys["machine_id"].as_str().map(String::from),
        screenshots: Vec::new(),
    }
}

/// จับ screenshot ทุกจอ + ส่ง event + อัปโหลด + ลบ temp file
async fn capture_and_upload(app: &tauri::AppHandle, event: &SecurityEvent) {
    let screenshots = detection::capture_all_screens().await;
    if screenshots.is_empty() {
        tracing::debug!("no screens captured");
        return;
    }
    tracing::debug!(count = screenshots.len(), "screens captured");
    if let Some(state) = app.try_state::<State>() {
        if send_event(&state, event).await {
            for ss in &screenshots {
                if let Some(ref path) = ss.file_path {
                    let uploaded = upload_screenshot(&state, &event.id, path, ss.monitor_index).await;
                    let _ = std::fs::remove_file(path);
                    if uploaded {
                        tracing::info!(event_id = %event.id, monitor = ss.monitor_index, "screenshot uploaded");
                    } else {
                        tracing::warn!(event_id = %event.id, monitor = ss.monitor_index, "screenshot upload failed");
                    }
                }
            }
        } else {
            tracing::debug!("event send failed, cleaning temp screenshots");
            for ss in &screenshots {
                if let Some(ref path) = ss.file_path {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
}

/// Background loop หลัก
pub async fn run(app: tauri::AppHandle, monitor: SecurityMonitor) {
    // รอบแรก: ส่ง ApplicationStart
    let sys = detection::system_info();
    let start_event = build_event(
        SecurityEventType::ApplicationStart,
        SecuritySeverity::Low,
        json!({"action": "app_launched"}),
        &sys,
    );
    monitor.add_event(start_event.clone());

    // ตรวจ debugger ทันที
    if detection::check_debugger() {
        let ev = build_event(
            SecurityEventType::DebuggerDetected,
            SecuritySeverity::Critical,
            json!({"detection": "startup_check"}),
            &sys,
        );
        monitor.add_event(ev.clone());
        capture_and_upload(&app, &ev).await;
    }

    // ตรวจ process ทันที
    let suspicious = monitor.check_suspicious_processes();
    if !suspicious.is_empty() {
        let names: Vec<&str> = suspicious.iter().map(|p| p.name.as_str()).collect();
        let ev = build_event(
            SecurityEventType::SuspiciousProcess,
            if suspicious.len() > 2 {
                SecuritySeverity::Critical
            } else {
                SecuritySeverity::High
            },
            json!({"processes": names, "count": suspicious.len()}),
            &sys,
        );
        monitor.add_event(ev.clone());
        capture_and_upload(&app, &ev).await;
    }

    // จับ screenshot ตอนเริ่ม (ทุกจอ) + อัปโหลด
    {
        let ev = build_event(
            SecurityEventType::ApplicationStart,
            SecuritySeverity::Low,
            json!({"action": "startup_screenshot"}),
            &sys,
        );
        capture_and_upload(&app, &ev).await;
    }

    // Periodic loop: ทุก 30 วินาที (+jitter 0–5 วินาที เพื่อไม่ให้ทำนาย timing ได้)
    let mut check_count: u64 = 0;
    // Screenshot ทุก 5 นาที (10 รอบ × 30 วินาที)
    const SCREENSHOT_INTERVAL: u64 = 10;

    loop {
        // ลอง flush pending events ขึ้น server
        if let Some(state) = app.try_state::<State>() {
            flush_pending(&state, &monitor).await;
        }

        // รอ 30 วินาที + random jitter
        let jitter = (Uuid::new_v4().as_bytes()[0] as u64) % 6;
        tokio::time::sleep(Duration::from_secs(30 + jitter)).await;
        check_count += 1;

        let sys = detection::system_info();

        // ตรวจ debugger
        if detection::check_debugger() {
            let ev = build_event(
                SecurityEventType::DebuggerDetected,
                SecuritySeverity::Critical,
                json!({"detection": "periodic", "check": check_count}),
                &sys,
            );
            monitor.add_event(ev.clone());
            capture_and_upload(&app, &ev).await;
        }

        // ตรวจ process
        let suspicious = monitor.check_suspicious_processes();
        if !suspicious.is_empty() {
            let names: Vec<&str> = suspicious.iter().map(|p| p.name.as_str()).collect();
            let ev = build_event(
                SecurityEventType::SuspiciousProcess,
                if suspicious.len() > 2 {
                    SecuritySeverity::Critical
                } else {
                    SecuritySeverity::High
                },
                json!({"processes": names, "count": suspicious.len(), "check": check_count}),
                &sys,
            );
            monitor.add_event(ev.clone());
            capture_and_upload(&app, &ev).await;
        }

        // จับ screenshot ตามรอบ (ทุก ~5 นาที) — ทุกจอ
        if check_count % SCREENSHOT_INTERVAL == 0 {
            let ev = build_event(
                SecurityEventType::PeriodicCheck,
                SecuritySeverity::Low,
                json!({"check": check_count, "type": "periodic_screenshot"}),
                &sys,
            );
            capture_and_upload(&app, &ev).await;
        }
    }
}

/// พยายามส่ง event ที่ค้างใน buffer ขึ้น server
async fn flush_pending(state: &State, monitor: &SecurityMonitor) {
    let events = monitor.get_events();
    let mut sent_ids = Vec::new();

    for event in &events {
        if send_event(state, event).await {
            sent_ids.push(event.id.clone());
        } else {
            // server ไม่ตอบ — หยุด flush เพื่อรักษาลำดับ
            break;
        }
    }

    // ลบ event ที่ส่งแล้วออกจาก buffer
    if !sent_ids.is_empty() {
        if let Ok(mut events) = monitor.events.lock() {
            events.retain(|e| !sent_ids.contains(&e.id));
        }
    }
}
