//! First beat measurement: finds where a track's first bar really starts
//! from decoded mono audio and an existing beat grid.
//!
//! Pure DSP with no I/O: takes mono PCM samples, sample rate, the grid's
//! beats, and any known phrase start beat indices (for example from a
//! track's ANLZ `PSSI` section).
//!
//! ## Definition of "full-level" low-frequency onset
//!
//! The audio is zero-phase band-passed to 30–160 Hz (kick sub and body,
//! excluding risers, hats and vocals) using forward–backward second-order
//! Butterworth filters, then summarised as a sliding 20 ms RMS envelope at
//! 2 ms hops (long enough that a steady 50–160 Hz sub-bass tone has almost
//! no ripple, short enough to resolve a kick's attack). At each frame `k`,
//! the low-frequency onset rise is the positive jump of the envelope above
//! its pre-onset level in `[k - 50 ms, k - 12 ms]`, gated so small ripples
//! on a sustained bass drone do not count as kicks (peak must rise at least
//! 1.4× above the pre-onset floor).
//!
//! Across the scanned grid beats, the track's **steady kick level** is the
//! median on-beat onset rise of its active kick beats (beats whose onset rise
//! is at least 25% of the 90th-percentile onset rise and above an absolute
//! floor of `0.008` RMS). A beat carries a **full-level** low-frequency
//! onset when its onset rise is at least [`FULL_LEVEL_RATIO`] (55%, ~−5.2 dB)
//! of that steady kick level.
//!
//! When anything makes the first-bar call uncertain, the measurement records
//! named [`UncertaintyFlag`] reasons and caps confidence below `0.60` so
//! doubtful tracks are held back for the DJ rather than guessed.

use serde::{Deserialize, Serialize};

use crate::tempo::Beat;

/// Band edges for low-frequency kick detection, in Hz.
const KICK_LOW_HZ: f32 = 30.0;
const KICK_HIGH_HZ: f32 = 160.0;

/// Band edges for mid/high arrangement energy (hats, chords, percussion), in Hz.
const ARRANGEMENT_LOW_HZ: f32 = 250.0;
const ARRANGEMENT_HIGH_HZ: f32 = 8_000.0;

/// Hop of the RMS envelopes, in seconds (2 ms).
const ENV_HOP_SECS: f64 = 0.002;

/// Sliding RMS window length, in seconds (20 ms — covers a full cycle of 50 Hz
/// so sustained sub-bass tones do not ripple into fake onsets).
const ENV_WIN_SECS: f64 = 0.020;

/// Maximum seconds of audio to inspect for steady kick level, drift and
/// first-beat detection. Keeps cost bounded on long DJ mixes.
const MAX_SCAN_SECS: f64 = 180.0;

/// Minimum absolute low-frequency RMS rise for a track to be considered as
/// having any kicks at all (prevents noise floor from scaling up).
const ABSOLUTE_KICK_FLOOR: f64 = 0.008;

/// Minimum peak-to-pre-floor ratio for a low-frequency rise to count as a
/// percussive onset rather than ripple on a sustained sub-bass pad (~3 dB).
const MIN_ONSET_CONTRAST: f64 = 1.4;

/// Fraction of the 90th-percentile kick onset above which a beat counts as
/// "active" when computing the track's steady kick level.
const ACTIVE_FRACTION_OF_P90: f64 = 0.25;

/// A beat carries a full-level low-frequency onset when its onset rise is at
/// least this fraction of the track's steady kick level (~−5.2 dB).
pub const FULL_LEVEL_RATIO: f64 = 0.55;

/// Maximum number of leading bars without a full-level kick before the track
/// is flagged as having a beatless or ambient intro (`NoClearKick`).
pub const MAX_INTRO_BARS: usize = 4;

/// Half-window around a grid beat for measuring its on-beat kick onset (ms).
const ON_BEAT_WINDOW_MS: f64 = 25.0;

/// Median timing error above this (in ms) flags `GridOffBeats`.
const OFF_BEAT_ERROR_MS: f64 = 35.0;

/// Signed timing drift between early and late active beats above this (in ms)
/// flags `TempoDrift`.
const DRIFT_THRESHOLD_MS: f64 = 20.0;

/// Reasons the first-beat measurement is unsure and should be held back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UncertaintyFlag {
    /// The grid's beats do not line up with low-frequency onsets (the grid
    /// itself is off, not just its bar lines).
    GridOffBeats,
    /// No clear full-level kick in the first bars (ambient or beatless intro,
    /// or no kicks in the track).
    NoClearKick,
    /// The kick pattern suggests the grid is at half or double tempo.
    HalfOrDoubleTempo,
    /// The first kicks look like a count-in or pickup before the groove
    /// settles, or a phrase boundary falls a whole bar later.
    PossibleCountIn,
    /// Tempo drift in the grid or between the audio kicks and the grid.
    TempoDrift,
    /// Phrase-anchored entry point disagrees with the first full-level kick,
    /// and several structural landmarks support preferring the phrase start
    /// (for example a count-in, pickup, or non-phrase-length intro).
    PhraseOverridesFirstKick,
    /// Phrase-anchored entry point disagrees with the first full-level kick,
    /// but phrase evidence is weak (only one landmark or split phases): held
    /// back for the DJ.
    WeakPhraseEvidence,
}

impl UncertaintyFlag {
    /// Stable `snake_case` identifier for display and JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GridOffBeats => "grid_off_beats",
            Self::NoClearKick => "no_clear_kick",
            Self::HalfOrDoubleTempo => "half_or_double_tempo",
            Self::PossibleCountIn => "possible_count_in",
            Self::TempoDrift => "tempo_drift",
            Self::PhraseOverridesFirstKick => "phrase_overrides_first_kick",
            Self::WeakPhraseEvidence => "weak_phrase_evidence",
        }
    }

    /// Plain-English explanation for the DJ.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::GridOffBeats => "grid beats do not match kicks",
            Self::NoClearKick => "no clear kick in intro",
            Self::HalfOrDoubleTempo => "half or double tempo",
            Self::PossibleCountIn => "possible count-in",
            Self::TempoDrift => "tempo drift",
            Self::PhraseOverridesFirstKick => "first phrase starts after first kick",
            Self::WeakPhraseEvidence => "weak phrase evidence; candidates disagree",
        }
    }

    /// Whether this flag holds the measurement back as uncertain rather than
    /// serving as an explanatory note on a strongly supported proposal.
    #[must_use]
    pub const fn is_blocking(self) -> bool {
        !matches!(self, Self::PhraseOverridesFirstKick)
    }
}

