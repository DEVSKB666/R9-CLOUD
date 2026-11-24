use crate::{
    audio::{self, Audio},
    Library, SamplePatch,
};
use anyhow::Result;
use rand::{rngs::StdRng, Rng, SeedableRng};
use std::f32::consts::TAU;

pub fn seed(library: &Library) -> Result<()> {
    if library.get_value("demo_seeded")?.is_some() {
        return Ok(());
    }
    let root = library.config.data_dir.join("Original demo sounds");
    std::fs::create_dir_all(&root)?;
    let sounds = [
        (
            "Midnight Circuit",
            "Drums",
            "Techno",
            "Warehouse drums",
            128.0,
            "C minor",
            "mint",
            0,
        ),
        (
            "Midnight Circuit",
            "Bass",
            "Techno",
            "Sub motion",
            128.0,
            "C minor",
            "mint",
            1,
        ),
        (
            "Midnight Circuit",
            "Synth",
            "Techno",
            "Glass arpeggio",
            128.0,
            "C minor",
            "mint",
            2,
        ),
        (
            "Midnight Circuit",
            "FX",
            "Techno",
            "Afterglow texture",
            128.0,
            "C minor",
            "mint",
            3,
        ),
        (
            "Velvet Hours",
            "Drums",
            "House",
            "Dusty four on the floor",
            120.0,
            "F minor",
            "amber",
            4,
        ),
        (
            "Velvet Hours",
            "Bass",
            "House",
            "Warm analog bass",
            120.0,
            "F minor",
            "amber",
            5,
        ),
        (
            "Velvet Hours",
            "Keys",
            "House",
            "Late night chords",
            120.0,
            "F minor",
            "amber",
            6,
        ),
        (
            "Velvet Hours",
            "Percussion",
            "House",
            "Loose shaker groove",
            120.0,
            "F minor",
            "amber",
            7,
        ),
        (
            "Dream State",
            "Synth",
            "Ambient",
            "Soft focus pad",
            90.0,
            "A minor",
            "violet",
            8,
        ),
        (
            "Dream State",
            "Keys",
            "Ambient",
            "Distant piano",
            90.0,
            "A minor",
            "violet",
            9,
        ),
        (
            "Dream State",
            "FX",
            "Ambient",
            "Tape atmosphere",
            90.0,
            "A minor",
            "violet",
            10,
        ),
        (
            "Dream State",
            "Bass",
            "Ambient",
            "Slow bloom bass",
            90.0,
            "A minor",
            "violet",
            11,
        ),
        (
            "Pocket Science",
            "Drums",
            "Hip Hop",
            "Crushed pocket",
            85.0,
            "D minor",
            "rose",
            12,
        ),
        (
            "Pocket Science",
            "Bass",
            "Hip Hop",
            "Round low end",
            85.0,
            "D minor",
            "rose",
            13,
        ),
        (
            "Pocket Science",
            "Keys",
            "Hip Hop",
            "Sunday keys",
            85.0,
            "D minor",
            "rose",
            14,
        ),
        (
            "Pocket Science",
            "Percussion",
            "Hip Hop",
            "Organic clicks",
            85.0,
            "D minor",
            "rose",
            15,
        ),
        (
            "Analog Objects",
            "Drums",
            "Electronic",
            "Deep kick",
            0.0,
            "",
            "blue",
            16,
        ),
        (
            "Analog Objects",
            "Drums",
            "Electronic",
            "Snappy snare",
            0.0,
            "",
            "blue",
            17,
        ),
        (
            "Analog Objects",
            "Drums",
            "Electronic",
            "Air hi hat",
            0.0,
            "",
            "blue",
            18,
        ),
        (
            "Analog Objects",
            "FX",
            "Electronic",
            "Reverse spark",
            0.0,
            "",
            "blue",
            19,
        ),
        (
            "Neon Coast",
            "Drums",
            "Pop",
            "Bright pop groove",
            110.0,
            "G major",
            "cyan",
            20,
        ),
        (
            "Neon Coast",
            "Synth",
            "Pop",
            "Neon lead",
            110.0,
            "G major",
            "cyan",
            21,
        ),
        (
            "Neon Coast",
            "Keys",
            "Pop",
            "Summer chord loop",
            110.0,
            "G major",
            "cyan",
            22,
        ),
        (
            "Neon Coast",
            "Bass",
            "Pop",
            "Rubber bass",
            110.0,
            "G major",
            "cyan",
            23,
        ),
    ];
    for (pack, instrument, genre, name, bpm, key, color, index) in sounds {
        let dir = root.join(pack);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.wav", name.replace(' ', "_")));
        if !path.exists() {
            audio::write_wav(&path, &synthesize(instrument, bpm, index))?;
        }
        let patch = SamplePatch {
            name: Some(name.into()),
            pack: Some(pack.into()),
            instrument: Some(instrument.into()),
            genre: Some(genre.into()),
            kind: Some(if bpm > 0.0 { "Loop" } else { "One-shot" }.into()),
            bpm: if bpm > 0.0 { Some(bpm) } else { None },
            key: Some(key.into()),
            tags: Some(vec![
                genre.to_lowercase(),
                instrument.to_lowercase(),
                "original demo".into(),
                if index % 2 == 0 { "warm" } else { "analog" }.into(),
            ]),
        };
        if let Some(mut sample) = library.import_file("demo", &path, "demo", Some(patch))? {
            sample.color = color.into();
            library.connect()?.execute(
                "UPDATE samples SET payload=?1 WHERE id=?2",
                rusqlite::params![serde_json::to_string(&sample)?, sample.id],
            )?;
        }
    }
    library.set_value("demo_seeded", "v1")?;
    Ok(())
}

