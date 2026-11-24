//! Recover source artwork and import an operator-reviewed pack-to-image manifest.
use crate::{cover_search, covers, remote_audio::RemoteAudio, AppState};
use anyhow::{ensure, Context, Result};
use samplevault_library::{archive, cloud, pack_layout::Layout};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::{
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_IMAGE: u64 = 10 * 1024 * 1024;

pub async fn run(s: &AppState) -> Result<()> {
    ensure!(
        covers::configured(s),
        "Configure private cover storage first"
    );
    let folders = covers::backfill_ready_folders(s).await?;
    let archives = scan_archives(s, 100).await?;
    println!("Recovered {folders} Drive folder covers and {archives} ZIP covers");
    Ok(())
}

pub fn start(s: AppState) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(300)).await;
            if let Err(error) = scan_archives(&s, 2).await {
                tracing::warn!(%error, "ZIP cover scan deferred");
            }
        }
    });
}

async fn scan_archives(s: &AppState, limit: usize) -> Result<u64> {
    if !covers::configured(s) || crate::connections::rejected(&s.config)? {
        return Ok(0);
    }
    // An archive may be a bundle or just a project nested in a larger pack.
    // Only consider archives that exclusively supply one published pack.
    let rows = sqlx::query(
        "SELECT p.id,p.title,MIN(a.file_id) AS file_id
        FROM packs p JOIN samples x ON x.pack_id=p.id JOIN asset_registry a ON a.id=x.id
        WHERE p.status='published' AND x.status='published'
        GROUP BY p.id,p.title HAVING COUNT(DISTINCT a.file_id)=1
        AND COUNT(NULLIF(x.cover_asset_id,''))=0 ORDER BY p.title",
    )
    .fetch_all(&s.db)
    .await?;
    let mut found = 0;
    let mut attempts = 0;
    for row in rows {
        let pack: String = row.try_get("id")?;
        let title: String = row.try_get("title")?;
        let file_id: String = row.try_get("file_id")?;
        let Ok((root, file, _)) = s.sources.catalog.resource(&file_id) else {
            continue;
        };
        if !root.enabled || !file.zip() {
            continue;
        }
        let stamp = format!("zip-cover-v1:{pack}:{}", cloud::content_version(&file));
        let catalog = &s.sources.catalog.library;
        let at = catalog
            .get_value(&stamp)?
            .and_then(|value| value.parse::<i64>().ok());
        let now = crate::routes::now();
        if at.is_some_and(|at| at > now) {
            continue;
        }
        if attempts == limit {
            break;
        }
        attempts += 1;
        if let Err(error) = recover_archive(s, &file, &pack, &title).await.map(|cover| {
            found += u64::from(cover);
        }) {
            tracing::warn!(%error, %title, "ZIP artwork could not be verified");
            catalog.set_value(&stamp, &(now + 60 * 60 * 1000).to_string())?;
        } else {
            catalog.set_value(&stamp, &(now + 30 * 24 * 60 * 60 * 1000_i64).to_string())?;
        }
    }
    Ok(found)
}