/// One candidate entry point (first full-level kick).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub time_ms: u32,
    pub beat_index: usize,
    pub grid_bar: u32,
    pub grid_beat: u16,
    pub shift_beats: u8,
}

/// Phrase-anchored entry point measured by stepping back from structural
/// landmarks in whole phrases (32 or 16 beats) to the earliest phrase start
/// at or after the first sound of the track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhraseCandidate {
    pub time_ms: u32,
    pub beat_index: usize,
    pub grid_bar: u32,
    pub grid_beat: u16,
    pub shift_beats: u8,
    /// Phrase step size in beats chosen by landmark phase voting (32 or 16).
    pub phrase_beats: u16,
    /// Number of detected structural landmarks agreeing with this phrase phase.
    pub agreeing_landmarks: usize,
    /// Total structural landmarks detected later in the track.
    pub total_landmarks: usize,
    /// 0-based beat indices of the agreeing landmarks.
    #[serde(default)]
    pub landmark_beats: Vec<usize>,
    /// Confidence of the phrase-anchored measurement alone (`0.0..=1.0`).
    pub confidence: f64,
    /// Flags specific to the phrase-anchored measurement.
    #[serde(default)]
    pub flags: Vec<UncertaintyFlag>,
}

/// Agreement between the first full-level kick and the phrase-anchored entry point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateAgreement {
    /// Both candidates exist and pick the exact same beat.
    Agree,
    /// Both candidates exist and pick different beats.
    Disagree,
    /// Only the first-kick candidate was found (no later structural landmarks).
    #[default]
    NoPhraseEvidence,
    /// Only the phrase-anchored candidate was found (no clear kick).
    PhraseOnly,
    /// Neither candidate was found.
    Neither,
}

/// Which candidate supplied the chosen top-level entry point fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChosenCandidate {
    /// Both candidates agreed on the exact same beat.
    Both,
    /// Phrase-anchored was preferred over the first kick on strong landmark evidence.
    PhraseAnchored,
    /// First full-level kick was chosen.
    #[default]
    FirstKick,
    /// No candidate could be chosen.
    None,
}

/// Result of measuring where a track's first bar / first full phrase starts
/// against its existing beat grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FirstBeat {
    /// Time in ms of the chosen entry point beat, or `None` when none was found.
    pub time_ms: Option<u32>,
    /// 0-based index of that beat in the input grid.
    pub beat_index: Option<usize>,
    /// 1-based bar number the existing grid gives that beat.
    pub grid_bar: Option<u32>,
    /// 1..=4 beat position in the bar the existing grid gives that beat.
    pub grid_beat: Option<u16>,
    /// Bar-line shift (0..=3 beats) that makes this beat bar 1 beat 1.
    /// `0` means the beat is already beat 1.
    pub shift_beats: Option<u8>,
    /// Confidence in `0.0..=1.0`, rounded to 3 decimal places.
    pub confidence: f64,
    /// Named reasons the measurement is unsure or overrode the first kick.
    pub flags: Vec<UncertaintyFlag>,
    /// The track's steady low-frequency kick onset level (30–160 Hz RMS rise).
    pub steady_kick_level: f64,
    /// Low-frequency onset level at the detected first kick (`0.0` if none).
    pub first_kick_level: f64,
    /// Median absolute timing offset in ms between active kicks and grid beats.
    pub median_offset_ms: Option<f64>,
    /// First full-level kick candidate, when found.
    #[serde(default)]
    pub first_kick: Option<Candidate>,
    /// Phrase-anchored candidate from structural landmarks, when found.
    #[serde(default)]
    pub phrase_anchored: Option<PhraseCandidate>,
    /// Whether the first-kick and phrase-anchored candidates agree.
    #[serde(default)]
    pub agreement: CandidateAgreement,
    /// Which candidate supplied the chosen top-level fields.
    #[serde(default)]
    pub chosen: ChosenCandidate,
}

impl FirstBeat {
    /// Whether any blocking uncertainty flag is present (holding the track back
    /// for the DJ rather than proposing automatically).
    #[must_use]
    pub fn has_blocking_flags(&self) -> bool {
        self.flags.iter().any(|f| f.is_blocking())
    }
}

