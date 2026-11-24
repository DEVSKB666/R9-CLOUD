//! One appearance policy for startup, settings changes, system theme, and Dock reopen.
use samplevault_library::Settings;
use tauri::{window::Color, WebviewWindow};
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
        use tauri::{utils::config::WindowEffectsConfig, window::Effect};
        // Windows 11 Mica; Windows 10 falls back to the opaque canvas.
        if settings.reduce_transparency {
            window.set_effects(None::<WindowEffectsConfig>)?;
            window.set_background_color(Some(solid))?;
        } else {
            let effects = WindowEffectsConfig { effects: vec![Effect::Mica], ..Default::default() };
            if window.set_effects(effects).is_err() {
                window.set_background_color(Some(solid))?;
            }
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = settings;
        window.set_background_color(Some(solid))?;
    }
    Ok(())
}
