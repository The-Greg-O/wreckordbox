//! Synthetic corpus proving `rbl_analysis::first_beat::measure` across clean
//! bar-line shifts, silence + riser lead-ins, one-bar count-ins, beatless
//! intros, half/double-tempo grids, off-beat grids, and tempo drift.
//!
//! All tracks are synthesised deterministically in-test (no audio files or
//! personal track data in the repository).
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use rbl_analysis::first_beat::{head_beat, measure, CandidateAgreement, ChosenCandidate, UncertaintyFlag};
use rbl_analysis::Beat;

const SR: u32 = 44_100;

/// Synthesises a dance kick drum starting at `start_sample`: pitched sine
/// sweep 145 Hz -> 50 Hz with exponential decay and a brief click.
fn add_kick(buf: &mut [f32], start_sample: usize, amp: f32) {
    let len = (SR as f64 * 0.16) as usize;
    let mut phase = 0.0_f64;
    for i in 0..len {
        let idx = start_sample + i;
        if idx >= buf.len() {
            break;
        }
        let t = i as f64 / f64::from(SR);
        let freq = 50.0 + 95.0 * (-t / 0.022).exp();
        phase += 2.0 * std::f64::consts::PI * freq / f64::from(SR);
        let env = (-t / 0.055).exp() as f32;
        let click = if t < 0.004 {
            (1.0 - (t / 0.004) as f32) * 0.35
        } else {
            0.0
        };
        buf[idx] += ((phase.sin() as f32) * env + click) * amp;
    }
}

/// Synthesises an off-beat open hi-hat / upper percussion hit (filtered noise
/// / high partials around 3–7 kHz) starting at `start_sample`.
fn add_hat(buf: &mut [f32], start_sample: usize, amp: f32) {
    let len = (SR as f64 * 0.07) as usize;
    for i in 0..len {
        let idx = start_sample + i;
        if idx >= buf.len() {
            break;
        }
        let t = i as f64 / f64::from(SR);
        let env = (-t / 0.025).exp() as f32;
        let sig = ((t * 2.0 * std::f64::consts::PI * 3410.0).sin()
            + (t * 2.0 * std::f64::consts::PI * 5180.0).sin()
            + (t * 2.0 * std::f64::consts::PI * 6920.0).sin()) as f32
            / 3.0;
        buf[idx] += sig * env * amp;
    }
}

/// Synthesises a quiet rising sweep (350 Hz -> 2800 Hz) over `[start_s, end_s)`.
fn add_riser(buf: &mut [f32], start_s: f64, end_s: f64, peak_amp: f32) {
    let lo = (start_s * f64::from(SR)) as usize;
    let hi = ((end_s * f64::from(SR)) as usize).min(buf.len());
    let span = (hi.saturating_sub(lo)).max(1) as f64;
    let mut phase = 0.0_f64;
    for (k, slot) in buf[lo..hi].iter_mut().enumerate() {
        let u = k as f64 / span;
        let freq = 350.0 + 2450.0 * u * u;
        phase += 2.0 * std::f64::consts::PI * freq / f64::from(SR);
        *slot += (phase.sin() as f32) * (u as f32) * peak_amp;
    }
}

/// Synthesises a smooth sustained pad (220 Hz + 330 Hz + 80 Hz sub) with gentle
/// attack/release over `[start_s, end_s)`.
fn add_pad(buf: &mut [f32], start_s: f64, end_s: f64, amp: f32) {
    let lo = (start_s * f64::from(SR)) as usize;
    let hi = ((end_s * f64::from(SR)) as usize).min(buf.len());
    let span = (hi.saturating_sub(lo)).max(1) as f64;
    for (k, slot) in buf[lo..hi].iter_mut().enumerate() {
        let u = k as f64 / span;
        let fade = (u * 8.0).min(1.0).min(((1.0 - u) * 8.0).min(1.0)) as f32;
        let t = (lo + k) as f64 / f64::from(SR);
        let sig = (0.4 * (2.0 * std::f64::consts::PI * 80.0 * t).sin()
            + 0.35 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()
            + 0.25 * (2.0 * std::f64::consts::PI * 330.0 * t).sin()) as f32;
        *slot += sig * fade * amp;
    }
}

/// Builds a constant-tempo grid starting at `first_ms`, with beat 0 given
/// `start_beat_number` in `1..=4`.
fn make_grid(bpm: f64, first_ms: f64, count: usize, start_beat_number: u16) -> Vec<Beat> {
    let period_ms = 60_000.0 / bpm;
    let tempo_x100 = (bpm * 100.0).round() as u16;
    (0..count)
        .map(|i| Beat {
            beat_number: ((usize::from(start_beat_number - 1) + i) % 4 + 1) as u16,
            tempo_x100,
            time_ms: (first_ms + i as f64 * period_ms).round() as u32,
        })
        .collect()
}

/// Builds a standard 4-on-the-floor groove starting at beat index `first_kick_idx`
/// with off-beat hats on every beat from `first_hat_idx` onward.
fn groove_audio(
    grid: &[Beat],
    first_kick_idx: usize,
    first_hat_idx: usize,
    kick_amp: f32,
) -> Vec<f32> {
    let last_ms = grid.last().map_or(0, |b| b.time_ms);
    let total = ((f64::from(last_ms) / 1000.0 + 1.0) * f64::from(SR)) as usize;
    let mut buf = vec![0.0_f32; total];
    let period_s = if grid.len() >= 2 {
        f64::from(grid[1].time_ms - grid[0].time_ms) / 1000.0
    } else {
        0.5
    };
    for (i, beat) in grid.iter().enumerate() {
        let s = f64::from(beat.time_ms) / 1000.0;
        if i >= first_kick_idx {
            add_kick(&mut buf, (s * f64::from(SR)).round() as usize, kick_amp);
        }
        if i >= first_hat_idx {
            let off = ((s + period_s * 0.5) * f64::from(SR)).round() as usize;
            add_hat(&mut buf, off, 0.25);
        }
    }
    buf
}