/// Measures where a track's first bar starts from decoded mono audio and an
/// existing beat grid.
///
/// `phrase_start_beats` holds optional 0-based beat indices where analysis
/// phrases start (for example `phrase.beat.saturating_sub(1)` from an ANLZ
/// `PSSI` section); pass `&[]` when unavailable.
#[must_use]
pub fn measure(
    samples: &[f32],
    sample_rate: u32,
    beats: &[Beat],
    phrase_start_beats: &[usize],
) -> FirstBeat {
    if samples.is_empty() || sample_rate == 0 || beats.len() < 4 {
        return uncertain_empty();
    }

    let max_samples = (MAX_SCAN_SECS * f64::from(sample_rate)) as usize;
    let slice = &samples[..samples.len().min(max_samples)];
    let duration_ms = (slice.len() as f64 / f64::from(sample_rate) * 1000.0) as u32;

    // Only consider grid beats that fall inside the scanned audio.
    let scanned_len = beats
        .iter()
        .take_while(|b| b.time_ms <= duration_ms)
        .count();
    let grid = &beats[..scanned_len];
    if grid.len() < 4 {
        return uncertain_empty();
    }

    // 1. Zero-phase band-pass sliding RMS envelopes.
    let hop = ((ENV_HOP_SECS * f64::from(sample_rate)).round() as usize).max(1);
    let win = ((ENV_WIN_SECS * f64::from(sample_rate)).round() as usize).max(hop);
    let step_ms = hop as f64 / f64::from(sample_rate) * 1000.0;

    let low_band = zero_phase_band_pass(slice, sample_rate, KICK_LOW_HZ, KICK_HIGH_HZ);
    let low_env = sliding_rms_envelope(&low_band, win, hop);
    let rise_env = onset_rise_envelope(&low_env, step_ms);

    let high_band =
        zero_phase_band_pass(slice, sample_rate, ARRANGEMENT_LOW_HZ, ARRANGEMENT_HIGH_HZ);
    let high_env = sliding_rms_envelope(&high_band, win, hop);

    if rise_env.len() < 8 {
        return uncertain_empty();
    }

    // 2. On-beat kick onset strength for every scanned grid beat, plus
    //    interval-wide reference peaks so a misaligned grid is caught.
    let beat_onsets: Vec<f64> = grid
        .iter()
        .map(|b| peak_in_window(&rise_env, step_ms, f64::from(b.time_ms), ON_BEAT_WINDOW_MS).0)
        .collect();

    let interval_peaks: Vec<f64> = grid
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let half_period = beat_period_ms(grid, i) * 0.5;
            peak_in_window(&rise_env, step_ms, f64::from(b.time_ms), half_period).0
        })
        .collect();

    let interval_steady = compute_steady_level(&interval_peaks);
    let onbeat_steady = compute_steady_level(&beat_onsets);

    let Some(steady_level) = onbeat_steady else {
        return no_kick_result(
            slice,
            sample_rate,
            grid,
            &beat_onsets,
            phrase_start_beats,
            interval_steady.unwrap_or(0.0),
            interval_steady.is_some(),
        );
    };

    let reference_level = interval_steady.map_or(steady_level, |iv| iv.max(steady_level));
    let grid_off_by_energy = interval_steady.is_some_and(|iv| steady_level < iv * 0.45);

    let full_threshold = reference_level * FULL_LEVEL_RATIO;

    // 3. First beat carrying a full-level low-frequency onset.
    let first_idx = beat_onsets.iter().position(|&v| v >= full_threshold);

    let Some(first_idx) = first_idx else {
        return no_kick_result(
            slice,
            sample_rate,
            grid,
            &beat_onsets,
            phrase_start_beats,
            reference_level,
            grid_off_by_energy,
        );
    };

    let first_beat = grid[first_idx];
    let first_level = beat_onsets[first_idx];
    let grid_bar = bar_of(grid, first_idx);
    let grid_beat = first_beat.beat_number;
    let shift_beats = u8::try_from(grid_beat.saturating_sub(1) % 4).unwrap_or(0);

    let first_kick_cand = Candidate {
        time_ms: first_beat.time_ms,
        beat_index: first_idx,
        grid_bar,
        grid_beat,
        shift_beats,
    };

    // 4. Evaluate all five kick/grid uncertainty flags.
    let mut flags = Vec::new();

    // (a) No clear kick in the first MAX_INTRO_BARS bars.
    if first_idx >= MAX_INTRO_BARS * 4 {
        flags.push(UncertaintyFlag::NoClearKick);
    }

    // (b) Beat alignment & timing offsets across active beats from first_idx onward.
    let offsets = beat_timing_offsets(grid, first_idx, &rise_env, step_ms, reference_level);
    let abs_errors: Vec<f64> = offsets.iter().map(|&(_, err)| err.abs()).collect();
    let median_abs_offset = median_of(&abs_errors);
    let mid_onsets = midpoint_onsets_from(grid, first_idx, &rise_env, step_ms);

    let grid_off = grid_off_by_energy
        || detect_grid_off_beats(
            &beat_onsets[first_idx..],
            &interval_peaks[first_idx..],
            &offsets,
            median_abs_offset,
            reference_level,
        );
    if grid_off {
        flags.push(UncertaintyFlag::GridOffBeats);
    }

    // (c) Half- or double-tempo kick pattern.
    let half_or_double =
        detect_half_or_double_tempo(&beat_onsets[first_idx..], &mid_onsets, reference_level);
    if half_or_double {
        flags.push(UncertaintyFlag::HalfOrDoubleTempo);
    }

    // (d) Tempo drift: either in the grid's own BPMs or audio kicks drifting against grid.
    let tempo_drift = detect_tempo_drift(grid, &offsets);
    if tempo_drift {
        flags.push(UncertaintyFlag::TempoDrift);
    }

    // (e) Count-in / pickup bar before the groove settles, or phrase boundary 1 bar later.
    if detect_count_in(
        grid,
        first_idx,
        &beat_onsets,
        &high_env,
        step_ms,
        reference_level,
        phrase_start_beats,
    ) {
        flags.push(UncertaintyFlag::PossibleCountIn);
    }

    // 5. Phrase-anchored entry point measurement from structural landmarks.
    let first_sound = crate::phrase_entry::find_first_sound_beat(
        slice,
        sample_rate,
        grid,
        &beat_onsets,
        reference_level,
    )
    .unwrap_or(first_idx)
    .min(first_idx);
    let phrase_measurement = crate::phrase_entry::measure_phrase_entry(
        slice,
        sample_rate,
        grid,
        phrase_start_beats,
        first_sound,
        Some(first_idx),
    );

    let grid_integrity_bad = grid_off || half_or_double || tempo_drift;
    combine_candidates(
        &first_kick_cand,
        phrase_measurement,
        &beat_onsets,
        reference_level,
        first_level,
        median_abs_offset,
        grid_integrity_bad,
        flags,
    )
}

/// How far before the start of the audio the grid's next earlier beat may
/// fall and still be taken for a beat on the very first sample.
pub const HEAD_BEAT_TOLERANCE_MS: f64 = 40.0;

/// A beat the grid cannot hold: the track starts right on a kick, and the
/// grid's next earlier beat would fall just before the start of the audio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeadBeat {
    /// How far later the grid must sit for that beat to land on the start of
    /// the audio (0:00.00), in ms. Always 1 or more.
    pub slide_ms: u32,
    /// The measurement taken with that beat counted as the grid's first.
    /// Its `time_ms` is 0, `beat_index` values count from the added beat, and
    /// `grid_bar` / `grid_beat` / `shift_beats` are that beat's numbering.
    pub measurement: FirstBeat,
}

