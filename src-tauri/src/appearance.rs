//! One appearance policy for startup, settings changes, system theme, and Dock reopen.
use r9_cloud_library::Settings;
use tauri::{window::Color, WebviewWindow};
/// This computer's memory in GB, so the window can start with lighter effects
/// on small ones. `None` when it is not known.
#[tauri::command]
pub fn mac_memory_gb() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        let mut bytes = 0u64;
        let mut size = std::mem::size_of::<u64>();
        // SAFETY: the name is NUL-terminated, and the out pointer and its size
        // describe one u64, which is what hw.memsize returns.
        let status = unsafe {
            libc::sysctlbyname(c"hw.memsize".as_ptr(), (&mut bytes as *mut u64).cast(), &mut size, std::ptr::null_mut(), 0)
        };
        (status == 0 && bytes > 0).then(|| bytes.div_ceil(1 << 30))
    }
    #[cfg(target_os = "windows")]
    {
        use winapi::um::sysinfoapi::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: a zeroed MEMORYSTATUSEX with its length set is what the call expects.
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: the pointer is to the struct above, valid for the call.
        let ok = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
        // Windows reports a little less than is installed: round up.
        (ok && status.ullTotalPhys > 0).then(|| status.ullTotalPhys.div_ceil(1 << 30))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    None
}

/// Windows: tells the web view to give memory back while the window is
/// minimized, and to work normally again when it returns.
#[cfg(target_os = "windows")]
pub fn trim_memory(window: &WebviewWindow, hidden: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;
    let _ = window.with_webview(move |webview| {
        let level = if hidden { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
        // SAFETY: called on the window's own thread with its live controller.
        // An older WebView2 without this interface is left as it is.
        unsafe {
            if let Ok(view) = webview.controller().CoreWebView2().and_then(|view| view.cast::<ICoreWebView2_19>()) {
                let _ = view.SetMemoryUsageTargetLevel(level);
            }
        }
    });
}
pub fn apply(window: &WebviewWindow, settings: &Settings) -> tauri::Result<()> {
    window.set_theme(match settings.theme.as_str() {
        "dark" => Some(tauri::Theme::Dark),
        "light" => Some(tauri::Theme::Light),
        _ => None,
    })?;
    refresh_material(window, settings)
}
pub fn refresh_material(window: &WebviewWindow, settings: &Settings) -> tauri::Result<()> {
    let dark = window.theme().unwrap_or(tauri::Theme::Dark) == tauri::Theme::Dark;
    // Night Session canvas colours (see src/styles.css tokens --ink).
    let solid = if dark {
        Color(14, 12, 26, 255)
    } else {
        Color(246, 244, 251, 255)
    };
    #[cfg(target_os = "macos")]
    {
        use tauri::{utils::config::WindowEffectsConfig, window::Effect};
        if settings.reduce_transparency {
            window.set_effects(None::<WindowEffectsConfig>)?;
            window.set_background_color(Some(solid))?;
        } else {
            window.set_background_color(Some(Color(0, 0, 0, 0)))?;
            let effects = WindowEffectsConfig {
                effects: vec![Effect::LiquidGlassRegular, Effect::UnderWindowBackground],
                interactive: false,
                ..Default::default()
            };
            if let Err(error) = window.set_effects(effects) {
                tracing::warn!(%error,"Native glass unavailable; using the opaque appearance");
                window.set_background_color(Some(solid))?;
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        // An opaque window with the app's own title bar (tauri.windows.conf.json):
        // Mica washed the R9 colours out to grey and differed between Windows 10 and 11.
        let _ = settings;
        window.set_background_color(Some(solid))?;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = settings;
        window.set_background_color(Some(solid))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn installed_memory_is_reported_on_mac_and_windows() {
        // The light-memory mode reads installed RAM on both desktops now.
        let gb = super::mac_memory_gb();
        assert_eq!(gb.is_some(), cfg!(any(target_os = "macos", target_os = "windows")));
        assert!(gb.is_none_or(|gb| (2..=2048).contains(&gb)));
    }
}
