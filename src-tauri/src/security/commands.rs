//! Tauri IPC commands สำหรับ security — ใช้จาก Owner Console ในแอป

use crate::security::{
    SecurityEvent, SecurityEventType, SecurityMonitor, SecuritySeverity, ScreenshotInfo,
};
use chrono::Utc;
use tauri::{command, State};
use uuid::Uuid;

#[command]
pub async fn security_check_processes(
    state: State<'_, SecurityMonitor>,
) -> Result<Vec<crate::security::ProcessInfo>, String> {
    Ok(state.inner().check_suspicious_processes())
}

#[command]
pub async fn security_capture_screenshot(
    state: State<'_, SecurityMonitor>,
    monitor_index: Option<usize>,
) -> Result<ScreenshotInfo, String> {
    let screenshot = state.inner().capture_screenshot(monitor_index).await?;

    let event = SecurityEvent {
        id: Uuid::new_v4().to_string(),
        event_type: SecurityEventType::ScreenshotCaptured,
        timestamp: Utc::now().to_rfc3339(),
        severity: SecuritySeverity::Medium,
        details: serde_json::json!({
            "monitor_index": screenshot.monitor_index,
            "source": "manual_capture",
        }),
        user_ip: None,
        machine_id: None,
        screenshots: vec![screenshot.clone()],
    };
    state.inner().add_event(event);

    Ok(screenshot)
}

#[command]
pub async fn security_capture_all_screens(
    state: State<'_, SecurityMonitor>,
) -> Result<Vec<ScreenshotInfo>, String> {
    let screenshots = crate::security::detection::capture_all_screens().await;

    if !screenshots.is_empty() {
        let event = SecurityEvent {
            id: Uuid::new_v4().to_string(),
            event_type: SecurityEventType::ScreenshotCaptured,
            timestamp: Utc::now().to_rfc3339(),
            severity: SecuritySeverity::Medium,
            details: serde_json::json!({
                "monitor_count": screenshots.len(),
                "source": "manual_capture_all",
            }),
            user_ip: None,
            machine_id: None,
            screenshots: screenshots.clone(),
        };
        state.inner().add_event(event);
    }

    Ok(screenshots)
}

#[command]
pub async fn security_get_system_info(
    state: State<'_, SecurityMonitor>,
) -> Result<serde_json::Value, String> {
    state.inner().get_system_info().await
}

#[command]
pub async fn security_get_events(
    state: State<'_, SecurityMonitor>,
    limit: Option<usize>,
) -> Result<Vec<SecurityEvent>, String> {
    let events = state.inner().get_events();
    let limit = limit.unwrap_or(100);
    Ok(events.into_iter().rev().take(limit).collect())
}

#[command]
pub async fn security_clear_events(
    state: State<'_, SecurityMonitor>,
) -> Result<(), String> {
    state.inner().clear_events();
    Ok(())
}

#[command]
pub async fn security_perform_full_check(
    state: State<'_, SecurityMonitor>,
) -> Result<serde_json::Value, String> {
    let suspicious_processes = state.inner().check_suspicious_processes();
    let debugger = crate::security::detection::check_debugger();

    let mut screenshots = Vec::new();
    if !suspicious_processes.is_empty() || debugger {
        screenshots = crate::security::detection::capture_all_screens().await;
    }

    let system_info = state.inner().get_system_info().await?;

    // บันทึก event ถ้าเจอสิ่งน่าสงสัย
    if !suspicious_processes.is_empty() || debugger {
        let event = SecurityEvent {
            id: Uuid::new_v4().to_string(),
            event_type: if debugger {
                SecurityEventType::DebuggerDetected
            } else {
                SecurityEventType::SuspiciousProcess
            },
            timestamp: Utc::now().to_rfc3339(),
            severity: if debugger || suspicious_processes.len() > 2 {
                SecuritySeverity::Critical
            } else {
                SecuritySeverity::High
            },
            details: serde_json::json!({
                "debugger_detected": debugger,
                "process_count": suspicious_processes.len(),
                "processes": suspicious_processes,
                "source": "manual_full_check",
            }),
            user_ip: system_info
                .get("local_ip")
                .and_then(|v| v.as_str())
                .map(String::from),
            machine_id: system_info
                .get("machine_id")
                .and_then(|v| v.as_str())
                .map(String::from),
            screenshots: screenshots.clone(),
        };
        state.inner().add_event(event);
    }

    Ok(serde_json::json!({
        "debugger_detected": debugger,
        "suspicious_processes": suspicious_processes,
        "suspicious_count": suspicious_processes.len(),
        "system_info": system_info,
        "screenshots": screenshots.len(),
        "timestamp": Utc::now().to_rfc3339(),
    }))
}
