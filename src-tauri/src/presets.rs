//! Opaque selected-only FST delivery. Presets never enter the audio decoder.
use crate::{drive, err, remote, Response, State};
use anyhow::{ensure, Context, Result};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Duration};
use tauri::Emitter;
fn valid(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|v| v.is_ascii_hexdigit())
}
fn init(state: &State) -> Result<()> {
    state.library.connect()?.execute_batch("CREATE TABLE IF NOT EXISTS desktop_presets(id TEXT PRIMARY KEY,payload TEXT NOT NULL,vault_path TEXT NOT NULL DEFAULT '',sha256 TEXT NOT NULL DEFAULT '')")?;
    Ok(())
}
fn local(state: &State, id: &str, verify: bool) -> Result<PathBuf> {
    init(state)?;
    ensure!(valid(id), "Invalid preset ID");
    let row = state
        .library
        .connect()?
        .query_row(
            "SELECT vault_path,sha256 FROM desktop_presets WHERE id=?1",
            [id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .context("Preset is not prepared")?;
    let path = PathBuf::from(row.0);
    ensure!(
        path.is_file() && !path.is_symlink() && state.library.is_vault_path(&path)?,
        "Preset is not in authorized permanent storage"
    );
    if verify {
        ensure!(
            r9_cloud_library::library::hash_file(&path)? == row.1,
            "Preset integrity check failed"
        );
    }
    Ok(path)
}
fn save(state: &State, items: &[Value]) -> Result<()> {
    init(state)?;
    let mut db = state.library.connect()?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    for item in items {
        let id = item["id"].as_str().context("Invalid preset catalog")?;
        ensure!(
            valid(id) && item["assetKind"] == "preset",
            "Invalid preset catalog ID"
        );
        tx.execute("INSERT INTO desktop_presets(id,payload) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET payload=excluded.payload",rusqlite::params![id,item.to_string()])?;
    }
    tx.commit()?;
    Ok(())
}
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    text: String,
    preset_type: Option<String>,
    pack_id: Option<String>,
    offset: u64,
    limit: Option<u64>,
}
#[tauri::command]
pub async fn preset_search(state: tauri::State<'_, State>, query: Query) -> Response<Value> {
    if query.text.len() > 512
        || query
            .preset_type
            .as_ref()
            .is_some_and(|v| !["mixer", "channel", "unknown"].contains(&v.as_str()))
    {
        return Err("Invalid preset search".into());
    }
    let encoded = {
        let mut params = url::form_urlencoded::Serializer::new(String::new());
        params
            .append_pair("text", &query.text)
            .append_pair("offset", &query.offset.to_string())
            .append_pair("limit", &query.limit.unwrap_or(100).min(1000).to_string());
        if let Some(pack) = &query.pack_id {
            params.append_pair("packId", pack);
        }
        if let Some(kind) = &query.preset_type {
            params.append_pair("presetType", kind);
        }
        params.finish()
    };
    match remote::request(&state, "GET", &format!("/v1/presets?{encoded}"), None).await {
        Ok(mut value) => {
            let items = value["items"]
                .as_array_mut()
                .ok_or("Invalid preset response")?;
            save(&state, items).map_err(err)?;
            let st = state.inner().clone();
            let values = items.clone();
            let values = tauri::async_runtime::spawn_blocking(move || {
                values
                    .into_iter()
                    .map(|mut p| {
                        p["ready"] = json!(p["id"]
                            .as_str()
                            .is_some_and(|id| local(&st, id, false).is_ok()));
                        p
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .map_err(err)?;
            value["items"] = json!(values);
            Ok(value)
        }
        Err(error) => {
            init(&state).map_err(err)?;
            let db = state.library.connect().map_err(err)?;
            let mut stmt = db
                .prepare("SELECT payload FROM desktop_presets ORDER BY id")
                .map_err(err)?;
            let values = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(err)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(err)?;
            let mut values = values
                .into_iter()
                .filter_map(|p| serde_json::from_str::<Value>(&p).ok())
                .filter(|p| {
                    (query.text.is_empty()
                        || format!("{} {} {}", p["name"], p["pack"], p["tags"])
                            .to_lowercase()
                            .contains(&query.text.to_lowercase()))
                        && query
                            .preset_type
                            .as_ref()
                            .is_none_or(|kind| p["presetType"].as_str() == Some(kind.as_str()))
                        && query
                            .pack_id
                            .as_ref()
                            .is_none_or(|pack| p["packId"].as_str() == Some(pack.as_str()))
                })
                .collect::<Vec<_>>();
            if values.is_empty() {
                return Err(err(error));
            }
            let total = values.len();
            values = values
                .into_iter()
                .skip(query.offset as usize)
                .take(query.limit.unwrap_or(100).min(1000) as usize)
                .map(|mut p| {
                    p["ready"] = json!(p["id"]
                        .as_str()
                        .is_some_and(|id| local(&state, id, false).is_ok()));
                    p
                })
                .collect();
            Ok(json!({"items":values,"total":total,"offline":true}))
        }
    }
}
#[tauri::command]
pub async fn sync_presets(state: tauri::State<'_, State>) -> Response<Value> {
    let mut offset = 0;
    loop {
        let value = remote::request(
            &state,
            "GET",
            &format!("/v1/presets?offset={offset}&limit=1000"),
            None,
        )
        .await
        .map_err(err)?;
        let items = value["items"].as_array().ok_or("Invalid preset response")?;
        save(&state, items).map_err(err)?;
        offset += items.len();
        if items.is_empty() || offset as u64 >= value["total"].as_u64().unwrap_or(0) {
            break;
        }
        if offset > 250_000 {
            return Err("Preset catalog exceeds sync limit".into());
        }
    }
    Ok(json!({"synced":offset}))
}
pub(crate) async fn ensure_local(
    app: &tauri::AppHandle,
    state: &State,
    id: &str,
) -> Result<PathBuf> {
    ensure!(valid(id), "Invalid preset ID");
    let local_state = state.clone();
    let local_id = id.to_owned();
    if let Ok(Ok(path)) =
        tauri::async_runtime::spawn_blocking(move || local(&local_state, &local_id, true)).await
    {
        return Ok(path);
    }
    let job = format!("preset-download:{id}");
    state.library.connect()?.execute("INSERT INTO jobs(id,kind,sample_id,payload,state) VALUES(?1,'preset_download',?2,'{}','running') ON CONFLICT(id) DO UPDATE SET state='running',error=NULL",rusqlite::params![job,id])?;
    let result = receive(app, state, id).await;
    match &result {
        Ok(_) => {
            state.library.connect()?.execute(
                "UPDATE jobs SET state='complete',error=NULL WHERE id=?1",
                [&job],
            )?;
        }
        Err(e) => {
            state.library.connect()?.execute(
                "UPDATE jobs SET state='retry',attempts=attempts+1,error=?1 WHERE id=?2",
                rusqlite::params![e.to_string(), job],
            )?;
            let _ = app.emit(
                "transfer-progress",
                json!({"id":id,"state":"error","error":e.to_string()}),
            );
        }
    }
    result
}
async fn receive(app: &tauri::AppHandle, state: &State, id: &str) -> Result<PathBuf> {
    ensure!(valid(id), "Invalid preset ID");
    let local_state = state.clone();
    let local_id = id.to_owned();
    if let Ok(Ok(path)) =
        tauri::async_runtime::spawn_blocking(move || local(&local_state, &local_id, true)).await
    {
        return Ok(path);
    }
    let _gate = state.download_gate.lock().await;
    let local_state = state.clone();
    let local_id = id.to_owned();
    if let Ok(Ok(path)) =
        tauri::async_runtime::spawn_blocking(move || local(&local_state, &local_id, true)).await
    {
        return Ok(path);
    }
    let _ = app.emit("transfer-progress", json!({"id":id,"state":"requesting"}));
    let manifest =
        remote::request(state, "POST", &format!("/v1/presets/{id}/download"), None).await?;
    let hash = manifest["sha256"]
        .as_str()
        .context("Missing preset SHA256")?;
    let size = manifest["bytes"].as_u64().context("Missing preset size")?;
    let product = &manifest["preset"];
    ensure!(
        product["id"].as_str() == Some(id) && product["assetKind"] == "preset",
        "Preset manifest identity mismatch"
    );
    save(state, &[product.clone()])?;
    let incoming = r9_cloud_library::cloud::incoming(&state.library)?;
    let partial = incoming.join(format!("preset-{hash}.part"));
    drive::transfer(
        state,
        manifest["url"].as_str().context("Missing preset URL")?,
        &partial,
        size,
        hash,
        |received| {
            let _ = app.emit(
                "transfer-progress",
                json!({"id":id,"state":"downloading","received":received,"total":size}),
            );
        },
        || {
            let _ = app.emit(
                "transfer-progress",
                json!({"id":id,"state":"verifying","received":size,"total":size}),
            );
        },
    )
    .await?;
    let mut signature = [0; 4];
    {
        use std::io::Read;
        std::fs::File::open(&partial)?.read_exact(&mut signature)?;
    }
    ensure!(&signature == b"FLhd", "Invalid FL Studio preset signature");
    let root = state.library.vault_root()?.join("Presets");
    ensure!(!root.is_symlink(), "Unsafe preset vault folder");
    let dir = root.join(id);
    ensure!(!dir.is_symlink(), "Unsafe preset vault folder");
    std::fs::create_dir_all(&dir)?;
    ensure!(
        state.library.is_vault_path(&dir)?,
        "Preset destination escaped vault"
    );
    let path = dir.join(format!("{hash}.fst"));
    ensure!(!path.is_symlink(), "Unsafe preset vault path");
    state.library.ensure_space(&dir, size)?;
    if !path.exists() {
        r9_cloud_library::library::atomic_copy_to(&partial, &path)?;
    }
    ensure!(
        r9_cloud_library::library::hash_file(&path)? == hash,
        "Stored preset failed verification"
    );
    state.library.connect()?.execute(
        "UPDATE desktop_presets SET vault_path=?1,sha256=?2 WHERE id=?3",
        rusqlite::params![path.to_string_lossy(), hash, id],
    )?;
    let _ = std::fs::remove_file(partial);
    let _ = app.emit(
        "transfer-progress",
        json!({"id":id,"state":"ready","received":size,"total":size}),
    );
    Ok(path)
}
#[tauri::command]
pub async fn prepare_preset(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    id: String,
    version: Option<String>,
) -> Response<Value> {
    let path = match version {
        Some(version) => crate::catalog_transfer::prepare(&state,&id,&version).await,
        None => ensure_local(&app,&state,&id).await,
    }.map_err(err)?;
    Ok(json!({"path":path.to_string_lossy(),"id":id,"ready":true}))
}
#[tauri::command]
pub async fn start_preset_drag(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, State>,
    id: String,
    gesture_id: String,
    version: Option<String>,
) -> Response<Value> {
    if uuid::Uuid::parse_str(&gesture_id).is_err() {
        return Err("Invalid drag gesture".into());
    }
    *state.drag.lock().map_err(err)? = Some((gesture_id.clone(), false));
    let path = match version {
        Some(version) => crate::catalog_transfer::prepare(&state,&id,&version).await,
        None => ensure_local(&app,&state,&id).await,
    }.map_err(err)?;
    let icon = state.library.config.data_dir.join("drag-icon.png");
    let intent = state.drag.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let active = intent
            .lock()
            .ok()
            .and_then(|x| x.clone())
            .is_some_and(|(g, c)| g == gesture_id && !c);
        #[cfg(target_os = "macos")]
        let pressed = objc2_app_kit::NSEvent::pressedMouseButtons() & 1 == 1;
        #[cfg(not(target_os = "macos"))]
        let pressed = true;
        if !active || !pressed {
            let _ = tx.send(Ok(json!({"status":"prepared"})));
            return;
        }
        let result = drag::start_drag(
            &window,
            drag::DragItem::Files(vec![path]),
            drag::Image::File(icon),
            |_, _| {},
            drag::Options {
                mode: drag::DragMode::Copy,
                ..Default::default()
            },
        )
        .map(|_| json!({"status":"started"}))
        .map_err(err);
        let _ = tx.send(result);
    })
    .map_err(err)?;
    rx.await.map_err(err)?
}
#[tauri::command]
pub async fn export_preset(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    id: String,
) -> Response<Option<String>> {
    let path = ensure_local(&app, &state, &id).await.map_err(err)?;
    let name = state
        .library
        .connect()
        .map_err(err)?
        .query_row(
            "SELECT json_extract(payload,'$.filename') FROM desktop_presets WHERE id=?1",
            [id],
            |r| r.get::<_, String>(0),
        )
        .map_err(err)?;
    let Some(target) = rfd::AsyncFileDialog::new()
        .set_title("Export FL Studio preset")
        .set_file_name(r9_cloud_library::library::safe_filename(&name))
        .save_file()
        .await
    else {
        return Ok(None);
    };
    tokio::fs::copy(path, target.path()).await.map_err(err)?;
    Ok(Some(target.path().to_string_lossy().into_owned()))
}
#[tauri::command]
pub async fn reveal_preset(state: tauri::State<'_, State>, id: String) -> Response<()> {
    let st = state.inner().clone();
    let path = tauri::async_runtime::spawn_blocking(move || local(&st, &id, true))
        .await
        .map_err(err)?
        .map_err(err)?;
    open::that(path.parent().ok_or("Invalid preset path")?).map_err(err)
}
#[tauri::command]
pub async fn open_google_auth(state: tauri::State<'_, State>) -> Response<Value> {
    let value = remote::request(&state, "POST", "/v1/admin/drive/oauth/start", None)
        .await
        .map_err(err)?;
    let url = url::Url::parse(value["url"].as_str().ok_or("Missing OAuth URL")?).map_err(err)?;
    if url.scheme() != "https"
        || url.host_str() != Some("accounts.google.com")
        || url.path() != "/o/oauth2/v2/auth"
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Invalid Google authorization URL".into());
    }
    open::that(url.as_str()).map_err(err)?;
    // The address Google sends the answer to. It must be listed, letter for
    // letter, under the OAuth client's "Authorized redirect URIs".
    let redirect = url
        .query_pairs()
        .find(|(k, _)| k == "redirect_uri")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();
    Ok(json!({"flowId":value["flowId"],"status":"opened","redirectUri":redirect}))
}
#[tauri::command]
pub async fn cover_preview(state: tauri::State<'_, State>, id: String) -> Response<String> {
    let data = cover(&state, &id).await.map_err(err)?;
    Ok(crate::artwork::data_url("image/webp", &data))
}

fn covers_dir(state: &State) -> Result<std::path::PathBuf> {
    // Covers used to sit in the preview cache, which "clear cache" empties.
    crate::artwork::dir(state, "covers", Some(state.library.cache_dir().join("covers")))
}

/// A pack cover: from this computer, or downloaded once and kept.
async fn cover(state: &State, id: &str) -> Result<Vec<u8>> {
    ensure!(valid(id), "Invalid cover ID");
    let dir = covers_dir(state)?;
    let path = dir.join(format!("{id}.webp"));
    if path.is_file() && !path.is_symlink() {
        let data = std::fs::read(&path)?;
        if data.len() <= 2 * 1024 * 1024 {
            crate::artwork::touch(&path);
            return Ok(data);
        }
    }
    let (mut response, expected_hash) = cover_response(state, id).await?;
    let mut data = vec![];
    while let Some(chunk) = response.chunk().await? {
        ensure!(data.len() + chunk.len() <= 2 * 1024 * 1024, "Cover exceeds cache limit");
        data.extend_from_slice(&chunk);
    }
    ensure!(hex::encode(Sha256::digest(&data)) == expected_hash, "Cover integrity check failed");
    let temp = dir.join(format!("{id}.{}.part", uuid::Uuid::new_v4()));
    tokio::fs::write(&temp, &data).await?;
    tokio::fs::rename(temp, &path).await?;
    crate::artwork::trim(&dir, 128 * 1024 * 1024, &path);
    Ok(data)
}

/// Download the covers of every pack in the library that are not here yet, so
/// each pack shows its picture when it is first opened, and offline.
pub async fn keep_covers(state: &State) -> Result<usize> {
    use futures_util::StreamExt;
    let dir = covers_dir(state)?;
    let missing: Vec<String> = state.library.cover_ids()?.into_iter()
        .filter(|id| valid(id) && !dir.join(format!("{id}.webp")).is_file())
        .collect();
    let kept = futures_util::stream::iter(missing)
        .map(|id| async move { cover(state, &id).await.inspect_err(|error| tracing::debug!(%error, "Cover not kept yet")).is_ok() })
        .buffer_unordered(4)
        .filter(|ok| std::future::ready(*ok))
        .count()
        .await;
    Ok(kept)
}

fn valid_cover_url(url: &url::Url, id: &str, supabase: &str) -> bool {
    let r2 = url.host_str().is_some_and(|host| host.ends_with(".r2.cloudflarestorage.com"))
        && url.path_segments().is_some_and(|mut path| {
            path.next().is_some_and(|bucket| !bucket.is_empty())
                && path.next() == Some("samplevault-covers")
                && path.next() == Some(id)
                && path.next() == Some("256.webp")
                && path.next().is_none()
        });
    let legacy = url::Url::parse(supabase).is_ok_and(|base| {
        url.origin() == base.origin() && url.path().starts_with("/storage/v1/object/sign/")
    });
    (r2 || legacy) && url.scheme() == "https" && url.port_or_known_default() == Some(443)
        && url.username().is_empty() && url.password().is_none() && url.fragment().is_none()
}

async fn cover_response(state: &State, id: &str) -> Result<(reqwest::Response, String)> {
    const TIMEOUT: Duration = Duration::from_secs(15);
    let settings = state.library.settings()?;
    let route = format!("/v1/covers/{id}");
    let manifest = state.http.get(remote::api_url(&settings, &route)?)
        .timeout(TIMEOUT).send().await?;
    if manifest.status() == reqwest::StatusCode::NOT_FOUND {
        // Installations with covers stored on the API serve them through the
        // image route. Published artwork is public; an owner-only server still
        // wants the session, so it is sent when there is one.
        let token = remote::access_token(&settings, &state.http).await.ok().flatten();
        let url = remote::api_url(&settings, &format!("{route}/image"))?;
        let mut request = state.http.get(url);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let response = request.timeout(TIMEOUT).send().await?.error_for_status()?;
        ensure!(
            response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|value| value.to_str().ok())
                == Some("image/webp"),
            "Unexpected cover format"
        );
        let hash = response.headers().get(reqwest::header::ETAG)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.trim_matches('"'))
            .filter(|value| valid(value))
            .context("Missing cover checksum")?.to_owned();
        return Ok((response, hash));
    }

    let manifest = remote::response(manifest).await?;
    let url = url::Url::parse(manifest["url"].as_str().context("Missing cover URL")?)?;
    ensure!(valid_cover_url(&url, id, &settings.supabase_url), "Cover URL escaped configured storage");
    ensure!(manifest["contentType"] == "image/webp", "Unexpected cover format");
    let hash = manifest["sha256"].as_str().filter(|value| valid(value))
        .context("Missing cover checksum")?.to_owned();
    let response = state.http.get(url).timeout(TIMEOUT).send().await
        .map_err(reqwest::Error::without_url)?
        .error_for_status().map_err(reqwest::Error::without_url)?;
    Ok((response, hash))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn r2_cover_url_includes_bucket_and_is_bound_to_the_requested_cover() {
        let id = "a".repeat(64);
        let base = "https://account.r2.cloudflarestorage.com";
        let path = format!("/bucket/samplevault-covers/{id}/256.webp");
        let url = url::Url::parse(&format!("{base}{path}?X-Amz-Signature=test")).unwrap();
        assert!(valid_cover_url(&url, &id, ""));
        assert!(!valid_cover_url(&url, &"b".repeat(64), ""));
        let extra = url::Url::parse(&format!("{base}{path}/extra")).unwrap();
        assert!(!valid_cover_url(&extra, &id, ""));
        let other_host = url::Url::parse(&format!("https://example.test{path}")).unwrap();
        assert!(!valid_cover_url(&other_host, &id, ""));
    }

    fn state(root: &std::path::Path) -> State {
        State {
            library: r9_cloud_library::Library::open(r9_cloud_library::LibraryConfig {
                data_dir: root.join("data"),
                music_dir: root.join("music"),
                min_free_bytes: 0,
            })
            .unwrap(),
            player: crate::playback::Player::new(),
            http: remote::client(),
            preview_gate: Arc::new(tokio::sync::RwLock::new(())),
            download_gate: Arc::new(tokio::sync::Mutex::new(())),
            catalog_gate: Arc::new(tokio::sync::Mutex::new(())),
            drag: Arc::new(Mutex::new(None)),
        }
    }
    #[test]
    fn opaque_presets_keep_their_path_after_cache_clear_metadata_change_reopen_and_vault_switch() {
        let temp = tempfile::tempdir().unwrap();
        let state = state(temp.path());
        let id = "e".repeat(64);
        let bytes = b"FLhd\x06\0\0\0\x40\0\0\0\0\0FLdt\0\0\0\0opaque state";
        let hash = hex::encode(Sha256::digest(bytes));
        let folder = state
            .library
            .vault_root()
            .unwrap()
            .join("Presets")
            .join(&id);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("{hash}.fst"));
        std::fs::write(&path, bytes).unwrap();
        save(
            &state,
            &[json!({"id":id,"name":"Original name","assetKind":"preset"})],
        )
        .unwrap();
        state
            .library
            .connect()
            .unwrap()
            .execute(
                "UPDATE desktop_presets SET vault_path=?1,sha256=?2 WHERE id=?3",
                rusqlite::params![path.to_string_lossy(), hash, id],
            )
            .unwrap();
        assert_eq!(local(&state, &id, true).unwrap(), path);
        state.library.clear_cache().unwrap();
        save(
            &state,
            &[json!({"id":id,"name":"New metadata","assetKind":"preset"})],
        )
        .unwrap();
        let selected = temp.path().join("new-drive");
        std::fs::create_dir(&selected).unwrap();
        state.library.choose_vault(&selected).unwrap();
        assert_eq!(local(&state, &id, true).unwrap(), path);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let reopened = super::tests::state(temp.path());
        assert_eq!(local(&reopened, &id, true).unwrap(), path);
        std::fs::write(&path, b"damaged").unwrap();
        assert!(local(&reopened, &id, true).is_err());
        assert!(local(&reopened, "../private", false).is_err());
    }
}
