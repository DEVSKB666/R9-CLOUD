//! Packet-at-a-time decoding: memory use does not grow with track duration.
use crate::audio::{Audio, MediaSource};
use anyhow::{ensure, Context, Result};
use std::io::{Read, Seek, SeekFrom};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{Decoder, DecoderOptions},
    errors::Error,
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo},
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
    units::Time,
};
// Present only encoded audio to the demuxer. Container timestamps/seeks stay
// relative to audio start while network ranges retain original physical offsets.
struct AudioRegion {
    inner: Box<dyn MediaSource>,
    base: u64,
    length: u64,
    position: u64,
    header: Vec<u8>,
}
impl Read for AudioRegion {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if let Some(header) = self
            .header
            .get(self.position as usize..)
            .filter(|bytes| !bytes.is_empty())
        {
            let length = out.len().min(header.len());
            out[..length].copy_from_slice(&header[..length]);
            self.position += length as u64;
            return Ok(length);
        }
        let length = out
            .len()
            .min((self.length - self.position).min(usize::MAX as u64) as usize);
        let n = self.inner.read(&mut out[..length])?;
        self.position += n as u64;
        Ok(n)
    }
}
impl Seek for AudioRegion {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let next = match from {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(n) => self.length as i128 + n as i128,
            SeekFrom::Current(n) => self.position as i128 + n as i128,
        };
        if next < 0 || next > self.length as i128 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Invalid audio seek",
            ));
        }
        let offset = (next as u64).saturating_sub(self.header.len() as u64);
        self.inner.seek(SeekFrom::Start(self.base + offset))?;
        self.position = next as u64;
        Ok(self.position)
    }
}
impl MediaSource for AudioRegion {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.length)
    }
}
/// Inspect only leading ID3 headers using seeks; never read their artwork payload.
pub fn leading_audio_start(source: &mut dyn MediaSource) -> Result<u64> {
    if !source.is_seekable() {
        return Ok(0);
    }
    let Some(length) = source.byte_len() else {
        return Ok(0);
    };
    let mut base = 0;
    for tags in 0..=8 {
        if length - base < 10 {
            break;
        }
        source.seek(SeekFrom::Start(base))?;
        let mut header = [0; 10];
        source.read_exact(&mut header)?;
        if &header[..3] != b"ID3" {
            break;
        }
        ensure!(tags < 8, "Too many leading ID3 tags");
        ensure!(
            (2..=4).contains(&header[3]) && header[4] != 255,
            "Unsupported ID3 version"
        );
        ensure!(
            header[6..].iter().all(|b| b & 0x80 == 0),
            "Invalid ID3 size"
        );
        let reserved = match header[3] {
            2 => 0x3f,
            3 => 0x1f,
            _ => 0x0f,
        };
        ensure!(header[5] & reserved == 0, "Invalid ID3 flags");
        let size = header[6..]
            .iter()
            .fold(0_u64, |size, b| (size << 7) | *b as u64);
        let footer = header[3] == 4 && header[5] & 0x10 != 0;
        let end = base
            .checked_add(10 + size + if footer { 10 } else { 0 })
            .context("ID3 size overflow")?;
        ensure!(end <= length, "ID3 tag exceeds source length");
        if footer {
            source.seek(SeekFrom::Start(end - 10))?;
            let mut tail = [0; 10];
            source.read_exact(&mut tail)?;
            ensure!(
                &tail[..3] == b"3DI" && tail[3..] == header[3..],
                "Invalid ID3 footer"
            );
        }
        base = end;
    }
    source.seek(SeekFrom::Start(0))?;
    Ok(base)
}
/// A seekable view into an encoded source. Original byte delivery is unchanged.
pub fn media_region(
    mut inner: Box<dyn MediaSource>,
    base: u64,
    length: u64,
) -> Result<Box<dyn MediaSource>> {
    ensure!(
        inner.is_seekable(),
        "Encoded region requires a seekable source"
    );
    let total = inner.byte_len().context("Missing source length")?;
    ensure!(
        length > 0 && base.checked_add(length).is_some_and(|end| end <= total),
        "Invalid encoded region"
    );
    inner.seek(SeekFrom::Start(base))?;
    if base == 0 && length == total {
        return Ok(inner);
    }
    Ok(Box::new(AudioRegion {
        inner,
        base,
        length,
        position: 0,
        header: Vec::new(),
    }))
}

