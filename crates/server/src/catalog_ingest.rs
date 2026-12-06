//! Publish new metadata in bounded SQL batches; audio analysis is a separate queue.
use crate::{sources::Sources, AppState};
use anyhow::Result;
use samplevault_library::{cloud::{WatchRoot,DriveFile,content_version}, Sample};
use serde_json::{json, Value};
use sqlx::{Any, QueryBuilder, Row};
use sha2::Digest;
use std::collections::{BTreeMap, HashSet};
pub(crate) type Item = (Sample, Value, String, String);
async fn ids(s: &AppState, sql: &str, values: &[String]) -> Result<HashSet<String>> {
    if values.is_empty() {
        return Ok(HashSet::new());
    }
    let mut q = QueryBuilder::<Any>::new(sql);
    let mut sep = q.separated(",");
    for v in values {
        sep.push_bind(v);
    }
    q.push(")");
    Ok(fetch_batch(&mut q, &s.db)
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect())
}
impl Sources {
    pub(crate) async fn publish_batch(
        &self,
        s: &AppState,
        root: &WatchRoot,
        items: &[Item],
    ) -> Result<()> {
        for batch in items.chunks(128) {
            let asset_ids = batch.iter().map(|i| i.0.id.clone()).collect::<Vec<_>>();
            let files = batch.iter().map(|i| i.3.clone()).collect::<Vec<_>>();
            let title_of = |i: &Item| if i.0.pack_series_name.is_empty() { i.0.pack.clone() } else { i.0.pack_series_name.clone() };
            let existing = crate::pack_registry::pack_titles(
                s,
                batch
                    .iter()
                    .filter(|i| i.1.get("archive").is_none())
                    .flat_map(|i| [hex::encode(sha2::Sha256::digest(i.2.as_bytes())), crate::pack_registry::identity(&title_of(i)).0])
                    .collect::<HashSet<_>>(),
            )
            .await?;
            let computed = batch
                .iter()
                .map(|i| crate::pack_registry::arriving_pack(&title_of(i), &i.2, i.1.get("archive").is_some(), &existing))
                .collect::<Vec<_>>();
            let aliases =
                sqlx::query("SELECT alias_id,target_id FROM canonical_pack_aliases LIMIT 100001")
                    .fetch_all(&s.db)
                    .await?
                    .into_iter()
                    .map(|r| {
                        (
                            r.get::<String, _>("alias_id"),
                            r.get::<String, _>("target_id"),
                        )
                    })
                    .collect::<std::collections::HashMap<_, _>>();
            anyhow::ensure!(aliases.len() <= 100000, "Pack alias snapshot exceeds limit");
            let packs = computed
                .iter()
                .map(|id| {
                    let mut id = id.clone();
                    let mut seen = HashSet::new();
                    for _ in 0..16 {
                        anyhow::ensure!(seen.insert(id.clone()), "Pack alias cycle");
                        match aliases.get(&id) {
                            Some(next) => id = next.clone(),
                            None => return Ok(id),
                        }
                    }
                    anyhow::bail!("Pack aliases are too deep")
                })
                .collect::<Result<Vec<String>>>()?;
            let mut resolved_titles = BTreeMap::new();
            for table in ["packs", "canonical_packs"] {
                let mut q =
                    QueryBuilder::<Any>::new(format!("SELECT id,title FROM {table} WHERE id IN ("));
                {
                    let mut sep = q.separated(",");
                    for id in &packs {
                        sep.push_bind(id);
                    }
                }
                q.push(")");
                for row in fetch_batch(&mut q, &s.db).await? {
                    resolved_titles
                        .insert(row.get::<String, _>("id"), row.get::<String, _>("title"));
                }
            }
            // Complex existing/manual projections keep their established reconciliation path.
            let base_fields = if s.config.database_url.starts_with("sqlite:") {
                "json_object('name',json_extract(b.payload,'$.name'),'filename',json_extract(b.payload,'$.filename'),'packId',json_extract(b.payload,'$.packId'),'pack',json_extract(b.payload,'$.pack'),'folderPath',json_extract(b.payload,'$.folderPath'))"
            } else {
                "CAST(json_build_object('name',b.payload::jsonb->'name','filename',b.payload::jsonb->'filename','packId',b.payload::jsonb->'packId','pack',b.payload::jsonb->'pack','folderPath',b.payload::jsonb->'folderPath') AS TEXT)"
            };
            let mut q=QueryBuilder::<Any>::new(format!("SELECT x.id,x.status,{base_fields} AS base,a.payload AS source FROM samples x LEFT JOIN source_assets a ON a.sample_id=x.id LEFT JOIN asset_metadata_base b ON b.asset_id=x.id WHERE x.id IN ("));
            {
                let mut sep = q.separated(",");
                for id in &asset_ids {
                    sep.push_bind(id);
                }
            }
            q.push(")");
            let old = fetch_batch(&mut q, &s.db)
                .await?
                .into_iter()
                .map(|r| (r.get::<String, _>("id"), r))
                .collect::<std::collections::HashMap<_, _>>();
            let mut unchanged=HashSet::new();
            for (i,item) in batch.iter().enumerate(){
                let pack=&packs[i];
                if let Some(previous) = old.get(&item.0.id) {
                    let base = previous
                        .try_get::<Option<String>, _>("base")?
                        .and_then(|v| serde_json::from_str::<Value>(&v).ok());
                    let source = previous
                        .try_get::<Option<String>, _>("source")?
                        .and_then(|v| serde_json::from_str::<Value>(&v).ok());
                    let source_title = if item.0.pack_series_name.is_empty() {
                        &item.0.pack
                    } else {
                        &item.0.pack_series_name
                    };
                    let title = if computed[i] != packs[i] {
                        resolved_titles.get(pack).unwrap_or(source_title)
                    } else {
                        source_title
                    };
                    let product=crate::pack_registry::identity(source_title).2;
                    let canonical_folder=if product.is_empty() || item.0.folder_path.split('/').next()==Some(product.as_str()) {item.0.folder_path.clone()} else if item.0.folder_path.is_empty(){product} else {format!("{product}/{}",item.0.folder_path)};
                    if previous.get::<String, _>("status") == "published"
                        && base.as_ref().is_some_and(|b| {
                            b["name"] == item.0.name
                                && b["filename"] == item.0.filename
                                && b["packId"] == pack.as_str()
                                && b["pack"] == title.as_str()
                                && (b["folderPath"] == item.0.folder_path || b["folderPath"] == canonical_folder)
                        })
                    {
                        if source.as_ref() == Some(&item.1) {unchanged.insert(i);continue;}
                        // Drive increments metadata versions without changing audio bytes.
                        // Acknowledge the current Drive snapshot without rebuilding analysis/projections.
                        if source.as_ref().is_some_and(|old| same_plain_content(old,&item.1)) {
                            // The imported original and display metadata already match.
                            // Keep the immutable delivery/provenance snapshot; the current
                            // Drive counter lives in drive_nodes and the acknowledged stamp.
                            unchanged.insert(i);continue;
                        }
                    }
                }
            }
            if unchanged.len()==batch.len(){continue;}
            let canonical = ids(
                s,
                "SELECT file_id FROM canonical_pack_files WHERE file_id IN (",
                &files,
            )
            .await?;
            let excluded = ids(
                s,
                "SELECT file_id FROM pack_source_exclusions WHERE file_id IN (",
                &files,
            )
            .await?;
            let lifecycle = ids(
                s,
                "SELECT pack_id FROM pack_lifecycle WHERE state!='published' AND pack_id IN (",
                &packs,
            )
            .await?;
            let logical = packs
                .iter()
                .chain(computed.iter())
                .map(|p| format!("pack:{p}"))
                .chain(files.iter().map(|f| format!("drive:{}:{f}", root.id)))
                .collect::<Vec<_>>();
            let overrides = ids(
                s,
                "SELECT logical_key FROM metadata_overrides WHERE field!='genreLookup' AND logical_key IN (",
                &logical,
            )
            .await?;
            let mut fast = Vec::new();
            for (i, item) in batch.iter().enumerate() {
                let pack = &packs[i];
                if unchanged.contains(&i){continue;}
                if old.contains_key(&item.0.id)
                    || canonical.contains(&item.3)
                    || excluded.contains(&item.3)
                    || lifecycle.contains(pack)
                    || overrides.contains(&format!("pack:{pack}"))
                    || overrides.contains(&format!("pack:{}", computed[i]))
                    || overrides.contains(&format!("drive:{}:{}", root.id, item.3))
                {
                    self.publish_sample(s, root, &item.0, &item.2, &item.3, &item.1, true)
                        .await?;
                } else {
                    let source_title = if item.0.pack_series_name.is_empty() {
                        &item.0.pack
                    } else {
                        &item.0.pack_series_name
                    };
                    let title = if computed[i] != packs[i] {
                        resolved_titles.get(pack).unwrap_or(source_title)
                    } else {
                        source_title
                    };
                    fast.push((item, pack.clone(), title.clone()));
                }
            }
            if fast.is_empty() {
                continue;
            }
            let _writer = if s.config.database_url.starts_with("sqlite:") {
                Some(self.publication.lock().await)
            } else {
                None
            };
            let mut records = Vec::new();
            let mut titles = BTreeMap::new();
            for ((sample, payload, _, file), pack, title) in &fast {
                let mut value = serde_json::to_value(sample)?;
                titles.insert(pack.clone(), title.clone());
                let relative = payload["normalizedEntry"]
                    .as_str()
                    .or(payload["entry"].as_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("{}/{}", sample.folder_path, sample.filename));
                let classification = samplevault_library::taxonomy::classify(&relative);
                value["packId"] = json!(pack);
                value["pack"] = json!(title);
                value["packSeriesId"] = json!(pack);
                value["packSeriesName"] = json!(title);
                value["assetKind"] = json!("sample");
                value["genre"] = json!(classification
                    .genre
                    .value
                    .as_deref()
                    .unwrap_or("Uncategorized"));
                value["instrument"] = json!(classification
                    .instrument
                    .value
                    .as_deref()
                    .unwrap_or("Other"));
                value["classification"] = serde_json::to_value(classification)?;
                let mut tags = vec![sample.instrument.clone()];
                for source in &sample.tags {
                    if source == &root.name {
                        continue;
                    }
                    let prefix = format!("{}/", root.name);
                    for part in source.strip_prefix(&prefix).unwrap_or(source).split('/') {
                        if !part.trim().is_empty()
                            && part != root.name
                            && !tags.iter().any(|t| t.eq_ignore_ascii_case(part))
                        {
                            tags.push(part.to_owned());
                        }
                    }
                }
                tags.truncate(24);
                value["tags"] = json!(tags);
                let source_file = if payload["id"].as_str() == Some(file.as_str()) {
                    serde_json::from_value::<DriveFile>(payload.clone()).ok()
                } else {
                    self.catalog.resource(file).ok().map(|(_, file, _)| file)
                };
                if let Some(source_file) = source_file {
                    value["categoryIds"] = json!(crate::metadata::auto_categories(&root.id, &source_file));
                }
                if let Some(bpm) = samplevault_library::library::bpm_from_name(&sample.filename) {
                    value["bpm"] = json!(bpm);
                }
                if let Some(key) = samplevault_library::library::key_from_name(&sample.filename) {
                    value["key"] = json!(key);
                }
                if payload.get("archive").is_some() {
                    value["archiveProvenance"] = json!({"zipFileId":payload["archive"],"entryPath":relative,"packFolder":payload["packFolder"],"attribution":"unassigned"});
                }
                let logical = if let Some(entry) = payload["entry"].as_str() {
                    format!("zip:{}:{file}:{entry}", root.id)
                } else {
                    format!("drive:{}:{file}", root.id)
                };
                // New rows have no manual overrides yet. Existing rows always use the full path above.
                value["overriddenFields"] = json!([]);
                records.push((
                    sample,
                    payload,
                    (*file).clone(),
                    pack.clone(),
                    logical,
                    value,
                ));
            }
            let mut tx = s.db.begin().await?;
            let now = crate::routes::now();
            // Title evidence is available before any web lookup. Keep the raw
            // metadata separately so existing per-sound resets remain possible.
            let pack_genres = titles.iter().filter_map(|(pack, title)| {
                let genres = crate::pack_genre::title_genres(title);
                (!genres.is_empty()).then(|| (pack, genres.join(", ")))
            }).collect::<BTreeMap<_, _>>();
            let plain = records
                .iter()
                .filter(|r| r.1.get("archive").is_none())
                .collect::<Vec<_>>();
            let retired = if plain.is_empty() {
                vec![]
            } else {
                let mut q = QueryBuilder::<Any>::new("WITH incoming(file_id,sample_id) AS (");
                q.push_values(&plain, |mut b, r| {
                    b.push_bind(&r.2).push_bind(&r.0.id);
                });
                q.push(") UPDATE samples SET status='draft' WHERE status='published' AND id IN (SELECT a.sample_id FROM source_assets a JOIN incoming i ON i.file_id=a.file_id WHERE a.sample_id!=i.sample_id) RETURNING id");
                fetch_transaction(&mut q, &mut tx)
                    .await?
                    .into_iter()
                    .map(|r| r.get::<String, _>("id"))
                    .collect::<Vec<_>>()
            };
            let mut q = QueryBuilder::<Any>::new("INSERT INTO packs(id,title,status,created_at) ");
            q.push_values(&titles, |mut b, (id, title)| {
                b.push_bind(id)
                    .push_bind(title)
                    .push_bind("published")
                    .push_bind(now);
            });
            q.push(" ON CONFLICT(id) DO NOTHING");
            crate::pack_registry::execute_batch(&mut q, &mut tx).await?;
            let mut q=QueryBuilder::<Any>::new("INSERT INTO samples(id,pack_id,name,filename,instrument,genre,kind,bpm,audio_key,duration,sample_rate,channels,bytes,tags,waveform,sha256,rights_accepted,status,created_at,analysis_state,category_ids) ");
            q.push_values(&records, |mut b, (sample, payload, _, pack, _, v)| {
                b.push_bind(&sample.id)
                    .push_bind(pack)
                    .push_bind(&sample.name)
                    .push_bind(&sample.filename)
                    .push_bind(v["instrument"].as_str().unwrap_or("Other"))
                    .push_bind(pack_genres.get(pack).map(String::as_str)
                        .or_else(|| v["genre"].as_str()).unwrap_or("Uncategorized"))
                    .push_bind(&sample.kind)
                    .push("CAST(")
                    .push_bind_unseparated(crate::storage::optional_real(v["bpm"].as_f64()))
                    .push_unseparated(" AS DOUBLE PRECISION)")
                    .push_bind(v["key"].as_str())
                    .push_bind(sample.duration)
                    .push_bind(sample.sample_rate as i64)
                    .push_bind(sample.channels as i64)
                    .push_bind(sample.bytes as i64)
                    .push_bind(v["tags"].to_string())
                    .push_bind(json!(sample.waveform).to_string())
                    .push_bind(payload["sha256Checksum"].as_str().unwrap_or(""))
                    .push_bind(1_i64)
                    .push_bind("published")
                    .push_bind(now)
                    .push_bind(&sample.analysis_state)
                    .push_bind(v["categoryIds"].to_string());
            });
            q.push(" ON CONFLICT(id) DO NOTHING");
            crate::pack_registry::execute_batch(&mut q, &mut tx).await?;
            let mut q = QueryBuilder::<Any>::new(
                "INSERT INTO source_assets(sample_id,root_id,file_id,payload) ",
            );
            q.push_values(&records, |mut b, (a, p, f, _, _, _)| {
                b.push_bind(&a.id)
                    .push_bind(&root.id)
                    .push_bind(f)
                    .push_bind(p.to_string());
            });
            q.push(" ON CONFLICT(sample_id) DO NOTHING");
            crate::pack_registry::execute_batch(&mut q, &mut tx).await?;
            let mut q=QueryBuilder::<Any>::new("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,root_id,file_id,version,created_at) ");
            q.push_values(&records, |mut b, (a, p, f, pack, logical, _)| {
                b.push_bind(&a.id)
                    .push_bind("sample")
                    .push_bind(logical)
                    .push_bind(pack)
                    .push_bind(&root.id)
                    .push_bind(f)
                    .push_bind(p["version"].as_str().unwrap_or(""))
                    .push_bind(now);
            });
            q.push(" ON CONFLICT(id) DO NOTHING");
            crate::pack_registry::execute_batch(&mut q, &mut tx).await?;
            for table in ["asset_metadata_base", "asset_metadata_effective"] {
                let mut q =
                    QueryBuilder::<Any>::new(format!("INSERT INTO {table}(asset_id,payload) "));
                q.push_values(&records, |mut b, (a, _, _, pack, _, v)| {
                    let payload = match pack_genres.get(pack).filter(|_| table == "asset_metadata_effective") {
                        Some(genre) => {
                            let mut effective = v.clone();
                            crate::pack_genre::inherit(&mut effective, genre);
                            effective.to_string()
                        }
                        None => v.to_string(),
                    };
                    b.push_bind(&a.id).push_bind(payload);
                });
                q.push(" ON CONFLICT(asset_id) DO NOTHING");
                crate::pack_registry::execute_batch(&mut q, &mut tx).await?;
            }
            let mut q = QueryBuilder::<Any>::new("INSERT INTO source_jobs(id,kind,payload) ");
            q.push_values(&records, |mut b, (a, p, _, _, _, _)| {
                b.push_bind(format!(
                    "preview-v4:{}:{}",
                    a.id,
                    p["version"].as_str().unwrap_or("")
                ))
                .push_bind("preview")
                .push_bind(json!({"id":a.id}).to_string());
            });
            q.push(" ON CONFLICT(id) DO NOTHING");
            crate::pack_registry::execute_batch(&mut q, &mut tx).await?;
            if crate::production::enabled(s) {
                let mut jobs=QueryBuilder::<Any>::new("INSERT INTO source_jobs(id,kind,payload,next_attempt) ");
                jobs.push_values(&records,|mut row,(sample,source,_,_,_,_)| {
                    row.push_bind(format!("waveform-v3:{}:{}",sample.id,source["version"].as_str().unwrap_or("")))
                        .push_bind("waveform-v3").push_bind(&sample.id).push_bind(-900_000_000_000_i64);
                });
                jobs.push(" ON CONFLICT(id) DO NOTHING");
                crate::pack_registry::execute_batch(&mut jobs,&mut tx).await?;
                // Instant lossless preview + waveform v4 for every new sample.
                let mut derive=QueryBuilder::<Any>::new("INSERT INTO source_jobs(id,kind,payload,next_attempt) ");
                derive.push_values(&records,|mut row,(sample,source,_,_,_,_)| {
                    row.push_bind(crate::derive::job_id(&sample.id,source["version"].as_str().unwrap_or("")))
                        .push_bind(crate::derive::JOB).push_bind(&sample.id).push_bind(-900_000_000_000_i64);
                });
                derive.push(" ON CONFLICT(id) DO NOTHING");
                crate::pack_registry::execute_batch(&mut derive,&mut tx).await?;
            }
            let end: i64 = sqlx::query_scalar(
                "UPDATE catalog_clock SET value=value+$1 WHERE id=1 RETURNING value",
            )
            .bind((records.len() + retired.len()) as i64)
            .fetch_one(&mut *tx)
            .await?;
            let events = retired
                .iter()
                .map(|id| (id.as_str(), "remove"))
                .chain(records.iter().map(|r| (r.0.id.as_str(), "upsert")))
                .collect::<Vec<_>>();
            let mut q =
                QueryBuilder::<Any>::new("INSERT INTO catalog_events(id,sample_id,action) ");
            q.push_values(events.iter().enumerate(), |mut b, (i, (id, action))| {
                b.push_bind(format!("{:020}", end - events.len() as i64 + i as i64 + 1))
                    .push_bind(*id)
                    .push_bind(*action);
            });
            crate::pack_registry::execute_batch(&mut q, &mut tx).await?;
            tx.commit().await?;
            // Project effective display metadata locally in one transaction, without media I/O.
            let mut db = self.catalog.library.connect()?;
            let tx = db.transaction()?;
            for (sample, _, _, pack, _, v) in &records {
                let mut local = serde_json::to_value(sample)?;
                for field in ["genre", "instrument", "bpm", "key", "tags", "categoryIds"] {
                    local[field] = v[field].clone();
                }
                if let Some(genre) = pack_genres.get(pack) {
                    crate::pack_genre::inherit(&mut local, genre);
                }
                tx.execute(
                    "UPDATE samples SET payload=?1 WHERE id=?2",
                    rusqlite::params![local.to_string(), sample.id],
                )?;
            }
            tx.commit()?;
        }
        Ok(())
    }
}

