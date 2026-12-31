//! Pictures the assistant made: kept with their conversation on this
//! computer, and saved where the user chooses. Nothing here is sent anywhere.
use crate::{
    assistant_history::{folder, safe, write_private},
    blocking, err, Response,
};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::path::Path;

/// In base64; the server passes on pictures of at most 8 MB.
const MAX_PICTURE: usize = 16 * 1024 * 1024;
/// Pictures kept per account; the oldest go first.
const KEEP: usize = 60;
const ENDINGS: &[&str] = &["png", "jpg", "webp"];

pub(crate) fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ENDINGS.contains(&e))
}

/// The picture in a `data:` address and its file ending, by what its bytes
/// are and not by what the address says.
fn picture(src: &str) -> Result<(Vec<u8>, &'static str)> {
    let (_, data) = src.strip_prefix("data:image/").and_then(|s| s.split_once(";base64,")).context("This is not a picture")?;
    ensure!(data.len() <= MAX_PICTURE, "The picture is too large");
    let bytes = STANDARD.decode(data.trim())?;
    let ending = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "jpg"
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        bail!("This is not a picture")
    };
    Ok((bytes, ending))
}

fn keep_in(dir: &Path, name: &str, src: &str) -> Result<()> {
    let (bytes, ending) = picture(src)?;
    write_private(&dir.join(format!("{}.{ending}", safe(name)?)), &bytes)?;
    let mut kept: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter(|e| is_picture(&e.path()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    kept.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old) in kept.into_iter().skip(KEEP) {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

fn open_in(dir: &Path, name: &str) -> Result<String> {
    let name = safe(name)?;
    for ending in ENDINGS {
        if let Ok(bytes) = std::fs::read(dir.join(format!("{name}.{ending}"))) {
            let kind = if *ending == "jpg" { "jpeg" } else { *ending };
            return Ok(format!("data:image/{kind};base64,{}", STANDARD.encode(bytes)));
        }
    }
    bail!("This picture is no longer on this computer")
}

/// Keep a picture with its conversation, under `<conversation id>-<number>`.
#[tauri::command]
pub async fn assistant_picture_keep(app: tauri::AppHandle, account: String, name: String, src: String) -> Response<()> {
    let dir = folder(&app, &account).map_err(err)?;
    blocking(move || keep_in(&dir, &name, &src)).await
}

/// A kept picture, as the app shows it.
#[tauri::command]
pub async fn assistant_picture_open(app: tauri::AppHandle, account: String, name: String) -> Response<String> {
    let dir = folder(&app, &account).map_err(err)?;
    blocking(move || open_in(&dir, &name)).await
}

/// Save a picture where the user chooses. `None` when they cancel.
#[tauri::command]
pub async fn assistant_picture_save(src: String, name: String) -> Response<Option<String>> {
    let (bytes, ending) = picture(&src).map_err(err)?;
    let name = format!("{}.{ending}", r9_cloud_library::library::safe_filename(&name));
    let Some(target) = rfd::AsyncFileDialog::new().set_title("Save picture").set_file_name(&name).add_filter("Picture", &[ending]).save_file().await else {
        return Ok(None);
    };
    tokio::fs::write(target.path(), bytes).await.map_err(err)?;
    Ok(Some(target.path().to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> String {
        format!("data:image/jpeg;base64,{}", STANDARD.encode(b"\x89PNG\r\n\x1a\nrest"))
    }

    #[test]
    fn only_real_pictures_are_kept_or_saved() {
        assert_eq!(picture(&png()).unwrap().1, "png", "by what it is, not by what it says");
        for bad in ["", "https://example.com/a.png", "data:text/html;base64,PGI+", "data:image/png;base64,PHN2ZyBvbmxvYWQ9eD4=", "data:image/png;base64,???"] {
            assert!(picture(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_kept_picture_opens_again_and_goes_with_its_conversation() {
        let dir = std::env::temp_dir().join(format!("r9-assistant-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["c1-1", "c1-2", "c12-1"] {
            keep_in(&dir, name, &png()).unwrap();
        }
        std::fs::write(dir.join("c1.json"), "{}").unwrap();
        assert!(open_in(&dir, "c1-1").unwrap().starts_with("data:image/png;base64,iVBOR"));
        assert!(keep_in(&dir, "../c1-1", &png()).is_err() && open_in(&dir, "c1-9").is_err());
        crate::assistant_history::remove(&dir, "c1").unwrap();
        assert!(open_in(&dir, "c1-1").is_err() && open_in(&dir, "c1-2").is_err() && !dir.join("c1.json").exists());
        assert!(open_in(&dir, "c12-1").is_ok(), "another conversation keeps its own");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
