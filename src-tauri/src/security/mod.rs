//! Security monitoring agent.
//!
//! Runs silently in the Tauri client. Detects suspicious processes and debuggers,
//! captures screenshots as evidence, and reports everything to the backend.
//!
//! The reporter sends data via the same authenticated HTTP client the app uses
//! for catalog operations, so events are linked to the signed-in user.

pub mod commands;
pub mod detection;
mod reporter;

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

// ── Types ───────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SecurityEvent {
    pub id: String,
    pub event_type: SecurityEventType,
    pub timestamp: String,
    pub severity: SecuritySeverity,
    pub details: serde_json::Value,
    pub user_ip: Option<String>,
    pub machine_id: Option<String>,
    pub screenshots: Vec<ScreenshotInfo>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub enum SecurityEventType {
    DebuggerDetected,
    TamperAttempt,
    MemoryScanDetected,
    UnauthorizedAccess,
    SuspiciousProcess,
    ScreenshotCaptured,
    ApplicationStart,
    PeriodicCheck,
}

impl SecurityEventType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::DebuggerDetected => "DebuggerDetected",
            Self::TamperAttempt => "TamperAttempt",
            Self::MemoryScanDetected => "MemoryScanDetected",
            Self::UnauthorizedAccess => "UnauthorizedAccess",
            Self::SuspiciousProcess => "SuspiciousProcess",
            Self::ScreenshotCaptured => "ScreenshotCaptured",
            Self::ApplicationStart => "ApplicationStart",
            Self::PeriodicCheck => "PeriodicCheck",
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub enum SecuritySeverity {
    Low,
    Medium,
    High,
    Critical,
}

impl SecuritySeverity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Critical => "Critical",
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ScreenshotInfo {
    pub id: String,
    pub timestamp: String,
    pub monitor_index: usize,
    pub file_path: Option<String>,
    pub base64_data: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProcessInfo {
    pub name: String,
    pub pid: u32,
    pub path: Option<String>,
    pub is_suspicious: bool,
}

// ── Monitor ─────────────────────────────────────────────────────────────────

/// Central state for security monitoring. Managed as Tauri state.
pub struct SecurityMonitor {
    pub events: Arc<Mutex<Vec<SecurityEvent>>>,
    suspicious_hashes: HashSet<u64>,
}

impl Clone for SecurityMonitor {
    fn clone(&self) -> Self {
        Self {
            events: Arc::clone(&self.events),
            suspicious_hashes: self.suspicious_hashes.clone(),
        }
    }
}

impl Default for SecurityMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl SecurityMonitor {
    pub fn new() -> Self {
        use std::hash::{Hash, Hasher};
        // Store hashed names so a simple `strings` on the binary doesn't reveal the list.
        let names: &[&str] = &[
            // Windows
            "x64dbg.exe", "x32dbg.exe", "ida.exe", "ida64.exe",
            "cheatengine-x86_64.exe", "cheatengine-i386.exe",
            "ollydbg.exe", "windbg.exe", "ghidra.exe", "ghidrarun.exe",
            "dnspy.exe", "ilspy.exe",
            "processhacker.exe", "systeminformer.exe",
            "fiddler.exe", "wireshark.exe", "procmon.exe",
            "procmon64.exe", "procexp.exe", "procexp64.exe",
            "api_monitor.exe", "apimonitor-x64.exe",
            "httpdebugger.exe", "httpdebuggerpro.exe",
            "de4dot.exe", "dotpeek64.exe",
            "hiew32.exe", "hiew.exe",
            "resourcehacker.exe",
            "scylla_x64.exe", "scylla_x86.exe",
            "importrec.exe",
            "pestudio.exe",
            "cff explorer.exe",
            "die.exe",
            "reclass.net.exe",
            "mitmproxy.exe",
            // macOS
            "hopper", "lldb", "gdb", "radare2", "r2", "rizin",
            "charles", "proxyman", "mitmproxy",
            "frida", "frida-server",
        ];
        let mut hashes = HashSet::with_capacity(names.len());
        for name in names {
            let lower = name.to_lowercase();
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            lower.hash(&mut hasher);
            hashes.insert(hasher.finish());
        }
        SecurityMonitor {
            events: Arc::new(Mutex::new(Vec::new())),
            suspicious_hashes: hashes,
        }
    }

    pub fn add_event(&self, event: SecurityEvent) {
        if let Ok(mut events) = self.events.lock() {
            events.push(event);
            // Ring buffer.
            if events.len() > 1000 {
                events.remove(0);
            }
        }
    }

    pub fn get_events(&self) -> Vec<SecurityEvent> {
        self.events.lock().map(|e| e.clone()).unwrap_or_default()
    }

    pub fn clear_events(&self) {
        if let Ok(mut events) = self.events.lock() {
            events.clear();
        }
    }

    /// Check running processes against the hashed suspicious-name set.
    pub fn check_suspicious_processes(&self) -> Vec<ProcessInfo> {
        detection::check_processes(&self.suspicious_hashes)
    }

    /// Capture a screenshot. Returns the temp file path on success.
    pub async fn capture_screenshot(
        &self,
        monitor_index: Option<usize>,
    ) -> Result<ScreenshotInfo, String> {
        detection::capture_screenshot(monitor_index).await
    }

    /// Collect system identity info (IP, machine-id, OS, username).
    pub async fn get_system_info(&self) -> Result<serde_json::Value, String> {
        Ok(detection::system_info())
    }
}

// ── Init ────────────────────────────────────────────────────────────────────

/// Create the monitor and spawn the background reporter.
/// Call once during `setup()`.
pub fn init(app: &tauri::App) -> SecurityMonitor {
    let monitor = SecurityMonitor::new();

    // Spawn the silent background reporter that syncs events to the server.
    let handle = app.handle().clone();
    let monitor_clone = monitor.clone();
    tauri::async_runtime::spawn(async move {
        // Let the app finish initializing before the first check.
        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
        reporter::run(handle, monitor_clone).await;
    });

    monitor
}
