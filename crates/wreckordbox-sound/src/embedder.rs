//! What turns spectrograms into vectors: the model, or a stand-in for it.

use crate::mel::{BANDS, FRAMES};

/// Why spectrograms could not become vectors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EmbedError {
    #[error("the sound model could not be loaded: {0}")]
    Load(String),
    #[error("the sound model failed: {0}")]
    Run(String),
    #[error("the sound model answered {got} where {expected} were expected")]
    Shape { expected: String, got: String },
}

/// Numbers in one window's spectrogram.
pub const SPECTROGRAM_LEN: usize = FRAMES * BANDS;

/// A model that hears one window at a time. The real one is the CLAP
/// audio encoder (the crate `wreckordbox-sound-model`); tests use
/// [`crate::fake::FakeEmbedder`], which needs no model file.
pub trait Embedder {
    /// The name recorded as the model a Sound profile was made with.
    fn model(&self) -> &str;

    /// How many numbers are in each vector.
    fn dimensions(&self) -> usize;

    /// One vector per window, in order. `spectrograms` holds `count`
    /// spectrograms of [`SPECTROGRAM_LEN`] numbers, one after another, as
    /// [`crate::mel::MelFrontEnd::log_mel`] writes them.
    ///
    /// # Errors
    ///
    /// When the model fails or answers something that is not `count`
    /// vectors of [`Embedder::dimensions`] finite numbers.
    fn embed(&mut self, spectrograms: &[f32], count: usize) -> Result<Vec<Vec<f32>>, EmbedError>;
}
