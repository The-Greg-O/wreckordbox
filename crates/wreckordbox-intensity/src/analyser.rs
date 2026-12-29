//! The two passes over the audio, and the curves made from what they keep.
//!
//! The flux is taken after the track has been brought to one master level,
//! and that level is the track's integrated loudness, which is known only
//! once all of it has been heard. So the audio is passed twice:
//!
//! 1. **loudness** ([`Analyser::weigh`]): the K-weighted mean square of
//!    every 100 ms, the two channels summed, as BS.1770 measures. The gated
//!    integrated loudness and the short-term loudness come from these.
//! 2. **flux** ([`Analyser::spectra`]): a Hann-windowed transform about
//!    46 ms long every 10 ms of the mono mix. A frame's flux in a band is
//!    the mean over the band's bins of the rise in `ln(1 + 1000 g m)` since
//!    the frame before, `m` being the magnitude (1 for a full-scale sine)
//!    and `g` the gain that brings the track to [`REFERENCE_LUFS`].
//!
//! Both are folded into **cells** as they go: every [`CELL_SECONDS`] of
//! audio, its loudness and the flux summed in each band. Cells are stored
//! with the value ([`Cells`]); every curve, the per-bar one included, is
//! made from them alone, so the curves can be made again for another beat
//! grid without the audio ([`Intensity::with_bars`]).
//!
//! The constants were set at 44.1 kHz with a 2048-sample frame. At another
//! rate the frame is as long in seconds (to the nearest length that
//! transforms quickly) and starts every 10 ms, so the bins are as wide in
//! hertz, the bands are the same hertz, and the constants hold. Nothing is
//! resampled.

use std::ops::Range;
use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

use crate::loudness::{integrated_lufs, lufs, KWeighting, BLOCK_SECONDS, SILENCE_LUFS};
use crate::{
    combine, grid_of, round, BarCurve, Cells, Features, Intensity, Invalid, MeasuredAudio, Method,
    Summary, TimeCurve, ATTACK_HZ, BRIGHT_HZ, CELL_SECONDS, KICK_HZ, LOW_PERCENTILE,
    REFERENCE_LUFS, STEP_SECONDS, SUMMARY_PERCENTILE, WINDOW_SECONDS,
};

/// Seconds of audio in one spectral frame: 2048 samples at 44.1 kHz, and
/// as long in seconds at any other rate.
const FRAME_SECONDS: f64 = 2_048.0 / 44_100.0;
/// Spectral frames begin this many times a second.
const FRAMES_PER_SECOND: u64 = 100;
/// How hard the magnitudes are compressed before the flux is taken:
/// `ln(1 + FLUX_COMPRESSION * magnitude)`, magnitude 1 being a full-scale
/// sine. The logarithm makes a rise count by its ratio.
const FLUX_COMPRESSION: f64 = 1_000.0;
/// The mix the flux is taken from is the two channels added at equal
/// power, `(left + right) / sqrt 2`: this much more than their mean, which
/// is what the decoder hands out. The scales in [`crate::SCALES`] were set
/// on that mix.
const MIX_GAIN: f64 = std::f64::consts::SQRT_2;
/// The window R128's short-term loudness is measured over.
const SHORT_TERM_SECONDS: f64 = 3.0;
/// Cells in a second; [`CELL_SECONDS`] is its inverse.
const CELLS_PER_SECOND: u64 = 5;

/// The second pass: spectral frames and the flux they give.
struct Flux {
    /// What brings the track to [`REFERENCE_LUFS`], times the compression
    /// and the window's normalisation: `ln(1 + scale * |bin|)`.
    scale: f64,
    frame_len: usize,
    window: Vec<f32>,
    /// The bins of the kick, attack and bright bands, which touch.
    bands: [Range<usize>; 3],
    transform: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    /// The compressed magnitudes of the frame before.
    previous: Vec<f64>,
    has_previous: bool,
    /// Mono samples not yet behind every frame to come; `pending[0]` is
    /// sample `pending_start` of the audio.
    pending: Vec<f32>,
    pending_start: u64,
    /// The next frame to transform.
    next_frame: u64,
    /// Samples pushed so far.
    pushed: u64,
    /// The flux of each band summed per cell.
    cells: [Vec<f64>; 3],
}