/// Looks for an entry point the grid has no beat for: a full-level kick on
/// the first sample of the audio, one beat before the grid's first beat.
///
/// Answers `None` unless the grid's next earlier beat would fall within
/// [`HEAD_BEAT_TOLERANCE_MS`] before the start of the audio, a full-level
/// kick is there, and the measurement with that beat counted chooses it as
/// the entry point. The caller then uses [`measure`] as usual.
#[must_use]
pub fn head_beat(
    samples: &[f32],
    sample_rate: u32,
    beats: &[Beat],
    phrase_start_beats: &[usize],
) -> Option<HeadBeat> {
    if samples.is_empty() || sample_rate == 0 || beats.len() < 4 {
        return None;
    }
    let first = beats[0];
    let period = if first.tempo_x100 > 0 {
        6_000_000.0 / f64::from(first.tempo_x100)
    } else {
        f64::from(beats[1].time_ms.saturating_sub(first.time_ms))
    };
    if period <= 0.0 {
        return None;
    }
    let before_start = period - f64::from(first.time_ms);
    if before_start <= 0.0 || before_start > HEAD_BEAT_TOLERANCE_MS {
        return None;
    }
    // Put one beat of silence before the audio, so the beat before the grid
    // has somewhere to sit and its kick has a floor to rise from.
    let pad_ms = period.ceil() as u32 + 100;
    let pad_samples = (f64::from(pad_ms) * f64::from(sample_rate) / 1000.0).round() as usize;
    let max_samples = (MAX_SCAN_SECS * f64::from(sample_rate)) as usize;
    let kept = &samples[..samples.len().min(max_samples.saturating_sub(pad_samples))];
    let mut padded = vec![0.0_f32; pad_samples];
    padded.extend_from_slice(kept);
    let mut grid = Vec::with_capacity(beats.len() + 1);
    grid.push(Beat {
        time_ms: (f64::from(pad_ms) - before_start).round() as u32,
        beat_number: (first.beat_number + 2) % 4 + 1,
        tempo_x100: first.tempo_x100,
    });
    grid.extend(beats.iter().map(|b| Beat {
        time_ms: b.time_ms.saturating_add(pad_ms),
        ..*b
    }));
    let phrases: Vec<usize> = phrase_start_beats.iter().map(|i| i + 1).collect();
    let mut measurement = measure(&padded, sample_rate, &grid, &phrases);
    let kick_at_head = measurement
        .first_kick
        .as_ref()
        .is_some_and(|kick| kick.beat_index == 0);
    if measurement.beat_index != Some(0) || !kick_at_head {
        return None;
    }
    measurement.time_ms = Some(0);
    if let Some(kick) = measurement.first_kick.as_mut() {
        kick.time_ms = kick.time_ms.saturating_sub(pad_ms);
    }
    if let Some(phrase) = measurement.phrase_anchored.as_mut() {
        phrase.time_ms = phrase.time_ms.saturating_sub(pad_ms);
    }
    Some(HeadBeat {
        slide_ms: (before_start.ceil() as u32).max(1),
        measurement,
    })
}

fn no_kick_result(
    slice: &[f32],
    sample_rate: u32,
    grid: &[Beat],
    beat_onsets: &[f64],
    phrase_start_beats: &[usize],
    steady_kick_level: f64,
    grid_off: bool,
) -> FirstBeat {
    let flags = if grid_off {
        vec![UncertaintyFlag::GridOffBeats]
    } else {
        vec![UncertaintyFlag::NoClearKick]
    };
    let first_sound = crate::phrase_entry::find_first_sound_beat(
        slice,
        sample_rate,
        grid,
        beat_onsets,
        steady_kick_level,
    )
    .unwrap_or(0);
    let phrase = crate::phrase_entry::measure_phrase_entry(
        slice,
        sample_rate,
        grid,
        phrase_start_beats,
        first_sound,
        None,
    );
    let agreement = if phrase.candidate.is_some() {
        CandidateAgreement::PhraseOnly
    } else {
        CandidateAgreement::Neither
    };
    FirstBeat {
        time_ms: None,
        beat_index: None,
        grid_bar: None,
        grid_beat: None,
        shift_beats: None,
        confidence: 0.0,
        flags,
        steady_kick_level: round4(steady_kick_level),
        first_kick_level: 0.0,
        median_offset_ms: None,
        first_kick: None,
        phrase_anchored: phrase.candidate,
        agreement,
        chosen: ChosenCandidate::None,
    }
}