// SQLx Any's builder emits '?'. Both supported databases accept numbered '$n';
// PostgreSQL cannot parse the default builder placeholders.
pub(crate) async fn fetch_batch(
    q: &mut QueryBuilder<'_, Any>,
    db: &sqlx::AnyPool,
) -> Result<Vec<sqlx::any::AnyRow>> {
    use sqlx::Execute;
    let mut query = q.build();
    let sql = numbered(query.sql());
    let args = query
        .take_arguments()
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .ok_or_else(|| anyhow::anyhow!("Missing batch arguments"))?;
    Ok(sqlx::query_with::<Any, _>(&sql, args).fetch_all(db).await?)
}
pub(crate) async fn execute_pool(q: &mut QueryBuilder<'_, Any>, db: &sqlx::AnyPool) -> Result<()> {
    use sqlx::Execute;
    let mut query = q.build();
    let sql = numbered(query.sql());
    let args = query
        .take_arguments()
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .ok_or_else(|| anyhow::anyhow!("Missing batch arguments"))?;
    sqlx::query_with::<Any, _>(&sql, args).execute(db).await?;
    Ok(())
}
fn numbered(sql: &str) -> String {
    let mut parts = sql.split('?');
    let mut out = parts.next().unwrap_or("").to_owned();
    for (i, part) in parts.enumerate() {
        out.push_str(&format!("${}", i + 1));
        out.push_str(part);
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn any_builder_parameters_are_numbered_for_both_databases() {
        let mut q = QueryBuilder::<Any>::new("SELECT id FROM samples WHERE id IN (");
        {
            let mut s = q.separated(",");
            s.push_bind("first").push_bind("second");
        }
        q.push(")");
        assert_eq!(
            numbered(q.sql()),
            "SELECT id FROM samples WHERE id IN ($1,$2)"
        );
    }
}

async fn fetch_transaction(
    q: &mut QueryBuilder<'_, Any>,
    tx: &mut sqlx::Transaction<'_, Any>,
) -> Result<Vec<sqlx::any::AnyRow>> {
    use sqlx::Execute;
    let mut query = q.build();
    let sql = numbered(query.sql());
    let args = query
        .take_arguments()
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .ok_or_else(|| anyhow::anyhow!("Missing batch arguments"))?;
    Ok(sqlx::query_with::<Any, _>(&sql, args)
        .fetch_all(&mut **tx)
        .await?)
}

fn same_plain_content(old:&Value,current:&Value)->bool {
    if old.get("archive").is_some() || current.get("archive").is_some(){return false;}
    let (Ok(a),Ok(b))=(serde_json::from_value::<DriveFile>(old.clone()),serde_json::from_value::<DriveFile>(current.clone())) else{return false;};
    a.id==b.id && a.name==b.name && a.parents==b.parents && a.size==b.size && a.mime_type==b.mime_type && a.trashed==b.trashed && content_version(&a)==content_version(&b)
}
