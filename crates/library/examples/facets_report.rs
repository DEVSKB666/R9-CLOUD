//! Print smart facets for a copy of a real library: `facets_report <data_dir>`.
use samplevault_library::*;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("data dir"));
    let lib = Library::open(LibraryConfig { data_dir: dir.clone(), music_dir: dir.join("music"), min_free_bytes: 0 }).unwrap();
    let t = std::time::Instant::now();
    let all = lib.smart_facets(&SearchQuery::default()).unwrap();
    println!("first call (classifies everything): {:?}", t.elapsed());
    let classified: u64 = all.instruments.iter().map(|i| i.count).sum();
    println!("sounds {}  with a real instrument {}", all.total, classified);
    println!(
        "instruments: {}",
        all.instruments
            .iter()
            .map(|i| format!("{} {} [{}]", i.value, i.count, i.types.iter().take(6).map(|t| format!("{} {}", t.value, t.count)).collect::<Vec<_>>().join(", ")))
            .collect::<Vec<_>>()
            .join("\n             ")
    );
    println!("genres: {}", all.genres.iter().map(|g| format!("{} {}", g.value, g.count)).collect::<Vec<_>>().join(", "));
    for ctx in [None, Some("Drums"), Some("FX"), Some("Synth"), Some("Vocals"), Some("Bass"), Some("Percussion")] {
        let q = SearchQuery { instrument: ctx.map(Into::into), ..Default::default() };
        let t = std::time::Instant::now();
        let f = lib.smart_facets(&q).unwrap();
        println!(
            "\n[{}] {} results, {:?}: {}",
            ctx.unwrap_or("All"),
            f.total,
            t.elapsed(),
            f.chips.iter().map(|c| format!("{} {}", c.value, c.count)).collect::<Vec<_>>().join(", ")
        );
    }
    pack_genre_report(&lib);
    let t = std::time::Instant::now();
    let kicks = lib
        .search(&SearchQuery { instrument: Some("Drums".into()), types: vec!["kick".into()], limit: Some(12), ..Default::default() })
        .unwrap();
    println!(
        "\nDrums > kick: {} results in {:?}; names: {}",
        kicks.total,
        t.elapsed(),
        kicks.samples.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(" | ")
    );
}

#[allow(dead_code)]
fn timings(lib: &Library) {
    for (label, q) in [
        ("plain", SearchQuery { limit: Some(100), ..Default::default() }),
        ("Drums", SearchQuery { instrument: Some("Drums".into()), limit: Some(100), ..Default::default() }),
        ("Drums+kick", SearchQuery { instrument: Some("Drums".into()), types: vec!["kick".into()], limit: Some(100), ..Default::default() }),
        ("text kick", SearchQuery { text: "kick".into(), limit: Some(100), ..Default::default() }),
    ] {
        let t = std::time::Instant::now();
        let r = lib.search(&q).unwrap();
        println!("search {label}: {} in {:?}", r.total, t.elapsed());
    }
}

#[allow(dead_code)]
pub fn pack_genre_report(lib: &Library) {
    let profiles = lib.pack_profiles().unwrap();
    let db = lib.connect().unwrap();
    let mut q = db.prepare("SELECT DISTINCT COALESCE(NULLIF(json_extract(payload,'$.packId'),''),json_extract(payload,'$.pack')), json_extract(payload,'$.pack') FROM samples").unwrap();
    let names: std::collections::HashMap<String, String> = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).unwrap().flatten().collect();
    let mut rows: Vec<_> = names.iter().map(|(id, name)| (name.clone(), samplevault_library::library::pack_label(id, name, &profiles, &names))).collect();
    rows.sort();
    for (name, label) in rows {
        println!("pack {name:.60} -> {label}");
    }
}