/// Measures Intensity from audio passed twice: all of it to
/// [`weigh`](Self::weigh) (or [`weigh_mono`](Self::weigh_mono)), then all
/// of it again to [`spectra`](Self::spectra).
pub struct Analyser {
    rate: u32,
    /// Sample frames weighed.
    weighed: u64,
    /// Whether any sample pushed was not a number.
    non_finite: bool,

    weighting: [KWeighting; 2],
    block_len: usize,
    in_block: usize,
    block_sum: f64,
    blocks: Vec<f64>,
    /// The K-weighted sum of squares of each cell so far, and its frames.
    cell_sums: Vec<f64>,
    cell_counts: Vec<u64>,

    /// The second pass, once the first is over.
    flux: Option<Flux>,
}

/// The whole of a mono signal held in memory, measured: both passes and
/// the curves. For audio that is generated or already decoded.
///
/// # Errors
///
/// As [`Analyser::finish`].
pub fn measure_mono(rate: u32, samples: &[f32], bar_starts: &[f64]) -> Result<Intensity, Invalid> {
    let mut analyser = Analyser::new(rate);
    analyser.weigh_mono(samples);
    analyser.spectra(samples);
    analyser.finish(bar_starts)
}

impl Analyser {
    /// For audio at `sample_rate`.
    #[must_use]
    pub fn new(sample_rate: u32) -> Self {
        let rate = sample_rate.max(1);
        Self {
            rate,
            weighed: 0,
            non_finite: false,
            weighting: [KWeighting::new(rate), KWeighting::new(rate)],
            block_len: ((f64::from(rate) * BLOCK_SECONDS).round() as usize).max(1),
            in_block: 0,
            block_sum: 0.0,
            blocks: Vec::new(),
            cell_sums: Vec::new(),
            cell_counts: Vec::new(),
            flux: None,
        }
    }

