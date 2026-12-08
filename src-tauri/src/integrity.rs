//! Anti-tamper checks for the licensed desktop app. Two questions only:
//! is our own process being debugged, and is a well-known reverse-engineering
//! tool running. Nothing here reads the user's files or captures the screen;
//! the strong signal is a debugger attached to *this* process, which real
//! users never have, so refusing to run on it does not lock anyone out.

use std::process::Command;

use crate::State;

/// What was found, for the refuse-to-run decision and the reported event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tamper {
    /// A debugger is attached to our own process (x64dbg, lldb, gdb, …).
    Debugger,
    /// A known reverse-engineering tool is running on the machine.
    Tool(String),
}

impl Tamper {
    /// A short, stable word for the event (`debugger` or `tool:<name>`).
    pub fn kind(&self) -> String {
        match self {
            Tamper::Debugger => "debugger".to_string(),
            Tamper::Tool(name) => format!("tool:{name}"),
        }
    }
    /// A debugger on our process is the signal we refuse to run under.
    pub fn blocks_run(&self) -> bool {
        matches!(self, Tamper::Debugger)
    }
}

/// The first tamper signal found, if any. The debugger check comes first: it is
/// the reliable one.
pub fn detect() -> Option<Tamper> {
    if debugger_present() {
        return Some(Tamper::Debugger);
    }
    reverse_tool().map(Tamper::Tool)
}

// ---------------------------------------------------------------- debugger

#[cfg(windows)]
fn debugger_present() -> bool {
    // kernel32!IsDebuggerPresent, linked without the windows crate.
    extern "system" {
        fn IsDebuggerPresent() -> i32;
    }
    unsafe { IsDebuggerPresent() != 0 }
}

#[cfg(target_os = "macos")]
fn debugger_present() -> bool {
    // The documented check: sysctl KERN_PROC_PID for our pid returns a
    // kinfo_proc; P_TRACED (0x800) in its kp_proc.p_flag means a debugger is
    // attached. libc does not define the struct, so read p_flag from the raw
    // buffer: on both 64-bit macOS arches p_un(16) + p_vmspace(8) + p_sigacts(8)
    // put the int p_flag at offset 32.
    const P_TRACED: i32 = 0x0000_0800;
    const P_FLAG_OFFSET: usize = 32;
    let mut mib = [
        libc::CTL_KERN,
        libc::KERN_PROC,
        libc::KERN_PROC_PID,
        unsafe { libc::getpid() },
    ];
    let mut size: libc::size_t = 0;
    let rc = unsafe {
        libc::sysctl(mib.as_mut_ptr(), mib.len() as u32, std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0)
    };
    if rc != 0 || size < P_FLAG_OFFSET + 4 {
        return false;
    }
    let mut buf = vec![0u8; size];
    let rc = unsafe {
        libc::sysctl(mib.as_mut_ptr(), mib.len() as u32, buf.as_mut_ptr() as *mut libc::c_void, &mut size, std::ptr::null_mut(), 0)
    };
    if rc != 0 || size < P_FLAG_OFFSET + 4 {
        return false;
    }
    let p_flag = i32::from_ne_bytes([buf[32], buf[33], buf[34], buf[35]]);
    (p_flag & P_TRACED) != 0
}

#[cfg(not(any(windows, target_os = "macos")))]
fn debugger_present() -> bool {
    false
}

// ------------------------------------------------------------- RE tooling

/// Distinctive reverse-engineering and debugging tools. Exact executable names
/// (stems), so a stray substring in an unrelated process never matches.
const TOOLS: &[&str] = &[
    "x64dbg", "x32dbg", "x96dbg", "ollydbg", "windbg", "ghidra", "ghidrarun", "frida",
    "frida-server", "dnspy", "de4dot", "cheatengine", "scylla", "scyllahide", "hopper",
    "binaryninja", "radare2", "cutter", "megadumper", "processhacker", "httpdebugger",
    "il2cppdumper", "dnspyex",
];

/// IDA ships under several names; match the family without catching words that
/// merely begin with "ida".
fn is_ida(stem: &str) -> bool {
    matches!(stem, "ida" | "ida64" | "ida32" | "idaq" | "idaq64" | "idat" | "idat64" | "idaw" | "idaw64")
}

