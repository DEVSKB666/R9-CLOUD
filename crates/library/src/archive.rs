use anyhow::{ensure, Context, Result};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
/// Extract the members whose normalized path satisfies `want`, to `destination`,
/// with the same zip-slip / symlink / per-entry size / compression-ratio
/// protections as [`extract_audio`], plus a total-bytes and entry-count cap.
/// Used for non-audio project members (the `.flp`, a cover image).
pub fn extract_members<F: Fn(&str) -> bool>(zip_path: &Path, destination: &Path, max_total: u64, max_count: usize, want: F) -> Result<Vec<PathBuf>> {
    fs::create_dir_all(destination)?;
    let root = destination.canonicalize()?;
    let mut archive = zip::ZipArchive::new(fs::File::open(zip_path)?)?;
    ensure!(archive.len() <= 10_000, "ZIP contains more than 10,000 entries");
    let mut total = 0u64;
    let mut indices = Vec::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let Some(name) = entry.enclosed_name() else { continue };
        ensure!(entry.unix_mode().is_none_or(|mode| mode & 0o170000 != 0o120000), "ZIP symlinks are not allowed");
        if entry.is_dir() || !want(&name.to_string_lossy().replace('\\', "/")) {
            continue;
        }
        ensure!(entry.size() <= 256 * 1024 * 1024, "ZIP member exceeds 256 MB");
        ensure!(entry.compressed_size() > 0 && entry.size() / entry.compressed_size().max(1) <= 200, "ZIP compression ratio exceeds the safety limit");
        total = total.checked_add(entry.size()).ok_or_else(|| anyhow::anyhow!("ZIP size overflow"))?;
        ensure!(total <= max_total, "ZIP members exceed the extraction storage limit");
        indices.push(i);
        if indices.len() >= max_count {
            break;
        }
    }
    let mut paths = Vec::new();
    for i in indices {
        let mut entry = archive.by_index(i)?;
        let path = root.join(entry.enclosed_name().unwrap());
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        ensure!(parent.canonicalize()?.starts_with(&root), "ZIP destination escaped its folder");
        let mut out = fs::OpenOptions::new().create_new(true).write(true).open(&path)?;
        let mut copied = 0u64;
        let mut buffer = [0u8; 65536];
        loop {
            let n = entry.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            copied += n as u64;
            ensure!(copied <= entry.size(), "ZIP entry exceeds its declared size");
            out.write_all(&buffer[..n])?;
        }
        ensure!(copied == entry.size(), "ZIP member is incomplete");
        out.sync_all()?;
        paths.push(path);
    }
    Ok(paths)
}

// Archive entries never choose absolute destinations, traverse symlinks or execute code.
pub fn extract_audio(zip_path: &Path, destination: &Path, max_total: u64) -> Result<Vec<PathBuf>> {
    fs::create_dir_all(destination)?;
    let root = destination.canonicalize()?;
    let mut archive = zip::ZipArchive::new(fs::File::open(zip_path)?)?;
    let entries = safe_audio_indices(&mut archive, max_total)?;
    let mut paths = Vec::new();
    for i in entries {
        let mut entry = archive.by_index(i)?;
        let path = root.join(entry.enclosed_name().unwrap());
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        ensure!(
            parent.canonicalize()?.starts_with(&root),
            "ZIP destination escaped its folder"
        );
        let mut out = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)?;
        let mut copied = 0u64;
        let mut buffer = [0u8; 65536];
        loop {
            let n = entry.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            copied += n as u64;
            ensure!(
                copied <= entry.size(),
                "ZIP entry exceeds its declared size"
            );
            out.write_all(&buffer[..n])?;
        }
        ensure!(copied == entry.size(), "ZIP audio is incomplete");
        out.sync_all()?;
        paths.push(path);
    }
    Ok(paths)
}

