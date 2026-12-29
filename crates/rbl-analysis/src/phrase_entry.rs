//! Phrase-anchored entry point measurement from structural landmarks.
//!
//! Models the DJ's own method for finding where a track's first full phrase
//! begins: locate strong structural landmarks later in the track (drops,
//! breakdowns, builds — sustained changes in spectral profile or density that
//! begin on a beat), pick the phrase grid (32 beats / 8 bars, or 16 beats / 4
//! bars when 16-beat phrasing explains strictly more landmarks) that the most
//! landmarks agree on, and step back in whole phrases to the earliest phrase
//! start at or after the first sound of the track.
//!
//! Pure DSP with no I/O. Optional ANLZ `PSSI` phrase starts are used only as
//! corroboration when the audio itself shows a structural transition there;
//! stale or wrong `PSSI` boundaries are ignored.

use crate::downbeat::{beat_profiles, BANDS};
use crate::first_beat::{bar_of, PhraseCandidate, UncertaintyFlag};
use crate::tempo::Beat;

/// Sustained comparison half-window (beats on each side) for detecting
/// structural landmarks: 4 bars (16 beats) catches both 32-beat and 16-beat
/// sections cleanly, including after a 6-bar (24-beat) intro.
const NOVELTY_WIN: usize = 16;

/// Longer sustained half-window (8 bars / 32 beats) blended in when enough
/// beats exist on both sides, favouring full-phrase boundaries over fills.
const LONG_NOVELTY_WIN: usize = 32;

/// Short local contrast half-window (1 bar / 4 beats) confirming that the
/// transition actually occurs at the beat itself rather than being a window
/// edge artifact from leading silence or a short riser.
const LOCAL_WIN: usize = 4;

/// Non-maximum suppression radius in beats around each chosen landmark.
/// Large enough to collapse side-lobes and pre-drop fills into the drop beat,
/// small enough to keep genuine 16-beat sections distinct.
const NMS_RADIUS: usize = 10;

/// Minimum sustained multi-band log-energy distance for a beat to qualify as a
/// standalone structural landmark. Uniform grooves sit below `0.3`; real
/// builds, drops and breakdowns typically exceed `2.5`–`12.0`.
const MIN_LANDMARK_NOVELTY: f64 = 1.4;

/// Minimum 1-bar immediate contrast confirming a transition starts at the beat.
const MIN_LOCAL_NOVELTY: f64 = 1.0;

/// Minimum ratio `nov4 / nov16` required for a peak to be an abrupt structural
/// boundary rather than the middle of a smooth crescendo/riser (where a linear
/// ramp has `nov4 / nov16 ≈ 0.25`, while a step boundary has `≈ 1.0`).
const MIN_STEP_SHARPNESS: f64 = 0.50;

/// Fraction of the strongest landmark score that other peaks must reach to
/// count as major structural landmarks.
const MIN_RELATIVE_SCORE: f64 = 0.28;

/// Minimum agreeing landmarks needed for phrase evidence to be considered
/// strong enough to override a disagreeing first kick.
pub const MIN_STRONG_LANDMARKS: usize = 2;

/// Candidate phrase lengths in beats, ordered by preference: standard 8-bar
/// (32-beat) dance phrases first, then 4-bar (16-beat) phrases.
const PHRASE_PERIODS: [usize; 2] = [32, 16];

/// A detected structural landmark on a beat.
#[derive(Debug, Clone, Copy)]
struct Landmark {
    beat_index: usize,
    score: f64,
}

/// Phase-voting summary for one candidate phrase length.
#[derive(Debug, Clone)]
struct PhaseVote {
    period: usize,
    landmarks: Vec<usize>,
    strength: f64,
}

/// Result of phrase-anchored entry point measurement.
#[derive(Debug, Clone)]
pub(crate) struct PhraseMeasurement {
    pub candidate: Option<PhraseCandidate>,
    /// True when at least [`MIN_STRONG_LANDMARKS`] landmarks agree on the
    /// chosen phase AND they form a strict majority of all detected landmarks.
    pub strong: bool,
}

