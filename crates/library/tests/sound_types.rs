use rusqlite::params;
use r9_cloud_library::{library::SmartFacets, *};
use serde_json::json;
use std::time::Instant;
use tempfile::TempDir;

fn library(temp: &TempDir) -> Library {
    Library::open(LibraryConfig { data_dir: temp.path().join("data"), music_dir: temp.path().join("music"), min_free_bytes: 0 }).unwrap()
}

type Row = (&'static str, &'static str, &'static str, &'static str, &'static str);

/// Insert catalog rows the way cloud sync does: tags = [instrument, pack, folders…].
fn insert(lib: &Library, start: usize, rows: &[Row]) {
    let db = lib.connect().unwrap();
    let tx = db.unchecked_transaction().unwrap();
    for (n, (name, instrument, pack, folder, kind)) in rows.iter().enumerate() {
        let i = start + n;
        let id = format!("s{i}");
        let mut tags = vec![instrument.to_string(), pack.to_string()];
        tags.extend(folder.split('/').filter(|f| !f.is_empty()).map(String::from));
        let payload = json!({
            "id": id, "name": name, "filename": format!("{name}.wav"), "pack": pack, "folderPath": folder,
            "instrument": instrument, "genre": "Uncategorized", "kind": kind, "bpm": null, "key": null,
            "duration": 1.0, "sampleRate": 44100, "channels": 2, "bytes": 1, "tags": tags, "waveform": [],
            "features": [], "favorite": false, "source": "cloud", "localAvailable": false, "ready": false,
            "color": "mint", "cloudState": "remote", "createdAt": i as i64,
        });
        tx.execute("INSERT INTO samples VALUES(?1,?2,?3,'','cloud',NULL,1,0)", params![id, format!("hash{i}"), payload.to_string()]).unwrap();
    }
    tx.commit().unwrap();
}

fn q(instrument: Option<&str>, types: &[&str], exclude: &[&str]) -> SearchQuery {
    SearchQuery {
        instrument: instrument.map(Into::into),
        types: types.iter().map(|t| t.to_string()).collect(),
        exclude_types: exclude.iter().map(|t| t.to_string()).collect(),
        limit: Some(200),
        ..Default::default()
    }
}

fn catalog() -> Vec<Row> {
    let mut rows = Vec::new();
    for i in 0..40 {
        rows.push((["Kick 01", "Snare 02", "Open Hat 3", "Clap 4"][i % 4], "Drums", "HIT KIT V3", "HK Drums/One_Shots", "One-shot"));
    }
    for i in 0..20 {
        rows.push((["Riser Long", "Impact Boom", "Sweep Up", "Foley Coin"][i % 4], "FX", "HIT KIT V3", "HK SFX", "One-shot"));
    }
    for i in 0..20 {
        rows.push((["Lead Saw", "Pad Warm", "Arp Bright", "Pluck Short"][i % 4], "Synth", "Lonely Studios Horizons Melodic Dubstep Sample Pack", "Synth Loops", "Loop"));
    }
    // Filed under "Other" by the catalog.
    for i in 0..8 {
        rows.push((["KSHMR Kick 9", "KSHMR 808 Long"][i % 2], "Other", "Sounds of KSHMR", "", "One-shot"));
    }
    rows
}

fn chip_names(f: &SmartFacets) -> Vec<&str> {
    f.chips.iter().map(|c| c.value.as_str()).collect()
}

#[test]
fn chips_follow_the_current_filter_and_never_show_pack_or_folder_noise() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    insert(&lib, 0, &catalog());
    let all = lib.smart_facets(&q(None, &[], &[])).unwrap();
    assert!(!chip_names(&all).contains(&"guitar"), "{:?}", chip_names(&all));
    let drums = lib.smart_facets(&q(Some("Drums"), &[], &[])).unwrap();
    let names = chip_names(&drums);
    for t in ["kick", "snare", "hi-hat", "clap"] {
        assert!(names.contains(&t), "{t} in {names:?}");
    }
    assert!(!names.contains(&"riser"), "only what the Drums results contain");
    // "HIT" in "HIT KIT V3" never counts as an impact: only the 5 "Impact Boom" sounds.
    let fx = lib.smart_facets(&q(Some("FX"), &[], &[])).unwrap();
    assert_eq!(fx.chips.iter().find(|c| c.value == "impact").unwrap().count, 5);
}

