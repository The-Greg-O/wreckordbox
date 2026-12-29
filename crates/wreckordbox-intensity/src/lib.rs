//! Intensity: a Measurement of how hard a track hits and how that changes
//! over its length.
//!
//! Method version 3. It is computed from decoded audio and the track's
//! beat grid, from five terms:
//!
//! | term | what it is | unit |
//! |---|---|---|
//! | `loudness` | K-weighted short-term loudness after ITU-R BS.1770 / EBU R128 ([`loudness`]) | LUFS |
//! | `kick` | how much the spectrum rises from 20 to 150 Hz | flux per second |
//! | `attack` | the same from 150 to 2500 Hz | flux per second |
//! | `bright` | the same from 2500 to 11000 Hz | flux per second |
//! | `tempo` | the beat grid's tempo, doubled under 90 | BPM |
//!
//! The flux is taken on log magnitudes after the track has been brought to
//! one master level ([`REFERENCE_LUFS`]), so how loud the master is enters
//! through `loudness` alone. Each term is centred and scaled by a fixed
//! [`Scale`] ([`SCALES`], [`TEMPO`]), clamped, weighted ([`WEIGHTS`]) and
//! added; a logistic curve ([`squash`]) spreads the sum over 0 to 1. The
//! constants are fixed: nothing is fitted to a Library and nothing is
//! learned, so a value means the same in every Library.
//!
//! The value has a summary, a curve on a fixed time grid
//! ([`STEP_SECONDS`]; each point is the [`WINDOW_SECONDS`] centred on its
//! second) and, when the track has a beat grid, a curve with one point per
//! bar. The summary is the time curve's 90th percentile: the track at its
//! hardest, which a long intro or breakdown does not pull down. Beside the
//! curves it keeps every term's own curve and the finer [`Cells`] they are
//! made from, and which beat grid the bars and the tempo were taken from
//! ([`grid_of`]), so that a grid added or corrected later, or another
//! weighting, needs the stored value only, not the audio
//! ([`Intensity::with_bars`], [`combine`]).
//! [`METHOD_VERSION`] changes whenever a number here would come out
//! differently for the same audio.
//!
//! Only mono and stereo audio is measured; a file of more channels is
//! refused ([`MeasureError::Channels`]). A mono file is measured as it is
//! heard, from both speakers. Audio at any sample rate is measured with
//! windows of the same length in seconds, so the constants hold: the same
//! band-limited audio measures the same at 44.1, 48, 88.2 or 96 kHz.
//!
//! The same audio gives the same value: there is no randomness, no clock
//! and no threading inside a measurement, and stored numbers are rounded.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sample counts and times convert between usize and f64 throughout"
)]

mod analyser;
pub mod loudness;

use std::path::Path;

use serde::{Deserialize, Serialize};

pub use analyser::{measure_mono, Analyser};

/// The name recorded as what produced a value, and the name of the tool
/// that is its source.
pub const METHOD_NAME: &str = "wreckordbox-intensity";
/// The version of the method. Bump it when the same audio would measure
/// differently: a stored value of another version is measured again.
pub const METHOD_VERSION: u32 = 3;

