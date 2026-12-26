use r9_cloud_library::{audio, library::hash_file, *};
use std::fs;
use tempfile::TempDir;

fn library(temp: &TempDir) -> Library {
    Library::open(LibraryConfig {
        data_dir: temp.path().join("data"),
        music_dir: temp.path().join("music"),
        min_free_bytes: 0,
    })
    .unwrap()
}
fn import(lib: &Library, temp: &TempDir) -> Sample {
    let input = temp.path().join("source");
    fs::create_dir_all(&input).unwrap();
    let file = input.join("drum_loop_120_Cmin.wav");
    audio::write_wav(&file, &demo::synthesize("Drums", 120.0, 42)).unwrap();
    let root = lib.register_root(&input).unwrap();
    lib.import_file(&root.id, &file, "local", None)
        .unwrap()
        .unwrap()
}

#[test]
fn daw_assets_survive_cache_clear_metadata_edits_restart_and_missing_source() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    let sample = import(&lib, &temp);
    let prepared = lib.prepare(&sample.id, &RenderSpec::default()).unwrap();
    let original_hash = hash_file(std::path::Path::new(&prepared.path)).unwrap();
    lib.update(
        &sample.id,
        SamplePatch {
            name: Some("Renamed sound".into()),
            tags: Some(vec!["edited".into()]),
            ..Default::default()
        },
    )
    .unwrap();
    fs::write(lib.cache_dir().join("preview.tmp"), b"preview").unwrap();
    assert_eq!(lib.clear_cache().unwrap(), 7);
    fs::remove_dir_all(temp.path().join("source")).unwrap();
    drop(lib);
    let restarted = library(&temp);
    assert_eq!(
        restarted
            .resolve_audio(&sample.id)
            .unwrap()
            .to_string_lossy(),
        prepared.path
    );
    assert_eq!(
        hash_file(&restarted.resolve_audio(&sample.id).unwrap()).unwrap(),
        original_hash
    );
    assert_eq!(
        restarted
            .prepare(&sample.id, &RenderSpec::default())
            .unwrap()
            .path,
        prepared.path
    );
    assert_eq!(
        restarted
            .search(&SearchQuery {
                text: "edited".into(),
                ..Default::default()
            })
            .unwrap()
            .total,
        1
    );
}

#[test]
fn pitch_and_tempo_exports_are_immutable_and_match_requested_duration() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    let sample = import(&lib, &temp);
    let first = lib
        .prepare(
            &sample.id,
            &RenderSpec {
                tempo: Some(150.0),
                semitones: 3.0,
                ..Default::default()
            },
        )
        .unwrap();
    let first_hash = hash_file(std::path::Path::new(&first.path)).unwrap();
    let second = lib
        .prepare(
            &sample.id,
            &RenderSpec {
                tempo: Some(100.0),
                semitones: -2.0,
                ..Default::default()
            },
        )
        .unwrap();
    assert_ne!(first.path, second.path);
    assert!((first.duration - sample.duration * 120.0 / 150.0).abs() < 0.002);
    assert!((second.duration - sample.duration * 120.0 / 100.0).abs() < 0.002);
    assert_eq!(
        hash_file(std::path::Path::new(&first.path)).unwrap(),
        first_hash
    );
    let output = audio::decode(std::path::Path::new(&first.path)).unwrap();
    assert!(output.samples.iter().any(|v| v.abs() > 0.01));
}

#[test]
fn imports_are_resumable_and_do_not_copy_the_whole_library_into_the_vault() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    let sample = import(&lib, &temp);
    assert_eq!(lib.stats().unwrap().vault_bytes, 0);
    let root = lib.register_root(&temp.path().join("source")).unwrap();
    let progress = lib.import_folder(&root.id, |_| {}, || false).unwrap();
    assert_eq!(progress.imported, 0);
    assert_eq!(progress.skipped, 1);
    let collection = lib.create_collection("Project A").unwrap();
    lib.collection_add(&collection.id, &sample.id).unwrap();
    lib.collection_add(&collection.id, &sample.id).unwrap();
    assert_eq!(lib.collections().unwrap()[0].count, 1);
    assert_eq!(
        lib.search(&SearchQuery {
            collection_id: Some(collection.id),
            ..Default::default()
        })
        .unwrap()
        .total,
        1
    );
    assert!(lib.backup().unwrap().is_file());
}