#[test]
fn instruments_come_with_their_sound_types_and_other_sounds_are_recovered() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    insert(&lib, 0, &catalog());
    let f = lib.smart_facets(&q(None, &[], &[])).unwrap();
    let drums = f.instruments.iter().find(|i| i.value == "Drums").unwrap();
    assert_eq!(drums.count, 44, "40 drums + 4 'Other' kicks recovered");
    assert_eq!(drums.types.iter().find(|t| t.value == "kick").unwrap().count, 14);
    let bass = f.instruments.iter().find(|i| i.value == "Bass").unwrap();
    assert_eq!((bass.count, bass.types[0].value.as_str()), (4, "808"));
    assert!(!f.instruments.iter().any(|i| i.value == "Other"));
    // Picking Drums now finds the recovered KSHMR kicks too.
    let kicks = lib.search(&q(Some("Drums"), &["kick"], &[])).unwrap();
    assert_eq!(kicks.total, 14);
    // Genre comes from the pack title when the catalog says Uncategorized.
    assert_eq!(f.genres.iter().find(|g| g.value == "Melodic Dubstep").unwrap().count, 20);
}

#[test]
fn include_exclude_and_legacy_tags() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    insert(&lib, 0, &catalog());
    let kicks = lib.search(&q(None, &["kick"], &[])).unwrap();
    assert_eq!(kicks.total, 14);
    assert!(kicks.samples.iter().all(|s| s.name.contains("Kick")));
    let no_kicks = lib.search(&q(Some("Drums"), &[], &["kick"])).unwrap();
    assert_eq!(no_kicks.total, 30, "44 drums minus 14 kicks");
    let f = lib.smart_facets(&q(Some("Drums"), &[], &["kick"])).unwrap();
    assert_eq!((f.chips[0].value.as_str(), f.chips[0].state), ("kick", "exclude"), "active chips first");
    // Saved filters from before: raw folder tag and the old single-type tag.
    let raw = SearchQuery { tag: Some("HK SFX".into()), limit: Some(200), ..Default::default() };
    assert_eq!(lib.search(&raw).unwrap().total, 20);
    let legacy = SearchQuery { tag: Some("snare".into()), limit: Some(200), ..Default::default() };
    assert_eq!(lib.search(&legacy).unwrap().total, 10);
}

#[test]
fn chips_that_do_not_narrow_or_repeat_the_instrument_are_dropped() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    // 13 chords + 3 leads: "chord" is 13/16 = 81% of the results.
    let mut rows: Vec<Row> = vec![("Guitar Chord 1", "Guitar", "Pack", "Guitar_Loops", "Loop"); 13];
    rows.extend(vec![("Guitar Lead 2", "Guitar", "Pack", "Guitar_Loops", "Loop"); 3]);
    insert(&lib, 0, &rows);
    let f = lib.smart_facets(&q(Some("Guitar"), &[], &[])).unwrap();
    assert_eq!(chip_names(&f), ["lead"]);
}

#[test]
fn new_and_changed_sounds_are_classified_automatically() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    insert(&lib, 0, &catalog()[..4]);
    assert_eq!(lib.search(&q(None, &["snare"], &[])).unwrap().total, 1);
    insert(&lib, 100, &[("Snare Late", "Drums", "P", "", "One-shot"), ("Riser New", "Other", "P", "", "One-shot")]);
    assert_eq!(lib.search(&q(None, &["snare"], &[])).unwrap().total, 2, "new sound classified");
    assert_eq!(lib.search(&q(Some("FX"), &["riser"], &[])).unwrap().total, 1, "new 'Other' riser filed under FX");
    // A renamed sound is reclassified.
    let db = lib.connect().unwrap();
    db.execute("UPDATE samples SET payload=json_set(payload,'$.name','Clap Renamed') WHERE id='s100'", []).unwrap();
    assert_eq!(lib.search(&q(None, &["snare"], &[])).unwrap().total, 1);
    assert_eq!(lib.search(&q(None, &["clap"], &[])).unwrap().total, 2);
}

