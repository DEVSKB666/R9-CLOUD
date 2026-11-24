//! Rebuild the server-side projection from an isolated copy of the Drive index.
use crate::{catalog_ingest::Item, AppState};
use anyhow::{ensure, Context, Result};
use samplevault_library::{
    archive::{safe_member_path, ArchiveEntry},
    cloud::{content_version, DriveFile},
    Sample,
};
use serde_json::{json, Value};
use sqlx::Row;
use std::collections::{BTreeMap, HashMap, HashSet};

const RECOVERED: &str = "owner-catalog-recovered-v1";

#[derive(Default)]
struct Candidate {
    root: String,
    file: String,
    payload: String,
    identity: String,
}

fn archive_key(root: &str, archive: &str, version: &str) -> String {
    format!("{root}:{archive}:{version}")
}

pub async fn rebuild(s: &AppState) -> Result<Value> {
    ensure!(
        s.config.owner_pilot && s.config.vps_auth.is_some(),
        "Recovery requires the isolated VPS owner pilot"
    );
    let catalog = &s.sources.catalog;
    let roots = catalog
        .roots()?
        .into_iter()
        .filter(|root| root.enabled)
        .map(|root| (root.id.clone(), root))
        .collect::<HashMap<_, _>>();
    ensure!(
        !roots.is_empty(),
        "The snapshot contains no active Drive sources"
    );

    if let Some(report) = catalog.library.get_value(RECOVERED)? {
        return Ok(serde_json::from_str(&report)?);
    }
    let (rows, mut candidates, locations, archives) = {
        let db = catalog.library.connect()?;
        let mut query = db.prepare("SELECT id,payload FROM samples WHERE json_extract(payload,'$.source')='cloud' ORDER BY id")?;
        let rows = query
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut query = db.prepare(
            "SELECT sample_id,root_id,file_id,payload,pack_id FROM drive_nodes n JOIN drive_watches w ON n.root_id=w.id
             WHERE n.removed=0 AND w.removed=0 AND w.enabled=1 AND n.sample_id IS NOT NULL
             ORDER BY w.is_primary DESC,w.id,n.file_id",
        )?;
        let mut entries = query.query([])?;
        let mut candidates = HashMap::new();
        while let Some(row) = entries.next()? {
            candidates
                .entry(row.get::<_, String>(0)?)
                .or_insert(Candidate {
                    root: row.get(1)?,
                    file: row.get(2)?,
                    payload: row.get(3)?,
                    identity: row.get(4)?,
                });
        }
        let mut query = db
            .prepare("SELECT substr(key,14),value FROM settings WHERE key GLOB 'zip-location:*'")?;
        let locations = query
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        let mut query = db.prepare(
            "SELECT root_id,file_id,payload FROM drive_nodes n JOIN drive_watches w ON n.root_id=w.id
             WHERE n.removed=0 AND w.removed=0 AND w.enabled=1
             AND n.sample_id IS NULL AND lower(json_extract(n.payload,'$.name')) LIKE '%.zip'
             ORDER BY w.is_primary DESC,w.id",
        )?;
        let mut entries = query.query([])?;
        let mut archives = HashMap::new();
        while let Some(row) = entries.next()? {
            let payload: String = row.get(2)?;
            let file: DriveFile = serde_json::from_str(&payload)?;
            archives
                .entry((row.get::<_, String>(1)?, content_version(&file)))
                .or_insert(row.get::<_, String>(0)?);
        }
        (rows, candidates, locations, archives)
    };
    let snapshot_count = rows.len();
    let mut batches: BTreeMap<String, Vec<Item>> = BTreeMap::new();
    let mut zip_counts = HashMap::<String, u64>::new();
    let mut cloud = 0usize;
    let mut zip = 0usize;
    let mut omitted = Vec::new();
    let mut published_ids = HashSet::new();
    for (id, payload) in rows {
        let mut sample: Sample =
            serde_json::from_str(&payload).context("Unreadable sample snapshot")?;
        ensure!(sample.id == id, "Sample ID disagrees with snapshot");
        if !samplevault_library::cloud::valid_sha(&id)
            || samplevault_library::audio::validate_audio_extension(std::path::Path::new(
                &sample.filename,
            ))
            .is_err()
        {
            omitted.push((id, "unsupported_sample"));
            continue;
        }
        if sample.cloud_state == "removed"
            || serde_json::from_str::<Value>(&payload)?["ownerHidden"] == 1
        {
            omitted.push((id, "hidden_or_removed"));
            continue;
        }
        // Existing artwork IDs may point to storage outside this database. The
        // Drive reconciliation will repopulate proven cover links independently.
        sample.cover_asset_id = None;
        sample.ready = false;
        sample.local_available = false;
        let (root, file, payload, identity) = if let Some(candidate) = candidates.remove(&id) {
            let file: Value = serde_json::from_str(&candidate.payload)?;
            if file["trashed"] == true || file["id"] != candidate.file {
                omitted.push((id, "invalid_drive_reference"));
                continue;
            }
            cloud += 1;
            (candidate.root, candidate.file, file, candidate.identity)
        } else if let Some(location) = locations.get(&id) {
            let payload: Value = serde_json::from_str(location)?;
            let Some(archive) = payload["archive"].as_str() else {
                omitted.push((id, "missing_archive"));
                continue;
            };
            let Some(version) = payload["archiveVersion"].as_str() else {
                omitted.push((id, "missing_archive_version"));
                continue;
            };
            let Some(root) = archives.get(&(archive.to_owned(), version.to_owned())) else {
                omitted.push((id, "archive_missing_or_changed"));
                continue;
            };
            let manifest = serde_json::from_value::<ArchiveEntry>(payload["manifest"].clone());
            if !manifest.is_ok_and(|entry| {
                safe_member_path(&entry.path)
                    && payload["entry"] == entry.path
                    && entry.bytes == sample.bytes
            }) {
                omitted.push((id, "archive_needs_reindex"));
                continue;
            }
            *zip_counts
                .entry(archive_key(root, archive, version))
                .or_default() += 1;
            zip += 1;
            (
                root.clone(),
                archive.to_owned(),
                payload,
                sample.pack_id.clone(),
            )
        } else {
            omitted.push((id, "missing_drive_reference"));
            continue;
        };
        ensure!(
            roots.contains_key(&root) && !identity.is_empty(),
            "Invalid sample pack reference"
        );
        published_ids.insert(id);
        batches
            .entry(root)
            .or_default()
            .push((sample, payload, identity, file));
    }
    ensure!(
        !published_ids.is_empty(),
        "No recoverable samples in this snapshot"
    );
    for (root, batch) in &batches {
        for items in batch.chunks(128) {
            catalog.library.ensure_space(&s.config.cloud_data_dir, 0)?;
            s.sources.publish_batch(s, &roots[root], items).await?;
        }
    }
    // Count the committed projection before preserving acknowledgements.
    let committed = sqlx::query(
        "SELECT s.id FROM samples s JOIN source_assets a ON a.sample_id=s.id
         JOIN asset_registry r ON r.id=s.id JOIN packs p ON p.id=s.pack_id
         WHERE s.status='published' AND p.status='published'",
    )
    .fetch_all(&s.db)
    .await?
    .into_iter()
    .map(|row| row.get::<String, _>("id"))
    .collect::<HashSet<_>>();
    ensure!(
        published_ids.is_subset(&committed),
        "Some rebuilt samples have not been committed"
    );

    let mut db = catalog.library.connect()?;
    let tx = db.transaction()?;
    let zip_done = {
        let mut query =
            tx.prepare("SELECT key FROM settings WHERE key GLOB 'zip-v8:*' AND value='complete'")?;
        let keys = query
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        keys
    };
    for key in zip_done {
        let Some(suffix) = key.strip_prefix("zip-v8:") else {
            continue;
        };
        let progress: Option<String> = rusqlite::OptionalExtension::optional(tx.query_row(
            "SELECT value FROM settings WHERE key=?1",
            [format!("zip-progress-v1:{suffix}")],
            |row| row.get(0),
        ))?;
        let proof = progress.and_then(|value| serde_json::from_str::<Value>(&value).ok());
        let keep = proof.is_some_and(|value| {
            value["total"].as_u64() == zip_counts.get(suffix).copied()
                && value["total"] == value["completed"]
        }) && zip_counts.contains_key(suffix);
        if !keep {
            tx.execute("DELETE FROM settings WHERE key=?1", [&key])?;
        }
    }
    // A fresh metadata scan reacquires Drive cursors in the new database. Proven
    // ZIP entries remain available without downloading any original bytes.
    for root in roots.keys() {
        tx.execute("DELETE FROM drive_scan_runs WHERE root_id=?1", [root])?;
        tx.execute("DELETE FROM drive_scan_pages WHERE root_id=?1", [root])?;
        tx.execute(
            "UPDATE drive_watches SET initialized=0,last_scan=0,error=NULL WHERE id=?1",
            [root],
        )?;
    }
    let report = json!({
        "snapshotSamples": snapshot_count, "recoveredFromDrive": cloud, "recoveredFromZip": zip,
        "recoveredTotal": published_ids.len(), "activeSources": roots.len(),
        "excluded": omitted.len(), "exceptions": omitted,
    });
    tx.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2)",
        rusqlite::params![RECOVERED, report.to_string()],
    )?;
    tx.commit()?;
    Ok(report)
}
