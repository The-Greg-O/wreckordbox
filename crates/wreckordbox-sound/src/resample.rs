//! Audio at any sample rate brought to the 48 kHz the model hears.

use rubato::{FftFixedIn, Resampler};

use crate::mel::SAMPLE_RATE;

/// Input frames handed to the resampler at a time.
const CHUNK: usize = 1024;

/// A stream of mono audio at one rate, handed on at 48 kHz. Audio already
/// at 48 kHz passes through untouched. The output is as long as the input
/// in seconds, to the sample, and starts where the input starts: the
/// filter's own delay is taken off the front.
pub struct To48k {
    rate: u32,
    resampler: Option<FftFixedIn<f32>>,
    pending: Vec<f32>,
    /// Output samples still to drop: the filter's delay.
    skip: usize,
    taken: u64,
    given: u64,
}

impl To48k {
    /// A stream of audio at `rate` hertz.
    ///
    /// # Errors
    ///
    /// When `rate` is zero or not a rate a resampler can be made for.
    pub fn new(rate: u32) -> Result<Self, String> {
        if rate == 0 {
            return Err("the audio declares a sample rate of zero".into());
        }
        let resampler = if rate == SAMPLE_RATE {
            None
        } else {
            Some(
                FftFixedIn::<f32>::new(rate as usize, SAMPLE_RATE as usize, CHUNK, 2, 1)
                    .map_err(|error| error.to_string())?,
            )
        };
        let skip = resampler.as_ref().map_or(0, Resampler::output_delay);
        Ok(Self {
            rate,
            resampler,
            pending: Vec::new(),
            skip,
            taken: 0,
            given: 0,
        })
    }

    /// The rate of the audio this stream takes.
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// How many output samples the input so far comes to.
    fn owed(&self) -> u64 {
        (u128::from(self.taken) * u128::from(SAMPLE_RATE) / u128::from(self.rate)) as u64
    }

    fn hand_on(&mut self, produced: &[f32], out: &mut Vec<f32>, limit: u64) {
        let drop = self.skip.min(produced.len());
        self.skip -= drop;
        let room = limit.saturating_sub(self.given) as usize;
        let keep = &produced[drop..];
        let keep = &keep[..keep.len().min(room)];
        out.extend_from_slice(keep);
        self.given += keep.len() as u64;
    }

    /// Takes the next samples of input and appends what they come to at
    /// 48 kHz to `out`.
    ///
    /// # Errors
    ///
    /// When the resampler refuses a chunk.
    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) -> Result<(), String> {
        self.taken += samples.len() as u64;
        if self.resampler.is_none() {
            out.extend_from_slice(samples);
            self.given += samples.len() as u64;
            return Ok(());
        }
        self.pending.extend_from_slice(samples);
        let mut at = 0;
        while self.pending.len() - at >= CHUNK {
            let produced = self.run(at)?;
            at += CHUNK;
            self.hand_on(&produced, out, u64::MAX);
        }
        self.pending.drain(..at);
        Ok(())
    }

    fn run(&mut self, at: usize) -> Result<Vec<f32>, String> {
        let Some(resampler) = self.resampler.as_mut() else {
            return Ok(Vec::new());
        };
        let mut produced = resampler
            .process(&[&self.pending[at..at + CHUNK]], None)
            .map_err(|error| error.to_string())?;
        Ok(produced.pop().unwrap_or_default())
    }

    /// Appends what is still inside the filter to `out`: after this the
    /// output is exactly as long, in seconds, as the input was.
    ///
    /// # Errors
    ///
    /// When the resampler refuses a chunk.
    pub fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
        if self.resampler.is_none() {
            return Ok(());
        }
        let owed = self.owed();
        while self.given < owed {
            self.pending.resize(CHUNK, 0.0);
            let produced = self.run(0)?;
            self.pending.clear();
            if produced.is_empty() {
                break;
            }
            self.hand_on(&produced, out, owed);
        }
        Ok(())
    }
}
