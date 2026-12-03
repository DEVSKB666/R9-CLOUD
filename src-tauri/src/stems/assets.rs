//! The "Stem separation" optional feature: a platform runtime (libtorch +
//! r9stems shim) and the TorchScript model, downloaded on first use and
//! verified by SHA-256 — the same delivery model FL Studio uses.

use crate::State;
use anyhow::{bail, ensure, Context, Result};
use futures_util::StreamExt;
use samplevault_library::stems_torch::library_file_name;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tauri::Emitter;
use tokio::io::AsyncWriteExt;

/// Published next to app releases. `R9_STEMS_MANIFEST` overrides it (an
/// http(s) URL or a local path) for testing new runtimes.
const MANIFEST_URL: &str =
    "https://github.com/DEVSKB666/R9-CLOUD-releases/releases/download/stems-v1/stems-manifest.json";
const MAX_ASSET_BYTES: u64 = 1536 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Asset {
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub model: Asset,
    /// Keyed by [`platform`], e.g. `macos-aarch64`.
    pub runtimes: std::collections::HashMap<String, Asset>,
}

#[derive(Default, Deserialize, Serialize)]
struct Installed {
    model_sha256: Option<String>,
    runtime_sha256: Option<String>,
}

/// Downloads of optional features. GitHub release links redirect to its CDN,
/// and the app's shared client follows no redirects (API calls must not).
pub(crate) fn download_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("SampleVault/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(std::time::Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .expect("download HTTP client")
    })
}

pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

pub fn root(state: &State) -> PathBuf {
    state
        .library
        .config
        .data_dir
        .join("optional-features")
        .join("stems")
}
pub fn runtime_dir(state: &State) -> PathBuf {
    root(state).join("runtime")
}
pub fn model_file(state: &State) -> PathBuf {
    root(state).join("model").join("htdemucs.ts.pt")
}

#[derive(Serialize)]
pub struct Status {
    pub installed: bool,
    pub runtime: bool,
    pub model: bool,
    pub platform: String,
    pub supported: bool,
}

pub fn status(state: &State) -> Status {
    let runtime = runtime_dir(state).join(library_file_name()).is_file();
    let model = model_file(state).is_file();
    Status {
        installed: runtime && model,
        runtime,
        model,
        platform: platform(),
        supported: matches!(
            platform().as_str(),
            "macos-aarch64" | "macos-x86_64" | "windows-x86_64"
        ),
    }
}

pub(crate) fn emit(app: &tauri::AppHandle, id: &str, stage: &str, received: u64, total: u64) {
    let _ = app.emit(
        "transfer-progress",
        json!({"id": id, "state": stage, "received": received, "total": total}),
    );
}

async fn manifest(state: &State) -> Result<Manifest> {
    let source = std::env::var("R9_STEMS_MANIFEST").unwrap_or_else(|_| MANIFEST_URL.into());
    let text = if source.starts_with("http://") || source.starts_with("https://") {
        download_client()
            .get(&source)
            .send()
            .await
            .context("Cannot reach the download server")?
            .error_for_status()
            .context("The stem feature is not available for download yet")?
            .text()
            .await?
    } else {
        tokio::fs::read_to_string(&source).await?
    };
    let manifest: Manifest = serde_json::from_str(&text).context("Download manifest is damaged")?;
    ensure!(manifest.version == 1, "Please update R9-CLOUD to install this feature");
    Ok(manifest)
}

fn read_installed(state: &State) -> Installed {
    std::fs::read(root(state).join("installed.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Resumable, hash-verified download of one asset into `target`.
pub(crate) async fn fetch(
    app: &tauri::AppHandle,
    state: &State,
    id: &str,
    asset: &Asset,
    target: &Path,
) -> Result<()> {
    ensure!(
        asset.size > 0 && asset.size <= MAX_ASSET_BYTES,
        "Download size is invalid"
    );
    ensure!(asset.sha256.len() == 64, "Download checksum is invalid");
    let dir = target.parent().context("Download folder is missing")?;
    tokio::fs::create_dir_all(dir).await?;
    let partial = target.with_extension("part");
    // A local path in the manifest (testing) is copied instead of downloaded.
    if !asset.url.starts_with("http") {
        tokio::fs::copy(&asset.url, &partial).await?;
    } else {
        let mut offset = tokio::fs::metadata(&partial).await.map(|m| m.len()).unwrap_or(0);
        if offset >= asset.size {
            tokio::fs::remove_file(&partial).await.ok();
            offset = 0;
        }
        state.library.ensure_space(dir, asset.size - offset)?;
        let mut request = download_client().get(&asset.url);
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let response = request.send().await?.error_for_status()?;
        if offset > 0 && response.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            offset = 0;
        }
        let mut file = if offset > 0 {
            tokio::fs::OpenOptions::new().append(true).open(&partial).await?
        } else {
            tokio::fs::File::create(&partial).await?
        };
        let mut received = offset;
        let mut last = 0u64;
        let mut body = response.bytes_stream();
        while let Some(chunk) = body.next().await {
            let chunk = chunk.context("Download interrupted; try again to resume")?;
            received += chunk.len() as u64;
            ensure!(received <= asset.size, "Download is larger than expected");
            file.write_all(&chunk).await?;
            if received - last > 512 * 1024 {
                last = received;
                emit(app, id, "downloading", received, asset.size);
            }
        }
        file.flush().await?;
        file.sync_all().await?;
        ensure!(received == asset.size, "Download ended early; try again to resume");
    }
    emit(app, id, "verifying", asset.size, asset.size);
    let check = partial.clone();
    let digest = tauri::async_runtime::spawn_blocking(move || -> Result<String> {
        use std::io::Read;
        let mut file = std::fs::File::open(check)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 1024 * 1024];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        Ok(hex::encode(hash.finalize()))
    })
    .await??;
    if !digest.eq_ignore_ascii_case(&asset.sha256) {
        tokio::fs::remove_file(&partial).await.ok();
        bail!("Downloaded file failed verification; please try again");
    }
    tokio::fs::rename(&partial, target).await?;
    Ok(())
}

fn extract(zip_path: &Path, dir: &Path) -> Result<()> {
    let staging = dir.with_extension("staging");
    if staging.exists() {
        std::fs::remove_dir_all(&staging)?;
    }
    std::fs::create_dir_all(&staging)?;
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip_path)?)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(name) = entry.enclosed_name() else {
            bail!("Runtime archive contains an unsafe path");
        };
        // Runtime archives are flat: keep file names only.
        let Some(file) = name.file_name() else { continue };
        if entry.is_dir() {
            continue;
        }
        let out = staging.join(file);
        let mut writer = std::fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut writer)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o755))?;
        }
    }
    ensure!(
        staging.join(library_file_name()).is_file(),
        "Runtime archive is missing {}",
        library_file_name()
    );
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    std::fs::rename(&staging, dir)?;
    Ok(())
}

