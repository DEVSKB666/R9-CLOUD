//! The app's log file. A packaged app has no console (on Windows the window
//! is all there is), so what went wrong has to be on disk to be found:
//! macOS `~/Library/Logs/R9 CLOUD`, Windows `%LOCALAPPDATA%\R9 CLOUD\logs`.
//! One file, started fresh once it passes 5 MB (the previous one is kept).

use std::path::PathBuf;
use std::sync::Mutex;
use tracing_subscriber::fmt::writer::MakeWriterExt;

const LIMIT: u64 = 5 * 1024 * 1024;

pub fn dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    return std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Logs/R9 CLOUD"));
    #[cfg(target_os = "windows")]
    return std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("R9 CLOUD").join("logs"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    return std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state/r9-cloud"));
}

fn open() -> Option<std::fs::File> {
    let dir = dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("r9-cloud.log");
    if std::fs::metadata(&path).map(|m| m.len() > LIMIT).unwrap_or(false) {
        let _ = std::fs::rename(&path, dir.join("r9-cloud.previous.log"));
    }
    std::fs::OpenOptions::new().create(true).append(true).open(path).ok()
}

/// Logs to the console and, when it can be opened, the log file.
pub fn init() {
    let builder = tracing_subscriber::fmt().with_env_filter("r9_cloud=info");
    match open() {
        Some(file) => builder.with_ansi(false).with_writer(std::io::stdout.and(Mutex::new(file))).init(),
        None => builder.init(),
    }
    tracing::info!(version = env!("CARGO_PKG_VERSION"), os = std::env::consts::OS, "R9 CLOUD started");
    record_panics();
}

/// A panic on any thread (audio, sync, a command) goes to the log file too,
/// with where it happened, before the default handler runs.
fn record_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        tracing::error!(%thread, %place, %message, "panic");
        default(info);
    }));
}

/// Errors from the app's window (a screen that failed to draw, an unhandled
/// promise), so they are in the same log as everything else. Length is capped.
#[tauri::command]
pub fn log_client_error(kind: String, message: String, stack: Option<String>) {
    let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    tracing::error!(
        kind = %cut(&kind, 40),
        message = %cut(&message, 2000),
        stack = %cut(stack.as_deref().unwrap_or(""), 8000),
        "client error"
    );
}

/// Opens the log folder, for sending the log to support.
#[tauri::command]
pub fn open_logs_folder() -> Result<(), String> {
    let dir = dir().ok_or("Log folder not found")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    open::that(dir).map_err(|e| e.to_string())
}
