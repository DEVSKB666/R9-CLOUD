//! One appearance policy for startup, settings changes, system theme, and Dock reopen.
use r9_cloud_library::Settings;
use tauri::{window::Color, WebviewWindow};
/// This Mac's memory in GB, so the window can start with lighter effects on
/// small ones. `None` on other systems.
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
    #[cfg(not(target_os = "macos"))]
    None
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
    fn memory_is_only_reported_on_a_mac() {
        let gb = super::mac_memory_gb();
        assert_eq!(gb.is_some(), cfg!(target_os = "macos"));
        assert!(gb.is_none_or(|gb| (2..=2048).contains(&gb)));
    }
}