/// The matched tool name for one process's executable name, if it is one.
fn tool_of(name: &str) -> Option<String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = base.strip_suffix(".exe").unwrap_or(base).to_ascii_lowercase();
    if is_ida(&stem) {
        return Some("ida".to_string());
    }
    TOOLS.contains(&stem.as_str()).then(|| stem)
}

fn reverse_tool() -> Option<String> {
    process_names().into_iter().find_map(|name| tool_of(&name))
}

/// The running processes' executable names, best effort. On Windows via
/// `tasklist`, elsewhere via `ps`; a failure returns an empty list.
fn process_names() -> Vec<String> {
    #[cfg(windows)]
    let output = {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashes when we ask.
        Command::new("tasklist").creation_flags(0x0800_0000).args(["/fo", "csv", "/nh"]).output()
    };
    #[cfg(not(windows))]
    let output = Command::new("ps").args(["-axo", "comm="]).output();
    let Ok(output) = output else { return Vec::new() };
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .map(|line| {
            // tasklist CSV: "name.exe","pid",… — take the first quoted field.
            line.trim().trim_start_matches('"').split('"').next().unwrap_or(line).trim().to_string()
        })
        .filter(|name| !name.is_empty())
        .collect()
}

// ------------------------------------------------------------- reporting

/// Report a tamper signal to the backend, best effort. Only the install id,
/// app version, OS and the kind — never a file, never the screen. The server
/// logs the request IP as it does for every request.
pub async fn report(app: &tauri::AppHandle, state: &State, tamper: &Tamper) {
    let Ok(settings) = state.library.settings() else { return };
    let Ok(url) = crate::remote::api_url(&settings, "/v1/desktop/tamper") else { return };
    let mut request = state
        .http
        .post(url)
        .json(&serde_json::json!({
            "kind": tamper.kind(),
            "version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
        }))
        .timeout(std::time::Duration::from_secs(10));
    if let Some(id) = crate::updates::install_id(app) {
        request = request.header("x-r9-install", id);
    }
    if let Err(error) = request.send().await {
        tracing::debug!(%error, "Could not report an integrity event");
    }
}

/// Close the app after a debugger is found on our own process. A real user
/// never hits this; it only fires under a live debugger.
async fn refuse(app: &tauri::AppHandle) {
    tracing::warn!("A debugger is attached to R9 CLOUD; closing to protect the app.");
    let _ = tauri::async_runtime::spawn_blocking(|| {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title("R9 CLOUD")
            .set_description("ตรวจพบดีบักเกอร์ที่เกาะกับโปรแกรม R9 CLOUD จะปิดเพื่อปกป้องลิขสิทธิ์")
            .show();
    })
    .await;
    app.exit(0);
}

/// Watch for tampering in shipped builds only: report each new signal once, and
/// close the app when a debugger is attached. Development builds (run under
/// cargo, sometimes a debugger) are left alone.
pub fn start(app: tauri::AppHandle, state: State) {
    if cfg!(debug_assertions) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let mut reported: std::collections::HashSet<String> = std::collections::HashSet::new();
        loop {
            let found = tauri::async_runtime::spawn_blocking(detect).await.unwrap_or(None);
            if let Some(tamper) = found {
                if reported.insert(tamper.kind()) {
                    report(&app, &state, &tamper).await;
                }
                if tamper.blocks_run() {
                    refuse(&app).await;
                    return;
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(45)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_tools_match_by_exact_executable_name_only() {
        assert_eq!(tool_of("x64dbg.exe"), Some("x64dbg".to_string()));
        assert_eq!(tool_of("/Applications/Ghidra.app/Contents/MacOS/ghidra"), Some("ghidra".to_string()));
        assert_eq!(tool_of(r"C:\Tools\ida64.exe"), Some("ida".to_string()));
        assert_eq!(tool_of("CheatEngine.exe"), Some("cheatengine".to_string()));
    }

    #[test]
    fn unrelated_processes_do_not_match() {
        for name in ["validator", "idanenhancer", "notepad.exe", "r9-cloud", "Finder", "consolidated"] {
            assert_eq!(tool_of(name), None, "{name} must not look like a tool");
        }
    }

    #[test]
    fn the_kind_word_is_stable() {
        assert_eq!(Tamper::Debugger.kind(), "debugger");
        assert_eq!(Tamper::Tool("x64dbg".into()).kind(), "tool:x64dbg");
        assert!(Tamper::Debugger.blocks_run());
        assert!(!Tamper::Tool("ghidra".into()).blocks_run());
    }
}
