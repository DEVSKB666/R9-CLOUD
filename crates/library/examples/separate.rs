//! Command-line stem separation, used for parity checks against Demucs.
//!
//!   cargo run --release -p samplevault-library --example separate -- \
//!       <runtime_dir> <model.ts.pt> <input audio> <out_dir> [--hq] [--mode standard]

use anyhow::{Context, Result};
use samplevault_library::{
    audio::{decode_long, write_wav},
    stems::{separate, Mode, Options, Stem},
    stems_torch::TorchModel,
};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Instant};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    anyhow::ensure!(positional.len() >= 4, "usage: separate <runtime_dir> <model> <input> <out_dir> [--hq] [--mode standard|extra]");
    let runtime = PathBuf::from(positional[0]);
    let model_file = PathBuf::from(positional[1]);
    let input = PathBuf::from(positional[2]);
    let out_dir = PathBuf::from(positional[3]);
    let mode = if args.iter().any(|a| a == "--standard") {
        Mode::Standard
    } else {
        Mode::ExtraResidual
    };
    let opts = Options {
        stems: Stem::ALL.to_vec(),
        mode,
        hq: args.iter().any(|a| a == "--hq"),
        ..Options::default()
    };
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let t0 = Instant::now();
    let mut model = TorchModel::load(&runtime, &model_file, threads, true)?;
    eprintln!("loaded in {:.1}s (gpu: {})", t0.elapsed().as_secs_f32(), model.uses_gpu());
    let audio = decode_long(&input).context("decode")?;
    let t1 = Instant::now();
    let stems = separate(
        &mut model,
        &audio,
        &opts,
        &mut |stage, done, total| eprint!("\r{stage:?} {done}/{total}   "),
        &AtomicBool::new(false),
    )?;
    eprintln!(
        "\nseparated {:.1}s of audio in {:.1}s",
        audio.duration(),
        t1.elapsed().as_secs_f32()
    );
    std::fs::create_dir_all(&out_dir)?;
    for s in stems {
        let path = out_dir.join(format!("{}.wav", s.name));
        write_wav(&path, &s.audio)?;
        println!("{}", path.display());
    }
    Ok(())
}