/// Seconds between points of the time curve.
pub const STEP_SECONDS: f64 = 1.0;
/// Seconds of audio in each point of the time curve, centred on the
/// point's own second: the window of R128's short-term loudness.
pub const WINDOW_SECONDS: f64 = 3.0;
/// Seconds of audio in one [`Cells`] entry.
pub const CELL_SECONDS: f64 = 0.2;
/// The kick band, in hertz: the kick's body and the sub.
pub const KICK_HZ: (f64, f64) = (20.0, 150.0);
/// The attack band, in hertz: where drums, stabs and voices strike.
pub const ATTACK_HZ: (f64, f64) = (150.0, 2_500.0);
/// The bright band, in hertz: hats, cymbals, air.
pub const BRIGHT_HZ: (f64, f64) = (2_500.0, 11_000.0);
/// The integrated loudness every track is brought to before its flux is
/// taken, so the flux does not rise with the master's level.
pub const REFERENCE_LUFS: f64 = -8.0;
/// No term counts below this many spreads under its centre ...
pub const TERM_FLOOR: f64 = -4.0;
/// ... or above this many over it.
pub const TERM_CEILING: f64 = 2.0;
/// The tempo term is held within this many spreads either side.
pub const TEMPO_LIMIT: f64 = 2.0;
/// A grid slower than this is counted at twice its tempo: it is written
/// in half time.
pub const TEMPO_DOUBLED_BELOW_BPM: f64 = 90.0;
/// The weighted sum that squashes to 0.5 is minus this.
pub const SQUASH_OFFSET: f64 = 0.3;
/// How much weighted sum the logistic curve takes to go from 0.5 to 0.73.
pub const SQUASH_WIDTH: f64 = 0.55;
/// The summary is this percentile of the time curve.
pub const SUMMARY_PERCENTILE: f64 = 90.0;
/// [`Summary::low`] is this percentile of the time curve.
pub const LOW_PERCENTILE: f64 = 10.0;

/// One number per term measured from the audio, in the order they are
/// always listed. The tempo term comes from the beat grid and is the same
/// at every point, so it is kept once ([`Summary::tempo_bpm`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Features<T> {
    pub loudness: T,
    pub kick: T,
    pub attack: T,
    pub bright: T,
}

impl<T: Clone> Features<T> {
    /// The same value for every feature.
    #[must_use]
    pub fn splat(value: T) -> Self {
        Self {
            loudness: value.clone(),
            kick: value.clone(),
            attack: value.clone(),
            bright: value,
        }
    }
}

/// The terms' names, in order.
pub const FEATURES: [&str; 5] = ["loudness", "kick", "attack", "bright", "tempo"];

/// How a term is centred and scaled: `(value - centre) / spread`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Scale {
    pub centre: f64,
    pub spread: f64,
}

impl Scale {
    /// How many spreads `value` is from the centre, held within
    /// [`TERM_FLOOR`] and [`TERM_CEILING`].
    #[must_use]
    pub fn term(&self, value: f64) -> f64 {
        ((value - self.centre) / self.spread).clamp(TERM_FLOOR, TERM_CEILING)
    }
}

/// How much each term counts in the weighted sum.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Weights {
    pub loudness: f64,
    pub kick: f64,
    pub attack: f64,
    pub bright: f64,
    pub tempo: f64,
}

/// The weights. They follow what the DJ said makes a track hard, in that
/// order of importance: how loud it is and how sharply things strike, then
/// the kick and the brightness, then the tempo. They were checked against
/// the DJ's Energy ratings, not fitted to them.
pub const WEIGHTS: Weights = Weights {
    loudness: 0.30,
    kick: 0.15,
    attack: 0.30,
    bright: 0.15,
    tempo: 0.10,
};

/// Where each term's centre lies and how wide it is: the middle and the
/// spread of a house and techno Library.
pub const SCALES: Features<Scale> = Features {
    loudness: Scale {
        centre: -7.0,
        spread: 2.5,
    },
    kick: Scale {
        centre: 20.2,
        spread: 3.9,
    },
    attack: Scale {
        centre: 22.6,
        spread: 2.4,
    },
    bright: Scale {
        centre: 19.5,
        spread: 3.5,
    },
};

/// The tempo term's centre and spread, in BPM.
pub const TEMPO: Scale = Scale {
    centre: 128.0,
    spread: 12.0,
};

/// The tempo term: 0 with no grid; a grid under
/// [`TEMPO_DOUBLED_BELOW_BPM`] counts at twice its tempo.
#[must_use]
pub fn tempo_term(bpm: Option<f64>, scale: &Scale) -> f64 {
    let Some(bpm) = bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.0) else {
        return 0.0;
    };
    let counted = if bpm < TEMPO_DOUBLED_BELOW_BPM {
        bpm * 2.0
    } else {
        bpm
    };
    ((counted - scale.centre) / scale.spread).clamp(-TEMPO_LIMIT, TEMPO_LIMIT)
}

