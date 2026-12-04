use samplevault_library::{archive, pack_layout::Layout, taxonomy};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
#[test]
fn multi_producer_bundle_keeps_packs_and_content_categories_separate() {
    let paths = [
        "Bundle/Producer A/AS Past 1/Drums/kick.wav",
        "Bundle/Producer A/AS Past 1/Bass/bass.wav",
        "Bundle/Producer A/AS Past 2/Loops/piano.wav",
        "Bundle/Producer B/AS Past 1/01 Kicks/kick.wav",
    ];
    let layout = Layout::detect("All Packs", paths);
    assert_eq!(layout.folders.len(), 3);
    assert_eq!(
        layout.group(paths[0]).unwrap(),
        layout.group(paths[1]).unwrap()
    );
    assert_ne!(
        layout.group(paths[0]).unwrap(),
        layout.group(paths[2]).unwrap()
    );
    assert_ne!(
        layout.group(paths[0]).unwrap().folder,
        layout.group(paths[3]).unwrap().folder
    );
    assert_eq!(layout.group(paths[3]).unwrap().name, "AS Past 1");
}
#[test]
fn wrappers_formats_loose_content_and_flattened_unknowns_are_not_fabricated() {
    let genres = Layout::detect(
        "Collection",
        ["House/Drums/kick.wav", "Techno/Drums/kick.wav"],
    );
    assert_eq!(genres.folders.len(), 1);
    assert_eq!(
        genres.group("House/Drums/kick.wav").unwrap(),
        genres.group("Techno/Drums/kick.wav").unwrap()
    );
    assert_eq!(genres.group("House/Drums/kick.wav").unwrap().folder, "");
    assert!(!genres.group("House/Drums/kick.wav").unwrap().needs_review);

    let layout = Layout::detect(
        "Collection",
        [
            "Samples/Pack A/Drums/kick.wav",
            "Samples/Pack B/Bass/bass.wav",
        ],
    );
    assert_eq!(layout.folders.len(), 2);
    assert_eq!(
        layout.group("Samples/Pack A/cover.jpg").unwrap().name,
        "Pack A"
    );
    let single = Layout::detect("Producer Pack", ["WAV/Drums/kick.wav", "WAV/Bass/bass.wav"]);
    assert_eq!(single.folders.len(), 1);
    let mixed = Layout::detect(
        "Bundle",
        ["loose.wav", "Pack A/Drums/kick.wav", "Pack B/FX/fx.wav"],
    );
    assert_eq!(mixed.folders.len(), 3);
    assert!(mixed.group("loose.wav").unwrap().needs_review);
    let flat = Layout::detect("Unknown", ["alice_kick.wav", "bob_kick.wav"]);
    assert_eq!(flat.folders.len(), 1);
    assert!(flat.folders[0].needs_review);
}
#[test]
fn series_identity_groups_product_variants_without_collapsing_unrelated_titles() {
    let drops = Layout::series("AMECKZIDAN - Vocal Drops").unwrap();
    let cut = Layout::series("AMECKZIDAN - Vocal Cut.zip").unwrap();
    let build = Layout::series("AMECKZIDAN — Vocal Build Up").unwrap();
    assert_eq!(drops.key, cut.key);
    assert_eq!(cut.key, build.key);
    assert_eq!(drops.name, "AMECKZIDAN");
    assert_eq!(drops.product, "Vocal Drops");
    assert_eq!(cut.product, "Vocal Cut");
    assert_ne!(
        drops.key,
        Layout::series("Brighter Days - Vocal Drops").unwrap().key
    );
    assert_ne!(
        drops.key,
        Layout::series("AMECKZIDAN - Vocal Drops Vol. 2")
            .unwrap()
            .key
    );
    assert!(Layout::series("Producer Pack").is_none());
    assert!(Layout::series(" - Vocal Drops").is_none());
}

