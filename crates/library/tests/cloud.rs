use samplevault_library::{cloud::*, *};
use std::{fs, io::Write};
fn catalog() -> (tempfile::TempDir, Catalog) {
    let t = tempfile::tempdir().unwrap();
    let c = Catalog::new(
        Library::open(LibraryConfig {
            data_dir: t.path().join("data"),
            music_dir: t.path().join("music"),
            min_free_bytes: 0,
        })
        .unwrap(),
    )
    .unwrap();
    (t, c)
}
fn file(id: &str, name: &str, parent: &str, folder: bool) -> DriveFile {
    DriveFile {
        id: id.into(),
        name: name.into(),
        parents: vec![parent.into()],
        mime_type: if folder {
            "application/vnd.google-apps.folder"
        } else {
            "audio/wav"
        }
        .into(),
        version: "1".into(),
        size: "512".into(),
        ..Default::default()
    }
}
#[test]
fn folder_boundaries_and_pack_hierarchy_are_stable() {
    let (_t, c) = catalog();
    c.add_root("root_main", "R9CLUB", true, false).unwrap();
    let root = c.roots().unwrap().remove(0);
    c.upsert(
        &root,
        &file("folder_a", "FUNKY_NIGHT", "root_main", true),
        "scan",
    )
    .unwrap();
    c.upsert(&root, &file("folder_b", "Drums", "folder_a", true), "scan")
        .unwrap();
    c.upsert(
        &root,
        &file("sound_1", "kick_120.wav", "folder_b", false),
        "scan",
    )
    .unwrap();
    let s = c
        .library
        .search(&SearchQuery::default())
        .unwrap()
        .samples
        .remove(0);
    assert_eq!(s.pack, "FUNKY_NIGHT");
    assert_eq!(s.instrument, "Drums");
    assert_eq!(s.bpm, Some(120.));
    assert!(!s.ready);
    assert!(s.waveform.is_empty());
    assert_eq!(c.library.stats().unwrap().vault_bytes, 0);
    assert!(c
        .upsert(
            &root,
            &file("alien_1", "secret.wav", "unselected", false),
            "scan"
        )
        .is_err());
    let mut rename = file("sound_1", "renamed.wav", "folder_b", false);
    assert!(!c.upsert(&root, &rename, "scan").unwrap());
    assert_eq!(
        c.library.search(&SearchQuery::default()).unwrap().samples[0].id,
        s.id
    );
    rename.version = "2".into();
    assert!(c.upsert(&root, &rename, "scan").unwrap());
    assert_ne!(c.sample_source(&s.id).unwrap().is_some(), true);
}
#[test]
fn paused_root_still_serves_existing_files_and_removal_promotes_primary() {
    let (_t, c) = catalog();
    c.add_root("root_main", "A", true, false).unwrap();
    c.add_root("root_extra", "B", false, false).unwrap();
    let root = c.roots().unwrap().remove(0);
    c.upsert(&root, &file("sound_1", "kick.wav", "root_main", false), "x")
        .unwrap();
    c.update_root("root_main", "pause").unwrap();
    assert!(c.resource("sound_1").is_ok());
    c.update_root("root_main", "remove").unwrap();
    assert!(c.resource("sound_1").is_err());
    assert_eq!(c.roots().unwrap().iter().filter(|r| r.primary).count(), 1);
    assert!(c.roots().unwrap()[0].primary);
}
#[test]
fn content_duplicates_keep_separate_pack_metadata() {
    let (_t, c) = catalog();
    c.add_root("root_main", "Root", true, false).unwrap();
    let root = c.roots().unwrap().remove(0);
    for (id, name) in [("pack_one", "One"), ("pack_two", "Two")] {
        c.upsert(&root, &file(id, name, "root_main", true), "x")
            .unwrap();
    }
    for (id, parent) in [("sound_one", "pack_one"), ("sound_two", "pack_two")] {
        let mut f = file(id, "same.wav", parent, false);
        f.sha256_checksum = "a".repeat(64);
        c.upsert(&root, &f, "x").unwrap();
    }
    let r = c.library.search(&SearchQuery::default()).unwrap();
    assert_eq!(r.total, 2);
    assert_ne!(r.samples[0].pack, r.samples[1].pack);
    // A featured collection lists its sounds by id.
    let only = r.samples[1].id.clone();
    let picked = c.library.search(&SearchQuery { ids: vec![only.clone(), "missing".into()], ..SearchQuery::default() }).unwrap();
    assert_eq!((picked.total, picked.samples[0].id.as_str()), (1, only.as_str()));
}
fn zip_at(path: &std::path::Path, entries: &[(&str, &[u8])]) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, data) in entries {
        z.start_file(
            *name,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap();
}
#[test]
fn zip_traversal_is_rejected_before_writing_audio() {
    let t = tempfile::tempdir().unwrap();
    let z = t.path().join("input.zip");
    zip_at(&z, &[("safe.wav", b"sound"), ("../escape.wav", b"bad")]);
    let out = t.path().join("out");
    assert!(archive::extract_audio(&z, &out, 1024).is_err());
    assert!(!out.join("safe.wav").exists());
    assert!(!t.path().join("escape.wav").exists());
}
#[test]
fn zip_extracts_audio_only_and_enforces_total_limit() {
    let t = tempfile::tempdir().unwrap();
    let z = t.path().join("input.zip");
    zip_at(
        &z,
        &[("Pack/kick.WAV", b"sound"), ("Pack/readme.txt", b"text")],
    );
    assert!(archive::extract_audio(&z, &t.path().join("limited"), 4).is_err());
    let files = archive::extract_audio(&z, &t.path().join("ok"), 32).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(fs::read(&files[0]).unwrap(), b"sound");
    assert!(!t.path().join("ok/Pack/readme.txt").exists());
}
#[test]
fn zip_symlinks_are_rejected() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("link.zip");
    let mut z = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    z.add_symlink(
        "escape.wav",
        "../../escape",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    z.finish().unwrap();
    assert!(archive::extract_audio(&path, &t.path().join("out"), 100).is_err());
}
#[test]
fn folder_urls_and_ids_cannot_escape_google_drive() {
    assert_eq!(
        parse_folder("https://drive.google.com/drive/u/0/folders/abc_DEF-123?usp=sharing").unwrap(),
        "abc_DEF-123"
    );
    for bad in [
        "https://evil.invalid/folders/abcde",
        "https://drive.google.com.evil/folders/abcde",
        "../secret",
        "https://drive.google.com/file/d/abcde",
        "x",
    ] {
        assert!(parse_folder(bad).is_err(), "{bad}");
    }
}

#[test]
fn same_named_pack_folders_remain_separate_and_filter_by_identity() {
    let (_t, c) = catalog();
    c.add_root("root_main", "Root", true, false).unwrap();
    let root = c.roots().unwrap().remove(0);
    for (id, sound) in [("pack_one", "sound_one"), ("pack_two", "sound_two")] {
        c.upsert(&root, &file(id, "Drums", "root_main", true), "x")
            .unwrap();
        c.upsert(&root, &file(sound, "kick.wav", id, false), "x")
            .unwrap();
    }
    let all = c.library.search(&SearchQuery::default()).unwrap();
    assert_eq!(all.total, 2);
    assert_eq!(all.samples[0].pack, all.samples[1].pack);
    assert_ne!(all.samples[0].pack_id, all.samples[1].pack_id);
    let one = c
        .library
        .search(&SearchQuery {
            pack: Some(all.samples[0].pack_id.clone()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(one.total, 1);
}
#[test]
fn source_changes_and_audit_outbox_commit_together() {
    let (_t, c) = catalog();
    c.add_root_audited("root_main", "Root", true, false, "owner")
        .unwrap();
    c.update_root_audited("root_main", "pause", "owner")
        .unwrap();
    assert!(c
        .update_root_audited("root_main", "invalid", "owner")
        .is_err());
    let db = c.library.connect().unwrap();
    let n: i64 = db
        .query_row("SELECT count(*) FROM source_audit_outbox", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 2);
    assert!(!c.roots().unwrap()[0].enabled);
}

#[test]
fn pack_list_groups_by_pack_identity_not_each_sample_primary_key() {
    let (_temp, c) = catalog();
    c.add_root("root_main", "Library", true, false).unwrap();
    let root = c.roots().unwrap().remove(0);
    c.upsert(
        &root,
        &file("folder_pack", "Vocal Drops", "root_main", true),
        "scan",
    )
    .unwrap();
    for id in ["voice_a", "voice_b", "voice_c"] {
        c.upsert(
            &root,
            &file(id, &format!("{id}.wav"), "folder_pack", false),
            "scan",
        )
        .unwrap();
    }
    let db = c.library.connect().unwrap();
    let mut stmt = db
        .prepare(samplevault_library::library::PACK_LIST_SQL)
        .unwrap();
    let rows = stmt
        .query_map([true], |r| {
            Ok((r.get::<_, String>(1)?, r.get::<_, i64>(3)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(rows, vec![("Vocal Drops".into(), 3)]);
}
