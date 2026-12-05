//! Sound profile: a Measurement of how a track sounds.
//!
//! Method version 1. The audio is decoded through the decoder the tempo,
//! key and waveform analysis reads with, mixed to mono, brought to 48 kHz
//! ([`resample`]) and cut into windows of [`WINDOW_SECONDS`] that do not
//! overlap; what is left at the end is a window of its own when it is at
//! least [`SHORTEST_LAST_WINDOW_SECONDS`] long (or when it is all there
//! is). Each window becomes a log-mel spectrogram ([`mel`]) and the model
//! ([`Embedder`]) turns that into one vector of length 1. A [`SoundProfile`]
//! keeps
//! every window's vector with where the window starts, and their mean: the
//! track as a whole.
//!
//! Two tracks sound alike when their vectors point the same way
//! ([`cosine`]); [`nearest`] ranks candidates by it. Nothing here is fitted
//! to a Library.
//!
//! The model is the audio half of LAION-CLAP ([`CLAP_MODEL`]; code
//! Apache-2.0, weights CC0), exported to ONNX and run on the CPU by the
//! crate `wreckordbox-sound-model`, which also knows where the model file
//! lives and how the `wreckordbox` CLI fetches it. This crate holds
//! everything but the model and needs no runtime and no network: the
//! Library service stores and compares Sound profiles with it and never
//! computes one.
//!
//! [`METHOD_VERSION`] changes whenever the same audio and the same model
//! would give different vectors: another window length, another front end,
//! another way to resample.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sample counts and times convert between usize, u64 and f64 throughout"
)]

mod embedder;
pub mod fake;
pub mod mel;
pub mod resample;
mod similar;
mod stored;

use std::path::Path;

pub use embedder::{EmbedError, Embedder, SPECTROGRAM_LEN};
pub use similar::{cosine, nearest, Neighbour};
pub use stored::{decode_vectors, encode_vectors, Method, Stored, StoredWindows, ENCODING};

use mel::{MelFrontEnd, SAMPLE_RATE, WINDOW_SAMPLES};

/// The name recorded as what produced a value, and the name of the tool
/// that is its source.
pub const METHOD_NAME: &str = "wreckordbox-sound";
/// The version of the method. Bump it when the same audio and model would
/// measure differently: a stored value of another version is measured
/// again.
pub const METHOD_VERSION: u32 = 1;
/// Seconds of audio in one window.
pub const WINDOW_SECONDS: f64 = 10.0;
/// What is left after the last full window is a window when it is at
/// least this long.
pub const SHORTEST_LAST_WINDOW_SECONDS: f64 = 5.0;
/// The model the DJ chose: LAION-CLAP's music-and-speech checkpoint.
pub const CLAP_MODEL: &str = "laion/larger_clap_music_and_speech";
/// Numbers in one of that model's vectors.
pub const CLAP_DIMENSIONS: usize = 512;
/// What a stereo file's mono mix (the mean of left and right) is scaled by
/// before the model hears it: left plus right over the square root of two,
/// the mix that keeps the power of two unrelated channels. The trial the
/// model was chosen on was mixed this way, so this keeps its vectors. A
/// mono file is heard as it is.
pub const STEREO_MIX_GAIN: f32 = std::f32::consts::SQRT_2;
/// Windows handed to the model at a time.
const BATCH: usize = 8;

/// One window of a track: where it starts and how it sounds.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub start_seconds: f64,
    pub vector: Vec<f32>,
}

/// How a track sounds: the Measurement. As JSON it is a [`Stored`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(into = "Stored", try_from = "Stored")]
pub struct SoundProfile {
    /// The model that heard it ([`Embedder::model`]).
    pub model: String,
    pub method_version: u32,
    pub window_seconds: f64,
    /// Seconds of audio measured.
    pub seconds: f64,
    /// The mean of the windows' vectors: the track as a whole. Not scaled
    /// to length 1; [`cosine`] does not need it to be.
    pub mean: Vec<f32>,
    pub windows: Vec<Window>,
}

impl SoundProfile {
    /// Numbers in each vector.
    #[must_use]
    pub fn dimensions(&self) -> usize {
        self.mean.len()
    }

