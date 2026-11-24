//! Opt-in codec matrix using an installed ffmpeg to generate disposable original fixtures.
use samplevault_library::stream_decode::PacketDecoder;
use std::{fs::File,process::{Command,Stdio}};
#[test]
#[ignore="requires installed ffmpeg; generates disposable source fixtures"]
fn packet_decoder_handles_long_original_formats_id3_and_seek(){
 let root=tempfile::tempdir().unwrap();
 for (name,options) in [
  ("original.wav",vec!["-c:a","pcm_s24le"]),
  ("original.aiff",vec!["-c:a","pcm_s24be"]),
  ("original.flac",vec!["-c:a","flac"]),
  ("cbr.mp3",vec!["-c:a","libmp3lame","-b:a","192k","-id3v2_version","3","-metadata","title=Original ID3 fixture"]),
  ("vbr.mp3",vec!["-c:a","libmp3lame","-q:a","3","-id3v2_version","4","-metadata","title=Original VBR fixture"]),
 ]{
  let path=root.path().join(name);
  assert!(Command::new("ffmpeg").args(["-nostdin","-hide_banner","-loglevel","error","-f","lavfi","-i","sine=frequency=440:sample_rate=44100:duration=30","-ac","2"]).args(options).arg(&path).stdout(Stdio::null()).status().unwrap().success());
  let open=||PacketDecoder::new(Box::new(File::open(&path).unwrap()),path.extension().unwrap().to_str().unwrap()).unwrap();
  let mut decoder=open();let mut frames=0;let mut peak=0;
  while let Some(packet)=decoder.packet().unwrap(){assert_eq!(packet.sample_rate,44100);assert_eq!(packet.channels,2);frames+=packet.frames();peak=peak.max(packet.samples.len());}
  assert!((frames as f64/44100.-30.).abs()<0.1,"{name}: {frames}");assert!(peak<2_000_000);
  let mut decoder=open();decoder.seek(14.).unwrap();assert!(decoder.packet().unwrap().is_some(),"{name} seek must decode original frames");
  println!("{name}: full-duration frames={frames}, largest packet floats={peak}, seek passed");
 }
}