/// Finds the first beat index carrying audible audio (broadband RMS at least
/// 5% of the track's 90th-percentile beat RMS and above an absolute noise
/// floor, or an active kick onset).
pub(crate) fn find_first_sound_beat(
    samples: &[f32],
    sample_rate: u32,
    grid: &[Beat],
    beat_onsets: &[f64],
    steady_kick: f64,
) -> Option<usize> {
    if samples.is_empty() || sample_rate == 0 || grid.is_empty() {
        return None;
    }
    let mut rms_per_beat = Vec::with_capacity(grid.len());
    let default_period_ms = if grid.len() >= 2 {
        f64::from(grid[1].time_ms.saturating_sub(grid[0].time_ms)).max(200.0)
    } else {
        500.0
    };
    for (i, beat) in grid.iter().enumerate() {
        let start_s = f64::from(beat.time_ms) / 1000.0;
        let end_ms = grid
            .get(i + 1)
            .map_or(f64::from(beat.time_ms) + default_period_ms, |b| {
                f64::from(b.time_ms)
            });
        let lo = ((start_s * f64::from(sample_rate)).floor() as usize).min(samples.len());
        let hi = ((end_ms / 1000.0 * f64::from(sample_rate)).ceil() as usize).min(samples.len());
        if hi <= lo {
            rms_per_beat.push(0.0);
            continue;
        }
        let sum_sq: f64 = samples[lo..hi]
            .iter()
            .map(|&s| f64::from(s) * f64::from(s))
            .sum();
        rms_per_beat.push((sum_sq / (hi - lo) as f64).sqrt());
    }

    let mut sorted = rms_per_beat.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p90 = sorted[((sorted.len() as f64 * 0.90) as usize).min(sorted.len() - 1)];
    if p90 < 0.002 && steady_kick <= 0.0 {
        return None;
    }
    let floor = (p90 * 0.05).max(0.004);
    let kick_floor = if steady_kick > 0.0 {
        steady_kick * 0.25
    } else {
        f64::INFINITY
    };

    rms_per_beat.iter().enumerate().position(|(i, &rms)| {
        rms >= floor || beat_onsets.get(i).copied().unwrap_or(0.0) >= kick_floor
    })
}

/// Computes the phrase-anchored entry point candidate from decoded mono audio,
/// the scanned beat grid, optional `PSSI` phrase start beat indices, the first
/// audible beat, and the first full-level kick index (used only as a tie-break
/// between equal-strength competing phases).
pub(crate) fn measure_phrase_entry(
    samples: &[f32],
    sample_rate: u32,
    grid: &[Beat],
    phrase_start_beats: &[usize],
    first_sound_idx: usize,
    first_kick_idx: Option<usize>,
) -> PhraseMeasurement {
    if grid.len() < NOVELTY_WIN * 2 || samples.is_empty() || sample_rate == 0 {
        return PhraseMeasurement {
            candidate: None,
            strong: false,
        };
    }

    let landmarks = detect_landmarks(
        samples,
        sample_rate,
        grid,
        phrase_start_beats,
        first_sound_idx,
    );
    if landmarks.is_empty() {
        return PhraseMeasurement {
            candidate: None,
            strong: false,
        };
    }

    let total_landmarks = landmarks.len();
    let best32 = vote_phase(&landmarks, PHRASE_PERIODS[0], first_kick_idx);
    let best16 = vote_phase(&landmarks, PHRASE_PERIODS[1], first_kick_idx);

    // Prefer 32-beat (8-bar) phrases unless 16-beat (4-bar) phrasing strictly
    // explains more detected landmarks AND meaningfully more total landmark
    // strength (+25%). This keeps 6-bar (24-beat) intros from stepping back 16
    // beats into bar 3 when drops/breakdowns sit on an 8-bar grid, while still
    // handling genuine 4-bar phrasing or 16-beat builds.
    let chosen = if best16.landmarks.len() > best32.landmarks.len()
        && best16.strength >= best32.strength * 1.25
    {
        best16
    } else {
        best32
    };

    let agreeing_landmarks = chosen.landmarks.len();
    let Some(&earliest_lm) = chosen.landmarks.first() else {
        return PhraseMeasurement {
            candidate: None,
            strong: false,
        };
    };

    // Step back from the earliest agreeing landmark in whole phrases to the
    // earliest phrase start at or after the first sound of the track.
    let mut entry_idx = earliest_lm;
    while entry_idx >= chosen.period && entry_idx - chosen.period >= first_sound_idx {
        entry_idx -= chosen.period;
    }

    let beat = grid[entry_idx];
    let grid_bar = bar_of(grid, entry_idx);
    let grid_beat = beat.beat_number;
    let shift_beats = u8::try_from(grid_beat.saturating_sub(1) % 4).unwrap_or(0);

    let strong =
        agreeing_landmarks >= MIN_STRONG_LANDMARKS && agreeing_landmarks * 2 > total_landmarks;
    let ratio = agreeing_landmarks as f64 / total_landmarks as f64;
    let mut flags = Vec::new();
    let confidence = if !strong {
        flags.push(UncertaintyFlag::WeakPhraseEvidence);
        if agreeing_landmarks == 1 {
            0.45
        } else {
            // Multiple landmarks exist but no phase holds a strict majority.
            round3((0.35 + 0.15 * ratio).min(0.49))
        }
    } else if agreeing_landmarks >= 3 {
        round3((0.86 + 0.09 * ratio).min(0.95))
    } else {
        round3((0.78 + 0.07 * ratio).min(0.85))
    };

    PhraseMeasurement {
        candidate: Some(PhraseCandidate {
            time_ms: beat.time_ms,
            beat_index: entry_idx,
            grid_bar,
            grid_beat,
            shift_beats,
            phrase_beats: u16::try_from(chosen.period).unwrap_or(32),
            agreeing_landmarks,
            total_landmarks,
            landmark_beats: chosen.landmarks,
            confidence,
            flags,
        }),
        strong,
    }
}

