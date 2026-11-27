//! Run library queries the way the app does: `search_check <data_dir> '<SearchQuery JSON>'`.
use samplevault_library::*;
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("data dir"));
    let q: SearchQuery = serde_json::from_str(&std::env::args().nth(2).unwrap_or_else(|| "{}".into())).expect("query json");
    let lib = Library::open(LibraryConfig { data_dir: dir.clone(), music_dir: dir.join("music"), min_free_bytes: 0 }).unwrap();
    for round in 0..2 {
        let t = std::time::Instant::now();
        match lib.search(&q) {
            Ok(r) => println!("search round {round}: {} results in {:?}", r.total, t.elapsed()),
            Err(e) => println!("search round {round}: ERROR {e:#}"),
        }
        let t = std::time::Instant::now();
        match lib.smart_facets(&q) {
            Ok(f) => println!("facets round {round}: {} chips in {:?}", f.chips.len(), t.elapsed()),
            Err(e) => println!("facets round {round}: ERROR {e:#}"),
        }
        let t = std::time::Instant::now();
        match lib.pack_profiles() {
            Ok(p) => println!("pack_profiles round {round}: {} packs in {:?}", p.len(), t.elapsed()),
            Err(e) => println!("pack_profiles round {round}: ERROR {e:#}"),
        }
    }
}