#[test]
fn genres_use_whole_words_specificity_and_conflict_abstention() {
    assert_eq!(
        taxonomy::classify("Producer/01 Drum Loops/loop_128.wav")
            .instrument
            .value
            .as_deref(),
        Some("Drums")
    );

    assert_eq!(
        taxonomy::classify("Producer/House/Tech House/Drums/kick.wav")
            .genre
            .value
            .as_deref(),
        Some("Tech House")
    );
    assert_eq!(
        taxonomy::classify("Household/Popcorn/trapdoor.wav")
            .genre
            .value,
        None
    );
    let c = taxonomy::classify("House/Trap/Drums/kick.wav");
    assert_eq!(c.genre.value, None);
    assert!(c.needs_review);
    assert_eq!(c.genre.status, "conflicting");
    assert_eq!(taxonomy::classify("Unknown/kick.wav").genre.value, None);
    assert_eq!(
        taxonomy::classify("Drum and Bass/Bass/bass_loop.wav")
            .instrument
            .value
            .as_deref(),
        Some("Bass")
    );
    assert_eq!(
        taxonomy::classify("Packs/Drums/bass.wav").instrument.value,
        None
    );
    assert_eq!(
        taxonomy::classify("AfroHouse/Loops/piano.wav")
            .genre
            .value
            .as_deref(),
        Some("Afro House")
    );
}
fn zip_data(paths: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in paths {
        w.start_file(
            *path,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        w.write_all(bytes).unwrap();
    }
    w.finish().unwrap().into_inner()
}
struct Tracked {
    reader: Cursor<Vec<u8>>,
    reads: std::sync::Arc<std::sync::Mutex<Vec<(u64, usize)>>>,
}
impl Read for Tracked {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let p = self.reader.position();
        let n = self.reader.read(b)?;
        self.reads.lock().unwrap().push((p, n));
        Ok(n)
    }
}
impl Seek for Tracked {
    fn seek(&mut self, s: SeekFrom) -> std::io::Result<u64> {
        self.reader.seek(s)
    }
}
#[test]
fn central_only_index_does_not_open_member_headers_and_selected_headers_are_verified() {
    let bytes = zip_data(&[
        ("Pack A/kick.wav", &vec![7; 2 * 1024 * 1024]),
        ("Pack B/kick.wav", &vec![8; 2 * 1024 * 1024]),
    ]);
    let len = bytes.len() as u64;
    let reads = Default::default();
    let mut reader = Tracked {
        reader: Cursor::new(bytes.clone()),
        reads,
    };
    let entries = archive::directory(&mut reader, len, 10 * 1024 * 1024).unwrap();
    assert_eq!(entries.len(), 2);
    assert!(
        reader
            .reads
            .lock()
            .unwrap()
            .iter()
            .all(|(p, _)| *p > len - 512 * 1024),
        "Index should only read the archive tail and directory"
    );
    let start = archive::data_start(&mut reader, &entries[0], len).unwrap();
    reader.seek(SeekFrom::Start(start)).unwrap();
    let mut b = [0; 4];
    reader.read_exact(&mut b).unwrap();
    assert_eq!(b, [7; 4]);
    let mut bad = bytes;
    bad[30] = b'X';
    assert!(archive::data_start(&mut Cursor::new(bad), &entries[0], len).is_err());
}
#[test]
fn unsafe_paths_and_case_collisions_skip_only_the_offending_members() {
    // A single Windows/traversal member or a case collision must not discard the
    // rest of an otherwise valid archive: those members are reported as skipped.
    for paths in [
        vec![("../bad.wav", b"x".as_slice())],
        vec![("A.wav", b"x".as_slice()), ("a.wav", b"y".as_slice())],
    ] {
        let b = zip_data(&paths);
        let items = archive::inspect(Cursor::new(&b), b.len() as u64, 1000).unwrap();
        assert_eq!(items.len(), paths.len());
        assert!(items.iter().any(|i| i.status == "skipped"));
        let entries = archive::directory(Cursor::new(&b), b.len() as u64, 1000).unwrap();
        assert!(entries.len() < paths.len());
    }
    let b = zip_data(&[
        ("Drums\\kick.wav", b"x".as_slice()),
        ("Drums/../bad.wav", b"y".as_slice()),
    ]);
    let entries = archive::directory(Cursor::new(&b), b.len() as u64, 1000).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, "Drums/kick.wav");
}