    /// The window that holds `seconds` into the track; the last one for a
    /// time in the tail that was too short to be a window of its own.
    /// `None` for a time before the start or past the end of the audio.
    #[must_use]
    pub fn window_at(&self, seconds: f64) -> Option<&Window> {
        if !(0.0..=self.seconds).contains(&seconds) {
            return None;
        }
        self.windows
            .iter()
            .rev()
            .find(|window| window.start_seconds <= seconds)
    }

    /// Whether this is a value [`Measurer`] could have made: every vector
    /// the same length and finite, the windows in order.
    ///
    /// # Errors
    ///
    /// Names the part that is wrong.
    pub fn validate(&self) -> Result<(), Invalid> {
        let bad = |part: &str| Err(Invalid::Result(part.to_owned()));
        let dimensions = self.mean.len();
        let finite = |vector: &[f32]| vector.iter().all(|value| value.is_finite());
        if dimensions == 0 || !finite(&self.mean) {
            return bad("the mean");
        }
        if !self.seconds.is_finite()
            || self.seconds <= 0.0
            || !self.window_seconds.is_finite()
            || self.window_seconds <= 0.0
        {
            return bad("the length");
        }
        if self.windows.is_empty() {
            return bad("the windows");
        }
        let mut before = f64::NEG_INFINITY;
        for window in &self.windows {
            if window.vector.len() != dimensions
                || !finite(&window.vector)
                || !window.start_seconds.is_finite()
                || window.start_seconds < 0.0
                || window.start_seconds <= before
            {
                return bad("a window");
            }
            before = window.start_seconds;
        }
        Ok(())
    }
}

/// Why audio could not become a value, or a value is not one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Invalid {
    #[error("the audio holds samples that are not numbers (NaN or infinite)")]
    NonFinite,
    #[error("the audio decoded to no samples")]
    Empty,
    #[error("the audio changed its sample rate part way through")]
    Changed,
    #[error("the audio could not be brought to 48 kHz: {0}")]
    Resample(String),
    #[error("the measurement is not valid: {0} has a number out of range or not a number")]
    Result(String),
}

