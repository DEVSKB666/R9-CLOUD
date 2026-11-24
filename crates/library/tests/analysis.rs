use samplevault_library::{
    audio::{self, Audio},
    library::{bpm_from_name, key_from_name},
    *,
};
#[test]
fn declared_metadata_accepts_producer_formats_and_ignores_take_numbers() {
    for name in [
        "loop_136bpm_F#minor.wav",
        "loop_BPM_136_F#_minor.WAV",
        "loop_136_F#min.wav",
    ] {
        assert_eq!(bpm_from_name(name), Some(136.));
        assert_eq!(key_from_name(name), Some("F# minor".into()));
    }
    assert_eq!(
        key_from_name("Piano-bb-major.aiff"),
        Some("A# major".into())
    );
    assert_eq!(key_from_name("Vocal_A_new_day.wav"), None);
    assert_eq!(bpm_from_name("kick_take_120.wav"), None);
    assert_eq!(bpm_from_name("bass_120_hz.wav"), None);
    assert_eq!(bpm_from_name("loop_120_140.wav"), None);
    assert_eq!(bpm_from_name("Pack_128_loop_90bpm.wav"), Some(90.));
}
#[test]
fn rhythm_estimation_tracks_non_integer_periods_and_rejects_silence() {
    let rate = 16000;
    for bpm in [80., 100., 120., 128., 136., 174.] {
        let mut samples = vec![0.; rate as usize * 10];
        let mut beat = 0.;
        while beat < 10. {
            let start = (beat * rate as f64) as usize;
            for i in 0..320 {
                if start + i < samples.len() {
                    samples[start + i] = (i as f32 * 0.9).sin() * (-(i as f32) / 65.).exp();
                }
            }
            beat += 60. / bpm;
        }
        let a = audio::analyze(&Audio {
            samples,
            sample_rate: rate,
            channels: 1,
        });
        let estimated = a.bpm.expect("regular clicks have a tempo");
        assert!(
            (estimated - bpm).abs() < 0.8,
            "expected {bpm}, got {estimated}"
        );
    }
    let empty = audio::analyze(&Audio {
        samples: vec![0.; rate as usize * 5],
        sample_rate: rate,
        channels: 1,
    });
    assert_eq!(empty.bpm, None);
    assert_eq!(empty.key, None);
}
#[test]
fn filters_compose_key_quality_tag_tempo_and_downloaded_without_changing_pack() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = Library::open(LibraryConfig {
        data_dir: tmp.path().join("data"),
        music_dir: tmp.path().join("music"),
        min_free_bytes: 0,
    })
    .unwrap();
    let input = tmp.path().join("input");
    std::fs::create_dir_all(&input).unwrap();
    let root = lib.register_root(&input).unwrap();
    let path = input.join("loop_128_Dbminor.wav");
    audio::write_wav(
        &path,
        &samplevault_library::demo::synthesize("Keys", 128., 3),
    )
    .unwrap();
    let s = lib
        .import_file(&root.id, &path, "local", None)
        .unwrap()
        .unwrap();
    lib.update(
        &s.id,
        SamplePatch {
            tags: Some(vec!["warm".into()]),
            ..Default::default()
        },
    )
    .unwrap();
    let mut q = SearchQuery {
        pack: Some(s.pack.clone()),
        key_root: Some("C#".into()),
        key_mode: Some("minor".into()),
        tag: Some("warm".into()),
        bpm_min: Some(128.),
        bpm_max: Some(128.),
        ..Default::default()
    };
    assert_eq!(lib.search(&q).unwrap().total, 1);
    q.downloaded = true;
    assert_eq!(lib.search(&q).unwrap().total, 0);
    lib.prepare(&s.id, &RenderSpec::default()).unwrap();
    assert_eq!(lib.search(&q).unwrap().total, 1);
    q.key_mode = Some("major".into());
    assert_eq!(lib.search(&q).unwrap().total, 0);
}