async fn recover_archive(
    s: &AppState,
    file: &cloud::DriveFile,
    pack: &str,
    title: &str,
) -> Result<bool> {
    s.sources.verify_file_version(s, file).await?;
    let mut remote = RemoteAudio::archive(s, file)?.for_index(s, file);
    let size = file.size.parse::<u64>()?;
    let title_for_scan = title.to_owned();
    let selected = tokio::task::spawn_blocking(move || -> Result<Option<(String, Vec<u8>)>> {
        let entries = archive::directory(&mut remote, size, 200 * 1024 * 1024 * 1024)?;
        let layout = Layout::detect(
            &title_for_scan,
            entries.iter().map(|entry| entry.path.as_str()),
        );
        let [group] = layout.groups() else {
            return Ok(None);
        };
        if !group.folder.is_empty() || group.needs_review {
            return Ok(None);
        }
        let mut qualified = entries
            .iter()
            .filter_map(|entry| {
                let (folder, name) = entry.path.rsplit_once('/').unwrap_or(("", &entry.path));
                let at_pack_root = folder.is_empty()
                    || folder == layout.wrapper
                    || layout
                        .wrapper
                        .strip_prefix(folder)
                        .is_some_and(|tail| tail.starts_with('/'));
                if !at_pack_root
                    || !covers::image_file(name)
                    || entry.bytes == 0
                    || entry.bytes > MAX_IMAGE
                    || entry.compressed > MAX_IMAGE
                {
                    return None;
                }
                covers::cover_rank(name, &title_for_scan, true).map(|rank| (rank, entry))
            })
            .collect::<Vec<_>>();
        qualified.sort_by_key(|(rank, _)| *rank);
        let Some((rank, entry)) = qualified.first() else {
            return Ok(None);
        };
        if qualified
            .iter()
            .take_while(|(other, _)| other == rank)
            .any(|(_, other)| other.crc != entry.crc || other.bytes != entry.bytes)
        {
            return Ok(None);
        }
        let start = archive::data_start(&mut remote, entry, size)?;
        remote.seek(SeekFrom::Start(start))?;
        let raw = remote.take(entry.compressed);
        let mut bytes = Vec::with_capacity(entry.bytes as usize);
        match entry.method {
            0 => raw.take(entry.bytes + 1).read_to_end(&mut bytes)?,
            8 => flate2::read::DeflateDecoder::new(raw)
                .take(entry.bytes + 1)
                .read_to_end(&mut bytes)?,
            _ => anyhow::bail!("Unsupported cover compression"),
        };
        ensure!(
            bytes.len() as u64 == entry.bytes && crc32fast::hash(&bytes) == entry.crc,
            "ZIP cover checksum mismatch"
        );
        Ok(Some((entry.path.clone(), bytes)))
    })
    .await??;
    let Some((member, bytes)) = selected else {
        return Ok(false);
    };
    s.sources.verify_file_version(s, file).await?;
    let cover = covers::store(s, bytes).await?;
    let count =
        cover_search::attach_verified(s, pack, title, &cover, "archive", "", &member).await?;
    println!("{title} | ZIP {member} | {count} samples");
    Ok(true)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VerifiedCover {
    pack_title: String,
    source_url: String,
    image_url: String,
    filename: String,
    sha256: String,
}

pub async fn import_verified(s: &AppState, directory: &Path) -> Result<()> {
    ensure!(
        covers::configured(s),
        "Configure private cover storage first"
    );
    let directory = directory.canonicalize()?;
    let manifest = read_bounded(&directory, "manifest.json", 256 * 1024)?;
    let entries: Vec<VerifiedCover> = serde_json::from_slice(&manifest)?;
    let mut seen = std::collections::HashSet::new();
    let mut verified = Vec::with_capacity(entries.len());
    for entry in entries {
        ensure!(
            seen.insert(entry.pack_title.clone()),
            "Duplicate reviewed pack title"
        );
        let source = cover_search::verified_source(&entry.source_url)?;
        let image = cover_search::verified_source(&entry.image_url)?;
        let packs = sqlx::query_scalar::<_, String>(
            "SELECT p.id FROM packs p WHERE p.title=$1 AND p.status='published'
             AND EXISTS(SELECT 1 FROM samples x WHERE x.pack_id=p.id AND x.status='published')",
        )
        .bind(&entry.pack_title)
        .fetch_all(&s.db)
        .await?;
        let [pack] = packs.as_slice() else {
            anyhow::bail!("No unique published pack matches {}", entry.pack_title);
        };
        let bytes = read_bounded(&directory, &entry.filename, MAX_IMAGE)?;
        ensure!(
            hex::encode(Sha256::digest(&bytes)) == entry.sha256,
            "Reviewed image checksum mismatch"
        );
        let id = covers::store(s, bytes).await?;
        verified.push((pack.clone(), entry.pack_title, id, source, image));
    }
    for (pack, title, cover, source, image) in verified {
        let count = cover_search::attach_verified(
            s,
            &pack,
            &title,
            &cover,
            "verified",
            source.as_str(),
            image.as_str(),
        )
        .await?;
        println!("{title} | {} | {count} samples", source.as_str());
    }
    Ok(())
}

fn read_bounded(directory: &Path, filename: &str, limit: u64) -> Result<Vec<u8>> {
    let path = PathBuf::from(filename);
    ensure!(
        path.file_name().and_then(|name| name.to_str()) == Some(filename),
        "Invalid cover filename"
    );
    let path = directory.join(path);
    ensure!(!path.is_symlink() && path.is_file(), "Invalid cover file");
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .context("Open reviewed cover file")?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "Cover input exceeds size limit"
    );
    Ok(bytes)
}
