//! What happened since the app started, kept in memory only: nothing is written
//! to the user's disk. It leaves the computer when the user presses "Send
//! problem report" (see diagnose.rs), without names, e-mails or tokens.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing_subscriber::fmt::writer::MakeWriterExt;

const LINES: usize = 1000;
const LINE_CHARS: usize = 2000;

static RECENT: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

struct Memory;
impl std::io::Write for Memory {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let text = String::from_utf8_lossy(bytes);
        let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            if recent.len() >= LINES {
                recent.pop_front();
            }
            recent.push_back(line.chars().take(LINE_CHARS).collect());
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn init() {
    tracing_subscriber::fmt()
        .with_env_filter("r9_cloud=info")
        .with_ansi(false)
        .with_writer(std::io::stdout.and(|| Memory))
        .init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), os = std::env::consts::OS, "R9 CLOUD started");
    record_panics();
    std::thread::spawn(remove_old_files);
}

/// Where versions up to 1.1.16 wrote log files.
fn old_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    return std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Logs/R9 CLOUD"));
    #[cfg(target_os = "windows")]
    return std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("R9 CLOUD").join("logs"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    return std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state/r9-cloud"));
}

fn remove_old_files() {
    if let Some(dir) = old_dir() {
        remove_log_files(&dir);
    }
}

/// Only R9's own two files. The FL Studio settings backups in the same folder
/// stay, and the folder goes only when nothing is left in it.
fn remove_log_files(dir: &Path) {
    for name in ["r9-cloud.log", "r9-cloud.previous.log"] {
        let _ = std::fs::remove_file(dir.join(name));
    }
    let _ = std::fs::remove_dir(dir);
}

/// The recent lines, oldest first, safe to send.
pub fn recent(lines: usize) -> Vec<String> {
    let recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    let skip = recent.len().saturating_sub(lines);
    recent.iter().skip(skip).map(|line| scrub(line)).collect()
}

/// Leaves out what identifies the user or opens their account: the home
/// folder's name, e-mail addresses, tokens and the query part of links.
pub fn scrub(line: &str) -> String {
    let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    scrub_with(line, &home)
}

fn scrub_with(line: &str, home: &str) -> String {
    let mut line = line.to_string();
    if home.len() > 3 {
        // Debug output doubles backslashes.
        line = line.replace(&home.replace('\\', "\\\\"), "~").replace(home, "~");
    }
    let mut out = String::with_capacity(line.len());
    let mut after_bearer = false;
    for piece in line.split_inclusive(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '(' | ')' | '<' | '>')) {
        let word = piece.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '(' | ')' | '<' | '>'));
        let end = &piece[word.len()..];
        let hidden = if word.is_empty() {
            String::new()
        } else if after_bearer || word.contains("eyJ") {
            "[token]".into()
        } else if word.split_once('@').is_some_and(|(name, host)| !name.is_empty() && host.contains('.')) {
            "[email]".into()
        } else if let Some((link, _)) = word.split_once('?').filter(|(link, _)| link.contains("://")) {
            format!("{link}?…")
        } else {
            word.to_string()
        };
        if !word.is_empty() {
            after_bearer = word.eq_ignore_ascii_case("bearer");
        }
        out.push_str(&hidden);
        out.push_str(end);
    }
    out
}

/// A panic on any thread (audio, sync, a command) is remembered too, with where
/// it happened, before the default handler runs.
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
/// promise), so they are with everything else. Length is capped.
#[tauri::command]
pub fn log_client_error(kind: String, message: String, stack: Option<String>) {
    let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    tracing::error!(
        kind = %cut(&kind, 40),
        message = %cut(&message, 1000),
        stack = %cut(stack.as_deref().unwrap_or(""), 800),
        "client error"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_carry_no_name_email_or_token() {
        let line = r#"open "C:\\Users\\Loy\\Music\\a.wav" C:\Users\Loy\x for me@mail.com, Bearer abc.def eyJhbGci.x https://h.co/a?sig=1 done"#;
        let safe = scrub_with(line, r"C:\Users\Loy");
        for secret in ["Loy", "me@", "abc.def", "eyJ", "sig=1"] {
            assert!(!safe.contains(secret), "{secret} in {safe}");
        }
        assert!(safe.starts_with("open ") && safe.contains("https://h.co/a?…") && safe.ends_with("done"), "{safe}");
    }

    #[test]
    fn only_old_log_files_are_removed() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("logs");
        std::fs::create_dir_all(dir.join("FL Studio backups")).unwrap();
        std::fs::write(dir.join("r9-cloud.log"), "x").unwrap();
        remove_log_files(&dir);
        assert!(!dir.join("r9-cloud.log").exists() && dir.join("FL Studio backups").is_dir());
        std::fs::remove_dir(dir.join("FL Studio backups")).unwrap();
        remove_log_files(&dir);
        assert!(!dir.exists());
    }
}
