//! Windows: running programs and FL Studio's window, asked from the system
//! directly (starting tasklist or PowerShell for it every few seconds is slow).

use std::path::PathBuf;
use winapi::shared::minwindef::{BOOL, DWORD, FALSE, LPARAM, MAX_PATH, TRUE};
use winapi::shared::windef::HWND;
use winapi::um::handleapi::{CloseHandle, INVALID_HANDLE_VALUE};
use winapi::um::processthreadsapi::OpenProcess;
use winapi::um::tlhelp32::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use winapi::um::winbase::QueryFullProcessImageNameW;
use winapi::um::winnt::PROCESS_QUERY_LIMITED_INFORMATION;
use winapi::um::winuser::{
    EnumWindows, GetForegroundWindow, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    SetForegroundWindow, ShowWindow, GW_OWNER, SW_RESTORE,
};

/// FL Studio's program in every version: 64-bit, 32-bit, and the "scaled" ones.
pub fn is_fl(image: &str) -> bool {
    ["fl64.exe", "fl.exe", "fl64 (scaled).exe", "fl (scaled).exe"].contains(&image.to_ascii_lowercase().as_str())
}

fn text(wide: &[u16]) -> String {
    let end = wide.iter().position(|c| *c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

/// Process ids of the programs `wanted` accepts by file name. `None` when
/// Windows does not say.
pub fn processes(wanted: impl Fn(&str) -> bool) -> Option<Vec<u32>> {
    let mut found = Vec::new();
    // SAFETY: the snapshot handle is checked and closed; the entry is a zeroed
    // struct with its size set, as the calls require.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as DWORD;
        let mut more = Process32FirstW(snapshot, &mut entry) != FALSE;
        while more {
            if wanted(&text(&entry.szExeFile)) {
                found.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry) != FALSE;
        }
        CloseHandle(snapshot);
    }
    Some(found)
}

/// Full path of a running program (also of one started as administrator).
pub fn path_of(pid: u32) -> Option<PathBuf> {
    let mut buffer = [0u16; MAX_PATH * 4];
    let mut len = buffer.len() as DWORD;
    // SAFETY: the handle is checked and closed; buffer and length belong together.
    let ok = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
        if process.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut len);
        CloseHandle(process);
        ok
    };
    (ok != FALSE).then(|| PathBuf::from(text(&buffer[..len as usize])))
}

fn window_pid(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: Windows accepts any window handle here and writes one u32.
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    pid
}

struct Search {
    pids: Vec<u32>,
    window: Option<HWND>,
}

unsafe extern "system" fn main_window(window: HWND, search: LPARAM) -> BOOL {
    let search = &mut *(search as *mut Search);
    let main = IsWindowVisible(window) != FALSE && GetWindow(window, GW_OWNER).is_null() && GetWindowTextLengthW(window) > 0;
    if main && search.pids.contains(&window_pid(window)) {
        search.window = Some(window);
        return FALSE;
    }
    TRUE
}

/// Puts FL Studio's window in front (restored when minimized). False when it
/// has none or Windows refused.
pub fn bring_fl_forward() -> bool {
    let mut search = Search { pids: processes(is_fl).unwrap_or_default(), window: None };
    if search.pids.is_empty() {
        return false;
    }
    // SAFETY: the callback only runs during this call, while `search` lives.
    unsafe {
        EnumWindows(Some(main_window), &mut search as *mut Search as LPARAM);
        let Some(window) = search.window else { return false };
        if IsIconic(window) != FALSE {
            ShowWindow(window, SW_RESTORE);
        }
        SetForegroundWindow(window) != FALSE
    }
}

pub fn fl_is_front() -> bool {
    // SAFETY: no arguments; a null window has no process.
    let pid = window_pid(unsafe { GetForegroundWindow() });
    pid != 0 && processes(is_fl).unwrap_or_default().contains(&pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fl_program_is_known() {
        for name in ["FL64.exe", "FL.exe", "FL64 (scaled).exe", "fl64.EXE"] {
            assert!(is_fl(name), "{name}");
        }
        assert!(!is_fl("FLEXnet.exe") && !is_fl("FL64.exe.bak"));
    }

    #[test]
    fn this_test_is_among_the_running_programs() {
        let me = std::env::current_exe().unwrap();
        let name = me.file_name().unwrap().to_str().unwrap().to_string();
        assert!(processes(|image| image.eq_ignore_ascii_case(&name)).unwrap().contains(&std::process::id()));
        assert_eq!(path_of(std::process::id()).unwrap().file_name(), me.file_name());
    }
}
