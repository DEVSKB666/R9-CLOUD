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
        "packIds": json_list(&r.get::<String,_>("pack_ids")),
        "signatureIds": json_list(&r.get::<String,_>("signature_ids")),
        "published": r.get::<i64,_>("published") != 0,
    });
    if full {
        v["bio"] = json!(if official { r.get::<String,_>("bio") } else { String::new() });
        v["links"] = if official { json_list(&r.get::<String,_>("links")) } else { json!([]) };
    }
    v
}

/// `GET /v1/artists`: published artist pages and collections.
pub async fn list(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM artists WHERE published=1 ORDER BY sort_order,name LIMIT 200")
        .fetch_all(&s.db)
        .await?;
    Ok(Json(json!({"artists": rows.iter().map(|r| row_json(r, false)).collect::<Vec<_>>()})))
}

/// `GET /v1/artists/{slug}`: page data plus "Sound DNA" (kind/character/instrument mix
/// of the linked packs) and signature sounds (owner-picked, else the first of each pack).
pub async fn detail(State(s): State<AppState>, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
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
    for pack in packs.iter().take(50) {
        for r in sqlx::query("SELECT x.id,x.instrument,f.kind,f.character FROM samples x
            LEFT JOIN sound_features f ON f.sample_id=x.id WHERE x.pack_id=$1 AND x.status='published' LIMIT 2000")
            .bind(pack)
            .fetch_all(&s.db)
            .await?
        {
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
    Ok(Json(page))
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
    published: bool,
    #[serde(default)]
    sort_order: i64,
}

fn https_or_empty(url: &str) -> bool {
    url.is_empty() || url::Url::parse(url).is_ok_and(|u| u.scheme() == "https")
}

/// `GET /v1/admin/artists`: every page including drafts (owner).
pub async fn admin_list(State(s): State<AppState>, _owner: crate::auth::Owner) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM artists ORDER BY sort_order,name LIMIT 500").fetch_all(&s.db).await?;
    Ok(Json(json!({"artists": rows.iter().map(|r| row_json(r, true)).collect::<Vec<_>>()})))
}

/// `PUT /v1/admin/artists/{slug}`: create or update (owner).
pub async fn upsert(
    State(s): State<AppState>,
    owner: crate::auth::Owner,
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
    if !https_or_empty(&input.hero_image) || input.links.iter().any(|l| !https_or_empty(l)) {
        return Err(ApiError::bad("Images and links must be https URLs"));
    }
    if kind == "inspired" && (!input.hero_image.is_empty() || !input.links.is_empty()) {
        return Err(ApiError::bad("Inspired collections cannot use artist images or links; mark the page official if you have permission"));
    }
    let palette: Vec<String> = input.palette.into_iter().filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|h| h.is_ascii_hexdigit())).take(4).collect();
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM artists WHERE slug=$1").bind(&slug).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO artists(slug,name,kind,tagline,bio,genres,palette,hero_image,links,pack_ids,signature_ids,published,sort_order,updated_at)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)")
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
        .execute(&mut *tx)
        .await?;
    crate::metadata::audit_tx(&mut tx, &owner.0.sub, "artist.save", &slug, json!({}), json!({"kind":kind}), "Owner artist page").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true,"slug":slug})))
}

/// `DELETE /v1/admin/artists/{slug}` (owner).
pub async fn remove(State(s): State<AppState>, owner: crate::auth::Owner, Path(slug): Path<String>) -> ApiResult<Json<Value>> {
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM artists WHERE slug=$1").bind(&slug).execute(&mut *tx).await?;
    crate::metadata::audit_tx(&mut tx, &owner.0.sub, "artist.delete", &slug, json!({}), json!({}), "Owner artist page").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{Claims, Owner};

    fn owner() -> Owner {
        Owner(Claims { sub: "owner".into(), exp: u64::MAX, iss: String::new(), email: String::new(), aal: "aal1".into(), role: String::new() })
    }

    fn input(kind: &str, hero: &str, published: bool) -> ArtistInput {
        ArtistInput {
            name: "Melodic Bass".into(), kind: kind.into(), tagline: "Soaring future bass".into(), bio: "bio".into(),
            genres: vec!["Future Bass".into()], palette: vec!["#7c6bff".into(), "nothex".into()], hero_image: hero.into(),
            links: vec![], pack_ids: vec![], signature_ids: vec![], published, sort_order: 0,
        }
    }

    #[tokio::test]
    async fn inspired_collections_cannot_carry_artist_images_and_drafts_stay_hidden() {
        let (_dir, s) = crate::security_tests::setup().await;
        let err = upsert(State(s.clone()), owner(), Path("melodic".into()), Json(input("inspired", "https://x/y.jpg", true))).await.unwrap_err();
        assert_eq!(err.0, axum::http::StatusCode::BAD_REQUEST);
        let _ = upsert(State(s.clone()), owner(), Path("melodic".into()), Json(input("inspired", "", false))).await.unwrap();
        assert!(list(State(s.clone())).await.unwrap().0["artists"].as_array().unwrap().is_empty(), "drafts are not public");
        let _ = upsert(State(s.clone()), owner(), Path("melodic".into()), Json(input("inspired", "", true))).await.unwrap();
        let page = detail(State(s.clone()), Path("melodic".into())).await.unwrap().0;
        assert_eq!(page["palette"], json!(["#7c6bff"]), "invalid colours dropped");
        assert_eq!(page["heroImage"], "");
        assert_eq!(page["bio"], "", "inspired pages never show an artist bio");
    }

    #[tokio::test]
    async fn official_pages_keep_approved_media() {
        let (_dir, s) = crate::security_tests::setup().await;
        let _ = upsert(State(s.clone()), owner(), Path("official-x".into()), Json(input("official", "https://cdn.example/x.jpg", true))).await.unwrap();
        let page = detail(State(s.clone()), Path("official-x".into())).await.unwrap().0;
        assert_eq!(page["heroImage"], "https://cdn.example/x.jpg");
        assert_eq!(page["bio"], "bio");
        assert!(upsert(State(s), owner(), Path("Bad Slug".into()), Json(input("official", "", true))).await.is_err());
    }
}