// Some Drive originals were saved with an overstated length or invalid tags in
// a LIST chunk. Feed the demuxer a valid header over the complete PCM frames that
// actually exist in the verified source. The original remains byte-for-byte intact.
//
// Two header quirks the demuxer refuses although the audio is fine are handled
// here too: a PCM `fmt ` chunk padded to a non-standard size (rewritten to the
// basic 16 bytes), and Ogg Vorbis stored in a WAV, as FL Studio exports (the Ogg
// stream is returned on its own, with no header).
fn wav_region(source: &mut dyn MediaSource, quirks_only: bool) -> Result<Option<(Vec<u8>, u64, u64)>> {
    let Some(length) = source
        .byte_len()
        .filter(|&length| length >= 44 && source.is_seekable())
    else {
        return Ok(None);
    };
    let mut riff = [0; 12];
    source.read_exact(&mut riff)?;
    if &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" {
        return Ok(None);
    }
    let riff_end = length.min(8 + u64::from(u32::from_le_bytes(riff[4..8].try_into()?)));
    let mut offset = 12;
    let mut format = Vec::new();
    let mut alignment = 0;
    let mut has_list = false;
    let mut odd_format = false;
    let mut ogg = false;
    // Bound sparse metadata traversal even for hostile files.
    for _ in 0..64 {
        if offset + 8 > riff_end {
            break;
        }
        source.seek(SeekFrom::Start(offset))?;
        let mut chunk = [0; 8];
        source.read_exact(&mut chunk)?;
        let bytes = u64::from(u32::from_le_bytes(chunk[4..].try_into()?));
        let payload = offset + 8;
        let available = riff_end - payload;
        match &chunk[..4] {
            b"fmt " if (16..=1024).contains(&bytes) && bytes <= available && format.is_empty() => {
                odd_format = !matches!(bytes, 16 | 18 | 40);
                format.resize(if odd_format { 16 } else { bytes as usize }, 0);
                source.read_exact(&mut format)?;
                let code = u16::from_le_bytes(format[..2].try_into()?);
                if is_ogg_wave(code) {
                    ogg = true;
                    offset = payload + bytes + (bytes & 1);
                    continue;
                }
                let channels = u16::from_le_bytes(format[2..4].try_into()?);
                let rate = u32::from_le_bytes(format[4..8].try_into()?);
                let block = u16::from_le_bytes(format[12..14].try_into()?);
                let bits = u16::from_le_bytes(format[14..16].try_into()?);
                let pcm = match code {
                    1 => matches!(bits, 8 | 16 | 24 | 32),
                    3 => matches!(bits, 32 | 64),
                    _ => false,
                };
                if !pcm
                    || !(1..=8).contains(&channels)
                    || !(8000..=384000).contains(&rate)
                    || block != channels * (bits / 8)
                {
                    return Ok(None);
                }
                alignment = u64::from(block);
            }
            b"fmt " => return Ok(None),
            b"LIST" => has_list = true,
            b"data" if ogg => {
                let mut magic = [0; 4];
                let length = bytes.min(available);
                if length < 4 {
                    return Ok(None);
                }
                source.read_exact(&mut magic)?;
                return Ok((&magic == b"OggS").then_some((Vec::new(), payload, length)));
            }
            b"data" if alignment != 0 => {
                let complete = bytes.min(available) / alignment * alignment;
                let damaged = !quirks_only && (complete != bytes || has_list);
                if complete == 0 || !(odd_format || damaged) {
                    return Ok(None);
                }
                let riff_size = u32::try_from(20 + format.len() as u64 + complete)?;
                let mut header = riff.to_vec();
                header[4..8].copy_from_slice(&riff_size.to_le_bytes());
                header.extend_from_slice(b"fmt ");
                header.extend_from_slice(&(format.len() as u32).to_le_bytes());
                header.extend_from_slice(&format);
                header.extend_from_slice(b"data");
                header.extend_from_slice(&(complete as u32).to_le_bytes());
                return Ok(Some((header, payload, complete)));
            }
            _ => (),
        }
        offset = payload + bytes + (bytes & 1);
    }
    Ok(None)
}

