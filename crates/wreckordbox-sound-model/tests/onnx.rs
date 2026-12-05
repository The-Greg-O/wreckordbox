//! The ONNX embedder, with the tiny stand-in model (no weights).
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::path::Path;

use wreckordbox_sound::{Embedder, SPECTROGRAM_LEN};
use wreckordbox_sound_model::OnnxEmbedder;

const TINY_MODEL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/tiny-sound-model.onnx"
);

#[test]
fn a_model_is_loaded_more_than_once_in_one_process() {
    let spectrograms: Vec<f32> = (0..2 * SPECTROGRAM_LEN)
        .map(|i| (i % 97) as f32 - 60.0)
        .collect();
    let mut answers = Vec::new();
    for _ in 0..3 {
        let mut embedder = OnnxEmbedder::open(Path::new(TINY_MODEL), Some(1)).unwrap();
        assert_eq!(embedder.model(), "wreckordbox-sound/tiny-test");
        let vectors = embedder.embed(&spectrograms, 2).unwrap();
        assert_eq!(vectors.len(), 2);
        assert_eq!(vectors[0].len(), embedder.dimensions());
        let length: f32 = vectors[0].iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((length - 1.0).abs() < 1e-4, "{length}");
        answers.push(vectors);
    }
    assert_eq!(answers[0], answers[2]);
}

#[test]
fn a_file_that_is_not_a_model_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("not-a-model.onnx");
    std::fs::write(&path, b"not a model").unwrap();
    assert!(OnnxEmbedder::open(&path, None).is_err());
}
