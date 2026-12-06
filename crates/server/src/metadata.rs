//! Source metadata and Owner overrides have independent lifetimes.
use crate::{
    error::{ApiError, ApiResult},
    AppState,
};
use anyhow::Result;
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

pub async fn record_base(s: &AppState, id: &str, value: &Value) -> Result<()> {
    sqlx::query("INSERT INTO asset_metadata_base(asset_id,payload) VALUES($1,$2) ON CONFLICT(asset_id) DO UPDATE SET payload=excluded.payload").bind(id).bind(value.to_string()).execute(&s.db).await?;
    Ok(())
}
pub async fn apply_effective(
    s: &AppState,
    id: &str,
    _kind: &str,
    mut value: Value,
) -> Result<Value> {
    value["coverAssetId"] = Value::Null;
    let logical = logical(s, id).await?;
    let rows = sqlx::query("SELECT field,value FROM metadata_overrides WHERE logical_key=$1")
        .bind(&logical)
        .fetch_all(&s.db)
        .await?;
    let mut overridden = vec![];
    for row in rows {
        let field: String = row.try_get("field")?;
        value[&field] = serde_json::from_str(&row.try_get::<String, _>("value")?)?;
        overridden.push(field);
    }
    if let Some(pack) = value["packId"].as_str().map(str::to_owned) {
        if let Some(row) = sqlx::query("SELECT title,genre FROM packs WHERE id=$1")
            .bind(&pack)
            .fetch_optional(&s.db)
            .await?
        {
            value["pack"] = json!(row.get::<String, _>("title"));
            value["packSeriesName"] = value["pack"].clone();
            // Genre lives on the pack; a sound keeps its own only when the owner set one on it.
            if let Some(map) = value.as_object_mut() {
                map.remove("packGenre");
            }
            if !overridden.iter().any(|f| f == "genre") {
                let genre = crate::pack_genre::pack_genre(s, &pack).await?.unwrap_or_else(|| {
                    crate::pack_genre::title_genres(value["pack"].as_str().unwrap_or_default()).join(", ")
                });
                if !genre.is_empty() {
                    crate::pack_genre::inherit(&mut value, &genre);
                }
            }
            if !overridden.iter().any(|f| f == "tags") {
                if let Some(tags) = sqlx::query_scalar::<_, String>(
                    "SELECT value FROM metadata_overrides WHERE logical_key=$1 AND field='tags'",
                )
                .bind(format!("pack:{pack}"))
                .fetch_optional(&s.db)
                .await?
                {
                    value["tags"] = serde_json::from_str(&tags)?;
                }
            }
        }
    }
    if value.get("categoryIds").is_none() {
        value["categoryIds"] = json!([]);
    }
    if value.get("coverAssetId").is_none_or(Value::is_null) {
        if let Some(pack) = value["packId"].as_str() {
            if let Some(row)=sqlx::query("SELECT value FROM metadata_overrides WHERE logical_key=$1 AND field='coverAssetId'").bind(format!("pack:{pack}")).fetch_optional(&s.db).await? {value["coverAssetId"]=serde_json::from_str(&row.try_get::<String,_>("value")?)?;}
        }
    }
    if value.get("coverAssetId").is_none_or(Value::is_null) {
        if let Some(embedded) = value.get("embeddedCoverAssetId").cloned() {
            value["coverAssetId"] = embedded;
        }
    }
    if value.get("coverAssetId").is_none_or(Value::is_null) {
        value["coverAssetId"] = json!(crate::covers::auto_cover(s, id).await?);
    }
    if let Some(cover) = value["coverAssetId"].as_str() {
        sqlx::query("INSERT INTO asset_cover_links(asset_id,cover_asset_id) VALUES($1,$2) ON CONFLICT(asset_id) DO UPDATE SET cover_asset_id=excluded.cover_asset_id WHERE asset_cover_links.cover_asset_id!=excluded.cover_asset_id").bind(id).bind(cover).execute(&s.db).await?;
    } else {
        sqlx::query("DELETE FROM asset_cover_links WHERE asset_id=$1")
            .bind(id)
            .execute(&s.db)
            .await?;
    }
    if value.get("classification").is_some() {
        for field in ["genre", "instrument"] {
            if overridden.iter().any(|f| f == field) {
                value["classification"][field] =
                    json!({"value":value[field],"status":"manual","evidence":[]});
            }
        }
        value["classification"]["needsReview"] = json!(["genre", "instrument"]
            .iter()
            .any(|f| value["classification"][f]["status"] == "conflicting"));
    }
    value["overriddenFields"] = json!(overridden);
    sqlx::query("INSERT INTO asset_metadata_effective(asset_id,payload) VALUES($1,$2) ON CONFLICT(asset_id) DO UPDATE SET payload=excluded.payload WHERE asset_metadata_effective.payload!=excluded.payload").bind(id).bind(value.to_string()).execute(&s.db).await?;
    Ok(value)
}
async fn logical(s: &AppState, id: &str) -> Result<String> {
    Ok(
        sqlx::query("SELECT logical_key FROM asset_registry WHERE id=$1")
            .bind(id)
            .fetch_optional(&s.db)
            .await?
            .and_then(|r| r.try_get::<String, _>("logical_key").ok())
            .unwrap_or_else(|| id.to_owned()),
    )
}
pub async fn sync_sample(s: &AppState, id: &str) -> Result<()> {
    sync_sample_impl(s, id, true).await
}
pub(crate) async fn sync_sample_impl(s: &AppState, id: &str, notify: bool) -> Result<()> {
    let Some(row) = sqlx::query("SELECT payload FROM asset_metadata_base WHERE asset_id=$1")
        .bind(id)
        .fetch_optional(&s.db)
        .await?
    else {
        return Ok(());
    };
    let base: Value = serde_json::from_str(&row.try_get::<String, _>("payload")?)?;
    let value = apply_effective(s, id, "sample", base).await?;
    sqlx::query("UPDATE samples SET name=$1,genre=$2,instrument=$3,kind=$4,bpm=CAST($5 AS DOUBLE PRECISION),audio_key=$6,tags=$7,cover_asset_id=$9,category_ids=$10 WHERE id=$8")
        .bind(value["name"].as_str().unwrap_or("Untitled")).bind(value["genre"].as_str().unwrap_or("Electronic")).bind(value["instrument"].as_str().unwrap_or("Other")).bind(value["kind"].as_str().unwrap_or("Loop")).bind(crate::storage::optional_real(value["bpm"].as_f64())).bind(value["key"].as_str()).bind(value["tags"].to_string()).bind(id).bind(value["coverAssetId"].as_str()).bind(value["categoryIds"].to_string()).execute(&s.db).await?;
    // Local catalog is a projection; retain source/vault identity and audio analysis.
    if let Ok(mut record) = s.sources.catalog.library.record(id) {
        let current = serde_json::to_value(&record.sample)?;
        let mut effective = current;
        for field in [
            "name",
            "pack",
            "packSeriesName",
            "folderPath",
            "packProduct",
            "genre",
            "instrument",
            "kind",
            "bpm",
            "key",
            "tags",
            "categoryIds",
            "coverAssetId",
        ] {
            if let Some(v) = value.get(field) {
                effective[field] = v.clone();
            }
        }
        // Present only while the pack has a genre; cleared with it.
        effective["packGenre"] = value.get("packGenre").cloned().unwrap_or(json!(""));
        record.sample = serde_json::from_value(effective)?;
        let db = s.sources.catalog.library.connect()?;
        db.execute(
            "UPDATE samples SET payload=?1 WHERE id=?2",
            rusqlite::params![serde_json::to_string(&record.sample)?, id],
        )?;
    }
    if notify {
        let mut tx = s.db.begin().await?;
        crate::sources::event_tx(&mut tx, id, "upsert").await?;
        tx.commit().await?;
    }
    Ok(())
}
async fn base_asset(s: &AppState, id: &str) -> ApiResult<Value> {
    let row=sqlx::query("SELECT a.asset_kind,b.payload FROM asset_registry a JOIN asset_metadata_base b ON b.asset_id=a.id WHERE a.id=$1").bind(id).fetch_optional(&s.db).await?.ok_or_else(ApiError::not_found)?;
    let mut value: Value = serde_json::from_str(&row.try_get::<String, _>("payload")?)
        .map_err(|_| ApiError::not_found())?;
    value["assetKind"] = json!(row.try_get::<String, _>("asset_kind")?);
    Ok(value)
}
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AssetQuery {
    review: bool,
    kind: String,
    text: String,
    offset: i64,
    limit: Option<i64>,
}
pub async fn assets(
    State(s): State<AppState>,
    _owner: crate::rbac::Staff<crate::rbac::perm::Read>,
    Query(q): Query<AssetQuery>,
) -> ApiResult<Json<Value>> {
    if q.text.len() > 512 || !["", "sample", "preset"].contains(&q.kind.as_str()) {
        return Err(ApiError::bad("Invalid asset search"));
    }
    let limit = q.limit.unwrap_or(100).clamp(1, 200);
    let offset = q.offset.max(0);
    let search = format!("%{}%", q.text.to_lowercase());
    let sql="FROM asset_registry a JOIN asset_metadata_base b ON b.asset_id=a.id LEFT JOIN asset_metadata_effective e ON e.asset_id=a.id LEFT JOIN samples x ON x.id=a.id LEFT JOIN presets p ON p.id=a.id WHERE ($1='' OR a.asset_kind=$1) AND (LOWER(COALESCE(x.name,p.name,'')) LIKE $2 OR LOWER(COALESCE(x.tags,p.tags,'')) LIKE $2) AND ($3=0 OR COALESCE(e.payload,b.payload) LIKE '%\"needsReview\":true%')";
    let total: i64 = sqlx::query(&format!("SELECT COUNT(*) AS n {sql}"))
        .bind(&q.kind)
        .bind(&search)
        .bind(if q.review { 1_i64 } else { 0 })
        .fetch_one(&s.db)
        .await?
        .try_get("n")?;
    let rows=sqlx::query(&format!("SELECT a.id,a.asset_kind,COALESCE(e.payload,b.payload) AS payload {sql} ORDER BY a.created_at DESC,a.id LIMIT $4 OFFSET $5")).bind(q.kind).bind(search).bind(if q.review{1_i64}else{0}).bind(limit).bind(offset).fetch_all(&s.db).await?;
    let mut items = vec![];
    for row in rows {
        let kind: String = row.try_get("asset_kind")?;
        let mut value: Value =
            serde_json::from_str(&row.try_get::<String, _>("payload")?).unwrap_or(json!({}));
        value["assetKind"] = json!(kind);
        items.push(value);
    }
    Ok(Json(
        json!({"assets":items,"total":total,"offset":offset,"limit":limit}),
    ))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mutation {
    #[serde(default)]
    pub patch: serde_json::Map<String, Value>,
    #[serde(default)]
    pub reset_fields: Vec<String>,
    #[serde(default)]
    pub reason: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BulkMutation {
    ids: Vec<String>,
    #[serde(flatten)]
    mutation: Mutation,
}
fn printable(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.chars().count() <= max && !value.chars().any(char::is_control)
}
fn validate_field(field: &str, value: &Value, kind: &str) -> ApiResult<()> {
    let valid = match field {
        "name" | "genre" | "instrument" => value.as_str().is_some_and(|v| printable(v, 160)),
        "kind" => kind == "sample" && ["Loop", "One-shot"].contains(&value.as_str().unwrap_or("")),
        "bpm" => {
            kind == "sample"
                && (value.is_null()
                    || value
                        .as_f64()
                        .is_some_and(|n| n.is_finite() && (20.0..=400.0).contains(&n)))
        }
        "key" => {
            kind == "sample"
                && (value.is_null() || value.as_str().is_some_and(|v| printable(v, 32)))
        }
        "tags" | "categoryIds" => value.as_array().is_some_and(|a| {
            a.len() <= 64
                && a.iter()
                    .all(|v| v.as_str().is_some_and(|v| printable(v, 80)))
        }),
        _ => false,
    };
    if !valid {
        return Err(ApiError::bad(format!(
            "Invalid or immutable metadata field: {field}"
        )));
    }
    Ok(())
}
async fn mutate(s: &AppState, owner: &str, ids: &[String], m: &Mutation) -> ApiResult<()> {
    if ids.is_empty()
        || ids.len() > 200
        || m.patch.len() > 9
        || m.reset_fields.len() > 9
        || m.reason.len() > 500
    {
        return Err(ApiError::bad("Invalid metadata batch"));
    }
    let mut records = vec![];
    for id in ids {
        let base = base_asset(s, id).await?;
        let kind = base["assetKind"].as_str().unwrap_or("sample");
        for (field, value) in &m.patch {
            validate_field(field, value, kind)?;
        }
        for field in &m.reset_fields {
            if ![
                "name",
                "genre",
                "instrument",
                "kind",
                "bpm",
                "key",
                "tags",
                "categoryIds",
            ]
            .contains(&field.as_str())
                || m.patch.contains_key(field)
            {
                return Err(ApiError::bad("Invalid reset field"));
            }
        }
        if let Some(categories) = m.patch.get("categoryIds").and_then(Value::as_array) {
            for category in categories {
                if sqlx::query("SELECT id FROM categories WHERE id=$1")
                    .bind(category.as_str().unwrap_or(""))
                    .fetch_optional(&s.db)
                    .await?
                    .is_none()
                {
                    return Err(ApiError::bad("Unknown category"));
                }
            }
        }
        records.push((id.clone(), logical(s, id).await?, kind.to_owned()));
    }
    let mut tx = s.db.begin().await?;
    for (id, logical, _) in &records {
        let before=sqlx::query("SELECT field,value FROM metadata_overrides WHERE logical_key=$1").bind(logical).fetch_all(&mut *tx).await?.into_iter().map(|r|json!({"field":r.try_get::<String,_>("field").unwrap_or_default(),"value":r.try_get::<String,_>("value").unwrap_or_default()})).collect::<Vec<_>>();
        for field in &m.reset_fields {
            sqlx::query("DELETE FROM metadata_overrides WHERE logical_key=$1 AND field=$2")
                .bind(logical)
                .bind(field)
                .execute(&mut *tx)
                .await?;
        }
        for (field, value) in &m.patch {
            sqlx::query("INSERT INTO metadata_overrides(logical_key,field,value,updated_by,updated_at) VALUES($1,$2,$3,$4,$5) ON CONFLICT(logical_key,field) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at").bind(logical).bind(field).bind(value.to_string()).bind(owner).bind(crate::routes::now()).execute(&mut *tx).await?;
        }
        audit_tx(
            &mut tx,
            owner,
            "asset.metadata",
            id,
            json!(before),
            json!({"patch":m.patch,"resetFields":m.reset_fields}),
            &m.reason,
        )
        .await?;
    }
    tx.commit().await?;
    let mut seen = std::collections::HashSet::new();
    for (_, logical, _) in records {
        let versions = sqlx::query("SELECT id FROM asset_registry WHERE logical_key=$1")
            .bind(logical)
            .fetch_all(&s.db)
            .await?;
        for version in versions {
            let id: String = version.try_get("id")?;
            if seen.insert(id.clone()) {
                sync_asset(s, &id).await?;
            }
        }
    }
    Ok(())
}
pub async fn patch(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Path(id): Path<String>,
    Json(m): Json<Mutation>,
) -> ApiResult<Json<Value>> {
    mutate(&s, &owner.sub, &[id.clone()], &m).await?;
    let base = base_asset(&s, &id).await?;
    Ok(Json(apply_effective(&s, &id, "", base).await?))
}
pub async fn bulk(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Json(m): Json<BulkMutation>,
) -> ApiResult<Json<Value>> {
    mutate(&s, &owner.sub, &m.ids, &m.mutation).await?;
    Ok(Json(json!({"updated":m.ids.len()})))
}
pub async fn categories(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(crate::taxonomy_admin::categories(&s,true).await?))
}
pub async fn admin_categories(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    Ok(Json(crate::taxonomy_admin::categories(&s,false).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CategoryInput {
    name: String,
    parent_id: Option<String>,
}
pub async fn create_category(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Json(input): Json<CategoryInput>,
) -> ApiResult<Json<Value>> {
    if !printable(&input.name, 80) {
        return Err(ApiError::bad("Use a category name of 1–80 characters"));
    }
    if let Some(parent) = &input.parent_id {
        if sqlx::query("SELECT id FROM categories WHERE id=$1")
            .bind(parent)
            .fetch_optional(&s.db)
            .await?
            .is_none()
        {
            return Err(ApiError::bad("Parent category not found"));
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    let mut tx = s.db.begin().await?;
    sqlx::query("INSERT INTO categories(id,parent_id,name,created_at) VALUES($1,$2,$3,$4)")
        .bind(&id)
        .bind(&input.parent_id)
        .bind(&input.name)
        .bind(crate::routes::now())
        .execute(&mut *tx)
        .await?;
    audit_tx(
        &mut tx,
        &owner.sub,
        "category.created",
        &id,
        json!({}),
        json!({"name":input.name,"parentId":input.parent_id}),
        "Owner created a category",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"id":id,"name":input.name,"parentId":input.parent_id}),
    ))
}
pub(crate) async fn audit_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    owner: &str,
    action: &str,
    id: &str,
    before: Value,
    after: Value,
    reason: &str,
) -> Result<()> {
    sqlx::query("INSERT INTO audit_log(id,actor_id,action,target_id,before_json,after_json,reason,created_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8)").bind(uuid::Uuid::new_v4().to_string()).bind(owner).bind(action).bind(id).bind(before.to_string()).bind(after.to_string()).bind(if reason.trim().is_empty(){"Owner updated catalog metadata"}else{reason}).bind(crate::routes::now()).execute(&mut **tx).await?;
    Ok(())
}
pub async fn patch_pack(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Path(id): Path<String>,
    Json(m): Json<Mutation>,
) -> ApiResult<Json<Value>> {
    if m.reset_fields.iter().any(|f| f != "name")
        || m.patch
            .keys()
            .any(|k| !["name", "description", "genre", "tags"].contains(&k.as_str()))
    {
        return Err(ApiError::bad(
            "Pack fields supported: name, description, genre, tags; reset supports name",
        ));
    }
    let row = sqlx::query("SELECT title,description,genre FROM packs WHERE id=$1")
        .bind(&id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut value =
        json!({"name":row.try_get::<String,_>("title")?,"description":row.try_get::<String,_>("description")?,"genre":row.try_get::<String,_>("genre")?});
    let before = value.clone();
    let mut tx = s.db.begin().await?;
    for field in &m.reset_fields {
        sqlx::query("DELETE FROM metadata_overrides WHERE logical_key=$1 AND field=$2")
            .bind(format!("pack:{id}"))
            .bind(field)
            .execute(&mut *tx)
            .await?;
        if let Some(row) = sqlx::query("SELECT title FROM canonical_packs WHERE id=$1")
            .bind(&id)
            .fetch_optional(&mut *tx)
            .await?
        {
            value["name"] = json!(row.get::<String, _>("title"));
        } else {
            return Err(ApiError::bad(
                "No original Drive name available yet. Rescan this pack first.",
            ));
        }
    }
    for (field, v) in m.patch {
        if field == "description" {
            let description = v.as_str().filter(|text| text.len() <= 5000)
                .ok_or_else(|| ApiError::bad("Description must be at most 5000 bytes"))?;
            sqlx::query("UPDATE packs SET description=$1 WHERE id=$2")
                .bind(description).bind(&id).execute(&mut *tx).await?;
            value["description"] = v;
            continue;
        }
        validate_field(&field, &v, "pack")?;
        sqlx::query("INSERT INTO metadata_overrides(logical_key,field,value,updated_by,updated_at) VALUES($1,$2,$3,$4,$5) ON CONFLICT(logical_key,field) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at").bind(format!("pack:{id}")).bind(&field).bind(v.to_string()).bind(&owner.sub).bind(crate::routes::now()).execute(&mut *tx).await?;
        value[field] = v;
    }
    for (field, column) in [("name", "title"), ("genre", "genre")] {
        if value[field] != before[field] {
            sqlx::query(&format!("UPDATE packs SET {column}=$1 WHERE id=$2"))
                .bind(value[field].as_str()).bind(&id).execute(&mut *tx).await?;
        }
    }
    audit_tx(
        &mut tx,
        &owner.sub,
        "pack.metadata",
        &id,
        before,
        value.clone(),
        &m.reason,
    )
    .await?;
    tx.commit().await?;
    for row in sqlx::query("SELECT id FROM asset_registry WHERE pack_id=$1")
        .bind(&id)
        .fetch_all(&s.db)
        .await?
    {
        sync_asset(&s, &row.get::<String, _>("id")).await?;
    }
    Ok(Json(value))
}

pub async fn folder_category(
    s: &AppState,
    root: &samplevault_library::cloud::WatchRoot,
    file: &samplevault_library::cloud::DriveFile,
) -> Result<()> {
    use sha2::{Digest, Sha256};
    if !file.folder() {
        return Ok(());
    }
    let id = hex::encode(Sha256::digest(format!("category:{}:{}", root.id, file.id)));
    let parent = file
        .parents
        .first()
        .filter(|p| p.as_str() != root.id)
        .map(|p| hex::encode(Sha256::digest(format!("category:{}:{p}", root.id))));
    let parent = if let Some(parent) = parent {
        if sqlx::query("SELECT id FROM categories WHERE id=$1")
            .bind(&parent)
            .fetch_optional(&s.db)
            .await?
            .is_some()
        {
            Some(parent)
        } else {
            None
        }
    } else {
        None
    };
    sqlx::query("INSERT INTO categories(id,parent_id,name,created_at) VALUES($1,$2,$3,$4) ON CONFLICT(id) DO UPDATE SET parent_id=excluded.parent_id,name=excluded.name").bind(id).bind(parent).bind(&file.name).bind(crate::routes::now()).execute(&s.db).await?;
    Ok(())
}
pub fn auto_categories(root: &str, file: &samplevault_library::cloud::DriveFile) -> Vec<String> {
    use sha2::{Digest, Sha256};
    file.parents
        .first()
        .filter(|p| p.as_str() != root)
        .map(|p| vec![hex::encode(Sha256::digest(format!("category:{root}:{p}")))])
        .unwrap_or_default()
}
pub fn infer_genre(path: &str) -> String {
    samplevault_library::taxonomy::classify(path)
        .genre
        .value
        .unwrap_or_else(|| "Uncategorized".into())
}
async fn sync_preset(s: &AppState, id: &str) -> Result<()> {
    let Some(row) = sqlx::query("SELECT payload FROM asset_metadata_base WHERE asset_id=$1")
        .bind(id)
        .fetch_optional(&s.db)
        .await?
    else {
        return Ok(());
    };
    let value = apply_effective(
        s,
        id,
        "preset",
        serde_json::from_str(&row.try_get::<String, _>("payload")?)?,
    )
    .await?;
    sqlx::query("UPDATE presets SET name=$1,tags=$2 WHERE id=$3")
        .bind(value["name"].as_str())
        .bind(value["tags"].to_string())
        .bind(id)
        .execute(&s.db)
        .await?;
    Ok(())
}
pub async fn sync_asset(s: &AppState, id: &str) -> Result<()> {
    let kind = sqlx::query("SELECT asset_kind FROM asset_registry WHERE id=$1")
        .bind(id)
        .fetch_optional(&s.db)
        .await?
        .and_then(|r| r.try_get::<String, _>("asset_kind").ok());
    if kind.as_deref() == Some("preset") {
        sync_preset(s, id).await?;
        let mut tx = s.db.begin().await?;
        crate::sources::event_tx(&mut tx, id, "preset").await?;
        tx.commit().await?;
    } else {
        sync_sample(s, id).await?;
    }
    Ok(())
}