#[test]
fn nested_wrappers_are_removed_but_content_categories_are_retained() {
    let layout = Layout::detect(
        "Bright day",
        [
            "download/Bright day/Bright day/WAV/Drums/kick.wav",
            "download/Bright day/Bright day/WAV/Vocals/voice.wav",
        ],
    );
    assert_eq!(
        layout.normalized_path("download/Bright day/Bright day/WAV/Drums/kick.wav"),
        "Drums/kick.wav"
    );
    assert_ne!(
        Layout::canonical("Bright day - Drums.zip").key,
        Layout::canonical("Bright day - Vocals.rar").key
    );
    assert_ne!(
        Layout::canonical("Producer - Midnight Piano.zip").key,
        Layout::canonical("Producer - Summer Brass.zip").key
    );
    assert_ne!(
        Layout::canonical("Bright day - Drums Vol. 1").key,
        Layout::canonical("Bright day - Vocals Vol. 2").key
    );
}

#[test]
fn full_drive_names_are_preserved_and_volumes_stay_separate() {
    assert_eq!(
        Layout::canonical("  Bright day - Drums Vol. 02.zip ".trim()).name,
        "Bright day - Drums Vol. 02"
    );
    assert_ne!(
        Layout::canonical("Bright day Vol. 1.zip").key,
        Layout::canonical("Bright day Vol. 2.zip").key
    );
}

#[test]
fn real_brighter_days_zip_is_one_pack_with_named_subfolders() {
    let paths=["Brighter Days Future Bass Sample Pack/Brighter Days - Sample Pack/Brighter Days - Closed Hats/hat.wav","Brighter Days Future Bass Sample Pack/Brighter Days - Sample Pack/Brighter Days - Ambience Shots/shot.wav","Brighter Days Future Bass Sample Pack/Brighter Days - Sample Pack/Brighter Days - Orchestral Drums/drum.wav"];
    let layout = Layout::detect("Brighter Days Future Bass Sample Pack.zip", paths);
    assert_eq!(layout.folders.len(), 1);
    assert_eq!(
        Layout::canonical(
            &layout.pack_title("Brighter Days Future Bass Sample Pack.zip", paths[0])
        )
        .name,
        "Brighter Days Future Bass Sample Pack"
    );
    assert_eq!(
        layout.normalized_path(paths[0]),
        "Brighter Days - Closed Hats/hat.wav"
    );
}

#[test]
fn duplicate_pack_names_in_two_producer_collection_keep_boundaries() {
    let paths = [
        "Producer A/AS Past 1/Drums/kick.wav",
        "Producer B/AS Past 1/Drums/kick.wav",
    ];
    let l = Layout::detect("Collection.zip", paths);
    assert_eq!(l.folders.len(), 2, "{l:?}");
    assert_ne!(
        l.pack_title("Collection.zip", paths[0]),
        l.pack_title("Collection.zip", paths[1])
    );
}

#[test]
fn logic_song_projects_are_one_pack_named_after_the_top_folder() {
    let paths = [
        "Remake Projects/Unfold - LOGIC PRO X/Audio Files/vocal.wav",
        "Remake Projects/Unfold - LOGIC PRO X/Bounces/drums.wav",
        "Remake Projects/Mother - LOGIC PRO X/Audio Files/pad.wav",
        "Remake Projects/Look at the Sky - LOGIC PRO X/Audio Files/lead.wav",
        "Remake Projects/Get Your Wish - LOGIC PRO X/Samples/kick.wav",
        "Remake Projects/Something Comforting - LOGIC PRO X/Audio Files/keys.wav",
    ];
    let layout = Layout::detect("Remake Projects", paths);
    assert_eq!(layout.groups().len(), 1, "{:?}", layout.groups());
    assert_eq!(layout.groups()[0].name, "Remake Projects");
    for path in paths {
        assert_eq!(layout.pack_title("Remake Projects", path), "Remake Projects");
    }
    // The song folders stay inside the pack, as its folders.
    assert_eq!(layout.categories(paths[2])[0], "Mother - LOGIC PRO X");
}

#[test]
fn logicx_bundles_are_one_pack() {
    let paths = [
        "Song Starters/Night.logicx/Media/Audio Files/a.wav",
        "Song Starters/Dawn.logicx/Media/Audio Files/b.wav",
        "Song Starters/Rain.logicx/Alternatives/000/Freeze Files/c.aif",
    ];
    let layout = Layout::detect("Song Starters Bundle", paths);
    assert_eq!(layout.groups().len(), 1, "{:?}", layout.groups());
}