#[allow(clippy::too_many_arguments, reason = "internal candidate combination")]
fn combine_candidates(
    first_kick: &Candidate,
    phrase_measurement: crate::phrase_entry::PhraseMeasurement,
    beat_onsets: &[f64],
    reference_level: f64,
    first_level: f64,
    median_abs_offset: Option<f64>,
    grid_integrity_bad: bool,
    mut flags: Vec<UncertaintyFlag>,
) -> FirstBeat {
    let first_idx = first_kick.beat_index;
    let (chosen, agreement, chosen_beat_idx, chosen_time_ms, chosen_bar, chosen_beat, chosen_shift) =
        match &phrase_measurement.candidate {
            None => (
                ChosenCandidate::FirstKick,
                CandidateAgreement::NoPhraseEvidence,
                first_idx,
                first_kick.time_ms,
                first_kick.grid_bar,
                first_kick.grid_beat,
                first_kick.shift_beats,
            ),
            Some(phrase) if phrase.beat_index == first_idx => (
                ChosenCandidate::Both,
                CandidateAgreement::Agree,
                first_idx,
                first_kick.time_ms,
                first_kick.grid_bar,
                first_kick.grid_beat,
                first_kick.shift_beats,
            ),
            Some(phrase) if phrase_measurement.strong && !grid_integrity_bad => {
                flags.retain(|&f| {
                    f != UncertaintyFlag::PossibleCountIn
                        && !(f == UncertaintyFlag::NoClearKick && phrase.beat_index < first_idx)
                });
                flags.push(UncertaintyFlag::PhraseOverridesFirstKick);
                (
                    ChosenCandidate::PhraseAnchored,
                    CandidateAgreement::Disagree,
                    phrase.beat_index,
                    phrase.time_ms,
                    phrase.grid_bar,
                    phrase.grid_beat,
                    phrase.shift_beats,
                )
            }
            Some(_) => {
                flags.push(UncertaintyFlag::WeakPhraseEvidence);
                (
                    ChosenCandidate::FirstKick,
                    CandidateAgreement::Disagree,
                    first_idx,
                    first_kick.time_ms,
                    first_kick.grid_bar,
                    first_kick.grid_beat,
                    first_kick.shift_beats,
                )
            }
        };

    flags.sort_unstable();
    flags.dedup();

    let mut confidence = compute_confidence(
        beat_onsets,
        first_idx,
        reference_level,
        median_abs_offset,
        &flags,
    );
    let has_blocking = flags.iter().any(|f| f.is_blocking());
    if !has_blocking {
        if let Some(phrase) = &phrase_measurement.candidate {
            match chosen {
                ChosenCandidate::Both if phrase_measurement.strong => {
                    confidence = round3(confidence.max(phrase.confidence).min(0.98));
                }
                ChosenCandidate::PhraseAnchored => {
                    let timing_score =
                        median_abs_offset.map_or(0.6, |err| (1.0 - err / 50.0).clamp(0.0, 1.0));
                    let combined =
                        (0.35 * timing_score + 0.65 * phrase.confidence).clamp(0.68, 0.88);
                    confidence = round3(combined);
                }
                _ => {}
            }
        }
    }

    FirstBeat {
        time_ms: Some(chosen_time_ms),
        beat_index: Some(chosen_beat_idx),
        grid_bar: Some(chosen_bar),
        grid_beat: Some(chosen_beat),
        shift_beats: Some(chosen_shift),
        confidence,
        flags,
        steady_kick_level: round4(reference_level),
        first_kick_level: round4(first_level),
        median_offset_ms: median_abs_offset.map(round2),
        first_kick: Some(first_kick.clone()),
        phrase_anchored: phrase_measurement.candidate,
        agreement,
        chosen,
    }
}

fn uncertain_empty() -> FirstBeat {
    FirstBeat {
        time_ms: None,
        beat_index: None,
        grid_bar: None,
        grid_beat: None,
        shift_beats: None,
        confidence: 0.0,
        flags: vec![UncertaintyFlag::NoClearKick],
        steady_kick_level: 0.0,
        first_kick_level: 0.0,
        median_offset_ms: None,
        first_kick: None,
        phrase_anchored: None,
        agreement: CandidateAgreement::Neither,
        chosen: ChosenCandidate::None,
    }
}

/// 1-based bar number for `beats[index]`: starts at bar 1 and increments
/// every time a beat after index 0 is numbered 1.
#[must_use]
pub fn bar_of(beats: &[Beat], index: usize) -> u32 {
    let mut bar = 1_u32;
    for (i, beat) in beats.iter().enumerate().take(index + 1) {
        if i > 0 && beat.beat_number == 1 {
            bar = bar.saturating_add(1);
        }
    }
    bar
}

/// Local beat period around `beats[index]` in milliseconds.
fn beat_period_ms(beats: &[Beat], index: usize) -> f64 {
    if let (Some(cur), Some(next)) = (beats.get(index), beats.get(index + 1)) {
        let diff = f64::from(next.time_ms.saturating_sub(cur.time_ms));
        if diff > 100.0 {
            return diff;
        }
    }
    if index > 0 {
        if let (Some(prev), Some(cur)) = (beats.get(index - 1), beats.get(index)) {
            let diff = f64::from(cur.time_ms.saturating_sub(prev.time_ms));
            if diff > 100.0 {
                return diff;
            }
        }
    }
    let bpm = beats
        .get(index)
        .map_or(120.0, |b| f64::from(b.tempo_x100) / 100.0);
    if bpm > 20.0 {
        60_000.0 / bpm
    } else {
        500.0
    }
}

/// Zero-phase 4th-order band-pass filter (forward + backward 2nd-order
/// Butterworth HPF and LPF).
fn zero_phase_band_pass(samples: &[f32], sample_rate: u32, low_hz: f32, high_hz: f32) -> Vec<f32> {
    let nyquist = sample_rate as f32 * 0.5;
    let lo = low_hz.clamp(1.0, nyquist * 0.92);
    let hi = high_hz.clamp(lo + 1.0, nyquist * 0.95);

    let mut out = samples.to_vec();
    let mut hp = Biquad::high_pass(lo, sample_rate);
    let mut lp = Biquad::low_pass(hi, sample_rate);
    for s in &mut out {
        *s = lp.run(hp.run(*s));
    }
    let mut hp_rev = Biquad::high_pass(lo, sample_rate);
    let mut lp_rev = Biquad::low_pass(hi, sample_rate);
    for s in out.iter_mut().rev() {
        *s = lp_rev.run(hp_rev.run(*s));
    }
    out
}

/// Sliding RMS envelope: frame `k` is the RMS over `[k*hop, k*hop + win)`,
/// computed in O(N) via prefix sums of squares. Frame `k` is timestamped at
/// `k * hop`, so a kick starting at `t` raises frame `t / hop` sharply.
fn sliding_rms_envelope(samples: &[f32], win: usize, hop: usize) -> Vec<f64> {
    if samples.len() < win || hop == 0 {
        return Vec::new();
    }
    let mut prefix = Vec::with_capacity(samples.len() + 1);
    prefix.push(0.0_f64);
    let mut acc = 0.0_f64;
    for &s in samples {
        acc += f64::from(s) * f64::from(s);
        prefix.push(acc);
    }
    let frames = (samples.len() - win) / hop + 1;
    let inv_win = 1.0 / win as f64;
    let mut out = Vec::with_capacity(frames);
    for k in 0..frames {
        let start = k * hop;
        let energy = (prefix[start + win] - prefix[start]).max(0.0) * inv_win;
        out.push(energy.sqrt());
    }
    out
}