pub fn synthesize(instrument: &str, bpm: f64, seed: u64) -> Audio {
    let sr = 44100;
    let duration = if bpm > 0.0 {
        8.0 * 60.0 / bpm
    } else {
        if seed == 16 {
            0.65
        } else {
            0.4
        }
    };
    let count = (duration * sr as f64) as usize;
    let mut samples = vec![0.0; count * 2];
    let mut rng = StdRng::seed_from_u64(seed + 4189);
    let beat = if bpm > 0.0 { 60.0 / bpm } else { 1.0 };
    let root = [130.8128_f32, 174.6141, 220.0, 146.8324, 195.9977][(seed as usize / 4) % 5];
    let mut smooth = 0.0;
    for i in 0..count {
        let t = i as f64 / sr as f64;
        let b = t / beat;
        let phase = b.fract() as f32;
        let noise = rng.gen_range(-1.0_f32..1.0);
        smooth = smooth * 0.94 + noise * 0.06;
        let kick = |p: f32| {
            ((TAU * (48.0 * p * beat as f32 + 4.0 * (1.0 - (-p * 35.0).exp()))).sin())
                * (-p * 18.0).exp()
        };
        let v = match instrument {
            "Drums" if bpm == 0.0 && seed == 16 => kick(t as f32),
            "Drums" if bpm == 0.0 && seed == 17 => {
                noise * (-t as f32 * 18.0).exp() * 0.65
                    + (TAU * 180.0 * t as f32).sin() * (-t as f32 * 25.0).exp() * 0.25
            }
            "Drums" if bpm == 0.0 => noise * (-t as f32 * 45.0).exp() * 0.4,
            "Drums" => {
                kick(phase) * 0.65
                    + noise * (-((b * 2.0).fract() as f32) * 50.0).exp() * 0.12
                    + if (b.floor() as i32) % 2 == 1 {
                        noise * (-phase * 25.0).exp() * 0.35
                    } else {
                        0.0
                    }
            }
            "Percussion" => {
                noise
                    * (-((b * 4.0).fract() as f32) * 35.0).exp()
                    * 0.32
                    * (0.65 + 0.35 * (b.floor() as f32).sin().abs())
            }
            "Bass" => {
                let f = root / 2.0
                    * if (b.floor() as u32) % 8 >= 6 {
                        1.5
                    } else {
                        1.0
                    };
                ((TAU * f * t as f32).sin() * 0.65 + (TAU * f * 2.0 * t as f32).sin() * 0.15)
                    * (-phase * 4.0).exp()
            }
            "Keys" => {
                [1.0_f32, 1.189207, 1.498307]
                    .iter()
                    .map(|m| (TAU * root * m * t as f32).sin())
                    .sum::<f32>()
                    * 0.21
                    * (-((b / 2.0).fract() as f32) * 2.0).exp()
            }
            "Synth" => {
                let intervals = [1.0_f32, 1.189207, 1.498307, 2.0];
                let f = root * intervals[((b * 2.0) as usize) % 4];
                ((TAU * f * t as f32).sin() + 0.22 * (TAU * f * 2.0 * t as f32).sin())
                    * 0.36
                    * (-((b * 2.0).fract() as f32) * 2.0).exp()
            }
            _ => smooth * 0.8 + (TAU * root * 0.5 * t as f32).sin() * 0.1,
        };
        let fade = (t / 0.006).min(1.0) as f32 * ((duration - t) / 0.015).min(1.0) as f32;
        let pan = (TAU * 0.13 * t as f32).sin() * 0.07;
        samples[i * 2] = v * fade * (1.0 - pan);
        samples[i * 2 + 1] = v * fade * (1.0 + pan);
    }
    Audio {
        samples,
        sample_rate: sr,
        channels: 2,
    }
}