/// Validate the complete directory before reading selected audio members.
pub fn safe_audio_indices<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    max_total: u64,
) -> Result<Vec<usize>> {
    ensure!(
        archive.len() <= 10_000,
        "ZIP contains more than 10,000 entries"
    );
    let mut total = 0u64;
    let mut entries = Vec::new();
    // Validate the complete central directory before writing even one entry.
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        ensure!(
            entry.enclosed_name().is_some(),
            "ZIP contains an unsafe path"
        );
        ensure!(
            entry
                .unix_mode()
                .is_none_or(|mode| mode & 0o170000 != 0o120000),
            "ZIP symlinks are not allowed"
        );
        if !entry.is_dir()
            && crate::audio::validate_audio_extension(entry.enclosed_name().unwrap().as_path())
                .is_ok()
        {
            ensure!(
                entry.size() <= 512 * 1024 * 1024,
                "ZIP audio exceeds 512 MB"
            );
            ensure!(
                entry.compressed_size() > 0 && entry.size() / entry.compressed_size().max(1) <= 200,
                "ZIP compression ratio exceeds the safety limit"
            );
            total = total
                .checked_add(entry.size())
                .ok_or_else(|| anyhow::anyhow!("ZIP size overflow"))?;
            ensure!(
                total <= max_total,
                "ZIP audio exceeds the extraction storage limit"
            );
            entries.push(i);
        }
    }
    Ok(entries)
}

