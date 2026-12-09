//! ตรวจจับ debugger, process น่าสงสัย, จับ screenshot และเก็บข้อมูลเครื่อง
//!
//! Windows: IsDebuggerPresent + CheckRemoteDebuggerPresent + process snapshot
//! macOS: sysctl P_TRACED + ps

use crate::security::{ProcessInfo, ScreenshotInfo};
use chrono::Utc;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use uuid::Uuid;

// ── Debugger detection ──────────────────────────────────────────────────────

#[cfg(target_os = "windows")]
pub fn check_debugger() -> bool {
    use winapi::um::debugapi;
    use winapi::um::processthreadsapi::GetCurrentProcess;
    unsafe {
        // 1. Local debugger
        if debugapi::IsDebuggerPresent() != 0 {
            return true;
        }
        // 2. Remote debugger (e.g. attached via DebugActiveProcess)
        let mut remote: i32 = 0;
        debugapi::CheckRemoteDebuggerPresent(GetCurrentProcess(), &mut remote);
        if remote != 0 {
            return true;
        }
        false
    }
}

#[cfg(target_os = "macos")]
pub fn check_debugger() -> bool {
    // ตรวจ P_TRACED flag ผ่าน sysctl โดยไม่ต้องพึ่ง libc::kinfo_proc
    // ใช้ raw buffer + known offset ที่เสถียรบน macOS (ทั้ง x86_64 และ arm64)
    use libc::{c_int, c_void, sysctl, CTL_KERN, KERN_PROC, KERN_PROC_PID};
    use std::ptr;

    const P_TRACED: i32 = 0x00000800;

    unsafe {
        let pid = libc::getpid();
        let mut mib: [c_int; 4] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, pid];
        let mut size: libc::size_t = 0;

        // ถามขนาดก่อน
        if sysctl(mib.as_mut_ptr(), 4, ptr::null_mut(), &mut size, ptr::null_mut(), 0) != 0 {
            return false;
        }
        if size == 0 {
            return false;
        }

        let mut buf = vec![0u8; size];
        if sysctl(mib.as_mut_ptr(), 4, buf.as_mut_ptr() as *mut c_void, &mut size, ptr::null_mut(), 0) != 0 {
            return false;
        }

        // p_flag อยู่ใน extern_proc ซึ่งเป็นสมาชิกแรกของ kinfo_proc
        // offset ของ p_flag ใน extern_proc = 16 bytes บน macOS (ทั้ง arm64 และ x86_64)
        // struct extern_proc { union { ... } p_un; /* 8 bytes */
        //                      void *p_vmspace;    /* 8 bytes */
        //                      ... p_flag; /* i32 ที่ offset 16 */ }
        //
        // อ่าน i32 ที่ offset 16 ซึ่งคือ p_flag
        const P_FLAG_OFFSET: usize = 16;
        if buf.len() < P_FLAG_OFFSET + 4 {
            return false;
        }
        let flag = i32::from_ne_bytes([
            buf[P_FLAG_OFFSET],
            buf[P_FLAG_OFFSET + 1],
            buf[P_FLAG_OFFSET + 2],
            buf[P_FLAG_OFFSET + 3],
        ]);
        (flag & P_TRACED) != 0
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn check_debugger() -> bool {
    false
}

// ── Process check ───────────────────────────────────────────────────────────

/// Hash ชื่อ process แล้วเทียบกับ set ที่เก็บไว้ — ไม่เก็บชื่อ plaintext ใน binary
fn name_hash(name: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.to_lowercase().hash(&mut hasher);
    hasher.finish()
}

#[cfg(target_os = "windows")]
pub fn check_processes(suspicious: &HashSet<u64>) -> Vec<ProcessInfo> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    let mut found = Vec::new();

    // CREATE_NO_WINDOW (0x08000000) ป้องกันไม่ให้ cmd flash ขึ้นมา
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let output = match Command::new("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(o) => o,
        Err(_) => return found,
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    for line in stdout.lines() {
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() < 2 {
            continue;
        }
        let raw_name = parts[0].trim_matches('"');
        let raw_pid = parts[1].trim_matches('"');
        let hash = name_hash(raw_name);
        if suspicious.contains(&hash) {
            found.push(ProcessInfo {
                name: raw_name.to_string(),
                pid: raw_pid.parse().unwrap_or(0),
                path: None,
                is_suspicious: true,
            });
        }
    }
    found
}

#[cfg(target_os = "macos")]
pub fn check_processes(suspicious: &HashSet<u64>) -> Vec<ProcessInfo> {
    use std::process::Command;
    let mut found = Vec::new();

    let output = match Command::new("ps").args(["-A", "-o", "pid,comm"]).output() {
        Ok(o) => o,
        Err(_) => return found,
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    for line in stdout.lines().skip(1) {
        let trimmed = line.trim();
        let (pid_str, comm) = match trimmed.split_once(char::is_whitespace) {
            Some(pair) => pair,
            None => continue,
        };
        let basename = std::path::Path::new(comm.trim())
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let hash = name_hash(&basename);
        if suspicious.contains(&hash) {
            found.push(ProcessInfo {
                name: basename,
                pid: pid_str.trim().parse().unwrap_or(0),
                path: Some(comm.trim().to_string()),
                is_suspicious: true,
            });
        }
    }
    found
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn check_processes(_suspicious: &HashSet<u64>) -> Vec<ProcessInfo> {
    Vec::new()
}

// ── Screenshot ──────────────────────────────────────────────────────────────

/// Resize screenshot ให้ด้านยาวสุดไม่เกิน 1920px แล้ว encode เป็น JPEG quality 85
fn resize_for_upload(w: u32, h: u32, img: &image::RgbaImage) -> image::DynamicImage {
    const MAX_EDGE: u32 = 1920;
    let dynamic = image::DynamicImage::ImageRgba8(img.clone());
    if w <= MAX_EDGE && h <= MAX_EDGE {
        return dynamic;
    }
    dynamic.resize(MAX_EDGE, MAX_EDGE, image::imageops::FilterType::Lanczos3)
}

/// บันทึก DynamicImage เป็น JPEG ลง temp file, return path
fn save_jpeg(img: &image::DynamicImage) -> Result<std::path::PathBuf, String> {
    use std::io::Cursor;
    let mut buf = Cursor::new(Vec::new());
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 85);
    img.write_with_encoder(encoder).map_err(|e| format!("jpeg: {e}"))?;
    let temp_dir = std::env::temp_dir();
    let file_name = format!(
        "sv_sec_{}_{}.jpg",
        Uuid::new_v4(),
        Utc::now().format("%Y%m%d_%H%M%S"),
    );
    let path = temp_dir.join(&file_name);
    std::fs::write(&path, buf.into_inner()).map_err(|e| format!("write: {e}"))?;
    Ok(path)
}

#[cfg(target_os = "windows")]
pub async fn capture_screenshot(monitor_index: Option<usize>) -> Result<ScreenshotInfo, String> {
    use screenshots::Screen;

    let screens = Screen::all().map_err(|e| format!("enumerate screens: {e}"))?;
    let idx = monitor_index.unwrap_or(0);
    if idx >= screens.len() {
        return Err(format!("monitor {idx} ไม่มี (ทั้งหมด {})", screens.len()));
    }

    let screen = &screens[idx];
    let shot = screen.capture().map_err(|e| format!("capture: {e}"))?;

    // `screenshots` ใช้ image crate คนละเวอร์ชันกับที่ resize ใช้ — สะพานด้วย raw
    // RGBA8 bytes (layout เดียวกัน) ให้เป็น RgbaImage ของ image เวอร์ชันหลัก
    let (w, h) = (shot.width(), shot.height());
    let image = image::RgbaImage::from_raw(w, h, shot.into_raw())
        .ok_or_else(|| "screenshot buffer size mismatch".to_string())?;

    // Resize ให้ด้านยาวสุดไม่เกิน 1920px แล้วบันทึกเป็น JPEG quality 85
    let resized = resize_for_upload(w, h, &image);
    let file_path = save_jpeg(&resized)?;

    Ok(ScreenshotInfo {
        id: Uuid::new_v4().to_string(),
        timestamp: Utc::now().to_rfc3339(),
        monitor_index: idx,
        file_path: Some(file_path.to_string_lossy().to_string()),
        base64_data: None,
    })
}

#[cfg(target_os = "macos")]
pub async fn capture_screenshot(monitor_index: Option<usize>) -> Result<ScreenshotInfo, String> {
    use std::process::Command;
    let temp_dir = std::env::temp_dir();
    let tmp_png = temp_dir.join(format!("sv_sec_tmp_{}.png", Uuid::new_v4()));

    let status = Command::new("screencapture")
        .arg("-x")
        .arg("-S")
        .arg(&tmp_png)
        .status()
        .map_err(|e| format!("screencapture: {e}"))?;
    if !status.success() {
        return Err("screencapture failed".into());
    }
    let meta = std::fs::metadata(&tmp_png).map_err(|e| format!("stat: {e}"))?;
    if meta.len() == 0 {
        let _ = std::fs::remove_file(&tmp_png);
        return Err("ต้องให้ Screen Recording permission ก่อน".into());
    }

    // อ่าน PNG → resize → save เป็น JPEG
    let img = image::open(&tmp_png).map_err(|e| format!("decode png: {e}"))?;
    let _ = std::fs::remove_file(&tmp_png);
    let rgba = img.to_rgba8();
    let resized = resize_for_upload(rgba.width(), rgba.height(), &rgba);
    let file_path = save_jpeg(&resized)?;

    Ok(ScreenshotInfo {
        id: Uuid::new_v4().to_string(),
        timestamp: Utc::now().to_rfc3339(),
        monitor_index: monitor_index.unwrap_or(0),
        file_path: Some(file_path.to_string_lossy().to_string()),
        base64_data: None,
    })
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub async fn capture_screenshot(_: Option<usize>) -> Result<ScreenshotInfo, String> {
    Err("ไม่รองรับ platform นี้".into())
}

/// จับ screenshot ทุกจอ (Windows), macOS จับทั้งหมดในรูปเดียว
pub async fn capture_all_screens() -> Vec<ScreenshotInfo> {
    let mut results = Vec::new();
    #[cfg(target_os = "windows")]
    {
        use screenshots::Screen;
        if let Ok(screens) = Screen::all() {
            for i in 0..screens.len() {
                match capture_screenshot(Some(i)).await {
                    Ok(s) => results.push(s),
                    Err(e) => tracing::debug!(monitor = i, error = %e, "skip screen"),
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(s) = capture_screenshot(None).await {
            results.push(s);
        }
    }
    results
}

// ── System info ─────────────────────────────────────────────────────────────

pub fn system_info() -> serde_json::Value {
    let mut info = serde_json::json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "username": whoami::username(),
    });

    // Local IP
    if let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if socket.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = socket.local_addr() {
                info["local_ip"] = serde_json::Value::String(addr.ip().to_string());
            }
        }
    }

    // Machine ID
    #[cfg(target_os = "windows")]
    {
        use winreg::enums::*;
        use winreg::RegKey;
        if let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey("SOFTWARE\\Microsoft\\Cryptography")
        {
            if let Ok(guid) = key.get_value::<String, _>("MachineGuid") {
                info["machine_id"] = serde_json::Value::String(guid);
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = std::process::Command::new("ioreg")
            .args(["-rd1", "-c", "IOPlatformExpertDevice"])
            .output()
        {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if let Some(line) = stdout.lines().find(|l| l.contains("IOPlatformUUID")) {
                if let Some(uuid_part) = line.split('=').nth(1) {
                    let uuid = uuid_part.trim().trim_matches('"');
                    info["machine_id"] = serde_json::Value::String(uuid.to_string());
                }
            }
        }
    }

    info
}
