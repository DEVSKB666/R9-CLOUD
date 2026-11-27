//! Keep one copy of a sound when the same pack exists in a Drive folder both as
//! ZIP archives and as extracted files (owners often upload both).
//!
//! Identity of a copy: same watched root + same filename (case-insensitive) +
//! same byte size. Extracted (loose) files win: they stream directly with no
//! inflate. Duplicates never become a second pack or a second sound.
use crate::AppState;
use anyhow::Result;
use sqlx::Row;
use std::collections::HashSet;

fn key(filename: &str, bytes: u64) -> (String, u64) {
    (filename.to_lowercase(), bytes)
}

/// Loose (non-archive) published sounds in `root`, as (filename, size) keys.
async fn loose_keys(s: &AppState, root: &str) -> Result<HashSet<(String, u64)>> {
    let rows = sqlx::query(
        "SELECT x.filename,x.bytes FROM samples x JOIN asset_registry a ON a.id=x.id
         WHERE a.root_id=$1 AND a.logical_key LIKE 'drive:%' AND x.status='published'",
    )
    .bind(root)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .iter()
        .map(|r| key(&r.get::<String, _>("filename"), r.get::<i64, _>("bytes").max(0) as u64))
        .collect())
}

/// Drop archive members that duplicate already-extracted files in the same root.
/// Returns the items to publish and how many were skipped.
pub(crate) async fn drop_extracted_duplicates(
    s: &AppState,
    root: &str,
    items: Vec<crate::catalog_ingest::Item>,
) -> Result<(Vec<crate::catalog_ingest::Item>, usize)> {
    let loose = loose_keys(s, root).await?;
    if loose.is_empty() {
        return Ok((items, 0));
    }
    let before = items.len();
    let kept: Vec<_> = items
        .into_iter()
        .filter(|item| !loose.contains(&key(&item.0.filename, item.0.bytes)))
        .collect();
    let skipped = before - kept.len();
    if skipped > 0 {
        tracing::info!(root, skipped, "Skipped ZIP members already present as extracted files");
    }
    Ok((kept, skipped))
}

/// Reverse order (ZIP imported first, extracted folder added later): retire the
/// archive copies that now have an extracted twin. Returns retired sample ids.
pub(crate) async fn retire_archive_twins(s: &AppState) -> Result<Vec<String>> {
    let twins: Vec<String> = sqlx::query_scalar(
        "SELECT z.id FROM samples z JOIN asset_registry za ON za.id=z.id
         WHERE z.status='published' AND za.logical_key LIKE 'zip:%'
         AND EXISTS (SELECT 1 FROM samples l JOIN asset_registry la ON la.id=l.id
                     WHERE la.root_id=za.root_id AND la.logical_key LIKE 'drive:%' AND l.status='published'
                     AND lower(l.filename)=lower(z.filename) AND l.bytes=z.bytes)
         LIMIT 500",
    )
    .fetch_all(&s.db)
    .await?;
    if twins.is_empty() {
        return Ok(twins);
    }
    let mut tx = s.db.begin().await?;
    for id in &twins {
        sqlx::query("UPDATE samples SET status='duplicate' WHERE id=$1 AND status='published'")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        crate::sources::event_tx(&mut tx, id, "remove").await?;
    }
    tx.commit().await?;
    tracing::info!(retired = twins.len(), "Retired ZIP copies that have extracted twins");
    Ok(twins)
}

/// Background pass, every few minutes, in the import worker.
/// Background job kinds keyed by sample, with their terminal state.
const SAMPLE_JOBS: &[(&str, &str)] = &[("derive-v1", "done"), ("preview", "complete"), ("waveform", "complete"), ("waveform-envelope", "complete")];

/// The sample a job is for: the payload is either the sample id or `{"id": …}`.
fn job_sample(payload: &str) -> String {
    serde_json::from_str::<serde_json::Value>(payload)
        .ok()
        .and_then(|v| v.get("id").and_then(|id| id.as_str()).map(str::to_owned))
        .unwrap_or_else(|| payload.to_owned())
}

/// Close pending jobs whose sound was deleted or retired (duplicate, unpublished):
/// they can never run, yet they kept the admin queues "busy" forever. Returns how
/// many were closed.
pub async fn prune_orphan_jobs(s: &AppState) -> Result<u64> {
    let mut closed = 0;
    for (kind, terminal) in SAMPLE_JOBS {
        let rows = sqlx::query("SELECT id,payload FROM source_jobs WHERE kind=$1 AND state IN ('queued','retry','running')")
            .bind(*kind)
            .fetch_all(&s.db)
            .await?;
        let jobs: Vec<(String, String)> = rows.iter().map(|r| (r.get::<String, _>("id"), job_sample(&r.get::<String, _>("payload")))).collect();
        let mut published = std::collections::HashSet::new();
        for chunk in jobs.chunks(500) {
            let placeholders: Vec<String> = (1..=chunk.len()).map(|i| format!("${i}")).collect();
            let sql = format!("SELECT id FROM samples WHERE status='published' AND id IN ({})", placeholders.join(","));
            let mut q = sqlx::query(&sql);
            for (_, sample) in chunk {
                q = q.bind(sample);
            }
            for r in q.fetch_all(&s.db).await? {
                published.insert(r.get::<String, _>("id"));
            }
        }
        let orphans: Vec<&String> = jobs.iter().filter(|(_, sample)| !published.contains(sample)).map(|(id, _)| id).collect();
        for chunk in orphans.chunks(500) {
            let placeholders: Vec<String> = (3..chunk.len() + 3).map(|i| format!("${i}")).collect();
            let sql = format!(
                "UPDATE source_jobs SET state=$1,error=$2 WHERE state IN ('queued','retry','running') AND id IN ({})",
                placeholders.join(",")
            );
            let mut q = sqlx::query(&sql).bind(*terminal).bind("Skipped: the sound was removed or merged as a duplicate");
            for id in chunk {
                q = q.bind(*id);
            }
            closed += q.execute(&s.db).await?.rows_affected();
        }
    }
    // Legacy waveform kinds: no worker serves them any more (waveform-v3 and the
    // v4 previews replaced them), so pending ones would wait forever.
    closed += sqlx::query(
        "UPDATE source_jobs SET state='complete',error='Superseded by waveform-v3' WHERE kind IN ('waveform','waveform-envelope') AND state IN ('queued','retry','running')",
    )
    .execute(&s.db)
    .await?
    .rows_affected();
    if closed > 0 {
        tracing::info!(closed, "Closed jobs for removed sounds and retired job kinds");
    }
    Ok(closed)
}