/// Speed on a catalog the size of production. Targets are for release builds;
/// run `cargo test --release -p r9-cloud-library --test sound_types -- --nocapture`.
#[test]
fn facets_stay_fast_on_a_catalog_the_size_of_production() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    let base = catalog();
    let rows: Vec<Row> = (0..21_000).map(|i| base[i % base.len()]).collect();
    insert(&lib, 0, &rows);
    let started = Instant::now();
    lib.smart_facets(&q(None, &[], &[])).unwrap();
    let first = started.elapsed();
    let started = Instant::now();
    let f = lib.smart_facets(&q(Some("Drums"), &[], &[])).unwrap();
    let facets = started.elapsed();
    let started = Instant::now();
    let r = lib.search(&q(Some("Drums"), &["kick"], &[])).unwrap();
    let search = started.elapsed();
    lib.connect().unwrap().execute("UPDATE samples SET payload=json_set(payload,'$.bpm',70+length(id)*7+(json_extract(payload,'$.createdAt')%110),'$.key','F minor')", []).unwrap();
    let project = SearchQuery { match_bpm: Some(140.), match_half_double: true, match_key: Some("F minor".into()), sort: Some("match".into()), ..Default::default() };
    let started = Instant::now();
    let near = lib.search(&project).unwrap();
    let matched = started.elapsed();
    let started = Instant::now();
    lib.matching_packs(&project).unwrap();
    let packs = started.elapsed();
    println!("21k sounds: classify all {first:?}; facets {facets:?}; search Drums+kick {search:?} ({} results); project match {matched:?} ({} results), packs {packs:?}", r.total, near.total);
    assert!(near.total > 0);
    assert!(!f.chips.is_empty());
    if !cfg!(debug_assertions) {
        assert!(first.as_millis() < 1500, "classification {first:?}");
        assert!(facets.as_millis() < 60, "facets {facets:?}");
        assert!(search.as_millis() < 60, "search {search:?}");
        assert!(matched.as_millis() < 250, "project match {matched:?}");
    }
}

#[test]
fn unrelated_updates_do_not_reclassify() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    insert(&lib, 0, &catalog()[..4]);
    lib.smart_facets(&q(None, &[], &[])).unwrap();
    let generation = || lib.connect().unwrap().query_row("SELECT value FROM settings WHERE key='sample_facets_generation'", [], |r| r.get::<_, String>(0)).unwrap();
    let before = generation();
    // A favourite (or waveform/cover) update touches the payload but not the categories.
    lib.connect().unwrap().execute("UPDATE samples SET payload=json_set(payload,'$.favorite',1) WHERE id='s0'", []).unwrap();
    lib.smart_facets(&q(None, &[], &[])).unwrap();
    assert_eq!(generation(), before, "no reclassification, no index rebuild");
    let packs = lib.pack_profiles().unwrap();
    assert_eq!(packs["HIT KIT V3"].instrument.as_ref().unwrap().0, "Drums");
}

/// Regression: a library classified by an older build (done table without the
/// newer columns) must rebuild on open, never show a nearly empty library.
#[test]
fn upgrading_an_older_classification_keeps_every_sound_visible() {
    let temp = TempDir::new().unwrap();
    {
        let lib = library(&temp);
        insert(&lib, 0, &catalog());
        lib.smart_facets(&q(None, &[], &[])).unwrap();
        // Simulate the previous schema: version stored, done table without columns.
        let db = lib.connect().unwrap();
        db.execute_batch("DROP TABLE sample_facets_done; CREATE TABLE sample_facets_done(sample_id TEXT PRIMARY KEY, visible INTEGER NOT NULL DEFAULT 1) WITHOUT ROWID;").unwrap();
    }
    let lib = library(&temp); // reopen: migration runs
    let all = lib.search(&q(None, &[], &[])).unwrap();
    assert_eq!(all.total, catalog().len() as u64, "every sound still visible after the upgrade");
    assert_eq!(lib.search(&q(None, &["kick"], &[])).unwrap().total, 14, "and classified again");
}

/// Sounds the classifier has not reached yet are still listed.
#[test]
fn unclassified_sounds_are_listed() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    insert(&lib, 0, &catalog()[..4]);
    lib.search(&q(None, &[], &[])).unwrap();
    // Remove the classification rows as if the classifier lagged behind.
    lib.connect().unwrap().execute_batch("DELETE FROM sample_facets_done WHERE sample_id='s1';").unwrap();
    let db_rows: u64 = lib.connect().unwrap().query_row("SELECT count(*) FROM samples", [], |r| r.get(0)).unwrap();
    let listed = lib.search(&q(None, &[], &[])).unwrap().total;
    assert_eq!(listed, db_rows);
}