/// Positive onset rise centred at each attack instant `k`.
///
/// Because `env[k]` is the RMS over `[t_k, t_k + 20 ms]`, a percussive kick
/// starting at `t_k` makes `env[k]` jump immediately above the pre-onset
/// floor in `[t_k - 50 ms, t_k - 12 ms]` while `env[k]` also rises above the
/// immediate previous frame. We also gate by relative contrast
/// (`env[k] >= MIN_ONSET_CONTRAST * floor`) so ripples on a sustained
/// sub-bass drone never register as kicks.
fn onset_rise_envelope(env: &[f64], step_ms: f64) -> Vec<f64> {
    let n = env.len();
    let pre_far = (50.0 / step_ms).round() as usize;
    let pre_near = ((12.0 / step_ms).round() as usize).max(1);
    let slope_back = ((10.0 / step_ms).round() as usize).max(1);
    let mut rise = vec![0.0_f64; n];
    for (k, slot) in rise.iter_mut().enumerate() {
        let floor = if k >= pre_near {
            let lo = k.saturating_sub(pre_far);
            let hi = k.saturating_sub(pre_near);
            env[lo..=hi].iter().copied().fold(f64::INFINITY, f64::min)
        } else {
            0.0
        };
        let cur = env[k];
        if cur <= floor || (floor > ABSOLUTE_KICK_FLOOR * 0.5 && cur < floor * MIN_ONSET_CONTRAST) {
            continue;
        }
        // Short-step slope keeps the peak tightly aligned with the attack edge
        // rather than drifting early into filter pre-ringing.
        let prev = env[k.saturating_sub(slope_back)];
        let jump = (cur - prev).max(0.0);
        *slot = (cur - floor).min(jump * 1.25);
    }
    rise
}

/// Strongest value and its timestamp (ms) in `env` within `center_ms ± half_window_ms`.
fn peak_in_window(env: &[f64], step_ms: f64, center_ms: f64, half_window_ms: f64) -> (f64, f64) {
    if env.is_empty() || step_ms <= 0.0 {
        return (0.0, center_ms);
    }
    let lo = ((center_ms - half_window_ms).max(0.0) / step_ms).floor() as usize;
    let hi = (((center_ms + half_window_ms).max(0.0) / step_ms).ceil() as usize).min(env.len() - 1);
    if lo > hi || lo >= env.len() {
        return (0.0, center_ms);
    }
    let mut best_val = -1.0_f64;
    let mut best_idx = lo;
    for (idx, &val) in env.iter().enumerate().take(hi + 1).skip(lo) {
        if val > best_val {
            best_val = val;
            best_idx = idx;
        }
    }
    let peak_ms = best_idx as f64 * step_ms;
    (best_val.max(0.0), peak_ms)
}

/// Steady kick level: median of active beats (`>= 25%` of the 90th percentile
/// and `>= ABSOLUTE_KICK_FLOOR`). Requires at least 4 active beats.
fn compute_steady_level(onsets: &[f64]) -> Option<f64> {
    if onsets.len() < 4 {
        return None;
    }
    let mut sorted: Vec<f64> = onsets.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.len() < 4 {
        return None;
    }
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p90_idx = ((sorted.len() as f64 * 0.90) as usize).min(sorted.len() - 1);
    let p90 = sorted[p90_idx];
    if p90 < ABSOLUTE_KICK_FLOOR {
        return None;
    }
    let active_floor = (p90 * ACTIVE_FRACTION_OF_P90).max(ABSOLUTE_KICK_FLOOR);
    let active: Vec<f64> = sorted.into_iter().filter(|&v| v >= active_floor).collect();
    if active.len() < 4 {
        return None;
    }
    median_of(&active)
}

/// Onset rise at the half-beat midpoint after each beat from `start` onward.
fn midpoint_onsets_from(beats: &[Beat], start: usize, rise_env: &[f64], step_ms: f64) -> Vec<f64> {
    beats[start..]
        .windows(2)
        .map(|w| {
            let mid = f64::midpoint(f64::from(w[0].time_ms), f64::from(w[1].time_ms));
            peak_in_window(rise_env, step_ms, mid, ON_BEAT_WINDOW_MS).0
        })
        .collect()
}

/// Signed timing offset `(beat_time_ms, peak_ms - beat_time_ms)` for each
/// active beat from `first_idx` onward. Searches `±35%` of the beat period
/// so a half-tempo midpoint kick at `±50%` does not pollute the offset.
fn beat_timing_offsets(
    beats: &[Beat],
    first_idx: usize,
    rise_env: &[f64],
    step_ms: f64,
    steady_level: f64,
) -> Vec<(f64, f64)> {
    let min_kick = steady_level * 0.35;
    let mut out = Vec::new();
    for i in first_idx..beats.len() {
        let period = beat_period_ms(beats, i);
        let search = (period * 0.35).min(180.0);
        let beat_ms = f64::from(beats[i].time_ms);
        let (peak, peak_ms) = peak_in_window(rise_env, step_ms, beat_ms, search);
        if peak >= min_kick {
            out.push((beat_ms, peak_ms - beat_ms));
        }
    }
    out
}

/// True when the grid's beats do not line up with kick onsets (wrong offset,
/// wrong BPM, or half-beat off).
fn detect_grid_off_beats(
    onbeat_from_first: &[f64],
    interval_from_first: &[f64],
    offsets: &[(f64, f64)],
    median_abs_offset: Option<f64>,
    steady_level: f64,
) -> bool {
    if median_abs_offset.is_some_and(|err| err > OFF_BEAT_ERROR_MS) {
        return true;
    }
    let kick_floor = steady_level * 0.40;
    let mut intervals_with_kick = 0_usize;
    let mut aligned = 0_usize;
    for (&on, &iv) in onbeat_from_first.iter().zip(interval_from_first.iter()) {
        if iv >= kick_floor {
            intervals_with_kick += 1;
            if on >= iv * 0.55 {
                aligned += 1;
            }
        }
    }
    if intervals_with_kick >= 4 && (aligned as f64 / intervals_with_kick as f64) < 0.50 {
        return true;
    }
    if offsets.len() >= 4 {
        let close = offsets
            .iter()
            .filter(|&&(_, err)| err.abs() <= OFF_BEAT_ERROR_MS)
            .count();
        if (close as f64 / offsets.len() as f64) < 0.50 {
            return true;
        }
    }
    false
}

