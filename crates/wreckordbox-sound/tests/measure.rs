//! A Sound profile measured from audio made here, with the stand-in model.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

mod common;

use wreckordbox_sound::fake::{FakeEmbedder, FAKE_DIMENSIONS, FAKE_MODEL};
use wreckordbox_sound::mel::{MelFrontEnd, BANDS, FRAMES, SAMPLE_RATE};
use wreckordbox_sound::resample::To48k;
use wreckordbox_sound::{
    cosine, measure_file, nearest, EmbedError, Embedder, Invalid, MeasureError, Measurer,
    SoundProfile, Stored, ENCODING, METHOD_VERSION,
};

fn measure(samples: &[f32]) -> SoundProfile {
    let mut embedder = FakeEmbedder;
    let mut measurer = Measurer::new(&mut embedder);
    for chunk in samples.chunks(7001) {
        measurer.push(chunk).unwrap();
    }
    measurer.finish().unwrap()
}

#[test]
fn a_track_is_cut_into_ten_second_windows_and_a_tail_of_five_seconds_is_kept() {
    let rate = SAMPLE_RATE;
    let starts = |seconds: f64| -> Vec<f64> {
        measure(&common::tone(220.0, rate, seconds))
            .windows
            .iter()
            .map(|w| w.start_seconds)
            .collect()
    };
    assert_eq!(starts(30.0), [0.0, 10.0, 20.0]);
    assert_eq!(
        starts(34.9),
        [0.0, 10.0, 20.0],
        "a tail under five seconds is not a window"
    );
    assert_eq!(
        starts(35.0),
        [0.0, 10.0, 20.0, 30.0],
        "a tail of five seconds is"
    );
    assert_eq!(
        starts(3.0),
        [0.0],
        "a track shorter than five seconds is one window"
    );
}

#[test]
fn the_profile_says_what_made_it_and_its_mean_is_the_mean_of_its_windows() {
    let mut samples = common::tone(80.0, SAMPLE_RATE, 10.0);
    samples.extend(common::hiss(SAMPLE_RATE, 10.0));
    let profile = measure(&samples);
    assert_eq!(profile.model, FAKE_MODEL);
    assert_eq!(profile.method_version, METHOD_VERSION);
    assert_eq!(profile.window_seconds, 10.0);
    assert!((profile.seconds - 20.0).abs() < 1e-9);
    assert_eq!(profile.dimensions(), FAKE_DIMENSIONS);
    assert_eq!(profile.windows.len(), 2);
    for (at, mean) in profile.mean.iter().enumerate() {
        let expected = (profile.windows[0].vector[at] + profile.windows[1].vector[at]) / 2.0;
        assert!((mean - expected).abs() < 1e-6);
    }
    // The bass tone and the hiss do not sound alike; each is like itself.
    let (bass, hiss) = (&profile.windows[0].vector, &profile.windows[1].vector);
    assert!(cosine(bass, hiss).unwrap() < 0.5);
    assert!((cosine(bass, bass).unwrap() - 1.0).abs() < 1e-9);
}

#[test]
fn window_at_finds_the_window_holding_a_time() {
    let profile = measure(&common::tone(220.0, SAMPLE_RATE, 33.0));
    assert_eq!(profile.window_at(0.0).unwrap().start_seconds, 0.0);
    assert_eq!(profile.window_at(19.99).unwrap().start_seconds, 10.0);
    // The three seconds past the last window belong to it.
    assert_eq!(profile.window_at(32.0).unwrap().start_seconds, 20.0);
    assert!(profile.window_at(33.5).is_none());
    assert!(profile.window_at(-1.0).is_none());
}

#[test]
fn nothing_and_not_numbers_are_refused() {
    let mut embedder = FakeEmbedder;
    let empty = Measurer::new(&mut embedder).finish();
    assert!(matches!(empty, Err(MeasureError::Invalid(Invalid::Empty))));
    let mut embedder = FakeEmbedder;
    let mut measurer = Measurer::new(&mut embedder);
    assert!(matches!(
        measurer.push(&[0.0, f32::NAN]),
        Err(MeasureError::Invalid(Invalid::NonFinite))
    ));
}

/// A model that answers the wrong number of vectors.
struct Short;
impl Embedder for Short {
    fn model(&self) -> &str {
        "short"
    }
    fn dimensions(&self) -> usize {
        4
    }
    fn embed(&mut self, _: &[f32], count: usize) -> Result<Vec<Vec<f32>>, EmbedError> {
        Ok(vec![vec![1.0, 0.0, 0.0, f32::NAN]; count])
    }
}

#[test]
fn a_model_that_answers_something_else_is_an_error_not_a_profile() {
    let mut embedder = Short;
    let mut measurer = Measurer::new(&mut embedder);
    measurer
        .push(&common::tone(220.0, SAMPLE_RATE, 6.0))
        .unwrap();
    assert!(matches!(
        measurer.finish(),
        Err(MeasureError::Embed(EmbedError::Shape { .. }))
    ));
}