    /// The sample rate this was made for.
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Sample frames weighed so far.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.weighed
    }

    /// First pass: the next stretch of audio, as the mono mix and the same
    /// sample frames as 16-bit stereo (one channel twice for a mono file),
    /// which is how the analysis decoder hands audio out. Loudness is
    /// measured from the two channels, as the standard says; the mix is
    /// only looked at for samples that are not numbers.
    pub fn weigh(&mut self, mono: &[f32], stereo: &[[i16; 2]]) {
        if mono.iter().any(|sample| !sample.is_finite()) {
            self.non_finite = true;
        }
        for [left, right] in stereo {
            self.weigh_frame(f64::from(*left) / 32_768.0, f64::from(*right) / 32_768.0);
        }
    }

    /// First pass, for audio that has one channel, heard from both
    /// speakers.
    pub fn weigh_mono(&mut self, mono: &[f32]) {
        for sample in mono {
            let sample = if sample.is_finite() {
                f64::from(*sample)
            } else {
                self.non_finite = true;
                0.0
            };
            self.weigh_frame(sample, sample);
        }
    }

    fn weigh_frame(&mut self, left: f64, right: f64) {
        let (left, right) = (self.weighting[0].next(left), self.weighting[1].next(right));
        let square = left * left + right * right;
        self.block_sum += square;
        self.in_block += 1;
        if self.in_block == self.block_len {
            self.blocks.push(self.block_sum / self.block_len as f64);
            self.block_sum = 0.0;
            self.in_block = 0;
        }
        let cell = cell_of(self.rate, self.weighed);
        if self.cell_sums.len() <= cell {
            self.cell_sums.resize(cell + 1, 0.0);
            self.cell_counts.resize(cell + 1, 0);
        }
        self.cell_sums[cell] += square;
        self.cell_counts[cell] += 1;
        self.weighed += 1;
    }

    /// Ends the first pass, if it has not ended: the last block counts
    /// however short it is, and the track's integrated loudness sets the
    /// level its flux is taken at.
    fn level(&mut self) -> &mut Flux {
        if self.in_block > 0 {
            self.blocks.push(self.block_sum / self.in_block as f64);
            self.block_sum = 0.0;
            self.in_block = 0;
        }
        let (rate, blocks) = (self.rate, &self.blocks);
        self.flux.get_or_insert_with(|| {
            let integrated = integrated_lufs(blocks);
            // A track that is silence throughout has no level to bring
            // anywhere: its flux is taken as it is.
            let gain = if integrated <= SILENCE_LUFS {
                1.0
            } else {
                10_f64.powf((REFERENCE_LUFS - integrated) / 20.0)
            };
            Flux::new(rate, gain)
        })
    }

    /// Second pass: the next stretch of the mono mix. The first call ends
    /// the first pass.
    pub fn spectra(&mut self, mono: &[f32]) {
        if mono.iter().any(|sample| !sample.is_finite()) {
            self.non_finite = true;
        }
        let rate = self.rate;
        self.level().push(rate, mono);
    }

    /// The Intensity of the audio passed. `bar_starts` is where each bar of
    /// the beat grid begins, in seconds and in order; empty for no grid.
    ///
    /// # Errors
    ///
    /// When nothing was passed, when a sample was not a number, when the
    /// second pass was not as long as the first, or when a number of the
    /// result is not one.
    pub fn finish(mut self, bar_starts: &[f64]) -> Result<Intensity, Invalid> {
        if self.non_finite {
            return Err(Invalid::NonFinite);
        }
        if self.weighed == 0 {
            return Err(Invalid::Empty);
        }
        if self.level().pushed != self.weighed {
            return Err(Invalid::Changed);
        }
        let seconds = round(self.weighed as f64 / f64::from(self.rate), 3);
        let mut intensity = Intensity {
            method: Method::current(),
            audio: MeasuredAudio {
                sample_rate: self.rate,
                seconds,
            },
            summary: Summary {
                intensity: 0.0,
                mean: 0.0,
                low: 0.0,
                loudness_integrated_lufs: round(integrated_lufs(&self.blocks), 2),
                loudness_short_term_max_lufs: round(self.short_term_max(), 2),
                tempo_bpm: None,
                features: Features::splat(0.0),
            },
            curve: TimeCurve {
                offset_seconds: 0.0,
                step_seconds: STEP_SECONDS,
                window_seconds: WINDOW_SECONDS,
                intensity: Vec::new(),
                features: Features::splat(Vec::new()),
            },
            grid: None,
            bars: None,
            cells: self.cells(),
        };
        assemble(&mut intensity, bar_starts);
        intensity.check()?;
        Ok(intensity)
    }

    /// The cells, rounded as they are stored.
    fn cells(&mut self) -> Cells {
        let count =
            ((self.weighed * CELLS_PER_SECOND).div_ceil(u64::from(self.rate))).max(1) as usize;
        let loudness = (0..count)
            .map(|cell| {
                let (sum, n) = (
                    self.cell_sums.get(cell).copied().unwrap_or(0.0),
                    self.cell_counts.get(cell).copied().unwrap_or(0),
                );
                if n == 0 {
                    SILENCE_LUFS
                } else {
                    round(lufs(sum / n as f64), 2)
                }
            })
            .collect();
        let flux = self.level();
        let band = |sums: &[f64]| -> Vec<f64> {
            (0..count)
                .map(|cell| round(sums.get(cell).copied().unwrap_or(0.0), 4))
                .collect()
        };
        Cells {
            step_seconds: CELL_SECONDS,
            loudness,
            kick: band(&flux.cells[0]),
            attack: band(&flux.cells[1]),
            bright: band(&flux.cells[2]),
        }
    }

    /// The loudest three seconds, stepped a block at a time.
    fn short_term_max(&self) -> f64 {
        let window = ((SHORT_TERM_SECONDS / BLOCK_SECONDS).round() as usize).max(1);
        if self.blocks.len() < window {
            return lufs(mean(&self.blocks));
        }
        self.blocks
            .windows(window)
            .map(|blocks| lufs(mean(blocks)))
            .fold(f64::NEG_INFINITY, f64::max)
    }
}