/// True when kicks suggest the grid is at half tempo (kicks on every beat AND
/// every half-beat midpoint) or double tempo (kicks strictly on every other
/// beat: even beats hit, odd beats empty).
fn detect_half_or_double_tempo(
    onbeat_from_first: &[f64],
    mid_onsets: &[f64],
    steady_level: f64,
) -> bool {
    let sample_len = onbeat_from_first.len().min(64);
    if sample_len < 8 {
        return false;
    }
    let slice = &onbeat_from_first[..sample_len];
    let hit_threshold = steady_level * 0.50;

    // 1. Half-tempo grid: strong kicks on beats AND on midpoints between beats.
    let mid_len = mid_onsets.len().min(sample_len);
    if mid_len >= 8 {
        let beat_hits =
            slice.iter().filter(|&&v| v >= hit_threshold).count() as f64 / sample_len as f64;
        let mid_hits = mid_onsets[..mid_len]
            .iter()
            .filter(|&&v| v >= hit_threshold)
            .count() as f64
            / mid_len as f64;
        if beat_hits >= 0.65 && mid_hits >= 0.65 {
            return true;
        }
    }

    // 2. Double-tempo grid: kicks strictly on every other beat (parity 0 hits,
    //    parity 1 nearly silent) over at least 4 bars (16 beats).
    if sample_len >= 16 {
        let mut even_vals = Vec::new();
        let mut odd_vals = Vec::new();
        for (i, &v) in slice.iter().enumerate() {
            if i % 2 == 0 {
                even_vals.push(v);
            } else {
                odd_vals.push(v);
            }
        }
        let even_hit_rate = even_vals.iter().filter(|&&v| v >= hit_threshold).count() as f64
            / even_vals.len() as f64;
        let odd_hit_rate = odd_vals
            .iter()
            .filter(|&&v| v >= steady_level * 0.30)
            .count() as f64
            / odd_vals.len() as f64;
        let even_med = median_of(&even_vals).unwrap_or(0.0);
        let odd_med = median_of(&odd_vals).unwrap_or(0.0);
        if even_hit_rate >= 0.75 && odd_hit_rate <= 0.15 && odd_med < even_med * 0.20 {
            return true;
        }
    }

    false
}

/// True when the grid's own tempo changes significantly or the audio's kicks
/// drift progressively earlier/later against the grid.
fn detect_tempo_drift(beats: &[Beat], offsets: &[(f64, f64)]) -> bool {
    let min_bpm = beats.iter().map(|b| b.tempo_x100).filter(|&t| t > 0).min();
    let max_bpm = beats.iter().map(|b| b.tempo_x100).max();
    if let (Some(lo), Some(hi)) = (min_bpm, max_bpm) {
        if hi.saturating_sub(lo) > 100 {
            return true;
        }
    }

    if offsets.len() < 12 {
        return false;
    }
    let third = (offsets.len() / 3).max(4);
    let early_med = median_of(&offsets[..third].iter().map(|&(_, e)| e).collect::<Vec<_>>());
    let late_med = median_of(
        &offsets[offsets.len() - third..]
            .iter()
            .map(|&(_, e)| e)
            .collect::<Vec<_>>(),
    );
    if let (Some(early), Some(late)) = (early_med, late_med) {
        if (late - early).abs() >= DRIFT_THRESHOLD_MS {
            return true;
        }
    }
    false
}

/// True when the first kicks look like a 1-bar count-in or pickup before the
/// main groove settles, or when an analysis phrase boundary lands a whole bar
/// later (`first_idx + 4`).
fn detect_count_in(
    beats: &[Beat],
    first_idx: usize,
    beat_onsets: &[f64],
    high_env: &[f64],
    step_ms: f64,
    steady_level: f64,
    phrase_start_beats: &[usize],
) -> bool {
    // Cue 1: Explicit phrase boundary from analysis (PSSI) falling exactly 1
    // bar (4 beats) after the first kick while the first kick itself is not a
    // phrase start.
    if !phrase_start_beats.is_empty()
        && phrase_start_beats.contains(&(first_idx + 4))
        && !phrase_start_beats.contains(&first_idx)
    {
        return true;
    }

    // Need at least 3 bars from `first_idx` (bar 0 + bars 1..2) to compare
    // bar 0 against the settled groove.
    if first_idx + 12 > beats.len() {
        return false;
    }

    let bar0_kicks = &beat_onsets[first_idx..first_idx + 4];
    let settled_end = (first_idx + 20).min(beats.len());
    let settled_kicks = &beat_onsets[first_idx + 4..settled_end];
    let hit_floor = steady_level * FULL_LEVEL_RATIO;

    // Cue 2: Kick count / density in bar 0 differs from a consistent pattern
    // in bars 1 and 2 (e.g. 1, 2, or 3 pickup kicks in bar 0, then 4 per bar).
    let bar0_hits = bar0_kicks.iter().filter(|&&v| v >= hit_floor).count();
    let bar1_hits = beat_onsets[first_idx + 4..first_idx + 8]
        .iter()
        .filter(|&&v| v >= hit_floor)
        .count();
    let bar2_hits = beat_onsets[first_idx + 8..first_idx + 12]
        .iter()
        .filter(|&&v| v >= hit_floor)
        .count();
    if bar1_hits == bar2_hits && bar1_hits >= 3 && bar0_hits < bar1_hits {
        return true;
    }

    // Cue 3: Bar 0 kick level differs markedly from the settled bars' kick
    // level (e.g. a quieter or louder 1-bar count-in), while bars 1 and 2 are
    // mutually consistent.
    let bar0_med = median_of(bar0_kicks).unwrap_or(0.0);
    let bar1_med = median_of(&beat_onsets[first_idx + 4..first_idx + 8]).unwrap_or(0.0);
    let bar2_med = median_of(&beat_onsets[first_idx + 8..first_idx + 12]).unwrap_or(0.0);
    let settled_med = median_of(settled_kicks).unwrap_or(0.0);
    let settled_consistent = bar1_med > 0.0
        && bar2_med > 0.0
        && (bar1_med - bar2_med).abs() / bar1_med.max(bar2_med) < 0.20;
    if settled_consistent && settled_med > 0.0 {
        let ratio = bar0_med / settled_med;
        if !(0.80..=1.25).contains(&ratio) {
            return true;
        }
    }

    // Cue 4: Bare-kick 1-bar count-in — compare off-beat mid/high arrangement
    // energy (between kicks, `[beat + 60 ms, next_beat - 30 ms]`, excluding
    // the kick's own click) in bar 0 vs bars 1 and 2.
    let bar_offbeat_high = |bar_start: usize| -> f64 {
        let mut sum = 0.0;
        let mut count = 0_usize;
        for b in bar_start..(bar_start + 4) {
            let t0 = f64::from(beats[b].time_ms) + 60.0;
            let period = beat_period_ms(beats, b);
            let t1 = f64::from(beats[b].time_ms) + period - 30.0;
            if t1 > t0 + 10.0 {
                sum += mean_in_range(high_env, step_ms, t0, t1);
                count += 1;
            }
        }
        if count == 0 {
            0.0
        } else {
            sum / count as f64
        }
    };
    let h0 = bar_offbeat_high(first_idx);
    let h1 = bar_offbeat_high(first_idx + 4);
    let h2 = bar_offbeat_high(first_idx + 8);
    let settled_high = f64::midpoint(h1, h2);
    let high_consistent = h1 > 0.0 && h2 > 0.0 && (h1 - h2).abs() / h1.max(h2) < 0.30;
    if settled_high >= 0.005 && high_consistent && h0 < settled_high * 0.45 {
        return true;
    }

    false
}