/// The logistic curve that spreads a weighted sum over 0 to 1.
#[must_use]
pub fn squash(sum: f64) -> f64 {
    1.0 / (1.0 + (-(sum + SQUASH_OFFSET) / SQUASH_WIDTH).exp())
}

/// The one place the terms become Intensity: each centred and scaled,
/// multiplied by its weight, added, and squashed onto 0 to 1.
#[must_use]
pub fn combine(
    features: &Features<f64>,
    tempo_bpm: Option<f64>,
    weights: &Weights,
    scales: &Features<Scale>,
    tempo: &Scale,
) -> f64 {
    squash(
        weights.loudness * scales.loudness.term(features.loudness)
            + weights.kick * scales.kick.term(features.kick)
            + weights.attack * scales.attack.term(features.attack)
            + weights.bright * scales.bright.term(features.bright)
            + weights.tempo * tempo_term(tempo_bpm, tempo),
    )
}

/// What produced a value: enough to tell whether it is current, and to
/// redo the combination from the stored features.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Method {
    pub name: String,
    pub version: u32,
    /// The terms, in order.
    pub features: Vec<String>,
    pub weights: Weights,
    pub scales: Features<Scale>,
    /// The tempo term's centre and spread.
    pub tempo: Scale,
}

impl Method {
    /// The method this build measures with.
    #[must_use]
    pub fn current() -> Self {
        Self {
            name: METHOD_NAME.to_owned(),
            version: METHOD_VERSION,
            features: FEATURES.iter().map(|name| (*name).to_owned()).collect(),
            weights: WEIGHTS,
            scales: SCALES,
            tempo: TEMPO,
        }
    }
}

/// The audio a value was measured from, as it was decoded.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MeasuredAudio {
    pub sample_rate: u32,
    pub seconds: f64,
}

/// The whole track in a few numbers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// The summary value: the 90th percentile of the time curve, 0 to 1.
    /// The track at its hardest.
    pub intensity: f64,
    /// The mean of the time curve: lower than `intensity` by as much as
    /// the track spends in intros and breakdowns.
    pub mean: f64,
    /// The 10th percentile of the time curve: the track at its calmest.
    pub low: f64,
    /// Integrated loudness of the whole track, gated as BS.1770 says.
    pub loudness_integrated_lufs: f64,
    /// The loudest three seconds (R128's maximum short-term loudness).
    pub loudness_short_term_max_lufs: f64,
    /// The tempo of the beat grid the value was made with, as the grid has
    /// it (not doubled); `null` with no grid, when the tempo term is 0.
    pub tempo_bpm: Option<f64>,
    /// Each feature over the whole track, in its own unit; `loudness` is
    /// the ungated loudness of all of it.
    pub features: Features<f64>,
}

/// Intensity on a fixed time grid: point `i` is the second from
/// `offset_seconds + i * step_seconds`, measured over the
/// `window_seconds` centred on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeCurve {
    pub offset_seconds: f64,
    pub step_seconds: f64,
    pub window_seconds: f64,
    /// The combined Intensity of each point, 0 to 1.
    pub intensity: Vec<f64>,
    /// Each feature of each point, in its own unit, before any scale or
    /// weight.
    pub features: Features<Vec<f64>>,
}

/// Intensity per bar of the beat grid: bar `i` runs from
/// `starts_seconds[i]` to `starts_seconds[i + 1]`, the last to
/// `end_seconds`. Each bar is measured over its own span.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarCurve {
    pub starts_seconds: Vec<f64>,
    pub end_seconds: f64,
    pub intensity: Vec<f64>,
    pub features: Features<Vec<f64>>,
}