#[test]
fn cloud_genres_from_older_catalog_rows_win_over_filename_guesses() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    insert(&lib, 0, &[("Hip Hop Kick", "Drums", "Test Pack", "", "One-shot")]);
    lib.connect().unwrap().execute(
        "UPDATE samples SET payload=json_set(payload,'$.genre','Melodic Bass') WHERE id='s0'",
        [],
    ).unwrap();
    let filter = SearchQuery { genre: Some("Melodic Bass".into()), ..Default::default() };
    assert_eq!(lib.search(&filter).unwrap().total, 1);
}

#[test]
fn search_ignores_standalone_punctuation_and_excludes_hidden_rows_from_the_total() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    let rows = [
        ("Drum Bass Loop", "Drums", "Pack", "", "Loop"),
        ("Drum Bass Hidden", "Drums", "Pack", "", "Loop"),
        ("Drum Fill", "Drums", "Pack", "", "Loop"),
    ];
    insert(&lib, 0, &rows);
    lib.connect().unwrap().execute(
        "UPDATE samples SET payload=json_set(payload,'$.ownerHidden',1) WHERE id='s1'",
        [],
    ).unwrap();

    for text in ["drum bass", "drum & bass", "drum - bass"] {
        let result = lib.search(&SearchQuery { text: text.into(), ..Default::default() }).unwrap();
        assert_eq!(result.total, 1, "{text}");
        assert_eq!(result.samples[0].name, "Drum Bass Loop");
    }
    let punctuation = SearchQuery { text: "-".into(), kind: Some("Loop".into()), ..Default::default() };
    assert_eq!(lib.search(&punctuation).unwrap().total, 2);
}

#[test]
fn desktop_can_search_while_catalog_sync_holds_the_write_lock() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp).with_background_facets();
    insert(&lib, 0, &catalog()[..4]);
    let mut db = lib.connect().unwrap();
    let write = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
    let started = Instant::now();
    assert_eq!(lib.search(&SearchQuery::default()).unwrap().total, 4);
    assert!(started.elapsed().as_secs_f32() < 2.0, "search waited for the write lock");
    write.commit().unwrap();
    assert_eq!(lib.classify_pending().unwrap(), 4);
    assert_eq!(lib.search(&q(None, &["kick"], &[])).unwrap().total, 1);
}

/// Every number in the filter menus equals the list that opens after a click,
/// and that list can be read to its end page by page.
#[test]
fn counts_match_the_list_and_every_page_can_be_read() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    // "KSHMR 808" is filed under Bass, "Drum 808" under Drums; many equal names.
    let mut rows: Vec<Row> = (0..1000).map(|i| catalog()[i % 88]).collect();
    rows.extend(vec![("808 Hit", "Drums", "P", "", "One-shot"); 30]);
    insert(&lib, 0, &rows);
    let count = |query: &SearchQuery| lib.search(query).unwrap().total;
    let f = lib.smart_facets(&q(None, &[], &[])).unwrap();
    for i in &f.instruments {
        assert_eq!(count(&q(Some(&i.value), &[], &[])), i.count, "{}", i.value);
        for t in &i.types {
            assert_eq!(count(&q(Some(&i.value), &[&t.value], &[])), t.count, "{} / {}", i.value, t.value);
        }
    }
    let without = lib.smart_facets(&q(Some("Drums"), &[], &["kick"])).unwrap();
    for c in without.chips.iter().filter(|c| c.state.is_empty()) {
        assert_eq!(count(&q(Some("Drums"), &[&c.value], &["kick"])), c.count, "{}", c.value);
    }
    for sort in [None, Some("name"), Some("bpm"), Some("duration")] {
        let mut seen = std::collections::HashSet::new();
        let mut offset = 0;
        loop {
            let page = lib.search(&SearchQuery { sort: sort.map(Into::into), offset, limit: Some(100), ..Default::default() }).unwrap();
            assert_eq!(page.total, 1030);
            if page.samples.is_empty() {
                break;
            }
            offset += page.samples.len() as u32;
            seen.extend(page.samples.into_iter().map(|s| s.id));
        }
        assert_eq!(seen.len(), 1030, "sorted by {sort:?}: nothing missing, nothing twice");
    }
}