/// The cell sample `at` falls in.
fn cell_of(rate: u32, at: u64) -> usize {
    (at * CELLS_PER_SECOND / u64::from(rate)) as usize
}

/// The whole number nearest `target` whose only prime factors are 2, 3, 5
/// and 7: a length the transform is quick at. A power of two is its own.
fn quick_length(target: usize) -> usize {
    let quick = |mut n: usize| {
        for prime in [2, 3, 5, 7] {
            while n % prime == 0 {
                n /= prime;
            }
        }
        n == 1
    };
    let target = target.max(64);
    (0..target)
        .find_map(|off| {
            if quick(target - off) {
                Some(target - off)
            } else if quick(target + off) {
                Some(target + off)
            } else {
                None
            }
        })
        .unwrap_or(target)
}

impl Flux {
    fn new(rate: u32, gain: f64) -> Self {
        let frame_len = quick_length((f64::from(rate) * FRAME_SECONDS).round() as usize);
        // Periodic Hann, as the transform of a running signal wants.
        let window: Vec<f32> = (0..frame_len)
            .map(|i| {
                let phase = 2.0 * std::f64::consts::PI * i as f64 / frame_len as f64;
                (0.5 - 0.5 * phase.cos()) as f32
            })
            .collect();
        let sum: f64 = window.iter().map(|w| f64::from(*w)).sum();
        let bins = frame_len / 2 + 1;
        let bin_of =
            |hz: f64| ((hz * frame_len as f64 / f64::from(rate)).ceil() as usize).min(bins);
        let band = |(from, to): (f64, f64)| bin_of(from).max(1)..bin_of(to);
        let transform = RealFftPlanner::<f32>::new().plan_fft_forward(frame_len);
        Self {
            // Magnitude to "1 is a full-scale sine" is `2 / sum of window`.
            scale: FLUX_COMPRESSION * gain * MIX_GAIN * 2.0 / sum,
            frame_len,
            window,
            bands: [band(KICK_HZ), band(ATTACK_HZ), band(BRIGHT_HZ)],
            input: transform.make_input_vec(),
            spectrum: transform.make_output_vec(),
            scratch: transform.make_scratch_vec(),
            transform,
            previous: vec![0.0; bins],
            has_previous: false,
            pending: Vec::new(),
            pending_start: 0,
            next_frame: 0,
            pushed: 0,
            cells: [Vec::new(), Vec::new(), Vec::new()],
        }
    }

    /// The sample frame `frame` begins at: one every 10 ms.
    fn start_of(rate: u32, frame: u64) -> u64 {
        frame * u64::from(rate) / FRAMES_PER_SECOND
    }

    fn push(&mut self, rate: u32, mono: &[f32]) {
        self.pending
            .extend(mono.iter().map(|s| if s.is_finite() { *s } else { 0.0 }));
        self.pushed += mono.len() as u64;
        loop {
            let start = Self::start_of(rate, self.next_frame);
            let from = (start - self.pending_start) as usize;
            if from + self.frame_len > self.pending.len() {
                break;
            }
            self.frame(from, cell_of(rate, start));
            self.next_frame += 1;
        }
        // Drop what every later frame is past, now and then.
        let keep_from = (Self::start_of(rate, self.next_frame) - self.pending_start) as usize;
        if keep_from > self.frame_len * 16 {
            let drop = keep_from.min(self.pending.len());
            self.pending.drain(..drop);
            self.pending_start += drop as u64;
        }
    }

