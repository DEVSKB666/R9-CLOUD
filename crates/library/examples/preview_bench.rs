//! Preview latency benchmark: the app's old path vs the progressive path, on real CDN
//! objects. Usage: `cargo run --release -p samplevault-library --example preview_bench -- urls.txt`
//!
//! OLD = fresh HTTP/1.1 connection, download the whole file, write it, decode it all
//!       (what `preview_cache::download` + `decode` did before).
//! NEW = warm pooled HTTP/2 connection, stream chunks into the progressive decoder,
//!       time until the first 0.25 s of audio is ready to play.
use samplevault_library::{audio, progressive};
use std::time::{Duration, Instant};

fn client(http1: bool) -> reqwest::Client {
    let b = reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(120));
    (if http1 { b.http1_only() } else { b }).build().unwrap()
}

async fn old_path(url: &str, dir: &std::path::Path) -> (f64, String, usize) {
    let t = Instant::now();
    let r = client(true).get(url).send().await.unwrap();
    let cache = r.headers().get("cf-cache-status").and_then(|v| v.to_str().ok()).unwrap_or("-").to_owned();
    let bytes = r.bytes().await.unwrap();
    let path = dir.join(url.rsplit('/').next().unwrap());
    std::fs::write(&path, &bytes).unwrap();
    let decoded = tokio::task::spawn_blocking(move || audio::decode(&path).unwrap()).await.unwrap();
    assert!(decoded.duration() > 0.0);
    (t.elapsed().as_secs_f64() * 1000.0, cache, bytes.len())
}

async fn new_path(http: &reqwest::Client, url: &str) -> (f64, String, usize) {
    let t = Instant::now();
    let mut r = http.get(url).send().await.unwrap();
    let cache = r.headers().get("cf-cache-status").and_then(|v| v.to_str().ok()).unwrap_or("-").to_owned();
    let ext = url.rsplit('.').next().unwrap_or("").to_owned();
    let growing = progressive::Growing::new();
    let reader = growing.reader(Duration::from_secs(20));
    let (tx, rx) = tokio::sync::oneshot::channel();
    let decode = tokio::task::spawn_blocking(move || {
        let mut tx = Some(tx);
        progressive::decode_progressive(reader, &ext, 0.25, 2.0, |p| {
            if let progressive::Progress::Ready(_) = p {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(t.elapsed().as_secs_f64() * 1000.0);
                }
            }
        })
    });
    let mut total = 0;
    let g = growing.clone();
    let feed = tokio::spawn(async move {
        while let Some(chunk) = r.chunk().await.unwrap() {
            total += chunk.len();
            g.push(&chunk);
        }
        g.finish();
        total
    });
    let ready = rx.await.unwrap();
    let total = feed.await.unwrap();
    decode.await.unwrap().unwrap();
    (ready, cache, total)
}

fn stats(label: &str, mut v: Vec<f64>) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    println!("{label:<34} n={:<3} median={:>6.0} ms  p90={:>6.0} ms  min={:>5.0}  max={:>6.0}", v.len(), p(0.5), p(0.9), v[0], v[v.len() - 1]);
}

#[tokio::main]
async fn main() {
    let file = std::env::args().nth(1).expect("urls file");
    let urls: Vec<String> = std::fs::read_to_string(file).unwrap().lines().filter(|l| !l.is_empty()).map(String::from).collect();
    let half = urls.len() / 2;
    let (a, b) = urls.split_at(half);
    let dir = tempfile::tempdir().unwrap();
    let warm = client(false);
    // Pre-connect (the app does this at launch / on hover).
    let _ = warm.head(&urls[0]).send().await;
    let (mut old_cold, mut new_cold, mut old_hit, mut new_hit) = (vec![], vec![], vec![], vec![]);
    for u in a {
        let (ms, c, n) = old_path(u, dir.path()).await;
        println!("old  {c:<5} {ms:>6.0} ms {:>8} B", n);
        if c == "MISS" { old_cold.push(ms) } else { old_hit.push(ms) }
    }
    for u in b {
        let (ms, c, n) = new_path(&warm, u).await;
        println!("new  {c:<5} {ms:>6.0} ms {:>8} B", n);
        if c == "MISS" { new_cold.push(ms) } else { new_hit.push(ms) }
    }
    // Second pass: every object is now in the edge cache.
    for u in a.iter().chain(b) {
        old_hit.push(old_path(u, dir.path()).await.0);
        new_hit.push(new_path(&warm, u).await.0);
    }
    println!();
    if !old_cold.is_empty() { stats("OLD  first audio, CDN MISS", old_cold); }
    if !new_cold.is_empty() { stats("NEW  first audio, CDN MISS", new_cold); }
    stats("OLD  first audio, CDN HIT", old_hit);
    stats("NEW  first audio, CDN HIT", new_hit);
}
