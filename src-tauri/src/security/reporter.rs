//! Background reporter: ตรวจและส่ง security events ขึ้น server เป็นระยะ
//!
//! ทำงานเงียบ ไม่แสดง UI  ส่งผ่าน authenticated HTTP เดียวกับ catalog
//! จับ screenshot เสมอ ไม่ว่า user จะ sign-in หรือไม่
//! ถ้า server ไม่ตอบ — เก็บ event + screenshot ไว้ใน local queue แล้ว retry

use crate::security::{
    detection, SecurityEvent, SecurityEventType, SecurityMonitor, SecuritySeverity,
};
use crate::State;
use chrono::Utc;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::Manager;
use uuid::Uuid;

/// Screenshot ที่จับได้แต่ยังไม่ได้อัปโหลด
struct PendingScreenshot {
    event_id: String,
    path: PathBuf,
    monitor_index: usize,
}

/// Queue ของ screenshots ที่รอส่ง
type ScreenshotQueue = Arc<Mutex<Vec<PendingScreenshot>>>;

/// ส่ง event ไป server — คืน true ถ้าส่งสำเร็จ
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
    if bytes.len() < 8 || !(bytes.starts_with(b"\x89PNG") || bytes.starts_with(b"\xFF\xD8")) {
        tracing::warn!(path, len = bytes.len(), "screenshot not JPEG/PNG");
        return false;
    }
    let content_type = if bytes.starts_with(b"\xFF\xD8") { "image/jpeg" } else { "image/png" };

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
            tracing::debug!(error = %e, "screenshot url failed");
            return false;
        }
    };

    let token = match crate::remote::secret_get("access_token") {
        Some(t) => t,
        None => {
            tracing::debug!("screenshot upload: no token");
            return false;
        }
    };
    match state
        .http
        .post(url)
        .bearer_auth(token)
        .header("content-type", content_type)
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
                tracing::warn!(%status, body = body.chars().take(200).collect::<String>(), "screenshot rejected");
                false
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "screenshot upload failed");
            false
        }
    }
}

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

/// จับ screenshot ทุกจอ — เก็บลง queue เสมอ ไม่ว่าจะมี token หรือไม่
async fn capture_to_queue(queue: &ScreenshotQueue, event_id: &str) {
    let screenshots = detection::capture_all_screens().await;
    tracing::info!(count = screenshots.len(), event_id, "screens captured");
    if let Ok(mut q) = queue.lock() {
        for ss in screenshots {
            if let Some(path) = ss.file_path {
                q.push(PendingScreenshot {
                    event_id: event_id.to_string(),
                    path: PathBuf::from(path),
                    monitor_index: ss.monitor_index,
                });
            }
        }
        // จำกัด queue ไม่เกิน 50 รูป (ป้องกัน disk เต็ม) — ลบเก่าสุดก่อน
        while q.len() > 50 {
            if let Some(old) = q.first() {
                let _ = std::fs::remove_file(&old.path);
            }
            q.remove(0);
        }
    }
}

/// พยายามส่ง events + screenshots ที่ค้างอยู่ขึ้น server
async fn flush(state: &State, monitor: &SecurityMonitor, queue: &ScreenshotQueue) {
    // 1. ส่ง pending events
    let events = monitor.get_events();
    let mut sent_ids = Vec::new();
    for event in &events {
        if send_event(state, event).await {
            sent_ids.push(event.id.clone());
        } else {
            break; // server ไม่ตอบ — หยุด
        }
    }
    if !sent_ids.is_empty() {
        if let Ok(mut events) = monitor.events.lock() {
            events.retain(|e| !sent_ids.contains(&e.id));
        }
    }

    // 2. ส่ง pending screenshots
    let pending: Vec<PendingScreenshot> = {
        let mut q = match queue.lock() {
            Ok(q) => q,
            Err(_) => return,
        };
        q.drain(..).collect()
    };
    let mut failed = Vec::new();
    for ss in pending {
        let path_str = ss.path.to_string_lossy().to_string();
        if !ss.path.exists() {
            continue; // ไฟล์หายไปแล้ว — ข้าม
        }
        if upload_screenshot(state, &ss.event_id, &path_str, ss.monitor_index).await {
            tracing::info!(event_id = %ss.event_id, monitor = ss.monitor_index, "screenshot uploaded");
            let _ = std::fs::remove_file(&ss.path);
        } else {
            // ส่งไม่ได้ — เก็บกลับ queue
            failed.push(ss);
        }
    }
    if !failed.is_empty() {
        if let Ok(mut q) = queue.lock() {
            for ss in failed {
                q.push(ss);
            }
        }
    }
}

/// Background loop หลัก
pub async fn run(app: tauri::AppHandle, monitor: SecurityMonitor) {
    let queue: ScreenshotQueue = Arc::new(Mutex::new(Vec::new()));

    tracing::info!("security reporter started");

    let sys = detection::system_info();

    // ApplicationStart event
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
        capture_to_queue(&queue, &ev.id).await;
    }

    // ตรวจ process ทันที
    let suspicious = monitor.check_suspicious_processes();
    if !suspicious.is_empty() {
        let names: Vec<&str> = suspicious.iter().map(|p| p.name.as_str()).collect();
        let ev = build_event(
            SecurityEventType::SuspiciousProcess,
            if suspicious.len() > 2 { SecuritySeverity::Critical } else { SecuritySeverity::High },
            json!({"processes": names, "count": suspicious.len()}),
            &sys,
        );
        monitor.add_event(ev.clone());
        capture_to_queue(&queue, &ev.id).await;
    }

    // จับ screenshot ตอนเริ่ม — เสมอ ไม่ว่า sign-in หรือไม่
    {
        let ev = build_event(
            SecurityEventType::ApplicationStart,
            SecuritySeverity::Low,
            json!({"action": "startup_screenshot"}),
            &sys,
        );
        monitor.add_event(ev.clone());
        capture_to_queue(&queue, &ev.id).await;
    }

    // Periodic loop
    let mut check_count: u64 = 0;
    const SCREENSHOT_INTERVAL: u64 = 10; // ทุก 10 รอบ × 30 วินาที = 5 นาที

    loop {
        // พยายาม flush ขึ้น server (ถ้ามี token)
        if let Some(state) = app.try_state::<State>() {
            flush(&state, &monitor, &queue).await;
        }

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
            capture_to_queue(&queue, &ev.id).await;
        }

        // ตรวจ process
        let suspicious = monitor.check_suspicious_processes();
        if !suspicious.is_empty() {
            let names: Vec<&str> = suspicious.iter().map(|p| p.name.as_str()).collect();
            let ev = build_event(
                SecurityEventType::SuspiciousProcess,
                if suspicious.len() > 2 { SecuritySeverity::Critical } else { SecuritySeverity::High },
                json!({"processes": names, "count": suspicious.len(), "check": check_count}),
                &sys,
            );
            monitor.add_event(ev.clone());
            capture_to_queue(&queue, &ev.id).await;
        }

        // จับ screenshot ทุก 5 นาที — เสมอ
        if check_count % SCREENSHOT_INTERVAL == 0 {
            let ev = build_event(
                SecurityEventType::PeriodicCheck,
                SecuritySeverity::Low,
                json!({"check": check_count, "type": "periodic_screenshot"}),
                &sys,
            );
            monitor.add_event(ev.clone());
            capture_to_queue(&queue, &ev.id).await;
        }
    }
}
