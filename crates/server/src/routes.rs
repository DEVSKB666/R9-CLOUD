use crate::{
    auth::User,
    error::{ApiError, ApiResult},
    storage, AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap},
    response::{Html, IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{any::AnyRow, Row};

pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn text(value: &str, max: usize) -> ApiResult<()> {
    if value.trim().is_empty() || value.chars().count() > max || value.chars().any(char::is_control)
    {
        return Err(ApiError::bad(format!("Use 1–{max} printable characters")));
    }
    Ok(())
}
fn reason(value: &str) -> ApiResult<()> {
    text(value, 500)?;
    if value.trim().len() < 8 {
        return Err(ApiError::bad(
            "Explain this change in at least eight characters",
        ));
    }
    Ok(())
}
fn valid_id(value: &str) -> ApiResult<()> {
    if uuid::Uuid::parse_str(value).is_err()
        && !(value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(ApiError::bad("Invalid item ID"));
    }
    Ok(())
}
fn currency(value: &str) -> ApiResult<()> {
    if !["usd", "thb", "eur", "gbp", "aud", "cad", "jpy"].contains(&value) {
        return Err(ApiError::bad("Unsupported currency"));
    }
    Ok(())
}
/// Columns used by sample_json. Keep public catalog reads away from internal audio metadata.
pub(crate) const CATALOG_SAMPLE_COLUMNS: &str = "s.id,s.pack_id,s.name,s.filename,s.genre,s.instrument,s.kind,s.bpm,s.audio_key,s.duration,s.sample_rate,s.channels,s.bytes,s.tags,s.waveform,s.cover_asset_id,s.category_ids,s.analysis_state,s.sha256,s.credit_cost,s.status,s.created_at";
pub(crate) const CATALOG_WAVEFORM_COLUMNS: &str = "w.peaks AS waveform_envelope,w.coverage AS waveform_coverage,w.duration AS waveform_duration,w.rate AS waveform_rate,d.overview,d.frames AS waveform_frames,d.lanes AS waveform_lanes,d.content_key AS waveform_version";
pub(crate) const CATALOG_WAVEFORM_JOIN: &str = "LEFT JOIN sample_waveforms sw ON sw.sample_id=s.id LEFT JOIN waveform_peak_cache w ON w.content_key=sw.content_key LEFT JOIN waveform_details d ON d.content_key=sw.content_key";

pub(crate) fn sample_json(r: &AnyRow) -> ApiResult<Value> {
    let mut value = json!({
        "id":r.try_get::<String,_>("id")?,"packId":r.try_get::<Option<String>,_>("pack_id")?,"name":r.try_get::<String,_>("name")?,"filename":r.try_get::<String,_>("filename")?,
        "genre":r.try_get::<String,_>("genre")?,"instrument":r.try_get::<String,_>("instrument")?,"kind":r.try_get::<String,_>("kind")?,"bpm":r.try_get::<Option<f64>,_>("bpm")?,"key":r.try_get::<Option<String>,_>("audio_key")?,
        "duration":r.try_get::<f64,_>("duration")?,"sampleRate":r.try_get::<i64,_>("sample_rate")?,"channels":r.try_get::<i64,_>("channels")?,"bytes":r.try_get::<i64,_>("bytes")?,
        "tags":serde_json::from_str::<Value>(&r.try_get::<String,_>("tags")?).unwrap_or(json!([])),"waveform":serde_json::from_str::<Value>(&r.try_get::<String,_>("waveform")?).unwrap_or(json!([])),
        "coverAssetId":r.try_get::<Option<String>,_>("cover_asset_id").ok().flatten(),"categoryIds":serde_json::from_str::<Value>(&r.try_get::<String,_>("category_ids").unwrap_or_else(|_|"[]".into())).unwrap_or(json!([])),
        "waveformStatus":r.try_get::<String,_>("analysis_state").unwrap_or_else(|_|"pending".into()),"previewStatus":r.try_get::<String,_>("analysis_state").unwrap_or_else(|_|"pending".into()),"analysisState":r.try_get::<String,_>("analysis_state").unwrap_or_else(|_|"ready".into()),"sha256":r.try_get::<String,_>("sha256")?,"creditCost":r.try_get::<i64,_>("credit_cost")?,"status":r.try_get::<String,_>("status")?,"createdAt":r.try_get::<i64,_>("created_at")?
    });
    if let Ok(payload) = r.try_get::<String, _>("payload") {
        if let Ok(payload) = serde_json::from_str::<Value>(&payload) {
            for key in [
                "packSeriesId",
                "packSeriesName",
                "packProduct",
                "packGenre",
                "folderPath",
                "categories",
                "archiveProvenance",
                "waveformDuration",
            ] {
                if let Some(value_from_payload) = payload.get(key) {
                    value[key] = value_from_payload.clone();
                }
            }
        }
    }
    if let Ok(Some(envelope)) = r.try_get::<Option<String>, _>("waveform_envelope") {
        value["waveformEnvelope"] = json!(envelope);
        value["waveformDuration"] = json!(r.try_get::<f64, _>("waveform_coverage")?);
        value["duration"] = json!(r.try_get::<f64, _>("waveform_duration")?);
    }
    if let Ok(Some(peaks)) = r.try_get::<Option<String>, _>("overview") {
        value["waveformV3"] = json!({"peaks":peaks,"frames":r.try_get::<i64,_>("waveform_frames")?,
            "rate":r.try_get::<i64,_>("waveform_rate")?,"lanes":r.try_get::<i64,_>("waveform_lanes")?,
            "version":r.try_get::<String,_>("waveform_version")?});
    }
    Ok(value)
}
fn pack_json(r: &AnyRow) -> ApiResult<Value> {
    Ok(
        json!({"id":r.try_get::<String,_>("id")?,"title":r.try_get::<String,_>("title")?,"description":r.try_get::<String,_>("description")?,"genre":r.try_get::<String,_>("genre")?,"color":r.try_get::<String,_>("color")?,"status":r.try_get::<String,_>("status")?,"currency":r.try_get::<String,_>("currency")?,"priceMinor":r.try_get::<i64,_>("price_minor")?,"stripePriceId":r.try_get::<String,_>("stripe_price_id")?}),
    )
}
fn plan_json(r: &AnyRow) -> ApiResult<Value> {
    Ok(
        json!({"id":r.try_get::<String,_>("id")?,"name":r.try_get::<String,_>("name")?,"description":r.try_get::<String,_>("description")?,"currency":r.try_get::<String,_>("currency")?,"priceMinor":r.try_get::<i64,_>("price_minor")?,"credits":r.try_get::<i64,_>("credits")?,"stripePriceId":r.try_get::<String,_>("stripe_price_id")?,"active":r.try_get::<i64,_>("active")?==1}),
    )
}

pub async fn auth_config(State(s): State<AppState>) -> Json<Value> {
    if s.config.vps_auth.is_some() {
        return Json(json!({"provider":"vps-google","issuer":s.config.public_api_url}));
    }
    // Only public application identifiers are needed before signing in.
    Json(json!({"supabaseUrl":s.config.supabase_url,"publicKey":s.config.supabase_public_key}))
}
pub async fn health(State(s): State<AppState>) -> Json<Value> {
    Json(
        json!({"ok":s.config.auth_ready(),"service":"r9-cloud","capabilities":["archive-inspector","drive-browser","pack-management"]}),
    )
}
pub async fn checkout_return() -> Html<&'static str> {
    Html("<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>R9 CLOUD checkout</title></head><body style='background:#111215;color:#e9eee9;font:16px system-ui;display:grid;place-items:center;min-height:95vh'><main style='max-width:420px;text-align:center'><h1>Your next idea is waiting.</h1><p style='color:#a4b3a8;line-height:1.8'>Return to R9 CLOUD. Your purchases and credits update once the payment is confirmed.</p><p>You can close this window.</p></main></body></html>")
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CatalogQuery {
    pub text: String,
    pub pack_id: String,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}
pub async fn catalog(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CatalogQuery>,
) -> ApiResult<Response> {
    if q.text.len() > 300 {
        return Err(ApiError::bad("Search is too long"));
    }
    let term = if q.text.trim().is_empty() {
        String::new()
    } else {
        format!("%{}%", q.text.to_lowercase())
    };
    let where_sql="s.status='published' AND EXISTS(SELECT 1 FROM packs p WHERE p.id=s.pack_id AND p.status='published') AND ($1='' OR LOWER(s.name) LIKE $1 OR LOWER(s.tags) LIKE $1) AND ($2='' OR s.pack_id=$2)";
    let count = sqlx::query(&format!(
        "SELECT count(*) AS total FROM samples s WHERE {where_sql}"
    ))
    .bind(&term)
    .bind(&q.pack_id)
    .fetch_one(&s.db)
    .await?
    .try_get::<i64, _>("total")?;
    let rows = sqlx::query(&format!(
        "SELECT {CATALOG_SAMPLE_COLUMNS},{CATALOG_WAVEFORM_COLUMNS},m.payload FROM samples s LEFT JOIN asset_metadata_effective m ON m.asset_id=s.id {CATALOG_WAVEFORM_JOIN} WHERE {where_sql} ORDER BY s.created_at DESC LIMIT $3 OFFSET $4"
    ))
    .bind(&term)
    .bind(&q.pack_id)
    .bind(q.limit.unwrap_or(100).clamp(1, 200))
    .bind(q.offset.unwrap_or(0).clamp(0, 10_000_000))
    .fetch_all(&s.db)
    .await?;
    let samples = rows
        .iter()
        .map(sample_json)
        .collect::<ApiResult<Vec<_>>>()?;
    catalog_response(json!({"samples":samples,"total":count,"billingEnabled":s.config.billing_enabled}), &headers)
}

/// Compress the public, metadata-only catalog for desktop clients on distant links.
pub(crate) fn catalog_response(value: Value, headers: &HeaderMap) -> ApiResult<Response> {
    let gzip = headers.get(header::ACCEPT_ENCODING).and_then(|value| value.to_str().ok())
        .is_some_and(|encodings| encodings.split(',').any(|item| item.trim().eq_ignore_ascii_case("gzip")));
    let mut response = if gzip {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        serde_json::to_writer(&mut encoder, &value).map_err(anyhow::Error::from)?;
        let bytes = encoder.finish().map_err(anyhow::Error::from)?;
        ([(header::CONTENT_TYPE, "application/json"), (header::CONTENT_ENCODING, "gzip")], bytes).into_response()
    } else {
        Json(value).into_response()
    };
    response.headers_mut().append(header::VARY, header::HeaderValue::from_static("Accept-Encoding"));
    Ok(response)
}
pub async fn packs(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(
        // A pack with no published sound yet (or any more) has nothing to show.
        "SELECT * FROM packs p WHERE p.status='published' AND EXISTS(SELECT 1 FROM samples s WHERE s.pack_id=p.id AND s.status='published') ORDER BY p.created_at DESC LIMIT 200",
    )
    .fetch_all(&s.db)
    .await?;
    // Packs the team featured in Admin Web come first, in the order they chose.
    let featured: Vec<String> = crate::admin_modules::setting(&s, "packs.featured").await["ids"]
        .as_array()
        .map(|ids| ids.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let mut packs = rows.iter().map(pack_json).collect::<ApiResult<Vec<_>>>()?;
    for pack in &mut packs {
        let rank = featured.iter().position(|id| pack["id"].as_str() == Some(id.as_str()));
        pack["featured"] = json!(rank.is_some());
        pack["featuredRank"] = json!(rank);
    }
    packs.sort_by_key(|p| p["featuredRank"].as_u64().unwrap_or(u64::MAX));
    // What the AI found for each pack: tags with its description, the artist,
    // and a Thai translation of the description.
    let found = sqlx::query("SELECT logical_key,field,value FROM metadata_overrides WHERE field IN ('aiDescribe','aiArtist','aiThai') AND logical_key LIKE 'pack:%'")
        .fetch_all(&s.db)
        .await?;
    let mut ai: std::collections::HashMap<String, (Value, Value, Value)> = std::collections::HashMap::new();
    for row in found {
        let value: Value = serde_json::from_str(&row.try_get::<String, _>("value")?).unwrap_or(Value::Null);
        if value["state"] != "found" {
            continue;
        }
        let entry = ai.entry(row.try_get::<String, _>("logical_key")?.trim_start_matches("pack:").to_owned()).or_insert((Value::Null, Value::Null, Value::Null));
        match row.try_get::<String, _>("field")?.as_str() {
            "aiDescribe" => entry.0 = value["tags"].clone(),
            "aiArtist" => entry.1 = json!({"name": value["artist"], "slug": value["slug"]}),
            _ => entry.2 = value,
        }
    }
    for pack in &mut packs {
        let id = pack["id"].as_str().unwrap_or_default().to_owned();
        let (tags, artist, thai) = ai.get(&id).cloned().unwrap_or((Value::Null, Value::Null, Value::Null));
        // Only a translation of the description as it reads now.
        let th = if thai["source"] == pack["description"] { thai["th"].clone() } else { Value::Null };
        // Which parts the AI wrote, so the app can say so.
        pack["ai"] = json!({ "description": tags.is_array(), "artist": !artist.is_null(), "descriptionTh": !th.is_null() });
        pack["descriptionTh"] = th;
        pack["tags"] = if tags.is_array() { tags } else { json!([]) };
        pack["artist"] = artist;
    }
    for pack in &mut packs {
        if let Some(map) = pack.as_object_mut() {
            map.remove("featuredRank");
        }
    }
    Ok(Json(json!({"packs": packs})))
}
pub async fn plans(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    if !s.config.billing_enabled {
        return Ok(Json(json!({"plans":[]})));
    }
    let rows = sqlx::query("SELECT * FROM plans WHERE active=1 ORDER BY price_minor LIMIT 50")
        .fetch_all(&s.db)
        .await?;
    Ok(Json(
        json!({"plans":rows.iter().map(plan_json).collect::<ApiResult<Vec<_>>>()?}),
    ))
}
pub async fn preview(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    crate::admin_modules::require_cloud_available(&s).await?;
    valid_id(&id)?;
    if sqlx::query("SELECT a.sample_id FROM source_assets a JOIN samples s ON a.sample_id=s.id JOIN packs p ON p.id=s.pack_id WHERE s.id=$1 AND s.status='published' AND p.status='published'").bind(&id).fetch_optional(&s.db).await?.is_some(){
        if s.config.vps_auth.is_some() {
            return Err(ApiError::conflict("Use full-length listening for this sample."));
        }
        // Ready derivatives travel directly from private object storage; the API remains the publication gate.
        match crate::media_worker::signed_preview(&s,&id).await {
            Ok(Some(url)) => return Ok(Json(json!({"url":url}))),
            Ok(None) => {},
            Err(error) => tracing::warn!(%error,"Direct preview deferred; using API cache"),
        }
        return Ok(Json(json!({"url":s.sources.url(&s,&id,"preview")})));}
    let row=sqlx::query("SELECT preview_key FROM samples WHERE id=$1 AND status='published' AND EXISTS(SELECT 1 FROM packs WHERE packs.id=samples.pack_id AND status='published')").bind(id).fetch_optional(&s.db).await?.ok_or_else(ApiError::not_found)?;
    let key: String = row.try_get("preview_key")?;
    if key.is_empty() {
        return Err(ApiError::not_found());
    }
    Ok(Json(
        json!({"url":storage::presign(&s.config,"GET",&key,120)?}),
    ))
}
pub async fn me(State(s): State<AppState>, User(user): User) -> ApiResult<Json<Value>> {
    let balance: i64 = sqlx::query("SELECT balance FROM wallets WHERE user_id=$1")
        .bind(&user.sub)
        .fetch_one(&s.db)
        .await?
        .try_get("balance")?;
    let profile = sqlx::query("SELECT status,display_name,avatar_url FROM users WHERE id=$1")
        .bind(&user.sub)
        .fetch_one(&s.db)
        .await?;
    Ok(Json(
        json!({"authenticated":true,"userId":user.sub,"email":user.email,"isOwner":user.sub==s.config.owner_user_id,"role":if user.sub==s.config.owner_user_id {"owner"} else {"customer"},"credits":balance,"accessStatus":profile.try_get::<String,_>("status")?,"name":profile.try_get::<Option<String>,_>("display_name")?,"picture":profile.try_get::<Option<String>,_>("avatar_url")?}),
    ))
}
pub async fn licenses(State(s): State<AppState>, User(user): User) -> ApiResult<Json<Value>> {
    let rows=sqlx::query("SELECT s.* FROM samples s JOIN licenses l ON l.sample_id=s.id WHERE l.user_id=$1 ORDER BY l.created_at DESC LIMIT 1000").bind(user.sub).fetch_all(&s.db).await?;
    Ok(Json(
        json!({"samples":rows.iter().map(sample_json).collect::<ApiResult<Vec<_>>>()?}),
    ))
}
pub async fn credits(State(s): State<AppState>, User(user): User) -> ApiResult<Json<Value>> {
    let balance: i64 = sqlx::query("SELECT balance FROM wallets WHERE user_id=$1")
        .bind(&user.sub)
        .fetch_one(&s.db)
        .await?
        .try_get("balance")?;
    let rows=sqlx::query("SELECT delta,reason,created_at FROM credits_ledger WHERE user_id=$1 ORDER BY created_at DESC LIMIT 100").bind(&user.sub).fetch_all(&s.db).await?;
    let ledger=rows.iter().map(|r|Ok(json!({"delta":r.try_get::<i64,_>("delta")?,"reason":r.try_get::<String,_>("reason")?,"createdAt":r.try_get::<i64,_>("created_at")?}))).collect::<ApiResult<Vec<Value>>>()?;
    Ok(Json(json!({"balance":balance,"ledger":ledger})))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Redeem {
    pub sample_id: String,
}
pub async fn redeem(
    State(s): State<AppState>,
    User(user): User,
    Json(input): Json<Redeem>,
) -> ApiResult<Json<Value>> {
    Ok(Json(redeem_sample(&s, &user.sub, &input.sample_id).await?))
}
pub async fn redeem_sample(s: &AppState, user: &str, sample: &str) -> ApiResult<Value> {
    valid_id(sample)?;
    let mut tx = s.db.begin().await?;
    // Lock the wallet before reading licenses. This also avoids SQLite read-to-write upgrade races.
    sqlx::query("UPDATE wallets SET balance=balance WHERE user_id=$1")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    let existing = sqlx::query("SELECT id FROM licenses WHERE user_id=$1 AND sample_id=$2")
        .bind(user)
        .bind(sample)
        .fetch_optional(&mut *tx)
        .await?;
    if existing.is_some() {
        tx.commit().await?;
        return Ok(json!({"licensed":true,"alreadyOwned":true}));
    }
    let row=sqlx::query("SELECT credit_cost FROM samples WHERE id=$1 AND status='published' AND rights_accepted=1 AND object_key!='' AND EXISTS(SELECT 1 FROM packs WHERE packs.id=samples.pack_id AND status='published')").bind(sample).fetch_optional(&mut *tx).await?.ok_or_else(ApiError::not_found)?;
    let cost: i64 = row.try_get("credit_cost")?;
    let balance = sqlx::query(
        "UPDATE wallets SET balance=balance-$2 WHERE user_id=$1 AND balance>=$2 RETURNING balance",
    )
    .bind(user)
    .bind(cost)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::conflict("Not enough credits. Choose a membership or buy the pack."))?
    .try_get::<i64, _>("balance")?;
    let inserted=sqlx::query("INSERT INTO licenses VALUES($1,$2,$3,'credits',NULL,$4) ON CONFLICT(user_id,sample_id) DO NOTHING").bind(id()).bind(user).bind(sample).bind(now()).execute(&mut *tx).await?.rows_affected();
    if inserted == 0 {
        tx.rollback().await?;
        return Ok(json!({"licensed":true,"alreadyOwned":true}));
    }
    sqlx::query("INSERT INTO credits_ledger VALUES($1,$2,$3,$4,$5,NULL,$6)")
        .bind(id())
        .bind(user)
        .bind(-cost)
        .bind(format!("Sample acquired: {sample}"))
        .bind(format!("redeem:{user}:{sample}"))
        .bind(now())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(json!({"licensed":true,"alreadyOwned":false,"balance":balance}))
}
#[derive(Deserialize)]
pub struct DownloadQuery {
    delivery: Option<String>,
}

pub async fn download(
    State(s): State<AppState>,
    headers: axum::http::HeaderMap,
    User(user): User,
    Path(id): Path<String>,
    Query(query): Query<DownloadQuery>,
) -> ApiResult<Json<Value>> {
    crate::admin_modules::require_cloud_available(&s).await?;
    valid_id(&id)?;
    let status: String = sqlx::query("SELECT status FROM users WHERE id=$1")
        .bind(&user.sub)
        .fetch_one(&s.db)
        .await?
        .try_get("status")?;
    if status != "active" {
        return Err(ApiError::forbidden());
    }
    crate::admin_modules::record_usage(&s, &user.sub, "download", &id, &headers);
    let compact = query.delivery.as_deref() == Some("daw");
    let source = sqlx::query("SELECT a.root_id,a.file_id,a.payload FROM source_assets a JOIN samples x ON x.id=a.sample_id
        JOIN packs p ON p.id=x.pack_id WHERE x.id=$1 AND x.status='published' AND p.status='published'")
        .bind(&id).fetch_optional(&s.db).await?;
    if let Some(source) = source {
        if compact && s.config.vps_auth.is_some() {
            let row = sqlx::query("SELECT x.filename,p.title,m.payload FROM samples x JOIN packs p ON p.id=x.pack_id
                LEFT JOIN asset_metadata_effective m ON m.asset_id=x.id WHERE x.id=$1")
                .bind(&id).fetch_one(&s.db).await?;
            let filename: String = row.try_get("filename")?;
            let pack: String = row.try_get("title")?;
            let metadata: Value = row.try_get::<Option<String>, _>("payload")?
                .and_then(|payload| serde_json::from_str(&payload).ok()).unwrap_or_default();
            let source_payload: Value = serde_json::from_str(&source.try_get::<String, _>("payload")?)
                .map_err(anyhow::Error::from)?;
            let layout = s.sources.daw_layout(
                &s, &source.try_get::<String, _>("root_id")?, &source.try_get::<String, _>("file_id")?,
                &source_payload, &pack, metadata["folderPath"].as_str().unwrap_or(""), &filename,
            ).await?;
            let mut manifest = crate::full_stream::download_manifest(&s, &id, &user.sub,
                json!({"id":id,"filename":layout.filename})).await?;
            manifest["dawLayout"] = json!(layout);
            return Ok(Json(manifest));
        }
        if s.config.vps_auth.is_none() {
            s.sources.asset(&s,&id).await?;
        }
        let row = sqlx::query(&format!(
            "SELECT s.*,p.title AS pack_name,m.payload,{CATALOG_WAVEFORM_COLUMNS}
             FROM samples s JOIN packs p ON p.id=s.pack_id LEFT JOIN asset_metadata_effective m ON m.asset_id=s.id
             {CATALOG_WAVEFORM_JOIN} WHERE s.id=$1"
        )).bind(&id).fetch_one(&s.db).await?;
        let mut sample = sample_json(&row)?;
        sample["packName"] = json!(row.try_get::<String,_>("pack_name")?);
        if s.config.vps_auth.is_some() {
            return Ok(Json(crate::full_stream::download_manifest(&s, &id, &user.sub, sample).await?));
        }
        return Ok(Json(json!({"sample":sample,"url":s.sources.url(&s,&id,"original"),
            "sha256":row.try_get::<String,_>("sha256")?,"bytes":row.try_get::<i64,_>("bytes")?,"expiresIn":180})));
    }
    let row=sqlx::query("SELECT s.* FROM samples s JOIN licenses l ON l.sample_id=s.id WHERE s.id=$1 AND l.user_id=$2").bind(&id).bind(&user.sub).fetch_optional(&s.db).await?.ok_or_else(ApiError::forbidden)?;
    let key: String = row.try_get("object_key")?;
    if key.is_empty() {
        return Err(ApiError::config("Original audio"));
    }
    Ok(Json(
        json!({"sample":sample_json(&row)?,"url":storage::presign(&s.config,"GET",&key,300)?,"sha256":row.try_get::<String,_>("sha256")?,"bytes":row.try_get::<i64,_>("bytes")?,"expiresIn":300}),
    ))
}

pub async fn collections(State(s): State<AppState>, User(user): User) -> ApiResult<Json<Value>> {
    let rows=sqlx::query("SELECT c.id,c.name,count(cs.sample_id) AS count FROM collections c LEFT JOIN collection_samples cs ON cs.collection_id=c.id WHERE c.user_id=$1 GROUP BY c.id,c.name ORDER BY c.name").bind(user.sub).fetch_all(&s.db).await?;
    let values=rows.iter().map(|r|Ok(json!({"id":r.try_get::<String,_>("id")?,"name":r.try_get::<String,_>("name")?,"count":r.try_get::<i64,_>("count")?}))).collect::<ApiResult<Vec<Value>>>()?;
    Ok(Json(json!({"collections":values})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionName {
    pub name: String,
}
pub async fn create_collection(
    State(s): State<AppState>,
    User(user): User,
    Json(input): Json<CollectionName>,
) -> ApiResult<Json<Value>> {
    text(&input.name, 80)?;
    let id = id();
    sqlx::query("INSERT INTO collections VALUES($1,$2,$3,$4)")
        .bind(&id)
        .bind(user.sub)
        .bind(&input.name)
        .bind(now())
        .execute(&s.db)
        .await?;
    Ok(Json(json!({"id":id,"name":input.name,"count":0})))
}
pub async fn collection_add(
    State(s): State<AppState>,
    User(user): User,
    Path(collection): Path<String>,
    Json(input): Json<Redeem>,
) -> ApiResult<Json<Value>> {
    let owned = sqlx::query("SELECT id FROM collections WHERE id=$1 AND user_id=$2")
        .bind(&collection)
        .bind(&user.sub)
        .fetch_optional(&s.db)
        .await?;
    if owned.is_none() {
        return Err(ApiError::not_found());
    }
    let sound=sqlx::query("SELECT id FROM samples WHERE id=$1 AND (status='published' OR EXISTS(SELECT 1 FROM licenses WHERE user_id=$2 AND sample_id=$1))").bind(&input.sample_id).bind(&user.sub).fetch_optional(&s.db).await?;
    if sound.is_none() {
        return Err(ApiError::not_found());
    }
    sqlx::query("INSERT INTO collection_samples VALUES($1,$2) ON CONFLICT(collection_id,sample_id) DO NOTHING").bind(collection).bind(input.sample_id).execute(&s.db).await?;
    Ok(Json(json!({"ok":true})))
}

pub async fn dashboard(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let count = |sql: &'static str| {
        let db = s.db.clone();
        async move {
            sqlx::query(sql)
                .fetch_one(&db)
                .await?
                .try_get::<i64, _>("n")
        }
    };
    let (published, drafts, packs, customers, paid) = tokio::try_join!(
        count("SELECT count(*) AS n FROM samples WHERE status='published'"),
        count("SELECT count(*) AS n FROM samples WHERE status='draft'"),
        count("SELECT count(*) AS n FROM packs"),
        count("SELECT count(*) AS n FROM users"),
        count("SELECT count(*) AS n FROM orders WHERE status='paid'")
    )?;
    Ok(Json(
        json!({"publishedSamples":published,"draftSamples":drafts,"packs":packs,"customers":customers,"paidOrders":paid,"authConfigured":s.config.auth_ready(),"storageConfigured":s.config.storage_ready(),"billingConfigured":!s.config.stripe_secret_key.is_empty(),"paymentMode":"test","billingEnabled":s.config.billing_enabled}),
    ))
}
pub async fn admin_packs(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM packs ORDER BY created_at DESC LIMIT 1000")
        .fetch_all(&s.db)
        .await?;
    Ok(Json(
        json!({"packs":rows.iter().map(pack_json).collect::<ApiResult<Vec<_>>>()?}),
    ))
}
pub async fn admin_samples(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM samples ORDER BY created_at DESC LIMIT 1000")
        .fetch_all(&s.db)
        .await?;
    Ok(Json(
        json!({"samples":rows.iter().map(sample_json).collect::<ApiResult<Vec<_>>>()?}),
    ))
}
pub async fn admin_plans(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM plans ORDER BY price_minor LIMIT 100")
        .fetch_all(&s.db)
        .await?;
    Ok(Json(
        json!({"plans":rows.iter().map(plan_json).collect::<ApiResult<Vec<_>>>()?}),
    ))
}
pub async fn users(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::UsersRead>) -> ApiResult<Json<Value>> {
    let rows=sqlx::query("SELECT u.id,u.email,u.status,w.balance FROM users u JOIN wallets w ON w.user_id=u.id ORDER BY u.created_at DESC LIMIT 1000").fetch_all(&s.db).await?;
    let users=rows.iter().map(|r|Ok(json!({"id":r.try_get::<String,_>("id")?,"email":r.try_get::<String,_>("email")?,"status":r.try_get::<String,_>("status")?,"balance":r.try_get::<i64,_>("balance")?}))).collect::<ApiResult<Vec<Value>>>()?;
    Ok(Json(json!({"users":users})))
}
pub async fn orders(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::BillingManage>) -> ApiResult<Json<Value>> {
    let rows=sqlx::query("SELECT o.*,u.email FROM orders o JOIN users u ON u.id=o.user_id ORDER BY o.created_at DESC LIMIT 1000").fetch_all(&s.db).await?;
    let orders=rows.iter().map(|r|Ok(json!({"id":r.try_get::<String,_>("id")?,"userId":r.try_get::<String,_>("user_id")?,"email":r.try_get::<String,_>("email")?,"kind":r.try_get::<String,_>("kind")?,"status":r.try_get::<String,_>("status")?,"currency":r.try_get::<String,_>("currency")?,"amountMinor":r.try_get::<i64,_>("amount_minor")?,"createdAt":r.try_get::<i64,_>("created_at")?}))).collect::<ApiResult<Vec<Value>>>()?;
    Ok(Json(json!({"orders":orders})))
}
async fn audit_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    actor: &str,
    action: &str,
    target: &str,
    before: Value,
    after: Value,
    reason: &str,
) -> ApiResult<()> {
    sqlx::query("INSERT INTO audit_log VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
        .bind(id())
        .bind(actor)
        .bind(action)
        .bind(target)
        .bind(before.to_string())
        .bind(after.to_string())
        .bind(reason)
        .bind(now())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackInput {
    pub id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "electronic")]
    pub genre: String,
    #[serde(default = "mint")]
    pub color: String,
    #[serde(default = "draft")]
    pub status: String,
    #[serde(default = "usd")]
    pub currency: String,
    pub price_minor: i64,
    #[serde(default)]
    pub stripe_price_id: String,
    pub reason: String,
    #[serde(default)]
    pub import_by_name: bool,
}
fn electronic() -> String {
    "Electronic".into()
}
fn mint() -> String {
    "mint".into()
}
fn draft() -> String {
    "draft".into()
}
fn usd() -> String {
    "usd".into()
}
pub async fn save_pack(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Json(p): Json<PackInput>,
) -> ApiResult<Json<Value>> {
    text(&p.title, 120)?;
    text(&p.genre, 60)?;
    reason(&p.reason)?;
    currency(&p.currency)?;
    if p.description.len() > 5000
        || !(0..=100_000_000).contains(&p.price_minor)
        || !["draft", "published"].contains(&p.status.as_str())
    {
        return Err(ApiError::bad("Invalid pack details"));
    }
    let reserve_import = p.import_by_name;
    let key = if reserve_import {
        if p.id.is_some() || p.status != "draft" {
            return Err(ApiError::bad("Only a new draft can reserve a Drive import name"));
        }
        let key = crate::pack_registry::identity(&p.title).0;
        if crate::pack_registry::resolve(&s, &key).await? != key {
            return Err(ApiError::conflict("This import name already belongs to another pack"));
        }
        key
    } else {
        p.id.unwrap_or_else(id)
    };
    valid_id(&key)?;
    if p.status == "published" {
        let count: i64 = sqlx::query(
            "SELECT count(*) AS n FROM samples WHERE pack_id=$1 AND status='published'",
        )
        .bind(&key)
        .fetch_one(&s.db)
        .await?
        .try_get("n")?;
        if count == 0 {
            return Err(ApiError::bad(
                "Publish at least one verified sound before publishing this pack",
            ));
        }
    }
    let mut tx = s.db.begin().await?;
    let before = sqlx::query("SELECT * FROM packs WHERE id=$1")
        .bind(&key)
        .fetch_optional(&mut *tx)
        .await?
        .as_ref()
        .map(pack_json)
        .transpose()?
        .unwrap_or(Value::Null);
    if reserve_import {
        let reserved = sqlx::query("INSERT INTO pack_lifecycle(pack_id,state,updated_at) VALUES($1,'draft',$2) ON CONFLICT(pack_id) DO NOTHING")
            .bind(&key).bind(now()).execute(&mut *tx).await?.rows_affected();
        if reserved != 1 || !before.is_null() {
            return Err(ApiError::conflict("A pack already uses this import name"));
        }
    }
    let on_conflict = if reserve_import {
        "DO NOTHING"
    } else {
        "DO UPDATE SET title=excluded.title,description=excluded.description,genre=excluded.genre,color=excluded.color,status=excluded.status,currency=excluded.currency,price_minor=excluded.price_minor,stripe_price_id=excluded.stripe_price_id"
    };
    let changed = sqlx::query(&format!("INSERT INTO packs VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) ON CONFLICT(id) {on_conflict}"))
        .bind(&key).bind(&p.title).bind(&p.description).bind(&p.genre).bind(&p.color).bind(&p.status)
        .bind(&p.currency).bind(p.price_minor).bind(&p.stripe_price_id).bind(now()).execute(&mut *tx).await?.rows_affected();
    if changed != 1 {
        return Err(ApiError::conflict("A pack already uses this import name"));
    }
    if reserve_import {
        sqlx::query("INSERT INTO metadata_overrides(logical_key,field,value,updated_by,updated_at)
            VALUES($1,'importName',$2,$3,$4)")
            .bind(format!("pack:{key}")).bind(json!(p.title).to_string()).bind(&owner.sub)
            .bind(now()).execute(&mut *tx).await?;
    }
    audit_tx(
        &mut tx,
        &owner.sub,
        "pack.saved",
        &key,
        before,
        json!({"title":p.title,"status":p.status,"priceMinor":p.price_minor,"currency":p.currency}),
        &p.reason,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":key})))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanInput {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "usd")]
    pub currency: String,
    pub price_minor: i64,
    pub credits: i64,
    pub stripe_price_id: String,
    #[serde(default)]
    pub active: bool,
    pub reason: String,
}
pub async fn save_plan(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::BillingManage>,
    Json(p): Json<PlanInput>,
) -> ApiResult<Json<Value>> {
    text(&p.name, 100)?;
    reason(&p.reason)?;
    currency(&p.currency)?;
    if !(1..=100_000_000).contains(&p.price_minor)
        || !(1..=100_000).contains(&p.credits)
        || !p.stripe_price_id.starts_with("price_")
    {
        return Err(ApiError::bad(
            "Set a positive price, credit allowance and a Stripe recurring test Price ID",
        ));
    }
    let key = p.id.unwrap_or_else(id);
    valid_id(&key)?;
    let mut tx = s.db.begin().await?;
    let before = sqlx::query("SELECT * FROM plans WHERE id=$1")
        .bind(&key)
        .fetch_optional(&mut *tx)
        .await?
        .as_ref()
        .map(plan_json)
        .transpose()?
        .unwrap_or(Value::Null);
    sqlx::query("INSERT INTO plans VALUES($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT(id) DO UPDATE SET name=excluded.name,description=excluded.description,currency=excluded.currency,price_minor=excluded.price_minor,credits=excluded.credits,stripe_price_id=excluded.stripe_price_id,active=excluded.active").bind(&key).bind(&p.name).bind(&p.description).bind(&p.currency).bind(p.price_minor).bind(p.credits).bind(&p.stripe_price_id).bind(i64::from(p.active)).execute(&mut *tx).await?;
    audit_tx(
        &mut tx,
        &owner.sub,
        "plan.saved",
        &key,
        before,
        json!({"name":p.name,"credits":p.credits,"priceMinor":p.price_minor,"active":p.active}),
        &p.reason,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":key})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SampleInput {
    pub id: String,
    pub pack_id: String,
    pub name: String,
    pub filename: String,
    pub genre: String,
    pub instrument: String,
    pub kind: String,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub duration: f64,
    pub sample_rate: i64,
    pub channels: i64,
    pub bytes: i64,
    pub tags: Vec<String>,
    pub waveform: Vec<f32>,
    #[serde(default)]
    pub features: Vec<f32>,
    pub sha256: String,
    pub credit_cost: i64,
    pub rights_accepted: bool,
    pub reason: String,
}
pub async fn save_sample(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Json(p): Json<SampleInput>,
) -> ApiResult<Json<Value>> {
    valid_id(&p.id)?;
    valid_id(&p.pack_id)?;
    text(&p.name, 160)?;
    text(&p.filename, 200)?;
    text(&p.genre, 60)?;
    text(&p.instrument, 60)?;
    reason(&p.reason)?;
    if p.filename.contains('/')
        || p.filename.contains('\\')
        || !p.duration.is_finite()
        || p.duration <= 0.0
        || p.duration > 1200.0
        || !p
            .bpm
            .is_none_or(|b| b.is_finite() && (20.0..=400.0).contains(&b))
        || !(1..=512 * 1024 * 1024).contains(&p.bytes)
        || !(1..=10000).contains(&p.credit_cost)
        || p.sha256.len() != 64
        || !p.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        || p.tags.len() > 24
        || p.waveform.len() > 512
        || p.waveform
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        || !["Loop", "One-shot"].contains(&p.kind.as_str())
        || !(8000..=384000).contains(&p.sample_rate)
        || !(1..=8).contains(&p.channels)
    {
        return Err(ApiError::bad("Invalid audio metadata"));
    }
    for tag in &p.tags {
        text(tag, 48)?;
    }
    let mut tx = s.db.begin().await?;
    if sqlx::query("SELECT id FROM packs WHERE id=$1")
        .bind(&p.pack_id)
        .fetch_optional(&mut *tx)
        .await?
        .is_none()
    {
        return Err(ApiError::bad("Choose an existing pack"));
    }
    let before = sqlx::query("SELECT * FROM samples WHERE id=$1")
        .bind(&p.id)
        .fetch_optional(&mut *tx)
        .await?
        .as_ref()
        .map(sample_json)
        .transpose()?
        .unwrap_or(Value::Null);
    // Existing originals are immutable: an audio revision needs a new sample ID.
    if !before.is_null() && before["sha256"] != p.sha256 {
        return Err(ApiError::conflict(
            "Publish changed audio as a new sample; existing licensed audio is immutable",
        ));
    }
    sqlx::query("INSERT INTO samples(id,pack_id,name,filename,genre,instrument,kind,bpm,audio_key,duration,sample_rate,channels,bytes,tags,waveform,features,sha256,credit_cost,rights_accepted,status,created_at) VALUES($1,$2,$3,$4,$5,$6,$7,CAST($8 AS DOUBLE PRECISION),$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,'draft',$20) ON CONFLICT(id) DO UPDATE SET pack_id=excluded.pack_id,name=excluded.name,genre=excluded.genre,instrument=excluded.instrument,kind=excluded.kind,bpm=excluded.bpm,audio_key=excluded.audio_key,tags=excluded.tags,waveform=excluded.waveform,credit_cost=excluded.credit_cost,rights_accepted=excluded.rights_accepted").bind(&p.id).bind(&p.pack_id).bind(&p.name).bind(&p.filename).bind(&p.genre).bind(&p.instrument).bind(&p.kind).bind(crate::storage::optional_real(p.bpm)).bind(&p.key).bind(p.duration).bind(p.sample_rate).bind(p.channels).bind(p.bytes).bind(json!(p.tags).to_string()).bind(json!(p.waveform).to_string()).bind(json!(p.features).to_string()).bind(&p.sha256).bind(p.credit_cost).bind(i64::from(p.rights_accepted)).bind(now()).execute(&mut *tx).await?;
    audit_tx(&mut tx,&owner.sub,"sample.saved",&p.id,before,json!({"name":p.name,"packId":p.pack_id,"creditCost":p.credit_cost,"rightsAccepted":p.rights_accepted}),&p.reason).await?;
    tx.commit().await?;
    Ok(Json(json!({"id":p.id})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publish {
    pub published: bool,
    pub reason: String,
}
pub async fn publish_sample(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Path(key): Path<String>,
    Json(p): Json<Publish>,
) -> ApiResult<Json<Value>> {
    reason(&p.reason)?;
    let mut tx = s.db.begin().await?;
    let row = sqlx::query("SELECT * FROM samples WHERE id=$1")
        .bind(&key)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if p.published
        && (row.try_get::<i64, _>("rights_accepted")? != 1
            || row.try_get::<String, _>("object_key")?.is_empty()
            || row.try_get::<String, _>("preview_key")?.is_empty())
    {
        return Err(ApiError::bad("Upload and verify both original and preview, and confirm distribution rights before publishing"));
    }
    let status = if p.published { "published" } else { "draft" };
    sqlx::query("UPDATE samples SET status=$1 WHERE id=$2")
        .bind(status)
        .bind(&key)
        .execute(&mut *tx)
        .await?;
    audit_tx(
        &mut tx,
        &owner.sub,
        "sample.publication",
        &key,
        json!({"status":row.try_get::<String,_>("status")?}),
        json!({"status":status}),
        &p.reason,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":key,"status":status})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountStatus {
    pub status: String,
    pub reason: String,
}
pub async fn user_status(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::UsersWrite>,
    Path(user): Path<String>,
    Json(p): Json<AccountStatus>,
) -> ApiResult<Json<Value>> {
    reason(&p.reason)?;
    if !["active", "pending", "suspended"].contains(&p.status.as_str())
        || user == s.config.owner_user_id
    {
        return Err(ApiError::bad("Invalid account status change"));
    }
    let mut tx = s.db.begin().await?;
    let before: String = sqlx::query("SELECT status FROM users WHERE id=$1")
        .bind(&user)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::not_found)?
        .try_get("status")?;
    sqlx::query("UPDATE users SET status=$1 WHERE id=$2")
        .bind(&p.status)
        .bind(&user)
        .execute(&mut *tx)
        .await?;
    audit_tx(
        &mut tx,
        &owner.sub,
        "account.status",
        &user,
        json!({"status":before}),
        json!({"status":p.status}),
        &p.reason,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Adjustment {
    pub user_id: String,
    pub delta: i64,
    pub reason: String,
    pub idempotency_key: String,
}
pub async fn adjust_credits(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::BillingManage>,
    Json(p): Json<Adjustment>,
) -> ApiResult<Json<Value>> {
    valid_id(&p.user_id)?;
    reason(&p.reason)?;
    text(&p.idempotency_key, 100)?;
    if p.delta == 0 || p.delta.unsigned_abs() > 1_000_000 {
        return Err(ApiError::bad("Adjust by 1–1,000,000 credits"));
    }
    let key = format!("admin:{}:{}", owner.sub, p.idempotency_key);
    let mut tx = s.db.begin().await?;
    sqlx::query("UPDATE wallets SET balance=balance WHERE user_id=$1")
        .bind(&p.user_id)
        .execute(&mut *tx)
        .await?;
    if let Some(row) =
        sqlx::query("SELECT user_id,delta FROM credits_ledger WHERE idempotency_key=$1")
            .bind(&key)
            .fetch_optional(&mut *tx)
            .await?
    {
        if row.try_get::<String, _>("user_id")? != p.user_id
            || row.try_get::<i64, _>("delta")? != p.delta
        {
            return Err(ApiError::conflict(
                "This request key was already used for a different adjustment",
            ));
        }
        tx.commit().await?;
        return Ok(Json(json!({"ok":true,"duplicate":true})));
    }
    let row=sqlx::query("UPDATE wallets SET balance=balance+$2 WHERE user_id=$1 AND balance+$2>=0 RETURNING balance").bind(&p.user_id).bind(p.delta).fetch_optional(&mut *tx).await?.ok_or_else(||ApiError::conflict("Account not found or adjustment would make its balance negative"))?;
    let balance: i64 = row.try_get("balance")?;
    sqlx::query("INSERT INTO credits_ledger VALUES($1,$2,$3,$4,$5,$6,$7)")
        .bind(id())
        .bind(&p.user_id)
        .bind(p.delta)
        .bind(&p.reason)
        .bind(key)
        .bind(&owner.sub)
        .bind(now())
        .execute(&mut *tx)
        .await?;
    audit_tx(
        &mut tx,
        &owner.sub,
        "credits.adjusted",
        &p.user_id,
        json!({"balance":balance-p.delta}),
        json!({"balance":balance,"delta":p.delta}),
        &p.reason,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true,"balance":balance})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Upload {
    pub sample_id: String,
    pub kind: String,
    pub bytes: i64,
    pub sha256: String,
    pub content_type: String,
}
pub async fn create_upload(
    State(s): State<AppState>,
    crate::rbac::Staff(_owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Json(p): Json<Upload>,
) -> ApiResult<Json<Value>> {
    valid_id(&p.sample_id)?;
    if !["original", "preview"].contains(&p.kind.as_str())
        || !(1..=512 * 1024 * 1024).contains(&p.bytes)
        || p.sha256.len() != 64
        || !p.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        || ![
            "audio/wav",
            "audio/flac",
            "audio/aiff",
            "audio/mpeg",
            "application/octet-stream",
        ]
        .contains(&p.content_type.as_str())
    {
        return Err(ApiError::bad("Invalid upload metadata"));
    }
    let row = sqlx::query("SELECT filename,sha256,object_key,preview_key FROM samples WHERE id=$1")
        .bind(&p.sample_id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if p.kind == "original" && row.try_get::<String, _>("sha256")? != p.sha256 {
        return Err(ApiError::bad(
            "Original checksum does not match the catalog record",
        ));
    }
    let ext = if p.kind == "preview" {
        "wav".to_owned()
    } else {
        std::path::Path::new(&row.try_get::<String, _>("filename")?)
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or("wav")
            .to_ascii_lowercase()
    };
    if !["wav", "wave", "aif", "aiff", "flac", "mp3"].contains(&ext.as_str()) {
        return Err(ApiError::bad("Unsupported audio extension"));
    }
    let key = format!("{}s/{}/{}/audio.{}", p.kind, p.sample_id, p.sha256, ext);
    let existing = row.try_get::<String, _>(if p.kind == "original" {
        "object_key"
    } else {
        "preview_key"
    })?;
    if !existing.is_empty() {
        return Ok(Json(json!({"alreadyUploaded":true,"objectKey":existing})));
    }
    let url = storage::presign(&s.config, "PUT", &key, 900)?;
    let upload = id();
    sqlx::query("INSERT INTO uploads(id,sample_id,kind,object_key,expected_bytes,sha256,created_at) VALUES($1,$2,$3,$4,$5,$6,$7)").bind(&upload).bind(&p.sample_id).bind(&p.kind).bind(&key).bind(p.bytes).bind(&p.sha256).bind(now()).execute(&s.db).await?;
    Ok(Json(
        json!({"id":upload,"url":url,"headers":{"Content-Type":p.content_type},"expiresIn":900,"alreadyUploaded":false}),
    ))
}
pub async fn complete_upload(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Path(upload): Path<String>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query("SELECT * FROM uploads WHERE id=$1")
        .bind(&upload)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if row.try_get::<String, _>("status")? == "complete" {
        return Ok(Json(json!({"ok":true})));
    }
    let key: String = row.try_get("object_key")?;
    let expected: i64 = row.try_get("expected_bytes")?;
    let head = s
        .http
        .head(storage::presign(&s.config, "HEAD", &key, 60)?)
        .send()
        .await
        .map_err(|_| ApiError::bad("Could not verify the uploaded object"))?;
    if !head.status().is_success()
        || head
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<i64>().ok())
            != Some(expected)
    {
        return Err(ApiError::bad(
            "Uploaded object is missing or has the wrong size",
        ));
    }
    let sample: String = row.try_get("sample_id")?;
    let kind: String = row.try_get("kind")?;
    let mut tx = s.db.begin().await?;
    let sql = if kind == "original" {
        "UPDATE samples SET object_key=$1 WHERE id=$2"
    } else {
        "UPDATE samples SET preview_key=$1 WHERE id=$2"
    };
    sqlx::query(sql)
        .bind(&key)
        .bind(&sample)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE uploads SET status='complete' WHERE id=$1")
        .bind(&upload)
        .execute(&mut *tx)
        .await?;
    audit_tx(
        &mut tx,
        &owner.sub,
        "audio.uploaded",
        &sample,
        Value::Null,
        json!({"kind":kind,"bytes":expected}),
        "Owner uploaded and verified audio",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