    /// Transforms the frame at `pending[from..]` and adds its flux to
    /// `cell`. A frame is counted in the cell it begins in.
    fn frame(&mut self, from: usize, cell: usize) {
        for ((slot, weight), sample) in self
            .input
            .iter_mut()
            .zip(&self.window)
            .zip(&self.pending[from..])
        {
            *slot = sample * weight;
        }
        // The lengths are the transform's own, so this cannot fail; a
        // frame that somehow did would count as silence.
        if self
            .transform
            .process_with_scratch(&mut self.input, &mut self.spectrum, &mut self.scratch)
            .is_err()
        {
            self.spectrum.fill(Complex::new(0.0, 0.0));
        }
        let mut rises = [0.0_f64; 3];
        for (rise, bins) in rises.iter_mut().zip(&self.bands) {
            for at in bins.clone() {
                let bin = self.spectrum[at];
                let magnitude = (f64::from(bin.re) * f64::from(bin.re)
                    + f64::from(bin.im) * f64::from(bin.im))
                .sqrt();
                let compressed = (self.scale * magnitude).ln_1p();
                *rise += (compressed - self.previous[at]).max(0.0);
                self.previous[at] = compressed;
            }
            *rise /= bins.len().max(1) as f64;
        }
        // The first frame rises from nothing, which is the file starting,
        // not the music.
        if self.has_previous {
            for (sums, rise) in self.cells.iter_mut().zip(rises) {
                if sums.len() <= cell {
                    sums.resize(cell + 1, 0.0);
                }
                sums[cell] += rise;
            }
        }
        self.has_previous = true;
    }
}

/// The tempo a beat grid's bars run at: four beats to the median bar.
/// `None` for fewer than two bar lines.
fn tempo_of(bar_starts: &[f64]) -> Option<f64> {
    let mut lengths: Vec<f64> = bar_starts
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .filter(|length| length.is_finite() && *length > 0.0)
        .collect();
    if lengths.is_empty() {
        return None;
    }
    lengths.sort_by(f64::total_cmp);
    let bpm = 240.0 / percentile(&lengths, 50.0);
    bpm.is_finite().then(|| round(bpm, 2))
}

/// Fills in everything that is made from the cells and the beat grid: the
/// tempo, the time curve, the summary and the bars.
pub(crate) fn assemble(intensity: &mut Intensity, bar_starts: &[f64]) {
    let seconds = intensity.audio.seconds;
    let tempo = tempo_of(bar_starts);
    let points = ((seconds / STEP_SECONDS - 1e-9).ceil() as usize).max(1);
    // Each point is the window centred on its own second, cut to the audio.
    let around = (WINDOW_SECONDS - STEP_SECONDS) / 2.0;
    let spans: Vec<(f64, f64)> = (0..points)
        .map(|point| {
            let from = point as f64 * STEP_SECONDS;
            (
                (from - around).max(0.0),
                (from + STEP_SECONDS + around).min(seconds),
            )
        })
        .collect();
    let cells = &intensity.cells;
    let (curve, features) = curve(cells, seconds, &spans, tempo);
    let mut ordered = curve.clone();
    ordered.sort_by(f64::total_cmp);
    intensity.summary.intensity = round(percentile(&ordered, SUMMARY_PERCENTILE), 4);
    intensity.summary.mean = round(mean(&curve), 4);
    intensity.summary.low = round(percentile(&ordered, LOW_PERCENTILE), 4);
    intensity.summary.tempo_bpm = tempo;
    intensity.summary.features = rounded(&span_features(cells, seconds, 0.0, seconds));
    intensity.curve.intensity = curve;
    intensity.curve.features = features;
    intensity.grid = grid_of(bar_starts);
    intensity.bars = bars(&intensity.cells, seconds, bar_starts, tempo);
}

/// One point per bar, from the cells: from each bar's start to the next
/// one's, the last bar as long as the one before it. Bars that begin after
/// the audio ends, or before it begins, are left out.
fn bars(cells: &Cells, seconds: f64, bar_starts: &[f64], tempo: Option<f64>) -> Option<BarCurve> {
    let inside = |start: &f64| start.is_finite() && *start >= 0.0 && *start < seconds;
    let starts: Vec<f64> = bar_starts.iter().copied().filter(inside).collect();
    let last_at = bar_starts.iter().rposition(inside)?;
    let last = bar_starts[last_at];
    let last_length = match (bar_starts.get(last_at + 1), last_at.checked_sub(1)) {
        // The grid's own next bar, when it has one past the audio.
        (Some(next), _) if next.is_finite() && *next > last => next - last,
        (_, Some(before)) => last - bar_starts[before],
        _ => seconds - last,
    };
    let end = (last + last_length).min(seconds).max(last);
    let spans: Vec<(f64, f64)> = starts
        .iter()
        .enumerate()
        .map(|(at, start)| (*start, starts.get(at + 1).copied().unwrap_or(end)))
        .collect();
    let (intensity, features) = curve(cells, seconds, &spans, tempo);
    Some(BarCurve {
        starts_seconds: starts.iter().map(|start| round(*start, 3)).collect(),
        end_seconds: round(end, 3),
        intensity,
        features,
    })
}

