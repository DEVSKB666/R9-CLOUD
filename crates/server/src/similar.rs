//! "Find similar sounds": fingerprints stored per sample and an in-memory cosine
//! index (≈ 21k × 68 floats today, a few MB) refreshed every minute.
use crate::{error::{ApiError, ApiResult}, AppState};
use anyhow::Result;
use axum::{
    extract::{Path, Query, State},
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use samplevault_library::fingerprint::{similarity, Fingerprint};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::sync::{Arc, OnceLock, RwLock};

pub const JOB: &str = "features-v1";

pub fn encode_embedding(v: &[f32]) -> String {
    STANDARD.encode(v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>())
}

pub fn decode_embedding(s: &str) -> Option<Vec<f32>> {
    let bytes = STANDARD.decode(s).ok()?;
    (bytes.len() % 4 == 0).then(|| bytes.chunks(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

/// Store a fingerprint (idempotent per sample).
pub async fn store<'e, E>(db: E, sample: &str, version: &str, fp: &Fingerprint) -> Result<()>
where
    E: sqlx::Executor<'e, Database = sqlx::Any>,
{
    // The Any driver cannot bind NULL floats/strings for Postgres: use NULL literals instead.
    let bpm = fp.bpm.filter(|v| v.is_finite());
    let sql = format!(
        "INSERT INTO sound_features(sample_id,version,bpm,audio_key,kind,character,embedding,created_at)
         VALUES($1,$2,{},{},$3,$4,$5,$6)
         ON CONFLICT(sample_id) DO UPDATE SET version=excluded.version,bpm=excluded.bpm,audio_key=excluded.audio_key,
         kind=excluded.kind,character=excluded.character,embedding=excluded.embedding,created_at=excluded.created_at",
        bpm.map_or("NULL".to_owned(), |v| format!("{v:.3}")),
        fp.key.as_deref().filter(|k| k.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '#'))
            .map_or("NULL".to_owned(), |k| format!("'{k}'")),
    );
    sqlx::query(&sql)
        .bind(sample)
        .bind(version)
        .bind(&fp.kind)
        .bind(serde_json::to_string(&fp.character)?)
        .bind(encode_embedding(&fp.embedding))
        .bind(crate::routes::now())
        .execute(db)
        .await?;
    Ok(())
}

#[derive(Clone)]
struct Entry {
    id: String,
    pack: String,
    kind: String,
    bpm: Option<f64>,
    key: Option<String>,
    embedding: Vec<f32>,
}

fn index() -> &'static RwLock<Arc<Vec<Entry>>> {
    static INDEX: OnceLock<RwLock<Arc<Vec<Entry>>>> = OnceLock::new();
    INDEX.get_or_init(|| RwLock::new(Arc::new(Vec::new())))
}

/// Reload the index from the database (published samples only).
pub async fn reload(s: &AppState) -> Result<usize> {
    let rows = sqlx::query("SELECT f.sample_id,x.pack_id,f.kind,f.bpm,f.audio_key,f.embedding FROM sound_features f
        JOIN samples x ON x.id=f.sample_id WHERE x.status='published'")
        .fetch_all(&s.db)
        .await?;
    let entries: Vec<Entry> = rows
        .iter()
        .filter_map(|r| {
            Some(Entry {
                id: r.get("sample_id"),
                pack: r.try_get::<Option<String>, _>("pack_id").ok().flatten().unwrap_or_default(),
                kind: r.get("kind"),
                bpm: r.try_get::<Option<f64>, _>("bpm").ok().flatten(),
                key: r.try_get::<Option<String>, _>("audio_key").ok().flatten(),
                embedding: decode_embedding(&r.get::<String, _>("embedding"))?,
            })
        })
        .collect();
    let count = entries.len();
    *index().write().unwrap_or_else(|e| e.into_inner()) = Arc::new(entries);
    Ok(count)
}

pub fn start(s: AppState) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = reload(&s).await {
                tracing::warn!(%error, "Similarity index reload deferred");
            }
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        }
    });
}