/// The audio every [`CELL_SECONDS`], what every curve is made from: cell
/// `i` is the audio from `i * step_seconds` (the last one is cut to the
/// audio's end). Rounded as stored, so a curve made from the stored cells
/// is the stored curve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cells {
    pub step_seconds: f64,
    /// K-weighted loudness of the cell, LUFS (silence -100).
    pub loudness: Vec<f64>,
    /// Flux in the kick band summed over the cell.
    pub kick: Vec<f64>,
    /// Flux in the attack band summed over the cell.
    pub attack: Vec<f64>,
    /// Flux in the bright band summed over the cell.
    pub bright: Vec<f64>,
}

/// A track's Intensity: the value of the Measurement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Intensity {
    pub method: Method,
    pub audio: MeasuredAudio,
    pub summary: Summary,
    pub curve: TimeCurve,
    /// Which beat grid `bars` and the tempo were taken from ([`grid_of`]
    /// its bar lines); `null` when the value was made with none.
    pub grid: Option<String>,
    /// One point per bar, when the track had a beat grid; `null` when not.
    pub bars: Option<BarCurve>,
    /// The finer timeline the curves are made from.
    pub cells: Cells,
}

impl Intensity {
    /// The same Intensity for another beat grid, made from the stored
    /// cells: exactly what measuring the audio again with that grid would
    /// give, without the audio. The grid sets the bars and the tempo term,
    /// so the time curve and the summary follow it too.
    ///
    /// # Errors
    ///
    /// When the value fails its [`check`](Self::check).
    pub fn with_bars(&self, bar_starts: &[f64]) -> Result<Self, Invalid> {
        let mut again = self.clone();
        analyser::assemble(&mut again, bar_starts);
        again.check()?;
        Ok(again)
    }

    /// Whether every number is a number and in its range, and the curves
    /// are as long as each other: what a value must be to be recorded, and
    /// to be reused.
    ///
    /// # Errors
    ///
    /// Says what is wrong.
    pub fn check(&self) -> Result<(), Invalid> {
        let bad = |what: &str| Err(Invalid::Result(what.to_owned()));
        let finite = |values: &[f64]| values.iter().all(|value| value.is_finite());
        let unit = |values: &[f64]| values.iter().all(|value| (0.0..=1.0).contains(value));
        let features = |f: &Features<Vec<f64>>, len: usize| {
            [&f.loudness, &f.kick, &f.attack, &f.bright]
                .iter()
                .all(|values| values.len() == len && finite(values))
        };
        let summary = &self.summary;
        let s = &summary.features;
        if !finite(&[
            self.audio.seconds,
            summary.loudness_integrated_lufs,
            summary.loudness_short_term_max_lufs,
            summary.tempo_bpm.unwrap_or(0.0),
            s.loudness,
            s.kick,
            s.attack,
            s.bright,
        ]) || !unit(&[summary.intensity, summary.mean, summary.low])
            || self.audio.seconds <= 0.0
        {
            return bad("the summary");
        }
        let curve = &self.curve;
        if curve.intensity.is_empty()
            || !unit(&curve.intensity)
            || !features(&curve.features, curve.intensity.len())
        {
            return bad("the time curve");
        }
        if let Some(bars) = &self.bars {
            let n = bars.intensity.len();
            if n == 0
                || bars.starts_seconds.len() != n
                || !finite(&bars.starts_seconds)
                || !finite(&[bars.end_seconds])
                || !unit(&bars.intensity)
                || !features(&bars.features, n)
            {
                return bad("the bars");
            }
        }
        let cells = &self.cells;
        let n = cells.loudness.len();
        if n == 0
            || cells.step_seconds.is_nan()
            || cells.step_seconds <= 0.0
            || [&cells.loudness, &cells.kick, &cells.attack, &cells.bright]
                .iter()
                .any(|values| values.len() != n || !finite(values))
        {
            return bad("the cells");
        }
        Ok(())
    }
}