pub fn start(s: AppState) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = retire_archive_twins(&s).await {
                tracing::warn!(%error, "Duplicate pass deferred");
            }
            if let Err(error) = prune_orphan_jobs(&s).await {
                tracing::warn!(%error, "Orphan job pass deferred");
            }
            tokio::time::sleep(std::time::Duration::from_secs(300)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_ignore_filename_case_but_not_size() {
        assert_eq!(key("Kick 01.WAV", 10), key("kick 01.wav", 10));
        assert_ne!(key("Kick 01.wav", 10), key("Kick 01.wav", 11));
    }

    async fn sample(s: &AppState, id: &str, pack: &str, key: &str, filename: &str, bytes: i64) {
        sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,$1,'published',0) ON CONFLICT(id) DO NOTHING")
            .bind(pack).execute(&s.db).await.unwrap();
        sqlx::query("INSERT INTO samples(id,pack_id,name,filename,bytes,status,created_at) VALUES($1,$2,$3,$3,$4,'published',0)")
            .bind(id).bind(pack).bind(filename).bind(bytes).execute(&s.db).await.unwrap();
        sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,root_id,created_at) VALUES($1,'audio',$2,$3,'root-1',0)")
            .bind(id).bind(key).bind(pack).execute(&s.db).await.unwrap();
    }

    #[tokio::test]
    async fn jobs_for_removed_or_duplicate_sounds_are_closed() {
        let (_dir, s) = crate::security_tests::setup().await;
        sample(&s, "live", "p", "k1", "Kick.wav", 10).await;
        sample(&s, "dupe", "p", "k2", "Kick2.wav", 10).await;
        sqlx::query("UPDATE samples SET status='duplicate' WHERE id='dupe'").execute(&s.db).await.unwrap();
        for (id, kind, payload) in [
            ("derive-v1:live:v", "derive-v1", "live"),
            ("derive-v1:dupe:v", "derive-v1", "dupe"),
            ("derive-v1:gone:v", "derive-v1", "gone"),
            ("preview-v4:gone:v", "preview", r#"{"id":"gone"}"#),
            ("preview-v4:live:v", "preview", r#"{"id":"live"}"#),
            ("waveform-v2:dupe:", "waveform", "dupe"),
            ("waveform-v2:live:", "waveform", "live"),
        ] {
            sqlx::query("INSERT INTO source_jobs(id,kind,payload) VALUES($1,$2,$3)").bind(id).bind(kind).bind(payload).execute(&s.db).await.unwrap();
        }
        assert_eq!(prune_orphan_jobs(&s).await.unwrap(), 5);
        let state = |id: &'static str| {
            let db = s.db.clone();
            async move { sqlx::query_scalar::<_, String>("SELECT state FROM source_jobs WHERE id=$1").bind(id).fetch_one(&db).await.unwrap() }
        };
        assert_eq!(state("derive-v1:live:v").await, "queued", "live sounds keep their jobs");
        assert_eq!(state("preview-v4:live:v").await, "queued");
        assert_eq!(state("derive-v1:dupe:v").await, "done");
        assert_eq!(state("derive-v1:gone:v").await, "done");
        assert_eq!(state("preview-v4:gone:v").await, "complete");
        assert_eq!(state("waveform-v2:dupe:").await, "complete");
        assert_eq!(state("waveform-v2:live:").await, "complete", "retired job kind: no worker serves it");
        assert_eq!(prune_orphan_jobs(&s).await.unwrap(), 0, "idempotent");
    }

    #[tokio::test]
    async fn zip_copies_of_extracted_files_are_retired_but_unique_zip_sounds_stay() {
        let (_dir, s) = crate::security_tests::setup().await;
        sample(&s, "loose-kick", "folder-pack", "drive:root-1:f1", "Kick 01.wav", 1000).await;
        sample(&s, "zip-kick", "zip-pack", "zip:root-1:z1:Kit/kick 01.WAV", "kick 01.WAV", 1000).await;
        sample(&s, "zip-snare-other-size", "zip-pack", "zip:root-1:z1:Kit/Snare.wav", "Snare.wav", 2000).await;
        sample(&s, "loose-snare", "folder-pack", "drive:root-1:f2", "Snare.wav", 1999).await;
        let retired = retire_archive_twins(&s).await.unwrap();
        assert_eq!(retired, vec!["zip-kick".to_owned()]);
        let status = |id: &'static str| {
            let db = s.db.clone();
            async move { sqlx::query_scalar::<_, String>("SELECT status FROM samples WHERE id=$1").bind(id).fetch_one(&db).await.unwrap() }
        };
        assert_eq!(status("zip-kick").await, "duplicate");
        assert_eq!(status("zip-snare-other-size").await, "published");
        assert_eq!(status("loose-kick").await, "published");
        assert!(retire_archive_twins(&s).await.unwrap().is_empty(), "idempotent");
    }
}