/// Camelot-compatible keys: same key, relative major/minor, and ±1 fifth.
pub fn compatible_keys(key: &str) -> Vec<String> {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let mut parts = key.split_whitespace();
    let (Some(note), Some(mode)) = (parts.next(), parts.next()) else { return vec![key.to_owned()] };
    let Some(i) = NAMES.iter().position(|n| *n == note) else { return vec![key.to_owned()] };
    let at = |offset: i32, mode: &str| format!("{} {mode}", NAMES[((i as i32 + offset).rem_euclid(12)) as usize]);
    match mode {
        "major" => vec![at(0, "major"), at(7, "major"), at(5, "major"), at(-3, "minor")],
        _ => vec![at(0, "minor"), at(7, "minor"), at(5, "minor"), at(3, "major")],
    }
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct SimilarQuery {
    limit: Option<usize>,
    same_kind: Option<bool>,
    compatible_key: Option<bool>,
    bpm_tolerance: Option<f64>,
}

/// Rank `entries` by similarity to `target` with optional filters.
fn rank(entries: &[Entry], target: &Entry, q: &SimilarQuery) -> Vec<(String, f32)> {
    let keys = q.compatible_key.unwrap_or(false).then(|| target.key.as_deref().map(compatible_keys)).flatten();
    let mut scored: Vec<(String, f32)> = entries
        .iter()
        .filter(|e| e.id != target.id)
        .filter(|e| !q.same_kind.unwrap_or(true) || e.kind == target.kind)
        .filter(|e| keys.as_ref().is_none_or(|k| e.key.as_ref().is_some_and(|key| k.contains(key))))
        .filter(|e| match (q.bpm_tolerance, target.bpm, e.bpm) {
            (Some(tol), Some(a), Some(b)) => (a - b).abs() <= tol || (a - b * 2.0).abs() <= tol || (a * 2.0 - b).abs() <= tol,
            (Some(_), Some(_), None) => false,
            _ => true,
        })
        .map(|e| (e.id.clone(), similarity(&target.embedding, &e.embedding)))
        .collect();
    let limit = q.limit.unwrap_or(24).clamp(1, 100);
    if scored.len() > limit {
        scored.select_nth_unstable_by(limit, |a, b| b.1.total_cmp(&a.1));
        scored.truncate(limit);
    }
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored
}

/// Unit-length mean of the given embeddings.
fn centroid<'a>(vectors: impl Iterator<Item = &'a [f32]>) -> Option<Vec<f32>> {
    let mut sum: Vec<f32> = Vec::new();
    for v in vectors {
        if sum.is_empty() {
            sum = vec![0.0; v.len()];
        }
        if v.len() == sum.len() {
            sum.iter_mut().zip(v).for_each(|(s, x)| *s += x);
        }
    }
    let norm = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
    (norm > 0.0).then(|| sum.into_iter().map(|x| x / norm).collect())
}