#[test]
fn clean_aligned_track_reports_shift_zero_and_high_confidence() {
    let grid = make_grid(124.0, 200.0, 48, 1);
    let audio = groove_audio(&grid, 0, 0, 0.8);
    let m = measure(&audio, SR, &grid, &[]);

    assert_eq!(m.time_ms, Some(grid[0].time_ms));
    assert_eq!(m.grid_bar, Some(1));
    assert_eq!(m.grid_beat, Some(1));
    assert_eq!(m.shift_beats, Some(0));
    assert!(m.flags.is_empty(), "expected no flags, got {:?}", m.flags);
    assert!(
        m.confidence >= 0.85,
        "expected >= 0.85, got {}",
        m.confidence
    );
}

#[test]
fn bar_lines_shifted_by_1_2_and_3_beats_are_recovered_cleanly() {
    for shift in [1_u16, 2, 3] {
        // True kicks start at beat index `shift` (which the grid numbers `shift + 1`
        // when beat 0 is numbered 1), so bar lines must shift by `shift` beats.
        let grid = make_grid(125.0, 350.0, 48, 1);
        let first_idx = usize::from(shift);
        let audio = groove_audio(&grid, first_idx, first_idx, 0.8);
        let m = measure(&audio, SR, &grid, &[]);

        assert_eq!(
            m.time_ms,
            Some(grid[first_idx].time_ms),
            "shift {shift}: wrong time_ms"
        );
        assert_eq!(m.grid_bar, Some(1), "shift {shift}: wrong grid_bar");
        assert_eq!(
            m.grid_beat,
            Some(shift + 1),
            "shift {shift}: wrong grid_beat"
        );
        assert_eq!(
            m.shift_beats,
            Some(shift as u8),
            "shift {shift}: wrong shift_beats"
        );
        assert!(
            m.flags.is_empty(),
            "shift {shift}: unexpected flags {:?}",
            m.flags
        );
        assert!(
            m.confidence >= 0.85,
            "shift {shift}: low confidence {}",
            m.confidence
        );
    }
}

#[test]
fn silence_and_riser_before_first_kick_on_beat_4_of_bar_1() {
    // Equivalent synthetic case to the DJ's reference house track (different
    // tempo and timings): silent start, quiet riser before beat 4, then full
    // kicks and groove from beat 4 of bar 1 onward.
    let grid = make_grid(126.0, 410.0, 64, 1);
    let first_idx = 3; // beat 4 of bar 1
    let mut audio = groove_audio(&grid, first_idx, first_idx, 0.85);
    let riser_end = f64::from(grid[first_idx].time_ms) / 1000.0;
    add_riser(&mut audio, 0.75, riser_end, 0.18);

    let m = measure(&audio, SR, &grid, &[]);
    assert_eq!(m.time_ms, Some(grid[first_idx].time_ms));
    assert_eq!(m.grid_bar, Some(1));
    assert_eq!(m.grid_beat, Some(4));
    assert_eq!(m.shift_beats, Some(3));
    assert!(
        m.flags.is_empty(),
        "expected clean riser, got {:?}",
        m.flags
    );
    assert!(m.confidence >= 0.85, "got confidence {}", m.confidence);
}

#[test]
fn one_bar_count_in_bare_kicks_flags_possible_count_in() {
    // 1 bar of bare kicks (no hats/arrangement), then hats join at bar 2.
    let grid = make_grid(128.0, 300.0, 64, 1);
    let audio = groove_audio(&grid, 0, 4, 0.8);

    let m = measure(&audio, SR, &grid, &[]);
    assert_eq!(m.time_ms, Some(grid[0].time_ms));
    assert!(
        m.flags.contains(&UncertaintyFlag::PossibleCountIn),
        "expected PossibleCountIn, got {:?}",
        m.flags
    );
    assert!(
        m.confidence < 0.60,
        "count-in should be held back, got {}",
        m.confidence
    );
}

#[test]
fn one_bar_quieter_count_in_flags_possible_count_in() {
    // 1 bar of quieter kicks (65% level) followed by 100% kicks.
    let grid = make_grid(128.0, 300.0, 64, 1);
    let mut audio = groove_audio(&grid, 4, 4, 0.85);
    for beat in &grid[0..4] {
        let sample = (f64::from(beat.time_ms) / 1000.0 * f64::from(SR)).round() as usize;
        add_kick(&mut audio, sample, 0.55);
    }

    let m = measure(&audio, SR, &grid, &[]);
    assert!(
        m.flags.contains(&UncertaintyFlag::PossibleCountIn),
        "expected PossibleCountIn, got {:?}",
        m.flags
    );
    assert!(m.confidence < 0.60, "got {}", m.confidence);
}

#[test]
fn phrase_boundary_one_bar_later_flags_possible_count_in() {
    let grid = make_grid(124.0, 200.0, 64, 1);
    let audio = groove_audio(&grid, 0, 0, 0.8);
    // Analysis phrases say the first real phrase starts at beat index 4 (1 bar later).
    let m = measure(&audio, SR, &grid, &[4, 36]);
    assert!(
        m.flags.contains(&UncertaintyFlag::PossibleCountIn),
        "expected PossibleCountIn from PSSI phrase, got {:?}",
        m.flags
    );
    assert!(m.confidence < 0.60, "got {}", m.confidence);
}

#[test]
fn beatless_intro_flags_no_clear_kick() {
    // 8 bars (32 beats) of sustained ambient pad, then full kicks from beat 32.
    let grid = make_grid(122.0, 250.0, 80, 1);
    let mut audio = groove_audio(&grid, 32, 32, 0.8);
    let intro_end = f64::from(grid[32].time_ms) / 1000.0;
    add_pad(&mut audio, 0.0, intro_end, 0.25);

    let m = measure(&audio, SR, &grid, &[]);
    assert_eq!(m.time_ms, Some(grid[32].time_ms));
    assert_eq!(m.grid_bar, Some(9));
    assert!(
        m.flags.contains(&UncertaintyFlag::NoClearKick),
        "expected NoClearKick for beatless intro, got {:?}",
        m.flags
    );
    assert!(m.confidence < 0.60, "got {}", m.confidence);
}