pub fn central_bounds<R: Read + Seek>(r: &mut R, size: u64) -> Result<()> {
    let length = size.min(65557);
    r.seek(SeekFrom::End(-(length as i64)))?;
    let mut tail = vec![0; length as usize];
    r.read_exact(&mut tail)?;
    let offset = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| {
            tail[i..].starts_with(b"PK\x05\x06")
                && i + 22 + u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize == tail.len()
        })
        .context("ZIP end record missing")?;
    let end = &tail[offset..];
    ensure!(
        u16::from_le_bytes(end[4..6].try_into()?) == 0
            && u16::from_le_bytes(end[6..8].try_into()?) == 0,
        "Multi-disk ZIP is unsupported"
    );
    let count = u16::from_le_bytes(end[10..12].try_into()?) as u64;
    let bytes = u32::from_le_bytes(end[12..16].try_into()?) as u64;
    let (count, bytes) = if count == 65535 || bytes == u32::MAX as u64 {
        let eocd = size - length + offset as u64;
        ensure!(eocd >= 20, "Invalid ZIP64 locator");
        r.seek(SeekFrom::Start(eocd - 20))?;
        let mut locator = [0; 20];
        r.read_exact(&mut locator)?;
        ensure!(&locator[..4] == b"PK\x06\x07", "ZIP64 locator missing");
        let position = u64::from_le_bytes(locator[8..16].try_into()?);
        ensure!(
            position.checked_add(56).is_some_and(|end| end <= size),
            "Invalid ZIP64 end offset"
        );
        r.seek(SeekFrom::Start(position))?;
        let mut header = [0; 56];
        r.read_exact(&mut header)?;
        ensure!(&header[..4] == b"PK\x06\x06", "Invalid ZIP64 record");
        ensure!(header[16..24] == [0; 8], "Multi-disk ZIP64 is unsupported");
        (
            u64::from_le_bytes(header[32..40].try_into()?),
            u64::from_le_bytes(header[40..48].try_into()?),
        )
    } else {
        (count, bytes)
    };
    ensure!(
        count <= 100_000 && bytes <= 128 * 1024 * 1024,
        "ZIP directory exceeds 100,000 entries or 128 MB"
    );
    r.seek(SeekFrom::Start(0))?;
    Ok(())
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntry {
    pub index: i64,
    pub path: String,
    pub bytes: u64,
    pub compressed: u64,
    pub crc: u32,
    pub start: u64,
    pub method: u16,
    #[serde(default)]
    pub header_offset: Option<u64>,
    #[serde(default)]
    pub flags: u16,
    #[serde(default)]
    pub directory_offset: Option<u64>,
}
pub fn safe_member_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && !path.starts_with('/')
        && !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
}
pub fn ignored_member(path: &str) -> bool {
    path.split('/')
        .any(|p| p == "__MACOSX" || p == ".DS_Store" || p.starts_with("._"))
}
pub fn distributable(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "wav"
            | "wave"
            | "aif"
            | "aiff"
            | "flac"
            | "mp3"
            | "ogg"
            | "m4a"
            | "aac"
            | "opus"
            | "fst"
            | "fxp"
            | "fxb"
            | "serumpreset"
            | "vstpreset"
            | "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "txt"
            | "md"
            | "pdf"
            | "nfo"
            | "sfz"
            | "sf2"
            | "mid"
            | "midi"
    )
}
/// A central-directory member together with the verdict used by the Owner inspector.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveItem {
    pub path: String,
    pub bytes: u64,
    pub compressed: u64,
    pub directory: bool,
    pub kind: String,
    pub status: String,
    pub reason: String,
}
fn member_kind(path: &str) -> String {
    let ext = Path::new(path)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "wav" | "wave" | "aif" | "aiff" | "flac" | "mp3" | "ogg" | "m4a" | "aac" | "opus" => {
            "audio"
        }
        "fst" | "sfz" | "sf2" | "mid" | "midi" => "preset",
        "jpg" | "jpeg" | "png" | "webp" => "image",
        "txt" | "md" | "pdf" | "nfo" => "document",
        _ => "other",
    }
    .into()
}
/// Archives authored on Windows commonly use backslashes, drive prefixes or `./`
/// segments. Normalising before validation keeps those members importable without
/// ever allowing traversal, absolute destinations or control characters.
pub fn normalize_member_path(raw: &[u8], is_dir: bool) -> Option<String> {
    let text = std::str::from_utf8(raw).ok()?;
    let replaced = text.replace('\\', "/");
    let trimmed = if is_dir {
        replaced.trim_end_matches('/')
    } else {
        replaced.as_str()
    };
    let bytes = trimmed.as_bytes();
    let stripped = if trimmed.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'/'
    {
        &trimmed[3..]
    } else {
        trimmed
    };
    let mut parts = Vec::new();
    for part in stripped.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        parts.push(part);
    }
    let path = parts.join("/");
    if path.is_empty()
        || path.len() > 1024
        || path.contains(':')
        || path.chars().any(char::is_control)
    {
        return None;
    }
    Some(path)
}
pub struct ArchiveScan {
    pub entries: Vec<ArchiveEntry>,
    pub items: Vec<ArchiveItem>,
}
pub fn inspect<R: Read + Seek>(
    reader: R,
    size: u64,
    max_expanded: u64,
) -> Result<Vec<ArchiveItem>> {
    Ok(scan(reader, size, max_expanded)?.items)
}
/// Reads the tail and central directory only; never opens every local file header.
pub fn directory<R: Read + Seek>(
    reader: R,
    size: u64,
    max_expanded: u64,
) -> Result<Vec<ArchiveEntry>> {
    Ok(scan(reader, size, max_expanded)?.entries)
}
fn scan<R: Read + Seek>(
    mut reader: R,
    size: u64,
    max_expanded: u64,
) -> Result<ArchiveScan> {
    central_bounds(&mut reader, size)?;
    let mut buffer = vec![0; rawzip::RECOMMENDED_BUFFER_SIZE];
    let zip = rawzip::ZipArchive::from_seekable(reader, &mut buffer)?;
    ensure!(zip.entries_hint() <= 100_000, "Too many ZIP entries");
    ensure!(
        zip.directory_offset() <= zip.eocd_offset()
            && zip.eocd_offset() - zip.directory_offset() <= 128 * 1024 * 1024,
        "ZIP directory exceeds 128 MB"
    );
    let mut iter = zip.entries(&mut buffer);
    let mut entries = Vec::new();
    let mut items = Vec::new();
    let mut names = std::collections::HashSet::new();
    let mut expanded = 0_u64;
    let mut count = 0;
    let skip = |items: &mut Vec<ArchiveItem>, path: String, bytes: u64, compressed: u64, directory: bool, kind: &str, reason: &str| {
        items.push(ArchiveItem {
            path,
            bytes,
            compressed,
            directory,
            kind: kind.into(),
            status: "skipped".into(),
            reason: reason.into(),
        });
    };
    while let Some(entry) = iter.next_entry()? {
        ensure!(count < 100_000, "Too many ZIP entries");
        let index = count;
        count += 1;
        let raw = entry.file_path();
        let is_dir = entry.is_dir();
        let bytes = entry.uncompressed_size_hint();
        let compressed = entry.compressed_size_hint();
        let Some(path) = normalize_member_path(raw.as_ref(), is_dir) else {
            skip(
                &mut items,
                String::from_utf8_lossy(raw.as_ref()).into_owned(),
                bytes,
                compressed,
                is_dir,
                "other",
                "ชื่อไฟล์ใน ZIP ใช้รูปแบบที่ปลอดภัยไม่ได้ (path traversal / อักขระควบคุม / อ่านชื่อไม่ได้)",
            );
            continue;
        };
        let kind = member_kind(&path);
        if ignored_member(&path) {
            skip(
                &mut items,
                path,
                bytes,
                compressed,
                is_dir,
                "other",
                "ไฟล์ระบบของ macOS ถูกข้าม",
            );
            continue;
        }
        if entry.mode().is_symlink()
            || entry.flags().is_encrypted()
            || entry.flags().has_strong_encryption()
            || entry.flags().is_masked()
        {
            skip(
                &mut items,
                path,
                bytes,
                compressed,
                is_dir,
                &kind,
                "Symlink หรือไฟล์เข้ารหัสไม่รองรับ",
            );
            continue;
        }
        if is_dir {
            skip(
                &mut items,
                path,
                bytes,
                compressed,
                true,
                "folder",
                "โฟลเดอร์",
            );
            continue;
        }
        expanded = expanded.checked_add(bytes).context("ZIP size overflow")?;
        ensure!(expanded <= max_expanded, "ZIP exceeds expanded size limit");
        if !names.insert(path.to_lowercase()) {
            skip(
                &mut items,
                path,
                bytes,
                compressed,
                false,
                &kind,
                "ชื่อไฟล์ซ้ำหลังจัดรูปแบบ path",
            );
            continue;
        }
        if !distributable(&path) {
            skip(
                &mut items,
                path,
                bytes,
                compressed,
                false,
                "other",
                "ชนิดไฟล์ไม่ได้นำเข้า",
            );
            continue;
        }
        let method = entry.compression_method().as_u16();
        let valid = (bytes == 0 || compressed > 0)
            && bytes <= compressed.saturating_mul(200).max(1024 * 1024)
            && [0, 8].contains(&method)
            && entry.local_header_offset() < zip.directory_offset()
            && entry
                .local_header_offset()
                .checked_add(30)
                .is_some_and(|end| end <= size);
        if !valid {
            skip(
                &mut items,
                path,
                bytes,
                compressed,
                false,
                &kind,
                "ข้อมูลขนาด/การบีบอัดของไฟล์ไม่ผ่านการตรวจความปลอดภัย",
            );
            continue;
        }
        items.push(ArchiveItem {
            path: path.clone(),
            bytes,
            compressed,
            directory: false,
            kind,
            status: "ready".into(),
            reason: String::new(),
        });
        entries.push(ArchiveEntry {
            index: index as i64,
            path,
            bytes,
            compressed,
            crc: entry.crc32(),
            start: 0,
            method,
            header_offset: Some(entry.local_header_offset()),
            flags: entry.flags().bits(),
            directory_offset: Some(zip.directory_offset()),
        });
    }
    ensure!(
        count as u64 == zip.entries_hint(),
        "ZIP directory entry count mismatch"
    );
    Ok(ArchiveScan { entries, items })
}
/// Verify the selected local header against central metadata before consuming its data.
/// Old persisted jobs retain their already validated data offset.
pub fn data_start<R: Read + Seek>(reader: &mut R, entry: &ArchiveEntry, size: u64) -> Result<u64> {
    let boundary = entry.directory_offset.unwrap_or(size).min(size);
    let Some(offset) = entry.header_offset else {
        ensure!(
            entry
                .start
                .checked_add(entry.compressed)
                .is_some_and(|end| end <= boundary),
            "ZIP entry exceeds source"
        );
        return Ok(entry.start);
    };
    reader.seek(SeekFrom::Start(offset))?;
    let mut header = [0; 30];
    reader.read_exact(&mut header)?;
    ensure!(&header[..4] == b"PK\x03\x04", "ZIP local header missing");
    let flags = u16::from_le_bytes(header[6..8].try_into()?);
    let method = u16::from_le_bytes(header[8..10].try_into()?);
    ensure!(
        flags == entry.flags && method == entry.method,
        "ZIP local/central header mismatch"
    );
    let name_len = u16::from_le_bytes(header[26..28].try_into()?) as usize;
    let extra_len = u16::from_le_bytes(header[28..30].try_into()?) as u64;
    ensure!(
        name_len == entry.path.len() && name_len <= 1024,
        "ZIP local/central path mismatch"
    );
    let mut name = vec![0; name_len];
    reader.read_exact(&mut name)?;
    ensure!(
        name == entry.path.as_bytes(),
        "ZIP local/central path mismatch"
    );
    if flags & 8 == 0 {
        ensure!(
            u32::from_le_bytes(header[14..18].try_into()?) == entry.crc,
            "ZIP local/central CRC mismatch"
        );
        for (raw, expected) in [
            (&header[18..22], entry.compressed),
            (&header[22..26], entry.bytes),
        ] {
            let value = u32::from_le_bytes(raw.try_into()?);
            ensure!(
                value == u32::MAX || value as u64 == expected,
                "ZIP local/central size mismatch"
            );
        }
    }
    let start = offset
        .checked_add(30 + name_len as u64 + extra_len)
        .context("ZIP offset overflow")?;
    ensure!(
        start
            .checked_add(entry.compressed)
            .is_some_and(|end| end <= boundary),
        "ZIP entry exceeds source"
    );
    Ok(start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    #[test]
    fn windows_member_paths_are_normalised_without_allowing_traversal() {
        assert_eq!(
            normalize_member_path(b"Drums\\kick.wav", false).as_deref(),
            Some("Drums/kick.wav")
        );
        assert_eq!(
            normalize_member_path(b"C:/Drums/kick.wav", false).as_deref(),
            Some("Drums/kick.wav")
        );
        assert_eq!(
            normalize_member_path(b"./Drums//kick.wav", false).as_deref(),
            Some("Drums/kick.wav")
        );
        assert_eq!(
            normalize_member_path(b"/absolute/kick.wav", false).as_deref(),
            Some("absolute/kick.wav")
        );
        assert_eq!(
            normalize_member_path("Drums/".as_bytes(), true).as_deref(),
            Some("Drums")
        );
        assert!(normalize_member_path(b"Drums/../kick.wav", false).is_none());
        assert!(normalize_member_path(b"Drums/..\x00.wav", false).is_none());
        assert!(normalize_member_path(&[0xff, 0xfe, b'.', b'w', b'a', b'v'], false).is_none());
    }

    #[test]
    fn one_bad_member_no_longer_rejects_the_whole_archive() {
        let mut buf = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file("Drums\\kick.wav", options).unwrap();
            writer.write_all(b"RIFF1234").unwrap();
            writer.start_file("../escape.wav", options).unwrap();
            writer.write_all(b"RIFF1234").unwrap();
            writer.finish().unwrap();
        }
        let size = buf.len() as u64;
        let items = inspect(Cursor::new(buf.clone()), size, 1024 * 1024 * 1024).unwrap();
        assert!(items
            .iter()
            .any(|item| item.path == "Drums/kick.wav" && item.status == "ready"));
        assert!(items
            .iter()
            .any(|item| item.status == "skipped" && item.path.contains("escape")));
        let entries = directory(Cursor::new(buf), size, 1024 * 1024 * 1024).unwrap();
        assert!(entries.iter().any(|entry| entry.path == "Drums/kick.wav"));
        assert_eq!(entries.len(), 1);
    }
}
