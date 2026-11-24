//! Synthetic range-I/O comparison. No network latency or full extraction throughput claims.
use samplevault_library::archive;
use std::{
    collections::VecDeque,
    io::{Cursor, Read, Seek, SeekFrom, Write},
    sync::Arc,
    time::Instant,
};
struct Pages {
    bytes: Arc<Vec<u8>>,
    position: u64,
    cache: VecDeque<(u64, Vec<u8>)>,
    requests: u64,
    received: u64,
}
impl Pages {
    fn new(bytes: Arc<Vec<u8>>) -> Self {
        Self {
            bytes,
            position: 0,
            cache: VecDeque::new(),
            requests: 0,
            received: 0,
        }
    }
}
impl Read for Pages {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() || self.position >= self.bytes.len() as u64 {
            return Ok(0);
        }
        let start = self.position / (64 * 1024) * (64 * 1024);
        let index = if let Some(i) = self.cache.iter().position(|(p, _)| *p == start) {
            i
        } else {
            let end = (start as usize + 64 * 1024).min(self.bytes.len());
            let data = self.bytes[start as usize..end].to_vec();
            self.requests += 1;
            self.received += data.len() as u64;
            if self.cache.len() == 4 {
                self.cache.pop_front();
            }
            self.cache.push_back((start, data));
            self.cache.len() - 1
        };
        let (_, data) = &self.cache[index];
        let offset = (self.position - start) as usize;
        let n = out.len().min(data.len() - offset);
        out[..n].copy_from_slice(&data[offset..offset + n]);
        self.position += n as u64;
        Ok(n)
    }
}
impl Seek for Pages {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let position = match from {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(n) => self.position as i128 + n as i128,
            SeekFrom::End(n) => self.bytes.len() as i128 + n as i128,
        };
        if position < 0 || position > self.bytes.len() as i128 {
            return Err(std::io::Error::other("outside source"));
        }
        self.position = position as u64;
        Ok(self.position)
    }
}
fn main() -> anyhow::Result<()> {
    let count = 1000;
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let data = vec![0; 64 * 1024];
    for i in 0..count {
        writer.start_file(
            format!("Bundle/Pack {i}/Drums/kick.wav"),
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )?;
        writer.write_all(&data)?;
    }
    let bytes = Arc::new(writer.finish()?.into_inner());
    let size = bytes.len() as u64;
    let mut modern = Pages::new(bytes.clone());
    let start = Instant::now();
    let entries = archive::directory(&mut modern, size, 128 * 1024 * 1024)?;
    let modern_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!(entries.len(), count);
    let legacy = Pages::new(bytes);
    let start = Instant::now();
    let mut old = zip::ZipArchive::new(legacy)?;
    let indices = archive::safe_audio_indices(&mut old, 128 * 1024 * 1024)?;
    assert_eq!(indices.len(), count);
    let legacy_ms = start.elapsed().as_secs_f64() * 1000.;
    let old = old.into_inner();
    assert!(modern.requests < 10);
    assert!(old.requests > 900);
    let report = serde_json::json!({"fixture":"synthetic, stored entries, 64 KiB range pages, 4-page cache","files":count,"archiveBytes":size,"centralOnly":{"requests":modern.requests,"receivedBytes":modern.received,"localMs":modern_ms},"legacyHeaderWalk":{"requests":old.requests,"receivedBytes":old.received,"localMs":legacy_ms},"limitations":"Simulates range transfer counts. Local timings are not Google Drive throughput or end-to-end ingestion latency."});
    println!("{}", serde_json::to_string_pretty(&report)?);
    std::fs::create_dir_all("artifacts")?;
    std::fs::write(
        "artifacts/zip-index-benchmark.json",
        serde_json::to_string_pretty(&report)?,
    )?;
    Ok(())
}
