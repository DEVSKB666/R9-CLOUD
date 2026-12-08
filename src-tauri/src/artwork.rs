//! Pictures the app keeps on the user's computer, so they show at once and
//! without internet: artist photos (any https image the server lists) and
//! pack covers. They live in `<data>/artwork`, apart from the preview cache,
//! so "clear preview cache" does not throw them away.
//!
//! The window's security policy only allows local images, so remote photos
//! are fetched here and handed over as data URLs.

use crate::{err, Response, State};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Largest photo accepted; bigger answers are refused, not truncated.
const MAX_IMAGE: usize = 8 * 1024 * 1024;
/// The photo folder is trimmed to this, oldest-used first.
const PHOTOS_LIMIT: u64 = 256 * 1024 * 1024;

/// `<data>/artwork/<kind>`, created if needed, never a symlink. Moves an
/// older folder (from inside the preview cache) here once.
pub fn dir(state: &State, kind: &str, legacy: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    let dir = state.library.artwork_dir().join(kind);
    if let Some(old) = legacy {
        if !dir.exists() && old.is_dir() && !old.is_symlink() {
            if let Some(parent) = dir.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if let Err(e) = std::fs::rename(&old, &dir) {
                tracing::warn!(error = %e, "could not move {kind} out of the preview cache");
            }
        }
    }
    std::fs::create_dir_all(&dir)?;
    anyhow::ensure!(!dir.is_symlink(), "Unsafe artwork folder");
    Ok(dir)
}

/// Removes the least recently used files until the folder fits `limit`.
pub fn trim(dir: &Path, limit: u64, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files = entries
        .filter_map(|x| x.ok())
        .filter_map(|x| {
            let m = x.metadata().ok()?;
            (!x.path().is_symlink() && m.is_file()).then(|| (x.path(), m.len(), m.modified().ok()))
        })
        .collect::<Vec<_>>();
    files.sort_by_key(|x| x.2);
    let mut bytes = files.iter().map(|x| x.1).sum::<u64>();
    for (file, size, _) in files {
        if bytes <= limit {
            break;
        }
        if file != keep && std::fs::remove_file(file).is_ok() {
            bytes -= size;
        }
    }
}

/// Marks a cached file as just used, for `trim`.
pub fn touch(path: &Path) {
    let _ = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .and_then(|f| f.set_modified(std::time::SystemTime::now()));
}

pub fn data_url(mime: &str, data: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(data))
}

/// The image types kept, and the file extension each is stored under.
fn extension(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/avif" => "avif",
        "image/gif" => "gif",
        _ => return None,
    })
}

fn mime_of(ext: &str) -> Option<&'static str> {
    ["image/jpeg", "image/png", "image/webp", "image/avif", "image/gif"]
        .into_iter()
        .find(|m| extension(m) == Some(ext))
}

/// Only public https addresses: no credentials, no other ports, no local
/// or private hosts written as an IP address.
fn allowed(url: &url::Url) -> bool {
    if url.scheme() != "https" || url.port_or_known_default() != Some(443) {
        return false;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.host() {
        Some(url::Host::Domain(d)) => !d.eq_ignore_ascii_case("localhost") && !d.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified()),
        Some(url::Host::Ipv6(ip)) => !(ip.is_loopback() || ip.is_unspecified() || (ip.segments()[0] & 0xfe00) == 0xfc00),
        None => false,
    }
}

/// An address a public image can live at (not this computer, not the local
/// network).
fn public_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast() || (ip.octets()[0] == 100 && (ip.octets()[1] & 0xc0) == 64)),
        std::net::IpAddr::V6(ip) => !(ip.is_loopback() || ip.is_unspecified() || (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80)
            && ip.to_ipv4_mapped().is_none_or(|v4| public_ip(v4.into())),
    }
}

