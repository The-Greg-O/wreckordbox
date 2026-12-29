//! The log-mel spectrogram the CLAP audio encoder was trained on.
//!
//! This repeats, number for number, what the checkpoint's own feature
//! extractor does to one window of 48 kHz mono audio when it is not asked
//! to fuse crops: a window shorter than ten seconds is repeated whole as
//! many times as fit and then filled with silence; the signal is reflected
//! half a frame at each end; frames of 1024 samples every 480 are weighted
//! with a periodic Hann window; the power spectrum is folded into 64
//! triangular bands spaced on Slaney's mel scale from 50 Hz to 14 kHz, each
//! scaled to unit area; and the result is taken in decibels with a floor of
//! -100 dB. Ten seconds give [`FRAMES`] frames of [`BANDS`] numbers.

use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex};

/// The sample rate the model hears.
pub const SAMPLE_RATE: u32 = 48_000;
/// Samples in one full window: ten seconds.
pub const WINDOW_SAMPLES: usize = 480_000;
/// Samples in one frame of the spectrogram.
pub const FRAME: usize = 1024;
/// Samples from one frame to the next.
pub const HOP: usize = 480;
/// Frames in one window's spectrogram.
pub const FRAMES: usize = WINDOW_SAMPLES / HOP + 1;
/// Mel bands in each frame.
pub const BANDS: usize = 64;
/// The lowest and highest frequency the bands cover, in hertz.
pub const BAND_HZ: (f64, f64) = (50.0, 14_000.0);
/// Power below this counts as this: -100 dB.
const FLOOR: f64 = 1e-10;

/// One band: the first spectrum bin it reads and its weight on each bin
/// from there.
struct Band {
    first: usize,
    weights: Vec<f64>,
}

/// Turns windows of audio into the spectrograms the model takes.
pub struct MelFrontEnd {
    fft: Arc<dyn RealToComplex<f64>>,
    hann: Vec<f64>,
    bands: Vec<Band>,
}

impl Default for MelFrontEnd {
    fn default() -> Self {
        Self::new()
    }
}

fn hertz_to_mel(hertz: f64) -> f64 {
    if hertz >= 1000.0 {
        15.0 + (hertz / 1000.0).ln() * (27.0 / 6.4_f64.ln())
    } else {
        3.0 * hertz / 200.0
    }
}

fn mel_to_hertz(mel: f64) -> f64 {
    if mel >= 15.0 {
        1000.0 * (6.4_f64.ln() / 27.0 * (mel - 15.0)).exp()
    } else {
        200.0 * mel / 3.0
    }
}

fn bands() -> Vec<Band> {
    let bins = FRAME / 2 + 1;
    let (low, high) = (hertz_to_mel(BAND_HZ.0), hertz_to_mel(BAND_HZ.1));
    let edges: Vec<f64> = (0..BANDS + 2)
        .map(|i| mel_to_hertz(low + (high - low) * i as f64 / (BANDS + 1) as f64))
        .collect();
    let nyquist = f64::from(SAMPLE_RATE / 2);
    (0..BANDS)
        .map(|band| {
            let (left, centre, right) = (edges[band], edges[band + 1], edges[band + 2]);
            let area = 2.0 / (right - left);
            let mut first = bins;
            let mut weights = Vec::new();
            for bin in 0..bins {
                let hertz = nyquist * bin as f64 / (bins - 1) as f64;
                let rising = (hertz - left) / (centre - left);
                let falling = (right - hertz) / (right - centre);
                let weight = rising.min(falling).max(0.0) * area;
                if weight > 0.0 {
                    if first == bins {
                        first = bin;
                    }
                    weights.resize(bin - first, 0.0);
                    weights.push(weight);
                }
            }
            Band {
                first: first.min(bins - 1),
                weights,
            }
        })
        .collect()
}

impl MelFrontEnd {
    #[must_use]
    pub fn new() -> Self {
        let hann = (0..FRAME)
            .map(|n| 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / FRAME as f64).cos())
            .collect();
        Self {
            fft: RealFftPlanner::<f64>::new().plan_fft_forward(FRAME),
            hann,
            bands: bands(),
        }
    }

    /// The spectrogram of one window, appended to `out`: [`FRAMES`] frames
    /// of [`BANDS`] decibel values, frame after frame.
    ///
    /// `samples` is up to [`WINDOW_SAMPLES`] of 48 kHz mono audio; anything
    /// past that is not read. A shorter window is repeated and then filled
    /// with silence, as the model's own front end does. An empty one is
    /// silence.
    pub fn log_mel(&self, samples: &[f32], out: &mut Vec<f32>) {
        let samples = &samples[..samples.len().min(WINDOW_SAMPLES)];
        let mut signal: Vec<f64> = Vec::with_capacity(WINDOW_SAMPLES + FRAME);
        let half = FRAME / 2;
        signal.resize(half, 0.0);
        if !samples.is_empty() {
            for _ in 0..WINDOW_SAMPLES / samples.len() {
                signal.extend(samples.iter().map(|&sample| f64::from(sample)));
            }
        }
        signal.resize(half + WINDOW_SAMPLES, 0.0);
        // Reflected about the first and the last sample, neither repeated.
        for i in 0..half {
            signal[i] = signal[2 * half - i];
        }
        let last = half + WINDOW_SAMPLES - 1;
        signal.resize(last + 1 + half, 0.0);
        for i in 1..=half {
            signal[last + i] = signal[last - i];
        }

        let mut frame = self.fft.make_input_vec();
        let mut spectrum = self.fft.make_output_vec();
        let mut power = vec![0.0_f64; spectrum.len()];
        out.reserve(FRAMES * BANDS);
        for index in 0..FRAMES {
            let start = index * HOP;
            for ((slot, &sample), &weight) in frame
                .iter_mut()
                .zip(&signal[start..start + FRAME])
                .zip(&self.hann)
            {
                *slot = sample * weight;
            }
            // The lengths are the plan's own, so the transform cannot refuse.
            if self.fft.process(&mut frame, &mut spectrum).is_err() {
                spectrum.fill(realfft::num_complex::Complex::new(0.0, 0.0));
            }
            for (slot, bin) in power.iter_mut().zip(&spectrum) {
                *slot = bin.re * bin.re + bin.im * bin.im;
            }
            for band in &self.bands {
                let energy: f64 = band
                    .weights
                    .iter()
                    .zip(&power[band.first..])
                    .map(|(weight, power)| weight * power)
                    .sum();
                out.push((10.0 * energy.max(FLOOR).log10()) as f32);
            }
        }
    }
}