#[test]
fn a_file_at_44100_measures_as_the_same_audio_at_48000() {
    let folder = tempfile::tempdir().unwrap();
    let mut profiles = Vec::new();
    for rate in [44_100_u32, 48_000] {
        // The same tones at either rate: the same audio.
        let mut samples = common::tone(90.0, rate, 12.0);
        samples.extend(
            common::tone(440.0, rate, 13.0)
                .iter()
                .zip(common::tone(3000.0, rate, 13.0))
                .map(|(low, high)| low + high),
        );
        let path = folder.path().join(format!("generated-{rate}.wav"));
        common::write_wav(&path, rate, 2, &samples);
        let profile = measure_file(&path, &mut FakeEmbedder, &|| false)
            .unwrap()
            .unwrap();
        assert!(
            (profile.seconds - 25.0).abs() < 0.001,
            "{}",
            profile.seconds
        );
        assert_eq!(profile.windows.len(), 3);
        profiles.push(profile);
    }
    assert!(cosine(&profiles[0].mean, &profiles[1].mean).unwrap() > 0.999);
    // The same measurement twice is the same value.
    let path = folder.path().join("generated-44100.wav");
    assert_eq!(
        measure_file(&path, &mut FakeEmbedder, &|| false)
            .unwrap()
            .unwrap(),
        profiles[0]
    );
}

#[test]
fn a_measurement_that_is_stopped_answers_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("generated.wav");
    common::write_wav(&path, 44_100, 1, &common::tone(220.0, 44_100, 6.0));
    assert!(measure_file(&path, &mut FakeEmbedder, &|| true)
        .unwrap()
        .is_none());
    assert!(matches!(
        measure_file(
            &folder.path().join("absent.wav"),
            &mut FakeEmbedder,
            &|| false
        ),
        Err(MeasureError::Audio(_))
    ));
}

#[test]
fn resampling_keeps_the_length_and_the_place_of_the_audio() {
    // A click 1.5 s into 3 s of silence at 44.1 kHz is 1.5 s in at 48 kHz.
    let mut samples = vec![0.0_f32; 132_300];
    samples[66_150] = 1.0;
    let mut to_48k = To48k::new(44_100).unwrap();
    let mut out = Vec::new();
    for chunk in samples.chunks(1152) {
        to_48k.push(chunk, &mut out).unwrap();
    }
    to_48k.finish(&mut out).unwrap();
    assert_eq!(out.len(), 144_000);
    let peak = out
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .unwrap()
        .0;
    assert!(
        (peak as i64 - 72_000).abs() <= 1,
        "the click moved to {peak}"
    );
}

#[test]
fn the_spectrogram_is_the_models_own() {
    // Values the checkpoint's own feature extractor gives for this signal
    // (transformers 5.26, ClapFeatureExtractor of
    // laion/larger_clap_music_and_speech, `rand_trunc`, `repeatpad`).
    let rate = f64::from(SAMPLE_RATE);
    let signal: Vec<f32> = (0..300_000)
        .map(|n| {
            let t = n as f64 / rate;
            (0.3 * (std::f64::consts::TAU * 110.0 * t).sin()
                + 0.05 * (std::f64::consts::TAU * 3000.0 * t * (1.0 + t)).sin()) as f32
        })
        .collect();
    let mut mel = Vec::new();
    MelFrontEnd::new().log_mel(&signal, &mut mel);
    assert_eq!(mel.len(), FRAMES * BANDS);
    let at = |frame: usize, band: usize| mel[frame * BANDS + band];
    for (frame, band, expected) in EXPECTED {
        assert!(
            (at(frame, band) - expected).abs() < 2e-3,
            "frame {frame} band {band}: {} not {expected}",
            at(frame, band)
        );
    }
}

/// `(frame, band, decibels)`.
const EXPECTED: [(usize, usize, f32); 8] = include!("mel_expected.in");

#[test]
fn a_profile_is_stored_as_text_and_read_back_the_same() {
    let profile = measure(&common::hiss(SAMPLE_RATE, 26.0));
    let json = serde_json::to_value(&profile).unwrap();
    assert_eq!(
        json["method"],
        serde_json::json!({"name": "wreckordbox-sound", "version": METHOD_VERSION})
    );
    assert_eq!(json["model"], FAKE_MODEL);
    assert_eq!(json["encoding"], ENCODING);
    assert_eq!(json["dimensions"], FAKE_DIMENSIONS);
    assert_eq!(
        json["windows"]["start_seconds"],
        serde_json::json!([0.0, 10.0, 20.0])
    );
    assert!(json["mean"].is_string() && json["windows"]["vectors"].is_string());
    let back: SoundProfile = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(back, profile);

    // A value that is not whole is not a profile.
    let mut stored: Stored = serde_json::from_value(json).unwrap();
    stored.windows.start_seconds.pop();
    assert!(SoundProfile::try_from(stored.clone()).is_err());
    stored.windows.start_seconds.push(20.0);
    stored.encoding = "json".into();
    assert!(SoundProfile::try_from(stored).is_err());
}

#[test]
fn nearest_ranks_by_cosine_and_leaves_out_what_cannot_be_compared() {
    let query = [1.0_f32, 0.0, 0.0];
    let candidates: Vec<(&str, Vec<f32>)> = vec![
        ("across", vec![0.0, 1.0, 0.0]),
        ("same", vec![2.0, 0.0, 0.0]),
        ("near", vec![1.0, 0.2, 0.0]),
        ("other length", vec![1.0, 0.0]),
        ("nothing", vec![0.0, 0.0, 0.0]),
        ("opposite", vec![-1.0, 0.0, 0.0]),
    ];
    let ranked = nearest(
        &query,
        candidates
            .iter()
            .map(|(key, vector)| (*key, vector.as_slice())),
        3,
    );
    assert_eq!(
        ranked.iter().map(|n| n.key).collect::<Vec<_>>(),
        ["same", "near", "across"]
    );
    assert!((ranked[0].similarity - 1.0).abs() < 1e-12);
    assert!(ranked[2].similarity.abs() < 1e-12);
    assert_eq!(cosine(&[1.0], &[1.0, 2.0]), None);
    assert_eq!(cosine(&[], &[]), None);
}