/// Manual check on a copy of a real library:
/// `R9_REAL_LIBRARY=<folder with data/library.sqlite> cargo test --test sound_types -- --ignored --nocapture real_library`
#[test]
#[ignore = "needs a copy of a real library"]
fn real_library_filters_are_complete_and_quick() {
    let root = std::path::PathBuf::from(std::env::var("R9_REAL_LIBRARY").unwrap());
    let lib = Library::open(LibraryConfig { data_dir: root.join("data"), music_dir: root.join("music"), min_free_bytes: 0 }).unwrap();
    lib.classify_pending().unwrap();
    let f = lib.smart_facets(&q(None, &[], &[])).unwrap();
    for i in &f.instruments {
        let started = Instant::now();
        let facets = lib.smart_facets(&q(Some(&i.value), &[], &[])).unwrap();
        let counted = started.elapsed();
        let started = Instant::now();
        let total = lib.search(&q(Some(&i.value), &[], &[])).unwrap().total;
        let first = started.elapsed();
        let mut seen = std::collections::HashSet::new();
        loop {
            let query = SearchQuery { offset: seen.len() as u32, limit: Some(500), ..q(Some(&i.value), &[], &[]) };
            let page = lib.search(&query).unwrap();
            if page.samples.is_empty() {
                break;
            }
            seen.extend(page.samples.into_iter().map(|s| s.id));
        }
        println!("{:<12} menu {:>6} list {total:>6} read {:>6} | filters {counted:?} first page {first:?} chips {}", i.value, i.count, seen.len(), facets.chips.len());
        assert_eq!((i.count, i.count as usize), (total, seen.len()), "{}", i.value);
    }
}

#[test]
fn a_project_finds_sounds_near_its_tempo_and_in_keys_that_mix() {
    let temp = TempDir::new().unwrap();
    let lib = library(&temp);
    insert(&lib, 0, &[
        ("Exact", "Synth", "One", "", "Loop"),
        ("Near", "Synth", "One", "", "Loop"),
        ("Half", "Synth", "Two", "", "Loop"),
        ("Far", "Synth", "Two", "", "Loop"),
        ("Clash", "Synth", "One", "", "Loop"),
        ("Drum Loop", "Drums", "One", "", "Loop"),
        ("Kick", "Drums", "Two", "", "One-shot"),
    ]);
    let db = lib.connect().unwrap();
    for (id, bpm, key) in [("s0", 140., "F minor"), ("s1", 137., "Ab major"), ("s2", 71., "C minor"), ("s3", 120., "F minor"), ("s4", 141., "F# minor"), ("s5", 142., "")] {
        db.execute("UPDATE samples SET payload=json_set(payload,'$.bpm',?2,'$.key',NULLIF(?3,'')) WHERE id=?1", params![id, bpm, key]).unwrap();
    }
    let names = |query: &SearchQuery| -> Vec<String> { lib.search(query).unwrap().samples.into_iter().map(|s| s.name).collect() };
    let fit = SearchQuery { match_bpm: Some(140.), match_half_double: true, sort: Some("match".into()), ..Default::default() };
    assert_eq!(names(&fit), ["Exact", "Clash", "Drum Loop", "Half", "Near"]);
    let in_key = SearchQuery { match_key: Some("F minor".into()), ..fit.clone() };
    assert_eq!(names(&in_key), ["Exact", "Drum Loop", "Half", "Near"]);
    assert_eq!(names(&SearchQuery { match_half_double: false, ..in_key.clone() }), ["Exact", "Drum Loop", "Near"]);
    assert_eq!(names(&SearchQuery { match_range: Some(1.), ..in_key.clone() }), ["Exact"]);
    // One-shots have no tempo: asking for them still finds them.
    assert_eq!(names(&SearchQuery { kind: Some("One-shot".into()), ..in_key.clone() }), ["Kick"]);
    // Counts in the menus follow the match, and packs are ranked by it.
    assert_eq!(lib.smart_facets(&in_key).unwrap().total, 4);
    let packs = lib.matching_packs(&SearchQuery { pack: Some("Two".into()), ..in_key }).unwrap();
    assert_eq!(packs, [PackCount { id: "One".into(), count: 3 }, PackCount { id: "Two".into(), count: 1 }]);
    // Numbers no project has are ignored instead of hiding everything.
    for odd in [f64::NAN, 0., 9999.] {
        assert_eq!(lib.search(&SearchQuery { match_bpm: Some(odd), sort: Some("match".into()), ..Default::default() }).unwrap().total, 7);
    }
}