#[test]
fn completely_ambient_track_reports_none_and_no_clear_kick() {
    let grid = make_grid(120.0, 200.0, 48, 1);
    let mut audio = vec![0.0_f32; (25.0 * f64::from(SR)) as usize];
    add_pad(&mut audio, 0.0, 24.0, 0.30);

    let m = measure(&audio, SR, &grid, &[]);
    assert_eq!(m.time_ms, None);
    assert_eq!(m.shift_beats, None);
    assert_eq!(m.confidence, 0.0);
    assert!(m.flags.contains(&UncertaintyFlag::NoClearKick));
}

#[test]
fn half_tempo_grid_flags_half_or_double_tempo() {
    // 128 BPM kicks, gridded at half tempo (64 BPM): kicks land on every grid
    // beat AND every half-beat midpoint.
    let true_grid = make_grid(128.0, 300.0, 64, 1);
    let audio = groove_audio(&true_grid, 0, 0, 0.8);
    let half_grid = make_grid(64.0, 300.0, 32, 1);

    let m = measure(&audio, SR, &half_grid, &[]);
    assert!(
        m.flags.contains(&UncertaintyFlag::HalfOrDoubleTempo),
        "expected HalfOrDoubleTempo, got {:?}",
        m.flags
    );
    assert!(m.confidence < 0.60, "got {}", m.confidence);
}

#[test]
fn double_tempo_grid_flags_half_or_double_tempo() {
    // 124 BPM kicks, gridded at double tempo (248 BPM): kicks land on even
    // beats only.
    let true_grid = make_grid(124.0, 300.0, 48, 1);
    let audio = groove_audio(&true_grid, 0, 0, 0.8);
    let double_grid = make_grid(248.0, 300.0, 96, 1);

    let m = measure(&audio, SR, &double_grid, &[]);
    assert!(
        m.flags.contains(&UncertaintyFlag::HalfOrDoubleTempo),
        "expected HalfOrDoubleTempo, got {:?}",
        m.flags
    );
    assert!(m.confidence < 0.60, "got {}", m.confidence);
}

#[test]
fn grid_off_beats_is_flagged() {
    // Kicks sit 140 ms away from every grid beat.
    let true_grid = make_grid(126.0, 300.0, 48, 1);
    let audio = groove_audio(&true_grid, 0, 0, 0.8);
    let off_grid = make_grid(126.0, 440.0, 48, 1);

    let m = measure(&audio, SR, &off_grid, &[]);
    assert!(
        m.flags.contains(&UncertaintyFlag::GridOffBeats),
        "expected GridOffBeats, got {:?}",
        m.flags
    );
    assert!(m.confidence < 0.60, "got {}", m.confidence);
}

#[test]
fn tempo_drift_against_constant_grid_is_flagged() {
    // Audio at 126.4 BPM against a 126.0 BPM grid (~1.5 ms drift per beat ->
    // ~90 ms drift across 60 beats).
    let true_grid = make_grid(126.4, 300.0, 64, 1);
    let audio = groove_audio(&true_grid, 0, 0, 0.8);
    let drifted_grid = make_grid(126.0, 300.0, 64, 1);

    let m = measure(&audio, SR, &drifted_grid, &[]);
    assert!(
        m.flags.contains(&UncertaintyFlag::TempoDrift),
        "expected TempoDrift, got {:?}",
        m.flags
    );
    assert!(m.confidence < 0.60, "got {}", m.confidence);
}

#[test]
fn corpus_summary_table_prints_expected_vs_measured() {
    // Exercises every required corpus case and asserts the expected answer so
    // the measured result table stays pinned by CI.
    struct Case {
        name: &'static str,
        grid: Vec<Beat>,
        audio: Vec<f32>,
        phrases: Vec<usize>,
        expected_shift: Option<u8>,
        expected_flag: Option<UncertaintyFlag>,
        expect_confident: bool,
    }

    let shift_case = |name: &'static str, shift: u16| -> Case {
        let grid = make_grid(125.0, 350.0, 48, 1);
        let idx = usize::from(shift);
        Case {
            name,
            audio: groove_audio(&grid, idx, idx, 0.8),
            grid,
            phrases: vec![],
            expected_shift: Some(shift as u8),
            expected_flag: None,
            expect_confident: true,
        }
    };

    let riser_grid = make_grid(126.0, 410.0, 64, 1);
    let mut riser_audio = groove_audio(&riser_grid, 3, 3, 0.85);
    add_riser(
        &mut riser_audio,
        0.75,
        f64::from(riser_grid[3].time_ms) / 1000.0,
        0.18,
    );

    let count_in_grid = make_grid(128.0, 300.0, 64, 1);
    let count_in_audio = groove_audio(&count_in_grid, 0, 4, 0.8);

    let beatless_grid = make_grid(122.0, 250.0, 80, 1);
    let mut beatless_audio = groove_audio(&beatless_grid, 32, 32, 0.8);
    add_pad(
        &mut beatless_audio,
        0.0,
        f64::from(beatless_grid[32].time_ms) / 1000.0,
        0.25,
    );

    let half_true = make_grid(128.0, 300.0, 64, 1);
    let half_audio = groove_audio(&half_true, 0, 0, 0.8);
    let half_grid = make_grid(64.0, 300.0, 32, 1);

    let off_true = make_grid(126.0, 300.0, 48, 1);
    let off_audio = groove_audio(&off_true, 0, 0, 0.8);
    let off_grid = make_grid(126.0, 440.0, 48, 1);

    let drift_true = make_grid(126.4, 300.0, 64, 1);
    let drift_audio = groove_audio(&drift_true, 0, 0, 0.8);
    let drift_grid = make_grid(126.0, 300.0, 64, 1);

    let cases = vec![
        shift_case("aligned (shift 0)", 0),
        shift_case("shifted +1 beat", 1),
        shift_case("shifted +2 beats", 2),
        shift_case("shifted +3 beats", 3),
        Case {
            name: "silence + riser -> beat 4",
            grid: riser_grid,
            audio: riser_audio,
            phrases: vec![],
            expected_shift: Some(3),
            expected_flag: None,
            expect_confident: true,
        },
        Case {
            name: "1-bar bare-kick count-in",
            grid: count_in_grid,
            audio: count_in_audio,
            phrases: vec![],
            expected_shift: Some(0),
            expected_flag: Some(UncertaintyFlag::PossibleCountIn),
            expect_confident: false,
        },
        Case {
            name: "8-bar beatless intro",
            grid: beatless_grid,
            audio: beatless_audio,
            phrases: vec![],
            expected_shift: Some(0),
            expected_flag: Some(UncertaintyFlag::NoClearKick),
            expect_confident: false,
        },
        Case {
            name: "half-tempo grid (64 vs 128)",
            grid: half_grid,
            audio: half_audio,
            phrases: vec![],
            expected_shift: Some(0),
            expected_flag: Some(UncertaintyFlag::HalfOrDoubleTempo),
            expect_confident: false,
        },
        Case {
            name: "grid off beats (+140 ms)",
            grid: off_grid,
            audio: off_audio,
            phrases: vec![],
            expected_shift: None,
            expected_flag: Some(UncertaintyFlag::GridOffBeats),
            expect_confident: false,
        },
        Case {
            name: "tempo drift (126.4 vs 126.0)",
            grid: drift_grid,
            audio: drift_audio,
            phrases: vec![],
            expected_shift: Some(0),
            expected_flag: Some(UncertaintyFlag::TempoDrift),
            expect_confident: false,
        },
    ];

    for case in &cases {
        let m = measure(&case.audio, SR, &case.grid, &case.phrases);
        eprintln!(
            "| {:28} | time={:?} | bar={:?} beat={:?} | shift={:?} | conf={:.3} | flags={:?} |",
            case.name, m.time_ms, m.grid_bar, m.grid_beat, m.shift_beats, m.confidence, m.flags
        );
        if let Some(shift) = case.expected_shift {
            assert_eq!(m.shift_beats, Some(shift), "{}: shift", case.name);
        }
        if let Some(flag) = case.expected_flag {
            assert!(
                m.flags.contains(&flag),
                "{}: flags {:?}",
                case.name,
                m.flags
            );
        } else {
            assert!(
                m.flags.is_empty(),
                "{}: unexpected flags {:?}",
                case.name,
                m.flags
            );
        }
        if case.expect_confident {
            assert!(m.confidence >= 0.80, "{}: conf {}", case.name, m.confidence);
        } else {
            assert!(m.confidence < 0.60, "{}: conf {}", case.name, m.confidence);
        }
    }
}