/// The host name must resolve to public addresses only: a name pointing at
/// this computer or the local network would get past `allowed`.
async fn resolves_publicly(url: &url::Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    match tokio::net::lookup_host((host, 443)).await {
        Ok(addresses) => {
            let addresses: Vec<_> = addresses.collect();
            !addresses.is_empty() && addresses.iter().all(|a| public_ip(a.ip()))
        }
        Err(_) => false,
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("R9-CLOUD/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        // Image hosts often redirect to a CDN; follow a few, https only.
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 3 && allowed(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .unwrap_or_default()
}

/// The cached copy of `url` in `dir`, as (path, mime), if there is one.
fn cached(dir: &Path, key: &str) -> Option<(PathBuf, &'static str)> {
    for ext in ["jpg", "png", "webp", "avif", "gif"] {
        let path = dir.join(format!("{key}.{ext}"));
        if path.is_file() && !path.is_symlink() {
            return Some((path, mime_of(ext)?));
        }
    }
    None
}

/// A photo from the web (artist pages), from the computer when it was
/// fetched before, otherwise downloaded once and kept.
#[tauri::command]
pub async fn remote_image(state: tauri::State<'_, State>, url: String) -> Response<String> {
    let parsed = url::Url::parse(&url).map_err(|_| "Invalid image address".to_string())?;
    if !allowed(&parsed) {
        return Err("Images must be public https addresses".into());
    }
    let dir = dir(&state, "photos", None).map_err(err)?;
    let key = hex::encode(Sha256::digest(url.as_bytes()));
    if let Some((path, mime)) = cached(&dir, &key) {
        if let Ok(data) = std::fs::read(&path) {
            touch(&path);
            return Ok(data_url(mime, &data));
        }
    }
    if !resolves_publicly(&parsed).await {
        return Err("Images must be public https addresses".into());
    }
    let mut response = client().get(parsed).send().await.map_err(err)?.error_for_status().map_err(err)?;
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let ext = extension(&mime).ok_or("Not an image")?;
    let mut data = vec![];
    while let Some(chunk) = response.chunk().await.map_err(err)? {
        if data.len() + chunk.len() > MAX_IMAGE {
            return Err("Image is too large".into());
        }
        data.extend_from_slice(&chunk);
    }
    let path = dir.join(format!("{key}.{ext}"));
    let temp = dir.join(format!("{key}.{}.part", uuid::Uuid::new_v4()));
    if tokio::fs::write(&temp, &data).await.is_ok() && tokio::fs::rename(&temp, &path).await.is_err() {
        let _ = tokio::fs::remove_file(&temp).await;
    }
    trim(&dir, PHOTOS_LIMIT, &path);
    Ok(data_url(mime_of(ext).unwrap_or("image/jpeg"), &data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_https_images_are_fetched() {
        let ok = |s: &str| allowed(&url::Url::parse(s).unwrap());
        assert!(ok("https://cdn.example.com/a.jpg"));
        assert!(!ok("http://cdn.example.com/a.jpg"));
        assert!(!ok("https://cdn.example.com:8443/a.jpg"));
        assert!(!ok("https://user:pw@cdn.example.com/a.jpg"));
        assert!(!ok("https://localhost/a.jpg"));
        assert!(!ok("https://127.0.0.1/a.jpg"));
        assert!(!ok("https://192.168.1.10/a.jpg"));
        assert!(!ok("https://[::1]/a.jpg"));
        assert!(!ok("file:///etc/passwd"));
    }

    #[test]
    fn local_and_private_addresses_are_not_public() {
        for ip in ["127.0.0.1", "10.0.0.2", "192.168.1.1", "169.254.1.1", "100.64.0.1", "::1", "fe80::1", "fd00::1", "::ffff:127.0.0.1"] {
            assert!(!public_ip(ip.parse().unwrap()), "{ip}");
        }
        assert!(public_ip("104.16.0.1".parse().unwrap()));
    }

    #[test]
    fn only_image_types_are_kept() {
        assert_eq!(extension("image/jpeg"), Some("jpg"));
        assert_eq!(extension("text/html"), None);
        assert_eq!(mime_of("webp"), Some("image/webp"));
    }

    #[test]
    fn trimming_keeps_the_newest_and_the_current_file() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.jpg");
        let current = dir.path().join("current.jpg");
        std::fs::write(&old, vec![0u8; 100]).unwrap();
        std::fs::write(&current, vec![0u8; 100]).unwrap();
        let past = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::OpenOptions::new().append(true).open(&old).unwrap().set_modified(past).unwrap();
        trim(dir.path(), 150, &current);
        assert!(!old.exists());
        assert!(current.exists());
    }
}