/// Packs whose sounds are closest to a style, given as reference sounds (or, when
/// none are set, the sounds of reference packs).
///
/// Measured on the production catalog (4 artist pages, 28 reference sounds; does the
/// pack a reference came from rank in the top 5, references excluded): raw cosine
/// of the mean embedding scored 3/16; centring the embeddings on the catalog mean
/// (removing the component every sound shares) and scoring each pack by its 5 best
/// sounds scored 7/16, the best of the variants tried. The reference sounds
/// themselves never count. `exclude` packs and packs with fewer than 3 analysed
/// sounds are skipped. Returns `(pack, relative rank 0..1 (1 = best of all packs),
/// analysed sounds)`; the rank is shown instead of a raw cosine, which sits at
/// 0.85-0.97 for almost every tonal pack and would overstate the match.
fn packs_like_in(entries: &[Entry], references: &[String], reference_packs: &[String], exclude: &[String], limit: usize) -> Vec<(String, f32, usize)> {
    let Some(dim) = entries.first().map(|e| e.embedding.len()) else { return Vec::new() };
    let mut mean = vec![0.0f32; dim];
    for e in entries.iter().filter(|e| e.embedding.len() == dim) {
        mean.iter_mut().zip(&e.embedding).for_each(|(m, x)| *m += x);
    }
    mean.iter_mut().for_each(|m| *m /= entries.len() as f32);
    let centred = |v: &[f32]| -> Vec<f32> {
        let c: Vec<f32> = v.iter().zip(&mean).map(|(x, m)| x - m).collect();
        let n = c.iter().map(|x| x * x).sum::<f32>().sqrt();
        if n > 0.0 { c.into_iter().map(|x| x / n).collect() } else { c }
    };
    let is_reference = |e: &Entry| if references.is_empty() { reference_packs.contains(&e.pack) } else { references.contains(&e.id) };
    let refs: Vec<Vec<f32>> = entries.iter().filter(|e| e.embedding.len() == dim && is_reference(e)).map(|e| centred(&e.embedding)).collect();
    let Some(style) = centroid(refs.iter().map(Vec::as_slice)) else { return Vec::new() };
    let mut by_pack: std::collections::HashMap<&str, Vec<f32>> = std::collections::HashMap::new();
    for e in entries.iter().filter(|e| e.embedding.len() == dim) {
        if !e.pack.is_empty() && !exclude.contains(&e.pack) && !(!references.is_empty() && references.contains(&e.id)) {
            by_pack.entry(e.pack.as_str()).or_default().push(similarity(&style, &centred(&e.embedding)));
        }
    }
    let mut ranked: Vec<(String, f32, usize)> = by_pack
        .into_iter()
        .filter(|(_, scores)| scores.len() >= 3)
        .map(|(pack, mut scores)| {
            scores.sort_by(|a, b| b.total_cmp(a));
            let top = scores.len().min(5);
            (pack.to_owned(), scores[..top].iter().sum::<f32>() / top as f32, scores.len())
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let total = ranked.len().max(1) as f32;
    for (i, r) in ranked.iter_mut().enumerate() {
        r.1 = 1.0 - i as f32 / total;
    }
    ranked.truncate(limit);
    ranked
}

pub fn packs_like(references: &[String], reference_packs: &[String], exclude: &[String], limit: usize) -> Vec<(String, f32, usize)> {
    let entries = index().read().unwrap_or_else(|e| e.into_inner()).clone();
    packs_like_in(&entries, references, reference_packs, exclude, limit)
}

/// `GET /v1/sounds/{id}/similar`: most similar published sounds with match %.
pub async fn similar(
    State(_s): State<AppState>,
    _user: crate::auth::User,
    Path(id): Path<String>,
    Query(q): Query<SimilarQuery>,
) -> ApiResult<Json<Value>> {
    let entries = index().read().unwrap_or_else(|e| e.into_inner()).clone();
    let Some(target) = entries.iter().find(|e| e.id == id).cloned() else {
        return Ok(Json(json!({"status":"pending","results":[]})));
    };
    let results: Vec<Value> = rank(&entries, &target, &q)
        .into_iter()
        .map(|(id, score)| json!({"id": id, "match": ((score.clamp(0.0, 1.0)) * 100.0).round()}))
        .collect();
    if results.is_empty() && entries.len() < 2 {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({"status":"ready","kind":target.kind,"key":target.key,"bpm":target.bpm,"results":results})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_are_ranked_against_the_style_without_counting_the_references() {
        let e = |id: &str, pack: &str, v: [f32; 2]| {
            let mut x = entry(id, "loop", None, None, v);
            x.pack = pack.into();
            x
        };
        // Catalog mean is around the diagonal; "close" sits on the style side of it.
        let entries = vec![
            e("ref", "own", [1.0, 0.0]),
            e("c1", "close", [0.95, 0.1]), e("c2", "close", [0.9, 0.2]), e("c3", "close", [0.97, 0.05]),
            e("f1", "far", [0.0, 1.0]), e("f2", "far", [0.1, 1.0]), e("f3", "far", [0.05, 1.0]),
            e("g1", "other", [0.0, 1.0]), e("g2", "other", [0.2, 1.0]), e("g3", "other", [0.1, 1.0]),
            e("t1", "tiny", [1.0, 0.0]), e("t2", "tiny", [1.0, 0.0]),
        ];
        let ranked = packs_like_in(&entries, &["ref".into()], &[], &["own".into()], 10);
        assert_eq!(ranked[0].0, "close", "{ranked:?}");
        assert_eq!(ranked[0].1, 1.0, "best pack gets the top relative rank");
        assert!(ranked.iter().all(|r| r.0 != "tiny" && r.0 != "own"), "tiny and excluded packs skipped");
        assert!(ranked.windows(2).all(|w| w[0].1 > w[1].1));
        let by_packs = packs_like_in(&entries, &[], &["own".into()], &["own".into()], 1);
        assert_eq!(by_packs[0].0, "close", "reference packs work when no sounds are picked");
        assert!(packs_like_in(&entries, &["missing".into()], &[], &[], 5).is_empty());
    }

    fn entry(id: &str, kind: &str, key: Option<&str>, bpm: Option<f64>, v: [f32; 2]) -> Entry {
        let n = (v[0] * v[0] + v[1] * v[1]).sqrt();
        Entry { id: id.into(), pack: String::new(), kind: kind.into(), key: key.map(Into::into), bpm, embedding: vec![v[0] / n, v[1] / n] }
    }

    #[test]
    fn embeddings_round_trip() {
        let v = vec![0.25f32, -1.5, 3.0];
        assert_eq!(decode_embedding(&encode_embedding(&v)).unwrap(), v);
    }

    #[test]
    fn camelot_neighbours() {
        let k = compatible_keys("A minor");
        assert!(k.contains(&"A minor".to_owned()) && k.contains(&"C major".to_owned()) && k.contains(&"E minor".to_owned()));
    }

    #[test]
    fn ranks_by_similarity_and_applies_filters() {
        let entries = vec![
            entry("t", "loop", Some("A minor"), Some(140.0), [1.0, 0.0]),
            entry("close", "loop", Some("C major"), Some(70.0), [0.95, 0.1]),
            entry("far", "loop", Some("A minor"), Some(140.0), [0.0, 1.0]),
            entry("shot", "one-shot", Some("A minor"), None, [1.0, 0.01]),
            entry("wrongkey", "loop", Some("F# major"), Some(140.0), [0.99, 0.05]),
        ];
        let target = entries[0].clone();
        let all = rank(&entries, &target, &SimilarQuery::default());
        assert_eq!(all.first().map(|r| r.0.as_str()), Some("wrongkey"));
        assert!(all.iter().all(|r| r.0 != "shot"), "same kind by default");
        let key = rank(&entries, &target, &SimilarQuery { compatible_key: Some(true), ..Default::default() });
        assert_eq!(key.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["close", "far"]);
        let tempo = rank(&entries, &target, &SimilarQuery { bpm_tolerance: Some(2.0), ..Default::default() });
        assert!(tempo.iter().any(|r| r.0 == "close"), "half-time 70 BPM matches 140");
    }
}
