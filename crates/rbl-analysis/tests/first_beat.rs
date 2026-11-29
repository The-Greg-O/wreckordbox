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

use rbl_analysis::first_beat::{measure, UncertaintyFlag};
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
