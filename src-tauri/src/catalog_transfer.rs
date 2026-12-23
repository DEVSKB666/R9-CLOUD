//! Selected-only delivery of MIDI and opaque preset originals.
use crate::{remote, State};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest,Sha256};
use std::{path::{Path,PathBuf}, time::Duration};
use tokio::io::AsyncWriteExt;

const LIMIT:u64=32*1024*1024;
fn filename(value:&str)->bool {
    let extension=Path::new(value).extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase();
    !value.is_empty() && value.len()<=255 && !value.contains(['/','\\',':'])
        && !value.chars().any(char::is_control)
        && matches!(extension.as_str(),"mid"|"midi"|"fst"|"fxp"|"fxb"|"serumpreset"|"vstpreset")
}

pub(crate) async fn prepare(state:&State,id:&str,version:&str)->Result<PathBuf> {
    ensure!(r9_cloud_library::cloud::valid_sha(id) && !version.is_empty() && version.len()<=256,"Invalid catalog asset");
    let _gate=state.download_gate.lock().await;
    let index=format!("catalog-file:{id}");
    let root=state.library.vault_root()?.join("Catalog files");
    let asset=root.join(id);
    ensure!(!root.is_symlink() && !asset.is_symlink(),"Unsafe catalog vault path");
    if let Some(record)=state.library.get_value(&index)?.and_then(|v|serde_json::from_str::<Value>(&v).ok()) {
        if record["version"]==version {
            if let (Some(name),Some(digest))=(record["filename"].as_str().filter(|name|filename(name)),
                record["sha256"].as_str().filter(|hash|r9_cloud_library::cloud::valid_sha(hash))) {
                let path=asset.join(digest).join(name);
                if !asset.join(digest).is_symlink() && !path.is_symlink() && path.is_file() && state.library.is_vault_path(&path)? {
                    let check=path.clone();
                    let verified=tokio::task::spawn_blocking(move||r9_cloud_library::library::hash_file(&check)).await??;
                    if verified==digest {return Ok(path)}
                }
            }
        }
    }
    let settings=state.library.settings()?;
    let token=remote::access_token(&settings,&state.http).await?.context("Sign in to prepare this file")?;
    let mut url=remote::api_url(&settings,&format!("/v1/catalog/extras/{id}/original"))?;
    url.query_pairs_mut().append_pair("version",version);
    let mut response=state.http.get(url).bearer_auth(token).timeout(Duration::from_secs(120)).send().await
        .map_err(|error|error.without_url())?;
    if !response.status().is_success() {
        return remote::response(response).await.and_then(|_|anyhow::bail!("Original is unavailable"));
    }
    let expected=response.content_length().filter(|v|(1..=LIMIT).contains(v)).context("Invalid original size")?;
    // Servers before the R9 CLOUD rename send only the x-samplevault-* names.
    let header=|key:&str| response.headers().get(format!("x-r9-{key}")).or_else(|| response.headers().get(format!("x-samplevault-{key}")));
    let encoded=|key:&str| -> Result<String> {
        let value=header(key).context("Missing asset identity")?.to_str()?;
        Ok(String::from_utf8(hex::decode(value)?)?)
    };
    let name=encoded("filename")?;
    ensure!(filename(&name) && encoded("version")?==version,"Unexpected asset identity");
    let digest=header("sha256").and_then(|v|v.to_str().ok())
        .filter(|v|r9_cloud_library::cloud::valid_sha(v)).context("Missing original checksum")?.to_owned();
    let folder=asset.join(&digest);
    ensure!(!folder.is_symlink(),"Unsafe catalog vault path");
    std::fs::create_dir_all(&folder)?;
    ensure!(state.library.is_vault_path(&folder)?,"Asset destination escaped the vault");
    state.library.ensure_space(&folder,expected)?;
    let path=folder.join(&name);
    ensure!(!path.is_symlink(),"Unsafe catalog filename");
    let guard=tempfile::Builder::new().prefix(".asset-").suffix(".part").tempfile_in(&folder)?;
    let mut out=tokio::fs::File::from_std(guard.reopen()?);
    let mut received=0u64;
    let mut hash=Sha256::new();
    while let Some(chunk)=response.chunk().await.map_err(|error|error.without_url())? {
        received+=chunk.len() as u64;
        ensure!(received<=expected,"Asset exceeded declared size");
        hash.update(&chunk);
        out.write_all(&chunk).await?;
    }
    ensure!(received==expected && hex::encode(hash.finalize())==digest,"Original verification failed");
    out.sync_all().await?;
    drop(out);
    guard.persist(&path)?;
    state.library.set_value(&index,&json!({"version":version,"sha256":digest,"filename":name}).to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    #[test]
    fn original_asset_name_must_remain_a_basename() {
        assert!(super::filename("เบส A#.MID"));
        assert!(super::filename("Lead.SerumPreset"));
        assert!(!super::filename("../Lead.fxp"));
        assert!(!super::filename("Lead.mid.exe"));
    }
}
