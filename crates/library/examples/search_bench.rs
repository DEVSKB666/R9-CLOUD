//! Time library searches and filter counts against a real library copy:
//! `SEARCH_BENCH_DIR=<dir with library.sqlite> cargo run --release -p samplevault-library --example search_bench`
//! Never point it at a live library: opening it runs migrations.
use samplevault_library::*;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let dir = std::path::PathBuf::from(std::env::var("SEARCH_BENCH_DIR")?);
    let library = Library::open(LibraryConfig { data_dir: dir.clone(), music_dir: dir.join("music"), min_free_bytes: 0 })?;
    let q = |f: &dyn Fn(&mut SearchQuery)| {
        let mut query: SearchQuery = serde_json::from_value(serde_json::json!({"text": "", "offset": 0, "limit": 100})).unwrap();
        f(&mut query);
        query
    };
    let cases: Vec<(&str, SearchQuery)> = vec![
        ("all", q(&|_| {})),
        ("all again", q(&|_| {})),
        ("genre House", q(&|x| x.genre = Some("House".into()))),
        ("instrument Drums", q(&|x| x.instrument = Some("Drums".into()))),
        ("type kick", q(&|x| x.types = vec!["kick".into()])),
        ("text kick", q(&|x| x.text = "kick".into())),
        ("text 'dark 808'", q(&|x| x.text = "dark 808".into())),
        ("text kick + Drums + key", q(&|x| { x.text = "kick".into(); x.instrument = Some("Drums".into()); x.key_root = Some("C".into()); })),
        ("bpm 120-130 sort name", q(&|x| { x.bpm_min = Some(120.0); x.bpm_max = Some(130.0); x.sort = Some("name".into()); })),
        ("page 50", q(&|x| x.offset = 5000)),
        ("typed house (old: genre)", q(&|x| x.genre = Some("House".into()))),
        ("typed house (new)", q(&|x| { x.text_genre = Some("House".into()); x.text_genre_phrase = Some("house".into()); })),
        ("typed dnb (old: genre)", q(&|x| x.genre = Some("Drum & Bass".into()))),
        ("typed dnb (new)", q(&|x| { x.text_genre = Some("Drum & Bass".into()); x.text_genre_phrase = Some("dnb".into()); })),
        ("typed afro (new)", q(&|x| { x.text_genre = Some("Afro House".into()); x.text_genre_phrase = Some("afro".into()); })),
    ];
    for (name, query) in &cases {
        let started = Instant::now();
        let result = library.search(query)?;
        let search = started.elapsed();
        let started = Instant::now();
        library.smart_facets(query)?;
        println!("{name:28} search {:>7.1} ms  facets {:>7.1} ms  total {}", search.as_secs_f64() * 1e3, started.elapsed().as_secs_f64() * 1e3, result.total);
    }
    Ok(())
}
