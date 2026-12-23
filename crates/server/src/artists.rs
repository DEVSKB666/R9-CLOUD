//! Artist pages and "inspired by" collections.
//!
//! Rights: `official` pages may show an owner-supplied, approved hero image, bio and
//! links. `inspired` collections never carry artist imagery or links; the app renders
//! generated art from the sounds instead.
use crate::{
    error::{ApiError, ApiResult},
    AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

fn json_list(text: &str) -> Value {
    serde_json::from_str::<Value>(text).ok().filter(Value::is_array).unwrap_or_else(|| json!([]))
}

fn valid_slug(slug: &str) -> bool {
    (2..=48).contains(&slug.len()) && slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn row_json(r: &sqlx::any::AnyRow, full: bool) -> Value {
    let kind: String = r.get("kind");
    let official = kind == "official";
    let mut v = json!({
        "slug": r.get::<String,_>("slug"),
        "name": r.get::<String,_>("name"),
        "kind": kind,
        "tagline": r.get::<String,_>("tagline"),
        "genres": json_list(&r.get::<String,_>("genres")),
        "palette": json_list(&r.get::<String,_>("palette")),
        "heroImage": if official { r.get::<String,_>("hero_image") } else { String::new() },
        "images": if official { json_list(&r.try_get::<String,_>("images").unwrap_or_default()) } else { json!([]) },
        "packIds": json_list(&r.get::<String,_>("pack_ids")),
        "referenceIds": json_list(&r.try_get::<String,_>("reference_ids").unwrap_or_default()),
        "signatureIds": json_list(&r.get::<String,_>("signature_ids")),
        "published": r.get::<i64,_>("published") != 0,
    });
    if full {
        v["bio"] = json!(if official { r.get::<String,_>("bio") } else { String::new() });
        v["links"] = if official { json_list(&r.get::<String,_>("links")) } else { json!([]) };
    }
    v
}

fn with_research(mut v: Value, r: &sqlx::any::AnyRow) -> Value {
    v["research"] = json!(r.try_get::<String, _>("research").unwrap_or_default());
    v
}

/// Public, identical for everyone: a CDN may serve it from the nearest edge and
/// keep serving a slightly stale copy while it refreshes.
const PUBLIC_CACHE: &str = "public, max-age=30, s-maxage=60, stale-while-revalidate=600";

fn cached(json: Value) -> ([(axum::http::header::HeaderName, &'static str); 1], Json<Value>) {
    ([(axum::http::header::CACHE_CONTROL, PUBLIC_CACHE)], Json(json))
}

/// `GET /v1/artists`: published artist pages and collections.
pub async fn list(State(s): State<AppState>) -> ApiResult<([(axum::http::header::HeaderName, &'static str); 1], Json<Value>)> {
    let rows = sqlx::query("SELECT * FROM artists WHERE published=1 ORDER BY sort_order,name LIMIT 200")
        .fetch_all(&s.db)
        .await?;
    Ok(cached(json!({"artists": rows.iter().map(|r| row_json(r, false)).collect::<Vec<_>>()})))
}

/// `GET /v1/artists/{slug}`: page data plus "Sound DNA" (kind/character/instrument mix
/// of the linked packs) and signature sounds (owner-picked, else the first of each pack).
pub async fn detail(State(s): State<AppState>, Path(slug): Path<String>) -> ApiResult<([(axum::http::header::HeaderName, &'static str); 1], Json<Value>)> {
    let row = sqlx::query("SELECT * FROM artists WHERE slug=$1 AND published=1")
        .bind(&slug)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut page = row_json(&row, true);
    let packs: Vec<String> = serde_json::from_value(page["packIds"].clone()).unwrap_or_default();
    let mut instruments = serde_json::Map::new();
    let mut characters = serde_json::Map::new();
    let mut kinds = serde_json::Map::new();
    let mut fallback = Vec::new();
    // DNA comes from the linked packs; pages defined only by reference sounds use those.
    let references: Vec<String> = serde_json::from_value(page["referenceIds"].clone()).unwrap_or_default();
    let mut rows = Vec::new();
    for pack in packs.iter().take(50) {
        rows.extend(sqlx::query("SELECT x.id,x.instrument,f.kind,f.character FROM samples x
            LEFT JOIN sound_features f ON f.sample_id=x.id WHERE x.pack_id=$1 AND x.status='published' LIMIT 2000")
            .bind(pack)
            .fetch_all(&s.db)
            .await?);
    }
    if packs.is_empty() {
        for id in references.iter().take(12) {
            rows.extend(sqlx::query("SELECT x.id,x.instrument,f.kind,f.character FROM samples x
                LEFT JOIN sound_features f ON f.sample_id=x.id WHERE x.id=$1 AND x.status='published'")
                .bind(id)
                .fetch_all(&s.db)
                .await?);
        }
    }
    {
        for r in rows {
            let bump = |map: &mut serde_json::Map<String, Value>, key: String| {
                let n = map.get(&key).and_then(Value::as_i64).unwrap_or(0) + 1;
                map.insert(key, json!(n));
            };
            bump(&mut instruments, r.get::<String, _>("instrument"));
            if let Ok(Some(kind)) = r.try_get::<Option<String>, _>("kind") {
                bump(&mut kinds, kind);
            }
            if let Ok(Some(character)) = r.try_get::<Option<String>, _>("character") {
                for c in serde_json::from_str::<Vec<String>>(&character).unwrap_or_default() {
                    bump(&mut characters, c);
                }
            }
            if fallback.len() < 6 && fallback.len() < packs.len() * 2 {
                fallback.push(r.get::<String, _>("id"));
            }
        }
    }
    if page["signatureIds"].as_array().is_none_or(Vec::is_empty) {
        page["signatureIds"] = json!(fallback);
    }
    page["dna"] = json!({"instruments": instruments, "characters": characters, "kinds": kinds});
    Ok(cached(page))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistInput {
    name: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    tagline: String,
    #[serde(default)]
    bio: String,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    palette: Vec<String>,
    #[serde(default)]
    hero_image: String,
    #[serde(default)]
    links: Vec<String>,
    #[serde(default)]
    pack_ids: Vec<String>,
    #[serde(default)]
    signature_ids: Vec<String>,
    #[serde(default)]
    images: Vec<String>,
    #[serde(default)]
    reference_ids: Vec<String>,
    #[serde(default)]
    research: String,
    #[serde(default)]
    published: bool,
    #[serde(default)]
    sort_order: i64,
}

fn https_or_empty(url: &str) -> bool {
    url.is_empty() || url::Url::parse(url).is_ok_and(|u| u.scheme() == "https")
}

/// `GET /v1/admin/artists`: every page including drafts (owner).
pub async fn admin_list(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM artists ORDER BY sort_order,name LIMIT 500").fetch_all(&s.db).await?;
    Ok(Json(json!({"artists": rows.iter().map(|r| with_research(row_json(r, true), r)).collect::<Vec<_>>()})))
}

/// `PUT /v1/admin/artists/{slug}`: create or update (owner).
pub async fn upsert(
    State(s): State<AppState>,
    owner: crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Path(slug): Path<String>,
    Json(input): Json<ArtistInput>,
) -> ApiResult<Json<Value>> {
    if !valid_slug(&slug) {
        return Err(ApiError::bad("Use 2-48 lowercase letters, numbers or dashes"));
    }
    let kind = if input.kind == "official" { "official" } else { "inspired" };
    if input.name.trim().is_empty() || input.name.len() > 80 {
        return Err(ApiError::bad("Name is required (max 80 characters)"));
    }
    if !https_or_empty(&input.hero_image)
        || input.links.iter().any(|l| !https_or_empty(l))
        || input.images.iter().any(|l| l.is_empty() || !https_or_empty(l))
    {
        return Err(ApiError::bad("Images and links must be https URLs"));
    }
    if kind == "inspired" && (!input.hero_image.is_empty() || !input.links.is_empty() || !input.images.is_empty()) {
        return Err(ApiError::bad("Inspired collections cannot use artist images or links; mark the page official if you have permission"));
    }
    let palette: Vec<String> = input.palette.into_iter().filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|h| h.is_ascii_hexdigit())).take(4).collect();
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM artists WHERE slug=$1").bind(&slug).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO artists(slug,name,kind,tagline,bio,genres,palette,hero_image,links,pack_ids,signature_ids,published,sort_order,updated_at,images,reference_ids,research)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)")
        .bind(&slug)
        .bind(input.name.trim())
        .bind(kind)
        .bind(input.tagline.chars().take(140).collect::<String>())
        .bind(input.bio.chars().take(2000).collect::<String>())
        .bind(json!(input.genres.into_iter().take(8).collect::<Vec<_>>()).to_string())
        .bind(json!(palette).to_string())
        .bind(&input.hero_image)
        .bind(json!(input.links.into_iter().take(6).collect::<Vec<_>>()).to_string())
        .bind(json!(input.pack_ids.into_iter().take(50).collect::<Vec<_>>()).to_string())
        .bind(json!(input.signature_ids.into_iter().take(12).collect::<Vec<_>>()).to_string())
        .bind(i64::from(input.published))
        .bind(input.sort_order)
        .bind(crate::routes::now())
        .bind(json!(input.images.into_iter().take(8).collect::<Vec<_>>()).to_string())
        .bind(json!(input.reference_ids.into_iter().take(12).collect::<Vec<_>>()).to_string())
        .bind(input.research.chars().take(8000).collect::<String>())
        .execute(&mut *tx)
        .await?;
    crate::metadata::audit_tx(&mut tx, &owner.0.sub, "artist.save", &slug, json!({}), json!({"kind":kind}), "Owner artist page").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true,"slug":slug})))
}

/// `DELETE /v1/admin/artists/{slug}` (owner).
pub async fn remove(State(s): State<AppState>, owner: crate::rbac::Staff<crate::rbac::perm::CatalogWrite>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM artists WHERE slug=$1").bind(&slug).execute(&mut *tx).await?;
    crate::metadata::audit_tx(&mut tx, &owner.0.sub, "artist.delete", &slug, json!({}), json!({}), "Owner artist page").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}

/// `GET /v1/artists/{slug}/matching-packs`: packs whose sound is closest to the
/// page's style (reference sounds, else the page's own packs), from audio
/// fingerprints. A computed match, never a claim that the artist uses a pack.
pub async fn matching_packs(State(s): State<AppState>, _: crate::full_stream::Guest, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let row = sqlx::query("SELECT * FROM artists WHERE slug=$1 AND published=1")
        .bind(&slug)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let list = |column: &str| -> Vec<String> {
        serde_json::from_str(&row.try_get::<String, _>(column).unwrap_or_default()).unwrap_or_default()
    };
    let (references, packs) = (list("reference_ids"), list("pack_ids"));
    let ranked = crate::similar::packs_like(&references, &packs, &packs, 12);
    let ids: Vec<&str> = ranked.iter().map(|r| r.0.as_str()).collect();
    let mut titles = std::collections::HashMap::new();
    if !ids.is_empty() {
        let placeholders: Vec<String> = (1..=ids.len()).map(|i| format!("${i}")).collect();
        let sql = format!("SELECT id,title FROM packs WHERE status='published' AND id IN ({})", placeholders.join(","));
        let mut q = sqlx::query(&sql);
        for id in &ids {
            q = q.bind(*id);
        }
        for r in q.fetch_all(&s.db).await? {
            titles.insert(r.get::<String, _>("id"), r.get::<String, _>("title"));
        }
    }
    let packs: Vec<Value> = ranked
        .into_iter()
        .filter_map(|(id, score, sounds)| {
            let title = titles.get(&id)?.clone();
            Some(json!({"id": id, "title": title, "match": (score.clamp(0.0, 1.0) * 100.0).round(), "sounds": sounds}))
        })
        .collect();
    Ok(Json(json!({"packs": packs, "basis": if references.is_empty() { "packs" } else { "sounds" }})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageUpload {
    data: String,
}

const MAX_IMAGE_BYTES: usize = 12 * 1024 * 1024;

/// Resize an owner photo for the hero (long edge 2400 px) and the index card
/// (1200 px), re-encoded as JPEG. Re-encoding also strips metadata (EXIF/GPS).
fn prepare_photo(bytes: &[u8]) -> anyhow::Result<(Vec<u8>, Vec<u8>, String)> {
    use sha2::Digest;
    let image = image::load_from_memory(bytes)?;
    anyhow::ensure!(image.width() >= 800 && image.height() >= 600, "Use a photo of at least 800 × 600 pixels");
    let encode = |edge: u32| -> anyhow::Result<Vec<u8>> {
        let resized = if image.width().max(image.height()) > edge { image.resize(edge, edge, image::imageops::FilterType::Lanczos3) } else { image.clone() };
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 86).encode_image(&resized.to_rgb8())?;
        Ok(out)
    };
    let large = encode(2400)?;
    let card = encode(1200)?;
    let hash = hex::encode(sha2::Sha256::digest(&large));
    Ok((large, card, hash))
}

/// `POST /v1/admin/artists/{slug}/images` (owner): add a photo to an official page.
/// Stored on the preview CDN (content-addressed); the owner confirms they hold the
/// rights by marking the page official.
pub async fn upload_image(
    State(s): State<AppState>,
    owner: crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Path(slug): Path<String>,
    Json(input): Json<ImageUpload>,
) -> ApiResult<Json<Value>> {
    use base64::Engine;
    if input.data.len() > MAX_IMAGE_BYTES * 4 / 3 + 16 {
        return Err(ApiError::bad("Photo exceeds 12 MB"));
    }
    if !s.config.previews_ready() {
        return Err(ApiError::config("Preview CDN"));
    }
    let row = sqlx::query("SELECT kind,images FROM artists WHERE slug=$1").bind(&slug).fetch_optional(&s.db).await?.ok_or_else(ApiError::not_found)?;
    if row.get::<String, _>("kind") != "official" {
        return Err(ApiError::bad("Photos are only for official artist pages (you have the artist's permission)"));
    }
    let mut images: Vec<String> = serde_json::from_str(&row.try_get::<String, _>("images").unwrap_or_default()).unwrap_or_default();
    if images.len() >= 8 {
        return Err(ApiError::bad("At most 8 photos per artist"));
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(input.data).map_err(|_| ApiError::bad("Invalid photo encoding"))?;
    let (large, card, hash) = tokio::task::spawn_blocking(move || prepare_photo(&bytes))
        .await
        .map_err(anyhow::Error::from)?
        .map_err(|e| ApiError::bad(e.to_string()))?;
    let key = format!("artists/{}/{hash}.jpg", &hash[..2]);
    let card_key = format!("artists/{}/{hash}-1200.jpg", &hash[..2]);
    crate::derive::upload(&s, &key, large, "image/jpeg").await?;
    crate::derive::upload(&s, &card_key, card, "image/jpeg").await?;
    let url = crate::derive::public_url(&s, &key);
    if !images.contains(&url) {
        images.push(url.clone());
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("UPDATE artists SET images=$1,updated_at=$2 WHERE slug=$3")
        .bind(json!(images).to_string())
        .bind(crate::routes::now())
        .bind(&slug)
        .execute(&mut *tx)
        .await?;
    crate::metadata::audit_tx(&mut tx, &owner.0.sub, "artist.image", &slug, json!({}), json!({"url": url}), "Owner artist photo").await?;
    tx.commit().await?;
    Ok(Json(json!({"url": url, "images": images})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Claims;

    fn owner<P: crate::rbac::Permission>() -> crate::rbac::Staff<P> {
        crate::rbac::Staff::internal(
            Claims { sub: "owner".into(), exp: u64::MAX, iss: String::new(), email: String::new(), aal: "aal1".into(), role: String::new(), amr: String::new() },
            crate::rbac::Role::Owner,
        )
    }

    fn input(kind: &str, hero: &str, published: bool) -> ArtistInput {
        ArtistInput {
            name: "Melodic Bass".into(), kind: kind.into(), tagline: "Soaring future bass".into(), bio: "bio".into(),
            genres: vec!["Future Bass".into()], palette: vec!["#7c6bff".into(), "nothex".into()], hero_image: hero.into(),
            links: vec![], pack_ids: vec![], signature_ids: vec![], published, sort_order: 0,
            images: vec![], reference_ids: vec![], research: String::new(),
        }
    }

    #[tokio::test]
    async fn inspired_collections_cannot_carry_artist_images_and_drafts_stay_hidden() {
        let (_dir, s) = crate::security_tests::setup().await;
        let err = upsert(State(s.clone()), owner(), Path("melodic".into()), Json(input("inspired", "https://x/y.jpg", true))).await.unwrap_err();
        assert_eq!(err.0, axum::http::StatusCode::BAD_REQUEST);
        let _ = upsert(State(s.clone()), owner(), Path("melodic".into()), Json(input("inspired", "", false))).await.unwrap();
        assert!(list(State(s.clone())).await.unwrap().1.0["artists"].as_array().unwrap().is_empty(), "drafts are not public");
        let _ = upsert(State(s.clone()), owner(), Path("melodic".into()), Json(input("inspired", "", true))).await.unwrap();
        let page = detail(State(s.clone()), Path("melodic".into())).await.unwrap().1.0;
        assert_eq!(page["palette"], json!(["#7c6bff"]), "invalid colours dropped");
        assert_eq!(page["heroImage"], "");
        assert_eq!(page["bio"], "", "inspired pages never show an artist bio");
    }

    #[test]
    fn photos_are_resized_and_small_images_rejected() {
        let photo = image::RgbImage::from_fn(3000, 2000, |x, y| image::Rgb([(x % 255) as u8, (y % 255) as u8, 90]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(photo).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let (large, card, hash) = prepare_photo(&png).unwrap();
        let large = image::load_from_memory(&large).unwrap();
        assert_eq!((large.width(), large.height()), (2400, 1600));
        assert_eq!(image::load_from_memory(&card).unwrap().width(), 1200);
        assert_eq!(hash.len(), 64);
        let tiny = image::RgbImage::new(400, 300);
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(tiny).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        assert!(prepare_photo(&png).is_err());
    }

    #[tokio::test]
    async fn inspired_pages_cannot_carry_photos() {
        let (_dir, s) = crate::security_tests::setup().await;
        let mut i = input("inspired", "", true);
        i.images = vec!["https://preview.example/a.jpg".into()];
        assert!(upsert(State(s.clone()), owner(), Path("x-style".into()), Json(i)).await.is_err());
        let mut i = input("official", "", true);
        i.images = vec!["https://preview.example/a.jpg".into()];
        i.reference_ids = vec!["s1".into()];
        let _ = upsert(State(s.clone()), owner(), Path("x-official".into()), Json(i)).await.unwrap();
        let page = detail(State(s.clone()), Path("x-official".into())).await.unwrap().1.0;
        assert_eq!(page["images"], json!(["https://preview.example/a.jpg"]));
        assert_eq!(page["referenceIds"], json!(["s1"]));
    }

    #[tokio::test]
    async fn pages_without_packs_take_their_dna_from_the_reference_sounds() {
        let (_dir, s) = crate::security_tests::setup().await;
        sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES('p','p','published',0)").execute(&s.db).await.unwrap();
        for (id, instrument) in [("r1", "Piano"), ("r2", "Piano"), ("r3", "Guitar")] {
            sqlx::query("INSERT INTO samples(id,pack_id,name,filename,bytes,status,created_at,instrument) VALUES($1,'p',$1,$1,1,'published',0,$2)")
                .bind(id).bind(instrument).execute(&s.db).await.unwrap();
        }
        let mut i = input("official", "", true);
        i.reference_ids = vec!["r1".into(), "r2".into(), "r3".into()];
        let _ = upsert(State(s.clone()), owner(), Path("ref-only".into()), Json(i)).await.unwrap();
        let page = detail(State(s), Path("ref-only".into())).await.unwrap().1.0;
        assert_eq!(page["dna"]["instruments"], json!({"Piano": 2, "Guitar": 1}));
    }

    #[tokio::test]
    async fn official_pages_keep_approved_media() {
        let (_dir, s) = crate::security_tests::setup().await;
        let _ = upsert(State(s.clone()), owner(), Path("official-x".into()), Json(input("official", "https://cdn.example/x.jpg", true))).await.unwrap();
        let page = detail(State(s.clone()), Path("official-x".into())).await.unwrap().1.0;
        assert_eq!(page["heroImage"], "https://cdn.example/x.jpg");
        assert_eq!(page["bio"], "bio");
        assert!(upsert(State(s), owner(), Path("Bad Slug".into()), Json(input("official", "", true))).await.is_err());
    }
}
