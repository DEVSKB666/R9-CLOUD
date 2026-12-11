//! Google Drive object storage for Project Library source ZIPs.
//!
//! The project source archive is kept in the central R9 Google Drive account
//! (the same OAuth connection the catalog import uses — see `connections.rs`),
//! inside a staff-chosen folder. Derived, web-served assets (previews, covers,
//! waveforms, plugin icons) stay on R2.
//!
//! The OAuth access token never leaves the server. Uploads use Drive's
//! **resumable** protocol: the server opens a session (authenticated) and hands
//! the browser the session URI, which is an unguessable capability the browser
//! streams the file to in chunks — mirroring the R2 presigned-PUT model, with no
//! size limit and resume on failure. Downloads and deletes run server-side.

use crate::AppState;
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::path::Path;
use tokio::io::AsyncWriteExt;

const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const UPLOAD_URL: &str = "https://www.googleapis.com/upload/drive/v3/files";
const FILES_URL: &str = "https://www.googleapis.com/drive/v3/files";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

/// A `source_object_key` that names a Drive file rather than an R2 object.
pub const PREFIX: &str = "drive:";

/// Returns the Drive file id if `key` is a Drive-backed source key.
pub fn file_id(key: &str) -> Option<&str> {
    key.strip_prefix(PREFIX)
}

/// Mint a fresh access token from the stored refresh token. Access tokens last
/// ~1h; each storage operation is a single call, so we don't cache here (the
/// catalog source keeps its own cache for its hot path).
async fn access_token(s: &AppState) -> Result<String> {
    ensure!(
        !crate::connections::rejected(&s.config)?,
        "Google Drive is not connected — connect it in Settings"
    );
    let refresh_token = crate::connections::refresh_token(&s.config)?;
    ensure!(
        !refresh_token.is_empty(),
        "Google Drive is not connected — connect it in Settings"
    );
    let (client_id, client_secret) = crate::connections::client(&s.config)?;
    let revision = crate::connections::credential_revision(&s.config)?;
    let response = s
        .http
        .post(TOKEN_URL)
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("refresh_token", refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::BAD_REQUEST {
        let value: Value = response.json().await.unwrap_or_default();
        if value["error"] == "invalid_grant" {
            crate::connections::reject(&s.config, &revision)?;
            bail!("Google Drive sign-in expired — reconnect it in Settings");
        }
        bail!("Google Drive rejected the OAuth refresh request");
    }
    let v: Value = response.error_for_status()?.json().await?;
    crate::connections::rotated(&s.config, v["refresh_token"].as_str())?;
    Ok(v["access_token"]
        .as_str()
        .context("Google did not return an access token")?
        .to_owned())
}

/// Open a resumable upload session in `folder_id` and return the session URI the
/// browser uploads to. `size` is advisory (`X-Upload-Content-Length`).
///
/// `web_origin` is the browser origin that will PUT the chunks. Google only adds
/// CORS headers to the session URI when the initiating request carries a matching
/// `Origin`; without it a browser upload is blocked by CORS. A server-side caller
/// passes `None`.
pub async fn begin_resumable(
    s: &AppState,
    folder_id: &str,
    name: &str,
    size: i64,
    web_origin: Option<&str>,
) -> Result<String> {
    let token = access_token(s).await?;
    let metadata = json!({ "name": name, "parents": [folder_id] });
    let mut req = s
        .http
        .post(UPLOAD_URL)
        .query(&[("uploadType", "resumable"), ("supportsAllDrives", "true")])
        .bearer_auth(&token)
        .header("X-Upload-Content-Type", "application/zip")
        .header("X-Upload-Content-Length", size.max(0).to_string());
    if let Some(origin) = web_origin.filter(|o| !o.is_empty()) {
        req = req.header(reqwest::header::ORIGIN, origin);
    }
    let resp = req.json(&metadata).send().await?;
    ensure!(
        resp.status().is_success(),
        "Google Drive refused the upload session ({})",
        resp.status()
    );
    let session = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .context("Google Drive did not return an upload session URI")?
        .to_owned();
    Ok(session)
}

/// Confirm an uploaded file exists and report its byte size.
pub async fn file_size(s: &AppState, file_id: &str) -> Result<i64> {
    let token = access_token(s).await?;
    let v: Value = s
        .http
        .get(format!("{FILES_URL}/{file_id}"))
        .query(&[("fields", "size"), ("supportsAllDrives", "true")])
        .bearer_auth(&token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    v["size"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
        .context("Google Drive did not report the file size")
}

/// Open a Drive file for streaming (used to proxy a download to a staff client).
pub async fn open_stream(s: &AppState, file_id: &str) -> Result<reqwest::Response> {
    let token = access_token(s).await?;
    Ok(s.http
        .get(format!("{FILES_URL}/{file_id}"))
        .query(&[("alt", "media"), ("supportsAllDrives", "true")])
        .bearer_auth(&token)
        .send()
        .await?
        .error_for_status()?)
}

/// Stream a Drive file to a local path.
pub async fn download_to(s: &AppState, file_id: &str, dest: &Path) -> Result<()> {
    let token = access_token(s).await?;
    let mut resp = s
        .http
        .get(format!("{FILES_URL}/{file_id}"))
        .query(&[("alt", "media"), ("supportsAllDrives", "true")])
        .bearer_auth(&token)
        .send()
        .await?
        .error_for_status()?;
    let mut file = tokio::fs::File::create(dest).await?;
    while let Some(chunk) = resp.chunk().await? {
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(())
}

/// Delete a Drive file. A missing file (404) is treated as already gone.
pub async fn delete_file(s: &AppState, file_id: &str) -> Result<()> {
    let token = access_token(s).await?;
    let resp = s
        .http
        .delete(format!("{FILES_URL}/{file_id}"))
        .query(&[("supportsAllDrives", "true")])
        .bearer_auth(&token)
        .send()
        .await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(());
    }
    ensure!(
        resp.status().is_success(),
        "Google Drive refused to delete the file ({})",
        resp.status()
    );
    Ok(())
}

/// List folders (id + name), optionally only children of `parent`.
pub async fn list_folders(s: &AppState, parent: Option<&str>) -> Result<Vec<Value>> {
    let token = access_token(s).await?;
    let mut q = format!("mimeType='{FOLDER_MIME}' and trashed=false");
    if let Some(parent) = parent {
        ensure!(
            parent.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')),
            "Invalid folder id"
        );
        q.push_str(&format!(" and '{parent}' in parents"));
    }
    let v: Value = s
        .http
        .get(FILES_URL)
        .query(&[
            ("q", q.as_str()),
            ("fields", "files(id,name)"),
            ("orderBy", "name"),
            ("pageSize", "200"),
            ("supportsAllDrives", "true"),
            ("includeItemsFromAllDrives", "true"),
        ])
        .bearer_auth(&token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(v["files"].as_array().cloned().unwrap_or_default())
}