/// Why a file could not be measured.
#[derive(Debug, thiserror::Error)]
pub enum MeasureError {
    #[error(transparent)]
    Audio(#[from] rbl_audio::AudioError),
    #[error(transparent)]
    Embed(#[from] EmbedError),
    #[error(transparent)]
    Invalid(#[from] Invalid),
}

/// Takes 48 kHz mono audio as it comes and makes a [`SoundProfile`] of it,
/// holding one window of samples and one batch of spectrograms however
/// long the audio is.
pub struct Measurer<'a> {
    embedder: &'a mut dyn Embedder,
    front: MelFrontEnd,
    window: Vec<f32>,
    batch: Vec<f32>,
    waiting: usize,
    vectors: Vec<Vec<f32>>,
    samples: u64,
}

impl<'a> Measurer<'a> {
    pub fn new(embedder: &'a mut dyn Embedder) -> Self {
        Self {
            embedder,
            front: MelFrontEnd::new(),
            window: Vec::with_capacity(WINDOW_SAMPLES),
            batch: Vec::new(),
            waiting: 0,
            vectors: Vec::new(),
            samples: 0,
        }
    }

    fn close_window(&mut self) -> Result<(), MeasureError> {
        self.front.log_mel(&self.window, &mut self.batch);
        self.window.clear();
        self.waiting += 1;
        if self.waiting == BATCH {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), MeasureError> {
        if self.waiting == 0 {
            return Ok(());
        }
        let dimensions = self.embedder.dimensions();
        let vectors = self.embedder.embed(&self.batch, self.waiting)?;
        if vectors.len() != self.waiting
            || vectors.iter().any(|vector| {
                vector.len() != dimensions || vector.iter().any(|value| !value.is_finite())
            })
        {
            return Err(EmbedError::Shape {
                expected: format!("{} vectors of {dimensions} numbers", self.waiting),
                got: format!(
                    "{} vectors, or one of another length or not finite",
                    vectors.len()
                ),
            }
            .into());
        }
        self.vectors.extend(vectors);
        self.batch.clear();
        self.waiting = 0;
        Ok(())
    }

    /// The next samples of the audio, at 48 kHz, mono.
    ///
    /// # Errors
    ///
    /// When a sample is not a number, or the model fails.
    pub fn push(&mut self, mut samples: &[f32]) -> Result<(), MeasureError> {
        if samples.iter().any(|sample| !sample.is_finite()) {
            return Err(Invalid::NonFinite.into());
        }
        self.samples += samples.len() as u64;
        while !samples.is_empty() {
            let take = (WINDOW_SAMPLES - self.window.len()).min(samples.len());
            self.window.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            if self.window.len() == WINDOW_SAMPLES {
                self.close_window()?;
            }
        }
        Ok(())
    }

    /// The Sound profile of everything pushed.
    ///
    /// # Errors
    ///
    /// When nothing was pushed, or the model fails.
    pub fn finish(mut self) -> Result<SoundProfile, MeasureError> {
        if self.samples == 0 {
            return Err(Invalid::Empty.into());
        }
        let shortest = (SHORTEST_LAST_WINDOW_SECONDS * f64::from(SAMPLE_RATE)) as usize;
        let none_yet = self.vectors.is_empty() && self.waiting == 0;
        if self.window.len() >= shortest || (none_yet && !self.window.is_empty()) {
            self.close_window()?;
        }
        self.flush()?;
        let dimensions = self.embedder.dimensions();
        let mut sums = vec![0.0_f64; dimensions];
        for vector in &self.vectors {
            for (sum, &value) in sums.iter_mut().zip(vector) {
                *sum += f64::from(value);
            }
        }
        let count = self.vectors.len().max(1) as f64;
        let sound = SoundProfile {
            model: self.embedder.model().to_owned(),
            method_version: METHOD_VERSION,
            window_seconds: WINDOW_SECONDS,
            seconds: self.samples as f64 / f64::from(SAMPLE_RATE),
            mean: sums.iter().map(|sum| (sum / count) as f32).collect(),
            windows: self
                .vectors
                .into_iter()
                .enumerate()
                .map(|(index, vector)| Window {
                    start_seconds: index as f64 * WINDOW_SECONDS,
                    vector,
                })
                .collect(),
        };
        sound.validate()?;
        Ok(sound)
    }
}

/// Measures an audio file through the decoder the tempo, key and waveform
/// analysis reads with, so a window's start is a time on the beat grid's
/// timeline. The file is decoded a packet at a time and never held whole.
///
/// `stop` is asked between packets; when it answers true the measurement
/// is abandoned and `None` is answered.
///
/// # Errors
///
/// When the file cannot be opened, decodes to nothing, holds samples that
/// are not numbers, changes its sample rate, or the model fails.
pub fn measure_file(
    path: &Path,
    embedder: &mut dyn Embedder,
    stop: &dyn Fn() -> bool,
) -> Result<Option<SoundProfile>, MeasureError> {
    let mut stream = rbl_audio::MonoStream::open(path)?;
    let mut measurer = Measurer::new(embedder);
    let mut resampler: Option<resample::To48k> = None;
    let mut packet: Vec<f32> = Vec::new();
    let mut at_48k: Vec<f32> = Vec::new();
    let resample = |error: String| MeasureError::from(Invalid::Resample(error));
    loop {
        if stop() {
            return Ok(None);
        }
        match stream.next_chunk() {
            Some(chunk) => {
                packet.clear();
                packet.extend_from_slice(chunk);
            }
            None => break,
        }
        // The rate and the channels are only certain once a packet has been
        // decoded.
        let rate = stream.sample_rate();
        if stream.source_channels() == 2 {
            for sample in &mut packet {
                *sample *= STEREO_MIX_GAIN;
            }
        }
        let to_48k = match resampler.as_mut() {
            Some(to_48k) => to_48k,
            None => resampler.insert(resample::To48k::new(rate).map_err(resample)?),
        };
        if to_48k.rate() != rate {
            return Err(Invalid::Changed.into());
        }
        at_48k.clear();
        to_48k.push(&packet, &mut at_48k).map_err(resample)?;
        measurer.push(&at_48k)?;
    }
    if let Some(to_48k) = resampler.as_mut() {
        at_48k.clear();
        to_48k.finish(&mut at_48k).map_err(resample)?;
        measurer.push(&at_48k)?;
    }
    if stop() {
        return Ok(None);
    }
    measurer.finish().map(Some)
}