/// Mean of `env` over `[start_ms, end_ms)`.
fn mean_in_range(env: &[f64], step_ms: f64, start_ms: f64, end_ms: f64) -> f64 {
    if env.is_empty() || step_ms <= 0.0 || end_ms <= start_ms {
        return 0.0;
    }
    let lo = (start_ms.max(0.0) / step_ms).floor() as usize;
    let hi = ((end_ms.max(0.0) / step_ms).ceil() as usize).min(env.len());
    if lo >= hi || lo >= env.len() {
        return 0.0;
    }
    let slice = &env[lo..hi];
    slice.iter().sum::<f64>() / slice.len() as f64
}

/// Confidence score in `0.0..=1.0`.
///
/// Clean tracks without flags score `0.85..=0.98`. Any uncertainty flag caps
/// confidence well below `0.60` (`LOW_CONFIDENCE` in Review) so doubtful
/// tracks are always held back for the DJ.
fn compute_confidence(
    beat_onsets: &[f64],
    first_idx: usize,
    steady_level: f64,
    median_abs_offset: Option<f64>,
    flags: &[UncertaintyFlag],
) -> f64 {
    // 1. Timing precision score (1.0 at 0 ms error, 0.5 at 25 ms error).
    let timing_score = median_abs_offset.map_or(0.6, |err| (1.0 - err / 50.0).clamp(0.0, 1.0));

    // 2. Contrast of the first full kick against preceding beats.
    let first_ratio = (beat_onsets[first_idx] / steady_level.max(1e-9)).clamp(0.0, 1.2);
    let max_before = beat_onsets[..first_idx]
        .iter()
        .copied()
        .fold(0.0_f64, f64::max);
    let contrast_score = if first_idx == 0 {
        first_ratio.clamp(0.6, 1.0)
    } else {
        let gap = (beat_onsets[first_idx] - max_before) / steady_level.max(1e-9);
        (gap / 0.8).clamp(0.3, 1.0)
    };

    // 3. Groove continuity over the 2 bars following `first_idx`.
    let follow_end = (first_idx + 8).min(beat_onsets.len());
    let follow = &beat_onsets[first_idx..follow_end];
    let follow_hits = follow
        .iter()
        .filter(|&&v| v >= steady_level * FULL_LEVEL_RATIO)
        .count() as f64
        / follow.len().max(1) as f64;

    let mut score =
        (0.45 * timing_score + 0.30 * contrast_score + 0.25 * follow_hits).clamp(0.0, 0.98);

    // Apply strict caps for each uncertainty flag so uncertain tracks never
    // pass a confidence filter. Advisory flags (PhraseOverridesFirstKick) cap
    // below clean agreement without forcing the track below 0.60.
    let mut blocking_count = 0_usize;
    for &flag in flags {
        if flag.is_blocking() {
            blocking_count += 1;
        }
        let cap = match flag {
            UncertaintyFlag::GridOffBeats => 0.20,
            UncertaintyFlag::HalfOrDoubleTempo => 0.30,
            UncertaintyFlag::NoClearKick => 0.35,
            UncertaintyFlag::PossibleCountIn
            | UncertaintyFlag::TempoDrift
            | UncertaintyFlag::WeakPhraseEvidence => 0.45,
            UncertaintyFlag::PhraseOverridesFirstKick => 0.88,
        };
        score = score.min(cap);
    }
    if blocking_count > 1 {
        score *= 0.75_f64.powi((blocking_count - 1) as i32);
    }

    round3(score.clamp(0.0, 1.0))
}

fn median_of(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = sorted.len() / 2;
    Some(if sorted.len() % 2 == 0 {
        f64::midpoint(sorted[mid - 1], sorted[mid])
    } else {
        sorted[mid]
    })
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

/// Second-order Butterworth biquad (Q = 1/sqrt(2)), direct form I.
#[derive(Debug, Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn from_coefficients(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn high_pass(hz: f32, sample_rate: u32) -> Self {
        let w = 2.0 * std::f32::consts::PI * hz / sample_rate as f32;
        let alpha = w.sin() * std::f32::consts::FRAC_1_SQRT_2;
        let c = w.cos();
        let half = f32::midpoint(1.0, c);
        Self::from_coefficients(half, -(1.0 + c), half, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
    }

    fn low_pass(hz: f32, sample_rate: u32) -> Self {
        let w = 2.0 * std::f32::consts::PI * hz / sample_rate as f32;
        let alpha = w.sin() * std::f32::consts::FRAC_1_SQRT_2;
        let c = w.cos();
        let half = f32::midpoint(1.0, -c);
        Self::from_coefficients(half, 1.0 - c, half, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}