/// Download and install whatever is missing or outdated.
pub async fn install(app: &tauri::AppHandle, state: &State) -> Result<Status> {
    let manifest = manifest(state).await?;
    let key = platform();
    let runtime = manifest
        .runtimes
        .get(&key)
        .with_context(|| format!("Stem separation is not available for {key} yet"))?
        .clone();
    let mut installed = read_installed(state);
    let root = root(state);
    tokio::fs::create_dir_all(&root).await?;

    let model_ok = model_file(state).is_file()
        && installed.model_sha256.as_deref() == Some(manifest.model.sha256.as_str());
    if !model_ok {
        fetch(app, state, "stems-model", &manifest.model, &model_file(state)).await?;
        installed.model_sha256 = Some(manifest.model.sha256.clone());
    }
    emit(app, "stems-model", "ready", manifest.model.size, manifest.model.size);

    install_runtime_from(app, state, &runtime, &mut installed).await?;
    std::fs::write(root.join("installed.json"), serde_json::to_vec(&installed)?)?;
    Ok(status(state))
}

/// Install only the runtime (other features, e.g. chords, share it).
pub async fn install_runtime(app: &tauri::AppHandle, state: &State) -> Result<()> {
    if runtime_dir(state).join(library_file_name()).is_file() {
        return Ok(());
    }
    let manifest = manifest(state).await?;
    let key = platform();
    let runtime = manifest
        .runtimes
        .get(&key)
        .with_context(|| format!("The AI runtime is not available for {key} yet"))?
        .clone();
    let mut installed = read_installed(state);
    tokio::fs::create_dir_all(root(state)).await?;
    install_runtime_from(app, state, &runtime, &mut installed).await?;
    std::fs::write(root(state).join("installed.json"), serde_json::to_vec(&installed)?)?;
    Ok(())
}

async fn install_runtime_from(
    app: &tauri::AppHandle,
    state: &State,
    runtime: &Asset,
    installed: &mut Installed,
) -> Result<()> {
    let root = root(state);
    let runtime_ok = runtime_dir(state).join(library_file_name()).is_file()
        && installed.runtime_sha256.as_deref() == Some(runtime.sha256.as_str());
    if !runtime_ok {
        let zip = root.join("runtime.zip");
        fetch(app, state, "stems-runtime", runtime, &zip).await?;
        emit(app, "stems-runtime", "preparing", runtime.size, runtime.size);
        let dir = runtime_dir(state);
        tauri::async_runtime::spawn_blocking(move || {
            let result = extract(&zip, &dir);
            std::fs::remove_file(&zip).ok();
            result
        })
        .await??;
        installed.runtime_sha256 = Some(runtime.sha256.clone());
    }
    emit(app, "stems-runtime", "ready", runtime.size, runtime.size);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, data) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn extract_flattens_and_requires_the_shim() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("rt.zip");
        let lib = format!("runtime/{}", library_file_name());
        make_zip(&archive, &[(&lib, b"shim"), ("runtime/libtorch_cpu.bin", b"torch")]);
        let out = dir.path().join("runtime");
        extract(&archive, &out).unwrap();
        assert!(out.join(library_file_name()).is_file());
        assert!(out.join("libtorch_cpu.bin").is_file());

        let bad = dir.path().join("bad.zip");
        make_zip(&bad, &[("readme.txt", b"no shim")]);
        // A rejected archive leaves the previous install intact.
        assert!(extract(&bad, &out).is_err());
        assert!(out.join(library_file_name()).is_file());
    }

    #[test]
    fn platform_keys_match_manifest_names() {
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            assert_eq!(platform(), "macos-aarch64");
        }
        if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            assert_eq!(platform(), "windows-x86_64");
        }
    }
}