/// WAV format tags for Ogg Vorbis (modes 1-3 and their "+" variants).
pub(crate) fn is_ogg_wave(code: u16) -> bool {
    matches!(code, 0x674f | 0x6750 | 0x6751 | 0x676f | 0x6770 | 0x6771)
}

/// A WAV the demuxer can read, see `wav_region`. With `quirks_only`, files it can
/// already read are passed through untouched, keeping their tags and artwork.
pub(crate) fn compatible_wave(mut source: Box<dyn MediaSource>, quirks_only: bool) -> Result<Box<dyn MediaSource>> {
    let region = wav_region(&mut *source, quirks_only)?;
    if let Some((header, base, bytes)) = region {
        source.seek(SeekFrom::Start(base))?;
        return Ok(Box::new(AudioRegion {
            inner: source,
            base,
            length: header.len() as u64 + bytes,
            position: 0,
            header,
        }));
    }
    if source.is_seekable() {
        source.seek(SeekFrom::Start(0))?;
    }
    Ok(source)
}
fn without_leading_id3(mut source: Box<dyn MediaSource>) -> Result<Box<dyn MediaSource>> {
    let base = leading_audio_start(&mut *source)?;
    if base == 0 {
        return Ok(source);
    }
    let length = source.byte_len().context("Missing source length")?;
    media_region(source, base, length - base)
}

