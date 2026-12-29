//! A stand-in for the model, for tests: no model file, no runtime.

use crate::embedder::{EmbedError, Embedder, SPECTROGRAM_LEN};
use crate::mel::BANDS;

/// The model name a [`FakeEmbedder`] records.
pub const FAKE_MODEL: &str = "wreckordbox-sound/fake";
/// Numbers in one of its vectors.
pub const FAKE_DIMENSIONS: usize = 8;

/// Hears only where a window's energy sits: its vector is the mean level
/// of eight groups of mel bands, low to high, with the window's own mean
/// taken off and scaled to length 1. Windows with the same balance of low
/// and high give the same vector; a bass tone and a hiss point apart.
/// Nothing like the model, but enough to tell test signals apart.
#[derive(Debug, Default, Clone, Copy)]
pub struct FakeEmbedder;

impl Embedder for FakeEmbedder {
    fn model(&self) -> &str {
        FAKE_MODEL
    }

    fn dimensions(&self) -> usize {
        FAKE_DIMENSIONS
    }

    fn embed(&mut self, spectrograms: &[f32], count: usize) -> Result<Vec<Vec<f32>>, EmbedError> {
        if spectrograms.len() != count * SPECTROGRAM_LEN {
            return Err(EmbedError::Shape {
                expected: format!("{count} spectrograms"),
                got: format!("{} numbers", spectrograms.len()),
            });
        }
        let group = BANDS / FAKE_DIMENSIONS;
        Ok(spectrograms
            .chunks_exact(SPECTROGRAM_LEN)
            .map(|spectrogram| {
                let mut levels = [0.0_f64; FAKE_DIMENSIONS];
                for frame in spectrogram.chunks_exact(BANDS) {
                    for (band, &level) in frame.iter().enumerate() {
                        levels[band / group] += f64::from(level);
                    }
                }
                let mean = levels.iter().sum::<f64>() / FAKE_DIMENSIONS as f64;
                for level in &mut levels {
                    *level -= mean;
                }
                let length = levels.iter().map(|level| level * level).sum::<f64>().sqrt();
                if length <= f64::EPSILON {
                    // Every band the same (silence): one fixed direction.
                    let mut flat = vec![0.0_f32; FAKE_DIMENSIONS];
                    flat[0] = 1.0;
                    return flat;
                }
                levels.iter().map(|level| (level / length) as f32).collect()
            })
            .collect())
    }
}