/// Names a beat grid by its bar lines: `g1:` and a hash of where each bar
/// begins, to the microsecond. `None` for no grid.
#[must_use]
pub fn grid_of(bar_starts: &[f64]) -> Option<String> {
    if bar_starts.is_empty() {
        return None;
    }
    // FNV-1a, 64 bits: stable across builds and machines.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for start in bar_starts {
        let micros = if start.is_finite() {
            (start * 1e6).round() as i64
        } else {
            i64::MIN
        };
        for byte in micros.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    Some(format!("g1:{hash:016x}"))
}

/// Why audio could not become a value, or a value is not one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Invalid {
    #[error("the audio holds samples that are not numbers (NaN or infinite)")]
    NonFinite,
    #[error("the audio decoded to no samples")]
    Empty,
    #[error("the audio was not the same length the second time it was read")]
    Changed,
    #[error("the measurement is not valid: {0} has a number out of range or not a number")]
    Result(String),
}

/// Why a file could not be measured.
#[derive(Debug, thiserror::Error)]
pub enum MeasureError {
    #[error(transparent)]
    Audio(#[from] rbl_audio::AudioError),
    #[error("the audio has {0} channels; Intensity measures mono and stereo files only")]
    Channels(u16),
    #[error(transparent)]
    Invalid(#[from] Invalid),
}

/// `value` to `places` decimal places: what is stored, so the same audio
/// stores the same text.
pub(crate) fn round(value: f64, places: i32) -> f64 {
    let scale = 10_f64.powi(places);
    let rounded = (value * scale).round() / scale;
    // Minus zero would print differently from zero.
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}

/// Measures an audio file through the decoder the tempo, key and waveform
/// analysis reads with, so a time here is a time on the beat grid's
/// timeline. The file is decoded twice, a packet at a time: once for its
/// loudness, which sets the level the flux is taken at, and once for the
/// flux. No more than a packet of audio is held, however long the file.
///
/// `bar_starts` is where each bar of the track's beat grid begins, in
/// seconds; empty for a track with no grid. `stop` is asked between
/// packets; when it answers true the measurement is abandoned and `None`
/// is answered.
///
/// # Errors
///
/// When the file cannot be opened, has more than two channels, decodes to
/// nothing, holds samples that are not numbers, or changes between the two
/// readings.
pub fn measure_file(
    path: &Path,
    bar_starts: &[f64],
    stop: &dyn Fn() -> bool,
) -> Result<Option<Intensity>, MeasureError> {
    let channels_ok = |stream: &rbl_audio::MonoStream| match stream.source_channels() {
        1 | 2 => Ok(()),
        other => Err(MeasureError::Channels(other)),
    };
    let mut analyser: Option<Analyser> = None;
    for pass in 0..2 {
        let mut stream = rbl_audio::MonoStream::open(path)?;
        channels_ok(&stream)?;
        // One packet, copied out so the stream can be asked its rate, which
        // is only certain once a packet has been decoded.
        let (mut mono, mut stereo) = (Vec::new(), Vec::new());
        loop {
            if stop() {
                return Ok(None);
            }
            match stream.next_frames() {
                Some((packet, frames)) => {
                    mono.clear();
                    mono.extend_from_slice(packet);
                    stereo.clear();
                    stereo.extend_from_slice(frames);
                }
                None => break,
            }
            // Said per packet, by the packet.
            channels_ok(&stream)?;
            let rate = stream.sample_rate();
            let analyser = analyser.get_or_insert_with(|| Analyser::new(rate));
            if analyser.rate() != rate {
                return Err(Invalid::Changed.into());
            }
            if pass == 0 {
                analyser.weigh(&mono, &stereo);
            } else {
                analyser.spectra(&mono);
            }
        }
        if analyser.is_none() {
            return Err(Invalid::Empty.into());
        }
    }
    let analyser = analyser.ok_or(Invalid::Empty)?;
    Ok(Some(analyser.finish(bar_starts)?))
}