pub struct PacketDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    pub duration: f64,
    pub pcm_frames: Option<u64>,
    timebase: Option<symphonia::core::units::TimeBase>,
    discard_before: f64,
}
impl PacketDecoder {
    pub fn new(source: Box<dyn MediaSource>, extension: &str) -> Result<Self> {
        Self::from_source(without_leading_id3(source)?, extension)
    }
    pub fn new_at(source: Box<dyn MediaSource>, extension: &str, audio_start: u64) -> Result<Self> {
        let length = source.byte_len().context("Missing source length")?;
        let remaining = length
            .checked_sub(audio_start)
            .context("Invalid encoded start")?;
        Self::from_source(media_region(source, audio_start, remaining)?, extension)
    }
    fn from_source(source: Box<dyn MediaSource>, extension: &str) -> Result<Self> {
        let source = if extension.eq_ignore_ascii_case("wav") {
            compatible_wave(source, false)?
        } else {
            source
        };
        let mut hint = Hint::new();
        hint.with_extension(extension);
        let format = symphonia::default::get_probe()
            .format(
                &hint,
                MediaSourceStream::new(source, Default::default()),
                &FormatOptions {
                    enable_gapless: true,
                    ..FormatOptions::default()
                },
                &MetadataOptions {
                    limit_metadata_bytes: symphonia::core::meta::Limit::Maximum(1024 * 1024),
                    limit_visual_bytes: symphonia::core::meta::Limit::Maximum(1024 * 1024),
                },
            )?
            .format;
        let track = format.default_track().context("No audio track")?;
        let id = track.id;
        let duration = track
            .codec_params
            .n_frames
            .zip(track.codec_params.sample_rate)
            .map(|(n, r)| n as f64 / r as f64)
            .unwrap_or(0.);
        let timebase = track.codec_params.time_base;
        let pcm_frames = if extension.eq_ignore_ascii_case("wav") {
            track.codec_params.n_frames.filter(|&frames| frames > 0)
        } else {
            None
        };
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())?;
        Ok(Self {
            format,
            decoder,
            track: id,
            duration,
            pcm_frames,
            timebase,
            discard_before: 0.,
        })
    }
    pub fn seek(&mut self, seconds: f64) -> Result<()> {
        self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time: Time::from(seconds),
                track_id: Some(self.track),
            },
        )?;
        self.decoder.reset();
        self.discard_before = seconds;
        Ok(())
    }
    pub fn packet(&mut self) -> Result<Option<Audio>> {
        loop {
            let p = match self.format.next_packet() {
                Ok(p) => p,
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(None)
                }
                Err(e) => return Err(e.into()),
            };
            if p.track_id() != self.track {
                continue;
            }
            let packet_time = self
                .timebase
                .map(|tb| {
                    let t = tb.calc_time(p.ts());
                    t.seconds as f64 + t.frac
                })
                .unwrap_or(0.);
            let decoded = match self.decoder.decode(&p) {
                Ok(d) => d,
                Err(Error::DecodeError(_)) => continue,
                Err(e) => return Err(e.into()),
            };
            let spec = *decoded.spec();
            ensure!(
                (1..=8).contains(&spec.channels.count()) && (8000..=384000).contains(&spec.rate),
                "Unsupported audio format"
            );
            ensure!(
                decoded.capacity().saturating_mul(spec.channels.count()) <= 2_000_000,
                "Audio packet exceeds memory budget"
            );
            let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
            samples.copy_interleaved_ref(decoded);
            let skip_frames = (self.discard_before - packet_time) * f64::from(spec.rate);
            // A timestamp subtraction can move a whole frame just above its
            // integer boundary. Allow for that rounding before selecting it.
            let skip = (skip_frames - 0.000_1).ceil().max(0.) as usize * spec.channels.count();
            if skip >= samples.samples().len() {
                continue;
            }
            return Ok(Some(Audio {
                samples: samples.samples()[skip..].to_vec(),
                sample_rate: spec.rate,
                channels: spec.channels.count() as u16,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct SparseTag {
        header: [u8; 10],
        tag: u64,
        footer: bool,
        body: Vec<u8>,
        position: u64,
    }
    impl SparseTag {
        fn new(tag: u64, footer: bool, body: Vec<u8>) -> Self {
            let mut header = *b"ID3\x04\x00\x00\x00\x00\x00\x00";
            if footer {
                header[5] = 0x10;
            }
            for i in 0..4 {
                header[6 + i] = ((tag >> (7 * (3 - i))) & 127) as u8;
            }
            Self {
                header,
                tag,
                footer,
                body,
                position: 0,
            }
        }
        fn audio_start(&self) -> u64 {
            10 + self.tag + if self.footer { 10 } else { 0 }
        }
    }
    impl Read for SparseTag {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let start = self.audio_start();
            let bytes = if self.position < 10 {
                self.header[self.position as usize..].to_vec()
            } else if self.footer && self.position >= start - 10 && self.position < start {
                let mut tail = self.header;
                tail[..3].copy_from_slice(b"3DI");
                tail[(self.position - (start - 10)) as usize..].to_vec()
            } else if self.position >= start {
                self.body[(self.position - start).min(self.body.len() as u64) as usize..].to_vec()
            } else {
                return Err(std::io::Error::other("Tag payload must never be read"));
            };
            let n = out.len().min(bytes.len());
            out[..n].copy_from_slice(&bytes[..n]);
            self.position += n as u64;
            Ok(n)
        }
    }
    impl Seek for SparseTag {
        fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
            self.position = match from {
                SeekFrom::Start(n) => n,
                SeekFrom::Current(n) => (self.position as i128 + n as i128) as u64,
                SeekFrom::End(n) => (self.byte_len().unwrap() as i128 + n as i128) as u64,
            };
            Ok(self.position)
        }
    }
    impl MediaSource for SparseTag {
        fn is_seekable(&self) -> bool {
            true
        }
        fn byte_len(&self) -> Option<u64> {
            Some(self.audio_start() + self.body.len() as u64)
        }
    }
    #[test]
    fn large_id3_and_footer_are_skipped_without_reading_tag_payload() {
        for footer in [false, true] {
            let mut source = without_leading_id3(Box::new(SparseTag::new(
                8 * 1024 * 1024,
                footer,
                b"abcdefghijklmno".to_vec(),
            )))
            .unwrap();
            assert_eq!(source.byte_len(), Some(15));
            let mut bytes = [0; 4];
            source.read_exact(&mut bytes).unwrap();
            assert_eq!(&bytes, b"abcd");
            assert_eq!(source.seek(SeekFrom::End(-4)).unwrap(), 11);
            source.read_exact(&mut bytes).unwrap();
            assert_eq!(&bytes, b"lmno");
            assert_eq!(source.seek(SeekFrom::Start(1)).unwrap(), 1);
            source.read_exact(&mut bytes).unwrap();
            assert_eq!(&bytes, b"bcde");
        }
    }
    #[test]
    fn malformed_id3_sizes_are_rejected_before_metadata_allocation() {
        let mut source = SparseTag::new(0, false, b"audio bytes".to_vec());
        source.header[6] = 128;
        assert!(without_leading_id3(Box::new(source)).is_err());
        let mut source = SparseTag::new(0, false, b"audio bytes".to_vec());
        source.header[8] = 127;
        assert!(without_leading_id3(Box::new(source)).is_err());
    }

    #[test]
    fn wav_uses_complete_pcm_frames_when_lengths_or_list_tags_are_broken() {
        for truncated in [false, true] {
            let mut bytes = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
            bytes.extend_from_slice(&1_u16.to_le_bytes());
            bytes.extend_from_slice(&2_u16.to_le_bytes());
            bytes.extend_from_slice(&48_000_u32.to_le_bytes());
            bytes.extend_from_slice(&192_000_u32.to_le_bytes());
            bytes.extend_from_slice(&4_u16.to_le_bytes());
            bytes.extend_from_slice(&16_u16.to_le_bytes());
            if !truncated {
                bytes.extend_from_slice(b"LIST\x0c\0\0\0INFOIART\xff\xff\xff\xff");
            }
            bytes.extend_from_slice(b"data");
            let declared = if truncated { 960_000_u32 } else { 9_600 };
            bytes.extend_from_slice(&declared.to_le_bytes());
            let riff_size = bytes.len() as u32 + declared - 8;
            bytes[4..8].copy_from_slice(&riff_size.to_le_bytes());
            for frame in 0..2_400_i16 {
                bytes.extend_from_slice(&frame.to_le_bytes());
                bytes.extend_from_slice(&(-frame).to_le_bytes());
            }
            if truncated {
                bytes.push(0xff);
            }
            let mut decoder =
                PacketDecoder::new(Box::new(std::io::Cursor::new(bytes)), "wav").unwrap();
            assert_eq!(decoder.pcm_frames, Some(2_400));
            let mut samples = Vec::new();
            while let Some(packet) = decoder.packet().unwrap() {
                samples.extend(packet.samples);
            }
            assert_eq!(samples.len(), 4_800);
            assert_eq!(&samples[4_798..], &[2_399. / 32_768., -2_399. / 32_768.]);
            decoder.seek(0.025).unwrap();
            let packet = decoder.packet().unwrap().unwrap();
            assert_eq!(&packet.samples[..2], &[1_200. / 32_768., -1_200. / 32_768.]);
        }
    }

    #[test]
    fn full_track_packets_and_seek_do_not_use_whole_track_decode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.wav");
        let mut wav = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 16000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..16000 * 30 {
            wav.write_sample((i % 1024) as i16).unwrap();
        }
        wav.finalize().unwrap();
        let mut decoder =
            PacketDecoder::new(Box::new(std::fs::File::open(&path).unwrap()), "wav").unwrap();
        assert!((decoder.duration - 30.).abs() < 0.01);
        let mut frames = 0;
        while let Some(p) = decoder.packet().unwrap() {
            assert!(p.samples.len() < 16000 * 2);
            frames += p.frames();
        }
        assert_eq!(frames, 16000 * 30);
        decoder.seek(20.).unwrap();
        let p = decoder.packet().unwrap().unwrap();
        assert!(!p.samples.is_empty());
    }
}