#[test]
fn selecting_new_storage_preserves_all_previously_exported_paths() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    let sample = import(&lib, &temp);
    let old = lib.prepare(&sample.id, &RenderSpec::default()).unwrap();
    let external = temp.path().join("external");
    fs::create_dir_all(&external).unwrap();
    lib.choose_vault(&external).unwrap();
    assert_eq!(
        lib.prepare(&sample.id, &RenderSpec::default())
            .unwrap()
            .path,
        old.path
    );
    let variant = lib
        .prepare(
            &sample.id,
            &RenderSpec {
                semitones: 2.0,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(std::path::Path::new(&variant.path).starts_with(external.canonicalize().unwrap()));
    assert!(std::path::Path::new(&old.path).exists());
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_escape_an_authorized_import_folder() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    let input = temp.path().join("allowed");
    fs::create_dir_all(&input).unwrap();
    let outside = temp.path().join("outside.wav");
    audio::write_wav(&outside, &demo::synthesize("Bass", 120.0, 99)).unwrap();
    let link = input.join("leak.wav");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let root = lib.register_root(&input).unwrap();
    assert!(lib.import_file(&root.id, &link, "local", None).is_err());
    assert_eq!(lib.stats().unwrap().samples, 0);
}

#[test]
fn invalid_render_settings_and_unselected_folders_are_rejected() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    let sample = import(&lib, &temp);
    assert!(lib
        .prepare(
            &sample.id,
            &RenderSpec {
                semitones: f32::NAN,
                ..Default::default()
            }
        )
        .is_err());
    assert!(lib
        .prepare(
            &sample.id,
            &RenderSpec {
                tempo: Some(0.0),
                ..Default::default()
            }
        )
        .is_err());
    assert!(lib.root_path("unknown").is_err());
    assert_eq!(
        lib.search(&SearchQuery {
            text: "\" OR 1=1 --".into(),
            ..Default::default()
        })
        .unwrap()
        .total,
        0
    );
}

#[test]
fn daw_basename_preserves_source_case_spaces_and_unicode_without_id() {
 let temp=TempDir::new().unwrap();let lib=library(&temp);let input=temp.path().join("exact");fs::create_dir_all(&input).unwrap();
 let name="เสียง Bright Day (C#)_01.WAV";let file=input.join(name);
 audio::write_wav(&file,&demo::synthesize("Drums",120.,47)).unwrap();
 let root=lib.register_root(&input).unwrap();let sample=lib.import_file(&root.id,&file,"local",None).unwrap().unwrap();
 let prepared=lib.prepare(&sample.id,&RenderSpec::default()).unwrap();assert_eq!(std::path::Path::new(&prepared.path).file_name().unwrap(),name);
 assert_eq!(hash_file(&file).unwrap(),prepared.sha256);
}

#[test]
fn same_basename_different_samples_keep_distinct_immutable_daw_paths() {
 let temp=TempDir::new().unwrap();let lib=library(&temp);let mut prepared=vec![];
 for (folder,seed) in [("pack-a",11),("pack-b",12)] {
  let input=temp.path().join(folder);fs::create_dir_all(&input).unwrap();let file=input.join("Kick Original.wav");
  audio::write_wav(&file,&demo::synthesize("Drums",120.,seed)).unwrap();let root=lib.register_root(&input).unwrap();let sample=lib.import_file(&root.id,&file,"local",None).unwrap().unwrap();
  let value=lib.prepare(&sample.id,&RenderSpec::default()).unwrap();assert_eq!(std::path::Path::new(&value.path).file_name().unwrap(),"Kick Original.wav");prepared.push(value);
 }
 assert_ne!(prepared[0].path,prepared[1].path);assert_ne!(prepared[0].sha256,prepared[1].sha256);
 for p in prepared{assert_eq!(hash_file(std::path::Path::new(&p.path)).unwrap(),p.sha256);}
}

#[test]
fn library_view_defaults_for_older_settings_and_rejects_unknown_values() {
    let old: Settings = serde_json::from_str(r#"{"density":"compact"}"#).unwrap();
    assert_eq!(old.sample_view, "list");

    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    let mut settings = lib.settings().unwrap();
    settings.sample_view = "gallery".into();
    lib.save_settings(&settings).unwrap();
    assert_eq!(library(&temp).settings().unwrap().sample_view, "gallery");
    settings.sample_view = "mosaic".into();
    assert!(lib.save_settings(&settings).is_err());
}
