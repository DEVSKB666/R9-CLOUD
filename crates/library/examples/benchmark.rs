use rusqlite::params;
use samplevault_library::*;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let temp = tempfile::TempDir::new()?;
    let library = Library::open(LibraryConfig {
        data_dir: temp.path().join("data"),
        music_dir: temp.path().join("music"),
        min_free_bytes: 0,
    })?;
    let mut db = library.connect()?;
    let start = Instant::now();
    let tx = db.transaction()?;
    {
        let mut insert = tx.prepare("INSERT INTO samples VALUES(?1,?1,?2,'','',NULL,0,0)")?;
        for i in 0..100_000 {
            let id = format!("{i:064x}");
            let sample = Sample {
                id: id.clone(),
                pack_product: String::new(),
                folder_path: String::new(),
                name: format!(
                    "{} {} loop {i:06}",
                    if i % 2 == 0 { "Techno" } else { "House" },
                    if i % 3 == 0 { "kick" } else { "synth" }
                ),
                filename: format!("sample_{i}.wav"),
                pack: format!("Pack {}", i % 200),
                pack_id: String::new(),
                pack_series_id: String::new(),
                pack_series_name: String::new(),
                pack_genre: String::new(),
                cover_asset_id: None,
                category_ids: vec![],
                instrument: if i % 3 == 0 { "Drums" } else { "Synth" }.into(),
                genre: if i % 2 == 0 { "Techno" } else { "House" }.into(),
                kind: "Loop".into(),
                bpm: Some(80.0 + (i % 80) as f64),
                key: Some("C minor".into()),
                duration: 8.0,
                sample_rate: 44100,
                channels: 2,
                bytes: 2_000_000,
                tags: vec!["analog".into(), "warm".into()],
                waveform: vec![0.5; 160],
                waveform_envelope: None,
                waveform_v3: None,
                waveform_duration: None,
                features: vec![0.05; 22],
                favorite: i % 10 == 0,
                source: "benchmark".into(),
                local_available: false,
                ready: false,
                color: "mint".into(),
                cloud_state: "local".into(),
                analysis_state: "ready".into(),
                created_at: i,
            };
            insert.execute(params![id, serde_json::to_string(&sample)?])?;
        }
    }
    tx.commit()?;
    db.execute_batch("ANALYZE; PRAGMA wal_checkpoint(TRUNCATE);")?;
    let indexing_ms = start.elapsed().as_millis();
    let cases = [
        "Techno kick",
        "House synth",
        "analog warm",
        "loop 005",
        "Techno",
        "missing sample",
    ];
    let mut timings = vec![];
    for n in 0..120 {
        let query = SearchQuery {
            text: cases[n % cases.len()].into(),
            limit: Some(100),
            ..Default::default()
        };
        let now = Instant::now();
        let result = library.search(&query)?;
        assert!(result.samples.len() <= 100);
        timings.push(now.elapsed().as_secs_f64() * 1000.0);
    }
    timings.sort_by(f64::total_cmp);
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"dataset":"100,000 synthetic metadata records with 160-bin waveforms; no real audio copied","records":100000,"queries":timings.len(),"indexingMs":indexing_ms,"p50Ms":timings[timings.len()/2],"p95Ms":timings[(timings.len() as f64*0.95) as usize],"maxMs":timings.last(),"targetP95Ms":200,"passed":timings[(timings.len() as f64*0.95) as usize]<200.0})
        )?
    );
    Ok(())
}