/// The combined Intensity and the features of each span, rounded as they
/// are stored.
fn curve(
    cells: &Cells,
    seconds: f64,
    spans: &[(f64, f64)],
    tempo: Option<f64>,
) -> (Vec<f64>, Features<Vec<f64>>) {
    let method = Method::current();
    let mut intensity = Vec::with_capacity(spans.len());
    let mut curves: Features<Vec<f64>> = Features::splat(Vec::with_capacity(spans.len()));
    for (from, to) in spans {
        // Combined from the rounded features, so the stored features give
        // back exactly the stored Intensity.
        let features = rounded(&span_features(cells, seconds, *from, *to));
        intensity.push(round(
            combine(
                &features,
                tempo,
                &method.weights,
                &method.scales,
                &method.tempo,
            ),
            4,
        ));
        curves.loudness.push(features.loudness);
        curves.kick.push(features.kick);
        curves.attack.push(features.attack);
        curves.bright.push(features.bright);
    }
    (intensity, curves)
}

/// The features of the audio from `from` to `to` seconds, each in its own
/// unit, from the cells: each cell counts by how much of it the span
/// covers. A span is cut to the audio's own length.
fn span_features(cells: &Cells, seconds: f64, from: f64, to: f64) -> Features<f64> {
    let step = cells.step_seconds;
    let (from, to) = (from.max(0.0), to.min(seconds));
    let mut covered = 0.0;
    let (mut loud, mut kick, mut attack, mut bright) = (0.0, 0.0, 0.0, 0.0);
    if to > from && step > 0.0 {
        let first = (from / step).floor() as usize;
        for cell in first..cells.loudness.len() {
            let start = cell as f64 * step;
            if start >= to {
                break;
            }
            let end = ((cell + 1) as f64 * step).min(seconds);
            let overlap = end.min(to) - start.max(from);
            if overlap <= 0.0 || end <= start {
                continue;
            }
            let share = overlap / (end - start);
            covered += overlap;
            loud += overlap * lufs_power(cells.loudness[cell]);
            kick += share * cells.kick[cell];
            attack += share * cells.attack[cell];
            bright += share * cells.bright[cell];
        }
    }
    if covered <= 0.0 {
        return Features {
            loudness: SILENCE_LUFS,
            kick: 0.0,
            attack: 0.0,
            bright: 0.0,
        };
    }
    Features {
        loudness: lufs(loud / covered),
        kick: kick / covered,
        attack: attack / covered,
        bright: bright / covered,
    }
}

/// The mean square a stored loudness stands for.
fn lufs_power(lufs: f64) -> f64 {
    if lufs <= SILENCE_LUFS {
        0.0
    } else {
        10_f64.powf((lufs + 0.691) / 10.0)
    }
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

/// The `percent`th percentile of values in rising order, on a straight
/// line between the two it falls between.
fn percentile(ordered: &[f64], percent: f64) -> f64 {
    let Some(last) = ordered.len().checked_sub(1) else {
        return 0.0;
    };
    let at = (percent / 100.0).clamp(0.0, 1.0) * last as f64;
    let below = at.floor() as usize;
    let above = (below + 1).min(last);
    ordered[below] + (ordered[above] - ordered[below]) * (at - below as f64)
}

fn rounded(features: &Features<f64>) -> Features<f64> {
    Features {
        loudness: round(features.loudness, 2),
        kick: round(features.kick, 3),
        attack: round(features.attack, 3),
        bright: round(features.bright, 3),
    }
}