#[test]
fn decoded_wav_round_trip_matches_direct_pcm() {
    let grid = make_grid(126.0, 410.0, 48, 1);
    let mut audio = groove_audio(&grid, 3, 3, 0.85);
    add_riser(&mut audio, 0.75, f64::from(grid[3].time_ms) / 1000.0, 0.18);

    // Write a standard 16-bit mono PCM WAV to a tempdir and decode through rbl_audio.
    let dir = tempfile::tempdir().unwrap();
    let wav_path = dir.path().join("riser.wav");
    write_wav_16_mono(&wav_path, SR, &audio);

    let decoded = rbl_audio::decode_mono(&wav_path, None).unwrap();
    assert_eq!(decoded.sample_rate, SR);
    let m = measure(&decoded.samples, decoded.sample_rate, &grid, &[]);
    assert_eq!(m.time_ms, Some(grid[3].time_ms));
    assert_eq!(m.grid_bar, Some(1));
    assert_eq!(m.grid_beat, Some(4));
    assert_eq!(m.shift_beats, Some(3));
    assert!(m.flags.is_empty(), "flags {:?}", m.flags);
    assert!(m.confidence >= 0.85, "conf {}", m.confidence);
}

fn write_wav_16_mono(path: &std::path::Path, sample_rate: u32, samples: &[f32]) {
    let data_bytes = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1_u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let pcm = (clamped * 32767.0).round() as i16;
        out.extend_from_slice(&pcm.to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}

/// Synthesises a snare/clap transient (mid/high band noise-like harmonic stack)
/// starting at `start_sample`.
fn add_clap(buf: &mut [f32], start_sample: usize, amp: f32) {
    let len = (SR as f64 * 0.11) as usize;
    for i in 0..len {
        let idx = start_sample + i;
        if idx >= buf.len() {
            break;
        }
        let t = i as f64 / f64::from(SR);
        let env = (-t / 0.032).exp() as f32;
        let sig = ((t * 2.0 * std::f64::consts::PI * 980.0).sin()
            + (t * 2.0 * std::f64::consts::PI * 1640.0).sin()
            + (t * 2.0 * std::f64::consts::PI * 2410.0).sin()
            + (t * 2.0 * std::f64::consts::PI * 4120.0).sin()) as f32
            / 4.0;
        buf[idx] += sig * env * amp;
    }
}

/// Synthesises a punchy drop synth chord + bass stab over one beat starting at
/// `start_sample` for `period_s` seconds.
fn add_drop_layer(buf: &mut [f32], start_sample: usize, period_s: f64, amp: f32) {
    let len = (period_s * 0.85 * f64::from(SR)) as usize;
    for i in 0..len {
        let idx = start_sample + i;
        if idx >= buf.len() {
            break;
        }
        let t = i as f64 / f64::from(SR);
        let env = (-t / (period_s * 0.55)).exp() as f32;
        let sig = (0.35 * (2.0 * std::f64::consts::PI * 110.0 * t).sin()
            + 0.25 * (2.0 * std::f64::consts::PI * 440.0 * t).sin()
            + 0.20 * (2.0 * std::f64::consts::PI * 660.0 * t).sin()
            + 0.12 * (2.0 * std::f64::consts::PI * 1320.0 * t).sin()
            + 0.08 * (2.0 * std::f64::consts::PI * 2640.0 * t).sin()) as f32;
        buf[idx] += sig * env * amp;
    }
}

/// Renders one musical section over `grid[start..end]` into `buf`.
enum Section {
    /// Bare kicks (no hats or accompaniment) — e.g. a 1-bar count-in or pickup.
    BareKicks { amp: f32 },
    /// Standard DJ intro: kick + off-beat open hat.
    Intro,
    /// Build: kick + hats + claps on beats 2/4 + mid-band riser.
    Build,
    /// Drop: loud kick + heavy off-beat hats + bass/chord synth layer.
    Drop,
    /// Breakdown: kickless warm sustained pad.
    Breakdown,
}

fn render_section(buf: &mut [f32], grid: &[Beat], start: usize, end: usize, kind: Section) {
    let end = end.min(grid.len());
    if start >= end {
        return;
    }
    let period_s = if grid.len() >= 2 {
        f64::from(grid[1].time_ms.saturating_sub(grid[0].time_ms)) / 1000.0
    } else {
        0.5
    };
    match kind {
        Section::BareKicks { amp } => {
            for beat in &grid[start..end] {
                let s = (f64::from(beat.time_ms) / 1000.0 * f64::from(SR)).round() as usize;
                add_kick(buf, s, amp);
            }
        }
        Section::Intro => {
            for beat in &grid[start..end] {
                let t = f64::from(beat.time_ms) / 1000.0;
                add_kick(buf, (t * f64::from(SR)).round() as usize, 0.78);
                add_hat(
                    buf,
                    ((t + period_s * 0.5) * f64::from(SR)).round() as usize,
                    0.18,
                );
            }
        }
        Section::Build => {
            let start_s = f64::from(grid[start].time_ms) / 1000.0;
            let end_s = f64::from(grid[end - 1].time_ms) / 1000.0 + period_s;
            add_riser(buf, start_s, end_s, 0.24);
            for (rel, beat) in grid[start..end].iter().enumerate() {
                let t = f64::from(beat.time_ms) / 1000.0;
                add_kick(buf, (t * f64::from(SR)).round() as usize, 0.78);
                add_hat(
                    buf,
                    ((t + period_s * 0.5) * f64::from(SR)).round() as usize,
                    0.24,
                );
                if rel % 2 == 1 {
                    add_clap(buf, (t * f64::from(SR)).round() as usize, 0.36);
                }
            }
        }
        Section::Drop => {
            for (rel, beat) in grid[start..end].iter().enumerate() {
                let t = f64::from(beat.time_ms) / 1000.0;
                let sample = (t * f64::from(SR)).round() as usize;
                add_kick(buf, sample, 0.90);
                add_hat(
                    buf,
                    ((t + period_s * 0.5) * f64::from(SR)).round() as usize,
                    0.34,
                );
                add_drop_layer(buf, sample, period_s, 0.42);
                if rel % 2 == 1 {
                    add_clap(buf, sample, 0.30);
                }
            }
        }
        Section::Breakdown => {
            let start_s = f64::from(grid[start].time_ms) / 1000.0;
            let end_s = f64::from(grid[end - 1].time_ms) / 1000.0 + period_s;
            add_pad(buf, start_s, end_s, 0.32);
        }
    }
}

fn empty_buf_for(grid: &[Beat]) -> Vec<f32> {
    let last_ms = grid.last().map_or(0, |b| b.time_ms);
    let total = ((f64::from(last_ms) / 1000.0 + 1.0) * f64::from(SR)) as usize;
    vec![0.0_f32; total]
}

/// Builds a structured 32-beat phrase track (intro, build, drop, breakdown, drop)
/// starting at `phrase_start` beats into `grid`.
fn structured_32_track(grid: &[Beat], phrase_start: usize) -> Vec<f32> {
    let mut buf = empty_buf_for(grid);
    render_section(
        &mut buf,
        grid,
        phrase_start,
        phrase_start + 32,
        Section::Intro,
    );
    render_section(
        &mut buf,
        grid,
        phrase_start + 32,
        phrase_start + 64,
        Section::Build,
    );
    render_section(
        &mut buf,
        grid,
        phrase_start + 64,
        phrase_start + 96,
        Section::Drop,
    );
    render_section(
        &mut buf,
        grid,
        phrase_start + 96,
        phrase_start + 128,
        Section::Breakdown,
    );
    render_section(
        &mut buf,
        grid,
        phrase_start + 128,
        grid.len(),
        Section::Drop,
    );
    buf
}

#[test]
fn structured_32_beat_track_with_shifted_bar_lines_agrees_with_high_confidence() {
    // Grid beat 0 is numbered 1, true phrase 1 starts at beat index 3 (bar 1 beat 4 -> shift 3).
    // Intro 3..35, Build 35..67, Drop 67..99, Breakdown 99..131, Drop 2 131..163.
    let grid = make_grid(126.0, 320.0, 168, 1);
    let audio = structured_32_track(&grid, 3);
    let m = measure(&audio, SR, &grid, &[]);

    assert_eq!(m.time_ms, Some(grid[3].time_ms));
    assert_eq!(m.beat_index, Some(3));
    assert_eq!(m.grid_bar, Some(1));
    assert_eq!(m.grid_beat, Some(4));
    assert_eq!(m.shift_beats, Some(3));
    assert_eq!(m.agreement, CandidateAgreement::Agree);
    assert_eq!(m.chosen, ChosenCandidate::Both);
    assert!(m.flags.is_empty(), "expected no flags, got {:?}", m.flags);
    assert!(
        m.confidence >= 0.90,
        "expected >= 0.90, got {}",
        m.confidence
    );

    let fk = m.first_kick.as_ref().expect("first_kick");
    assert_eq!(fk.beat_index, 3);
    let pa = m.phrase_anchored.as_ref().expect("phrase_anchored");
    assert_eq!(pa.beat_index, 3);
    assert_eq!(pa.phrase_beats, 32);
    assert!(
        pa.agreeing_landmarks >= 3,
        "expected >= 3 agreeing landmarks, got {:?}",
        pa
    );
}

#[test]
fn structured_track_with_one_bar_count_in_prefers_phrase_anchored_and_flags_it() {
    // 1-bar bare-kick count-in at beats 3..7, then full 32-beat phrases starting at beat 7
    // (bar 2 beat 4, shift 3): Intro 7..39, Build 39..71, Drop 71..103, Breakdown 103..135.
    let grid = make_grid(126.0, 320.0, 172, 1);
    let mut audio = structured_32_track(&grid, 7);
    render_section(&mut audio, &grid, 3, 7, Section::BareKicks { amp: 0.78 });

    let m = measure(&audio, SR, &grid, &[]);

    assert_eq!(m.first_kick.as_ref().map(|c| c.beat_index), Some(3));
    let pa = m.phrase_anchored.as_ref().expect("phrase_anchored");
    assert_eq!(pa.beat_index, 7);
    assert_eq!(pa.phrase_beats, 32);
    assert!(pa.agreeing_landmarks >= 3, "{pa:?}");

    assert_eq!(m.agreement, CandidateAgreement::Disagree);
    assert_eq!(m.chosen, ChosenCandidate::PhraseAnchored);
    assert_eq!(m.beat_index, Some(7));
    assert_eq!(m.time_ms, Some(grid[7].time_ms));
    assert_eq!(m.grid_bar, Some(2));
    assert_eq!(m.grid_beat, Some(4));
    assert_eq!(m.shift_beats, Some(3));
    assert!(
        m.flags.contains(&UncertaintyFlag::PhraseOverridesFirstKick),
        "expected PhraseOverridesFirstKick, got {:?}",
        m.flags
    );
    assert!(
        !m.has_blocking_flags(),
        "strong phrase landmarks should resolve count-in without blocking flags: {:?}",
        m.flags
    );
    assert!(
        m.confidence >= 0.75 && m.confidence <= 0.90,
        "expected confident override in 0.75..=0.90, got {}",
        m.confidence
    );
}

#[test]
fn structured_track_with_two_beat_pickup_prefers_phrase_anchored_bar_1() {
    // 2-beat pickup at beats 1..3 (first kick on beat 1 -> wrong shift 1),
    // then full 32-beat phrases starting at beat 3 (bar 1 beat 4 -> true shift 3).
    let grid = make_grid(125.0, 350.0, 168, 1);
    let mut audio = structured_32_track(&grid, 3);
    render_section(&mut audio, &grid, 1, 3, Section::BareKicks { amp: 0.75 });

    let m = measure(&audio, SR, &grid, &[]);

    assert_eq!(m.first_kick.as_ref().map(|c| c.beat_index), Some(1));
    assert_eq!(m.first_kick.as_ref().map(|c| c.shift_beats), Some(1));
    let pa = m.phrase_anchored.as_ref().expect("phrase_anchored");
    assert_eq!(pa.beat_index, 3);
    assert_eq!(pa.shift_beats, 3);
    assert!(pa.agreeing_landmarks >= 3, "{pa:?}");

    assert_eq!(m.agreement, CandidateAgreement::Disagree);
    assert_eq!(m.chosen, ChosenCandidate::PhraseAnchored);
    assert_eq!(m.beat_index, Some(3));
    assert_eq!(m.shift_beats, Some(3));
    assert!(m.flags.contains(&UncertaintyFlag::PhraseOverridesFirstKick));
    assert!(!m.has_blocking_flags(), "{:?}", m.flags);
    assert!(m.confidence >= 0.75, "got {}", m.confidence);
}

#[test]
fn non_phrase_length_six_bar_intro_prefers_first_full_phrase_and_flags_it() {
    // 6-bar (24-beat) intro from beats 2..26 (shift 2), then 32-beat Build 26..58,
    // Drop 58..90, Breakdown 90..122, Drop 2 122..154.
    // Stepping back by 32 from 26 cannot reach 2, so the first full phrase starts at beat 26.
    let grid = make_grid(124.0, 300.0, 160, 1);
    let mut audio = empty_buf_for(&grid);
    render_section(&mut audio, &grid, 2, 26, Section::Intro);
    render_section(&mut audio, &grid, 26, 58, Section::Build);
    render_section(&mut audio, &grid, 58, 90, Section::Drop);
    render_section(&mut audio, &grid, 90, 122, Section::Breakdown);
    render_section(&mut audio, &grid, 122, 160, Section::Drop);

    let m = measure(&audio, SR, &grid, &[]);

    assert_eq!(m.first_kick.as_ref().map(|c| c.beat_index), Some(2));
    let pa = m.phrase_anchored.as_ref().expect("phrase_anchored");
    assert_eq!(pa.beat_index, 26);
    assert_eq!(pa.phrase_beats, 32);
    assert_eq!(pa.shift_beats, 2);
    assert!(pa.agreeing_landmarks >= 3, "{pa:?}");

    assert_eq!(m.agreement, CandidateAgreement::Disagree);
    assert_eq!(m.chosen, ChosenCandidate::PhraseAnchored);
    assert_eq!(m.beat_index, Some(26));
    assert_eq!(m.grid_bar, Some(7));
    assert_eq!(m.grid_beat, Some(3));
    assert_eq!(m.shift_beats, Some(2));
    assert!(m.flags.contains(&UncertaintyFlag::PhraseOverridesFirstKick));
    assert!(!m.has_blocking_flags(), "{:?}", m.flags);
    assert!(m.confidence >= 0.75, "got {}", m.confidence);
}

#[test]
fn single_landmark_only_disagreeing_with_first_kick_is_held_back() {
    // 1-bar count-in at beats 3..7, 32-beat intro 7..39, then ONE drop at 39..110 (no other changes).
    // Only 1 landmark at beat 39 -> steps back to beat 7 -> disagrees with first kick at beat 3.
    // Because 1 landmark is weak evidence, do NOT override: hold back with low confidence.
    let grid = make_grid(126.0, 320.0, 112, 1);
    let mut audio = empty_buf_for(&grid);
    render_section(&mut audio, &grid, 3, 7, Section::BareKicks { amp: 0.78 });
    render_section(&mut audio, &grid, 7, 39, Section::Intro);
    render_section(&mut audio, &grid, 39, 112, Section::Drop);

    let m = measure(&audio, SR, &grid, &[]);

    assert_eq!(m.first_kick.as_ref().map(|c| c.beat_index), Some(3));
    let pa = m.phrase_anchored.as_ref().expect("phrase_anchored");
    assert_eq!(pa.beat_index, 7);
    assert_eq!(pa.agreeing_landmarks, 1);
    assert_eq!(pa.total_landmarks, 1);

    assert_eq!(m.agreement, CandidateAgreement::Disagree);
    assert_eq!(m.chosen, ChosenCandidate::FirstKick);
    assert!(
        m.flags.contains(&UncertaintyFlag::WeakPhraseEvidence),
        "expected WeakPhraseEvidence, got {:?}",
        m.flags
    );
    assert!(m.has_blocking_flags());
    assert!(
        m.confidence < 0.60,
        "single landmark disagreement must be held back, got {}",
        m.confidence
    );
}

#[test]
fn sixteen_beat_phrasing_chooses_16_beat_step_over_32() {
    // 16-beat sections starting at beat 2: Intro 2..18, Build 18..34, Drop 34..50, Breakdown 50..66, Drop 66..82.
    // Landmarks at 18, 34, 50, 66 -> 4 agree mod 16 (vs only 2 mod 32) -> chooses 16-beat phrases!
    let grid = make_grid(128.0, 300.0, 96, 1);
    let mut audio = empty_buf_for(&grid);
    render_section(&mut audio, &grid, 2, 18, Section::Intro);
    render_section(&mut audio, &grid, 18, 34, Section::Build);
    render_section(&mut audio, &grid, 34, 50, Section::Drop);
    render_section(&mut audio, &grid, 50, 66, Section::Breakdown);
    render_section(&mut audio, &grid, 66, 96, Section::Drop);

    let m = measure(&audio, SR, &grid, &[]);
    assert_eq!(m.beat_index, Some(2));
    assert_eq!(m.shift_beats, Some(2));
    assert_eq!(m.agreement, CandidateAgreement::Agree);
    let pa = m.phrase_anchored.as_ref().expect("phrase_anchored");
    assert_eq!(pa.phrase_beats, 16);
    assert_eq!(pa.beat_index, 2);
    assert!(pa.agreeing_landmarks >= 3, "{pa:?}");
    assert!(m.confidence >= 0.90, "got {}", m.confidence);
}

#[test]
fn stale_pssi_phrases_on_flat_audio_do_not_corrupt_structured_landmarks() {
    // Structured 32-beat track at beat 3, but caller passes bogus PSSI indices on wrong beats.
    let grid = make_grid(126.0, 320.0, 168, 1);
    let audio = structured_32_track(&grid, 3);
    let bogus_pssi = [10, 22, 46, 80, 114];
    let m = measure(&audio, SR, &grid, &bogus_pssi);

    assert_eq!(m.beat_index, Some(3));
    assert_eq!(m.shift_beats, Some(3));
    assert_eq!(m.agreement, CandidateAgreement::Agree);
    assert!(m.flags.is_empty(), "{:?}", m.flags);
    assert!(m.confidence >= 0.90, "got {}", m.confidence);
}

#[test]
fn phrase_corpus_summary_table_prints_expected_vs_measured() {
    struct PhraseCase {
        name: &'static str,
        grid: Vec<Beat>,
        audio: Vec<f32>,
        expected_kick_beat: usize,
        expected_phrase_beat: usize,
        expected_chosen_beat: usize,
        expected_shift: u8,
        expected_agreement: CandidateAgreement,
        expected_chosen: ChosenCandidate,
        expect_propose: bool,
    }

    let g1 = make_grid(126.0, 320.0, 168, 1);
    let a1 = structured_32_track(&g1, 3);

    let g2 = make_grid(126.0, 320.0, 172, 1);
    let mut a2 = structured_32_track(&g2, 7);
    render_section(&mut a2, &g2, 3, 7, Section::BareKicks { amp: 0.78 });

    let g3 = make_grid(125.0, 350.0, 168, 1);
    let mut a3 = structured_32_track(&g3, 3);
    render_section(&mut a3, &g3, 1, 3, Section::BareKicks { amp: 0.75 });

    let g4 = make_grid(124.0, 300.0, 160, 1);
    let mut a4 = empty_buf_for(&g4);
    render_section(&mut a4, &g4, 2, 26, Section::Intro);
    render_section(&mut a4, &g4, 26, 58, Section::Build);
    render_section(&mut a4, &g4, 58, 90, Section::Drop);
    render_section(&mut a4, &g4, 90, 122, Section::Breakdown);
    render_section(&mut a4, &g4, 122, 160, Section::Drop);

    let g5 = make_grid(126.0, 320.0, 112, 1);
    let mut a5 = empty_buf_for(&g5);
    render_section(&mut a5, &g5, 3, 7, Section::BareKicks { amp: 0.78 });
    render_section(&mut a5, &g5, 7, 39, Section::Intro);
    render_section(&mut a5, &g5, 39, 112, Section::Drop);

    let g6 = make_grid(128.0, 300.0, 96, 1);
    let mut a6 = empty_buf_for(&g6);
    render_section(&mut a6, &g6, 2, 18, Section::Intro);
    render_section(&mut a6, &g6, 18, 34, Section::Build);
    render_section(&mut a6, &g6, 34, 50, Section::Drop);
    render_section(&mut a6, &g6, 50, 66, Section::Breakdown);
    render_section(&mut a6, &g6, 66, 96, Section::Drop);

    let cases = vec![
        PhraseCase {
            name: "32-beat structure (shift +3)",
            grid: g1,
            audio: a1,
            expected_kick_beat: 3,
            expected_phrase_beat: 3,
            expected_chosen_beat: 3,
            expected_shift: 3,
            expected_agreement: CandidateAgreement::Agree,
            expected_chosen: ChosenCandidate::Both,
            expect_propose: true,
        },
        PhraseCase {
            name: "32-beat + 1-bar count-in",
            grid: g2,
            audio: a2,
            expected_kick_beat: 3,
            expected_phrase_beat: 7,
            expected_chosen_beat: 7,
            expected_shift: 3,
            expected_agreement: CandidateAgreement::Disagree,
            expected_chosen: ChosenCandidate::PhraseAnchored,
            expect_propose: true,
        },
        PhraseCase {
            name: "32-beat + 2-beat pickup",
            grid: g3,
            audio: a3,
            expected_kick_beat: 1,
            expected_phrase_beat: 3,
            expected_chosen_beat: 3,
            expected_shift: 3,
            expected_agreement: CandidateAgreement::Disagree,
            expected_chosen: ChosenCandidate::PhraseAnchored,
            expect_propose: true,
        },
        PhraseCase {
            name: "6-bar (24-beat) intro",
            grid: g4,
            audio: a4,
            expected_kick_beat: 2,
            expected_phrase_beat: 26,
            expected_chosen_beat: 26,
            expected_shift: 2,
            expected_agreement: CandidateAgreement::Disagree,
            expected_chosen: ChosenCandidate::PhraseAnchored,
            expect_propose: true,
        },
        PhraseCase {
            name: "single landmark + count-in",
            grid: g5,
            audio: a5,
            expected_kick_beat: 3,
            expected_phrase_beat: 7,
            expected_chosen_beat: 3,
            expected_shift: 3,
            expected_agreement: CandidateAgreement::Disagree,
            expected_chosen: ChosenCandidate::FirstKick,
            expect_propose: false,
        },
        PhraseCase {
            name: "16-beat structure (shift +2)",
            grid: g6,
            audio: a6,
            expected_kick_beat: 2,
            expected_phrase_beat: 2,
            expected_chosen_beat: 2,
            expected_shift: 2,
            expected_agreement: CandidateAgreement::Agree,
            expected_chosen: ChosenCandidate::Both,
            expect_propose: true,
        },
    ];

    for c in &cases {
        let m = measure(&c.audio, SR, &c.grid, &[]);
        let pa = m.phrase_anchored.as_ref().expect(c.name);
        eprintln!(
            "| {:28} | kick={} | phrase={} ({}b, {}/{} lm) | chosen={} ({:?}) | shift={:?} | conf={:.3} | flags={:?} |",
            c.name,
            m.first_kick.as_ref().map_or(999, |k| k.beat_index),
            pa.beat_index,
            pa.phrase_beats,
            pa.agreeing_landmarks,
            pa.total_landmarks,
            m.beat_index.unwrap_or(999),
            m.chosen,
            m.shift_beats,
            m.confidence,
            m.flags,
        );
        assert_eq!(
            m.first_kick.as_ref().map(|k| k.beat_index),
            Some(c.expected_kick_beat),
            "{}: kick beat",
            c.name
        );
        assert_eq!(
            pa.beat_index, c.expected_phrase_beat,
            "{}: phrase beat",
            c.name
        );
        assert_eq!(
            m.beat_index,
            Some(c.expected_chosen_beat),
            "{}: chosen beat",
            c.name
        );
        assert_eq!(m.shift_beats, Some(c.expected_shift), "{}: shift", c.name);
        assert_eq!(m.agreement, c.expected_agreement, "{}: agreement", c.name);
        assert_eq!(m.chosen, c.expected_chosen, "{}: chosen", c.name);
        if c.expect_propose {
            assert!(
                !m.has_blocking_flags(),
                "{}: blocking flags {:?}",
                c.name,
                m.flags
            );
            assert!(m.confidence >= 0.75, "{}: conf {}", c.name, m.confidence);
        } else {
            assert!(
                m.has_blocking_flags(),
                "{}: expected blocking flags",
                c.name
            );
            assert!(m.confidence < 0.60, "{}: conf {}", c.name, m.confidence);
        }
    }
}

/// A 134 BPM grid whose first stored beat is beat 2, a hair under one beat
/// in: the beat before it would fall 3 ms before the start of the audio.
fn grid_missing_its_head_beat(secs: f64) -> Vec<Beat> {
    let period = 60_000.0 / 134.0;
    let first = period - 3.0;
    let mut beats = Vec::new();
    let mut k = 0_u32;
    loop {
        let time = first + f64::from(k) * period;
        if time > secs * 1000.0 {
            break;
        }
        beats.push(Beat {
            beat_number: ((k + 1) % 4 + 1) as u16,
            tempo_x100: 13_400,
            time_ms: time.round() as u32,
        });
        k += 1;
    }
    beats
}

#[test]
fn a_kick_on_the_first_sample_before_the_grids_first_beat_is_the_entry_point() {
    let secs = 60.0;
    let period = 60.0 / 134.0;
    let mut buf = vec![0.0_f32; (secs * f64::from(SR)) as usize];
    let mut k = 0;
    while f64::from(k) * period < secs {
        add_kick(&mut buf, (f64::from(k) * period * f64::from(SR)) as usize, 0.8);
        k += 1;
    }
    let beats = grid_missing_its_head_beat(secs);
    assert_eq!(beats[0].beat_number, 2);

    // The grid alone cannot see it: its first beat is the second kick.
    let plain = measure(&buf, SR, &beats, &[]);
    assert_eq!(plain.grid_beat, Some(2));

    let head = head_beat(&buf, SR, &beats, &[]).expect("the head beat is found");
    assert_eq!(head.slide_ms, 3);
    assert_eq!(head.measurement.time_ms, Some(0));
    assert_eq!(head.measurement.grid_beat, Some(1));
    assert_eq!(head.measurement.shift_beats, Some(0));
}

#[test]
fn no_head_beat_when_the_audio_starts_silent_or_the_grid_already_reaches_the_start() {
    let secs = 60.0;
    let period = 60.0 / 134.0;
    let beats = grid_missing_its_head_beat(secs);

    // Silence where the head beat would be: the first kick is the grid's own.
    let mut late = vec![0.0_f32; (secs * f64::from(SR)) as usize];
    let mut k = 1;
    while f64::from(k) * period < secs {
        add_kick(&mut late, (f64::from(k) * period * f64::from(SR)) as usize, 0.8);
        k += 1;
    }
    assert!(head_beat(&late, SR, &beats, &[]).is_none());

    // A grid whose first beat is well inside the first beat: nothing is missing.
    let reaching: Vec<Beat> = beats
        .iter()
        .map(|b| Beat { time_ms: b.time_ms - 200, ..*b })
        .collect();
    assert!(head_beat(&late, SR, &reaching, &[]).is_none());
}