/// Locates major structural landmarks later in the track (drops, breakdowns,
/// builds) from per-beat 12-band spectral novelty, optionally corroborated by
/// `PSSI` phrase starts when the audio itself shows a real change there.
fn detect_landmarks(
    samples: &[f32],
    sample_rate: u32,
    grid: &[Beat],
    phrase_start_beats: &[usize],
    first_sound_idx: usize,
) -> Vec<Landmark> {
    let beat_secs: Vec<f64> = grid.iter().map(|b| f64::from(b.time_ms) / 1000.0).collect();
    let profiles = beat_profiles(samples, sample_rate, &beat_secs);
    let n = profiles.len();
    if n < NOVELTY_WIN * 2 {
        return Vec::new();
    }

    // Prefix sums over the 12 log-energy spectral bands for O(1) window means.
    let mut prefix = vec![[0.0_f64; BANDS]; n + 1];
    for (i, p) in profiles.iter().enumerate() {
        for b in 0..BANDS {
            prefix[i + 1][b] = prefix[i][b] + p[b];
        }
    }

    let window_dist = |center: usize, win: usize| -> f64 {
        let inv = 1.0 / win as f64;
        let lo = &prefix[center - win];
        let mid = &prefix[center];
        let hi = &prefix[center + win];
        let mut sum_sq = 0.0;
        for ((&l, &m), &h) in lo.iter().zip(mid.iter()).zip(hi.iter()) {
            let before = (m - l) * inv;
            let after = (h - m) * inv;
            let diff = after - before;
            sum_sq += diff * diff;
        }
        sum_sq.sqrt()
    };

    // Start scanning only once a full NOVELTY_WIN of audio precedes the beat,
    // so leading silence never creates a fake edge peak at beat 16.
    let scan_start = (first_sound_idx + NOVELTY_WIN).max(NOVELTY_WIN);
    let scan_end = n.saturating_sub(NOVELTY_WIN);
    if scan_start > scan_end {
        return Vec::new();
    }

    let mut sustained = vec![0.0_f64; n];
    let mut nov16_vec = vec![0.0_f64; n];
    let mut local = vec![0.0_f64; n];
    let mut score = vec![0.0_f64; n];

    for i in scan_start..=scan_end {
        let nov16 = window_dist(i, NOVELTY_WIN);
        let nov32 = if i >= first_sound_idx + LONG_NOVELTY_WIN && i + LONG_NOVELTY_WIN <= n {
            window_dist(i, LONG_NOVELTY_WIN)
        } else {
            nov16
        };
        let nov4 = window_dist(i, LOCAL_WIN);
        let sus = 0.65 * nov16 + 0.35 * nov32;
        nov16_vec[i] = nov16;
        sustained[i] = sus;
        local[i] = nov4;
        score[i] = 0.55 * nov16 + 0.25 * nov32 + 0.20 * nov4;
    }

    // Collect local maxima that pass sustained, local-contrast, and abrupt-step
    // sharpness gates.
    let mut raw_peaks: Vec<Landmark> = Vec::new();
    for i in scan_start..=scan_end {
        let s = score[i];
        let left = if i > 0 { score[i - 1] } else { 0.0 };
        let right = score.get(i + 1).copied().unwrap_or(0.0);
        let sharp = nov16_vec[i] > 0.0 && local[i] >= nov16_vec[i] * MIN_STEP_SHARPNESS;
        if s > left
            && s >= right
            && sharp
            && sustained[i] >= MIN_LANDMARK_NOVELTY
            && local[i] >= MIN_LOCAL_NOVELTY
        {
            let pssi_bonus = if phrase_start_beats.contains(&i) {
                1.10
            } else {
                1.0
            };
            raw_peaks.push(Landmark {
                beat_index: i,
                score: s * pssi_bonus,
            });
        }
    }

    // Corroborate PSSI phrase boundaries that show genuine (slightly softer)
    // audio transitions, without ever trusting a PSSI mark on flat audio.
    for &p in phrase_start_beats {
        if p < scan_start || p > scan_end {
            continue;
        }
        if raw_peaks
            .iter()
            .any(|lm| lm.beat_index.abs_diff(p) <= NMS_RADIUS)
        {
            continue;
        }
        let s = score[p];
        let lo = p.saturating_sub(2);
        let hi = (p + 2).min(n - 1);
        let is_near_peak = (lo..=hi).all(|j| j == p || score[j] <= s);
        if is_near_peak
            && sustained[p] >= MIN_LANDMARK_NOVELTY * 0.70
            && local[p] >= MIN_LOCAL_NOVELTY * 0.70
        {
            raw_peaks.push(Landmark {
                beat_index: p,
                score: s,
            });
        }
    }

    if raw_peaks.is_empty() {
        return Vec::new();
    }

    // Keep peaks within MIN_RELATIVE_SCORE of the strongest landmark, then apply
    // greedy non-maximum suppression so each structural section transition
    // contributes at most one beat.
    let strongest = raw_peaks.iter().map(|lm| lm.score).fold(0.0_f64, f64::max);
    let min_score = (strongest * MIN_RELATIVE_SCORE).max(MIN_LANDMARK_NOVELTY);
    raw_peaks.retain(|lm| lm.score >= min_score);
    raw_peaks.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.beat_index.cmp(&b.beat_index))
    });

    let mut kept: Vec<Landmark> = Vec::new();
    for cand in raw_peaks {
        if kept
            .iter()
            .all(|other| other.beat_index.abs_diff(cand.beat_index) > NMS_RADIUS)
        {
            kept.push(cand);
        }
    }
    kept.sort_by_key(|lm| lm.beat_index);
    kept
}

/// Finds the phase `r in 0..period` that the most landmarks fall on, breaking
/// ties by total landmark score and then by agreement with `first_kick_idx`.
fn vote_phase(landmarks: &[Landmark], period: usize, first_kick_idx: Option<usize>) -> PhaseVote {
    let mut best = PhaseVote {
        period,
        landmarks: Vec::new(),
        strength: 0.0,
    };
    let mut best_agrees_kick = false;

    for phase in 0..period {
        let mut beats = Vec::new();
        let mut strength = 0.0;
        for lm in landmarks {
            if lm.beat_index % period == phase {
                beats.push(lm.beat_index);
                strength += lm.score;
            }
        }
        if beats.is_empty() {
            continue;
        }
        let agrees_kick = first_kick_idx.is_some_and(|k| k % period == phase);
        let better = match beats.len().cmp(&best.landmarks.len()) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => {
                if (strength - best.strength).abs() > 1e-6 {
                    strength > best.strength
                } else {
                    agrees_kick && !best_agrees_kick
                }
            }
        };
        if better {
            best = PhaseVote {
                period,
                landmarks: beats,
                strength,
            };
            best_agrees_kick = agrees_kick;
        }
    }
    best
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}
