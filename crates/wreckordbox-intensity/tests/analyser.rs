//! Intensity on generated signals whose answer is known by construction.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

mod common;

use common::{bars_at, hard_bright, joined, loud_busy, quiet_sparse, soft_dark, RATE};
use wreckordbox_intensity::{measure_mono, Analyser, Features, Intensity};

fn measure(samples: &[f32]) -> Intensity {
    measure_mono(RATE, samples, &[]).unwrap()
}

/// The time of the curve's `point`th value, in seconds.
fn time_of(intensity: &Intensity, point: usize) -> f64 {
    intensity.curve.offset_seconds + point as f64 * intensity.curve.step_seconds
}

fn median(values: &[f64]) -> f64 {
    let mut ordered = values.to_vec();
    ordered.sort_by(f64::total_cmp);
    ordered[ordered.len() / 2]
}

#[test]
fn a_track_quiet_in_its_first_half_and_full_in_its_second_is_low_then_high_and_summed_up_by_the_full_half(
) {
    let full = hard_bright(40.0, 128.0, 1.0);
    let quiet: Vec<f32> = soft_dark(40.0, 128.0);
    let intensity = measure(&joined(&[quiet, full.clone()]));

    let curve = &intensity.curve.intensity;
    assert_eq!(curve.len(), 80, "one point a second");
    assert!(curve.iter().all(|v| (0.0..=1.0).contains(v)), "{curve:?}");
    // Clear of the change (each point hears three seconds), every full
    // point is far above every quiet one.
    let highest_quiet = curve[..38].iter().copied().fold(0.0, f64::max);
    let lowest_full = curve[42..].iter().copied().fold(1.0, f64::min);
    assert!(lowest_full - highest_quiet > 0.4, "{curve:?}");
    assert!(time_of(&intensity, 42) == 42.0);

    // The summary is the track at its hardest: near the level of the full
    // half, not the average of the two.
    let full_level = median(&curve[42..]);
    let summary = intensity.summary;
    assert!(
        (summary.intensity - full_level).abs() < 0.05,
        "{summary:?} {full_level}"
    );
    assert!(summary.mean < summary.intensity - 0.2, "{summary:?}");
    assert!(summary.low < 0.2, "{summary:?}");
    assert!(summary.low <= summary.mean && summary.mean <= summary.intensity);
}

#[test]
fn a_hard_bright_fast_loop_measures_well_above_a_soft_slow_dark_one() {
    let hard = measure_mono(RATE, &hard_bright(30.0, 140.0, 1.0), &bars_at(140.0, 30.0)).unwrap();
    let soft = measure_mono(RATE, &soft_dark(30.0, 100.0), &bars_at(100.0, 30.0)).unwrap();
    assert!(hard.summary.intensity > 0.7, "{:?}", hard.summary);
    assert!(soft.summary.intensity < 0.2, "{:?}", soft.summary);
    // Each feature says so by itself, in its own unit.
    let (h, s) = (hard.summary.features, soft.summary.features);
    assert!(h.loudness > s.loudness + 6.0, "{h:?} {s:?}");
    assert!(h.kick > s.kick, "{h:?} {s:?}");
    assert!(h.attack > s.attack * 2.0, "{h:?} {s:?}");
    assert!(h.bright > s.bright * 2.0, "{h:?} {s:?}");
}

#[test]
fn a_louder_master_measures_higher_by_about_four_hundredths_a_decibel_and_only_its_loudness_changes(
) {
    // Three decibels either side of the same loop.
    let at = |db: f32| measure(&hard_bright(20.0, 126.0, 0.8 * 10_f32.powf(db / 20.0)));
    let (down, base, up) = (at(-3.0), at(0.0), at(3.0));
    let per_db = (up.summary.intensity - down.summary.intensity) / 6.0;
    assert!(
        (0.03..=0.055).contains(&per_db),
        "{per_db}: {:?} {:?} {:?}",
        down.summary,
        base.summary,
        up.summary
    );
    let rise = up.summary.features.loudness - down.summary.features.loudness;
    assert!((rise - 6.0).abs() < 0.1, "{rise}");
    // The master's level is taken out of the flux: the same things strike
    // as hard.
    for (a, b) in [
        (up.summary.features.kick, down.summary.features.kick),
        (up.summary.features.attack, down.summary.features.attack),
        (up.summary.features.bright, down.summary.features.bright),
    ] {
        assert!((a - b).abs() < 0.01 * a.max(1.0), "{a} {b}");
    }
}

#[test]
fn the_tempo_term_follows_the_beat_grid() {
    let audio = hard_bright(30.0, 128.0, 0.5);
    let with = |bpm: f64| measure_mono(RATE, &audio, &bars_at(bpm, 30.0)).unwrap();
    let none = measure(&audio);
    assert_eq!(none.summary.tempo_bpm, None);
    // At the centre the term is nothing: as with no grid.
    let centre = with(128.0);
    assert_eq!(centre.summary.tempo_bpm, Some(128.0));
    assert_eq!(centre.curve, none.curve);
    assert_eq!(centre.summary.intensity, none.summary.intensity);
    // Faster is harder, slower is softer, by the weight and the squash.
    let (fast, slow) = (with(140.0), with(116.0));
    assert!(fast.summary.intensity > centre.summary.intensity + 0.02);
    assert!(slow.summary.intensity < centre.summary.intensity - 0.02);
    // A grid written in half time counts at twice its tempo.
    let half = with(70.0);
    assert_eq!(half.summary.tempo_bpm, Some(70.0));
    assert_eq!(half.curve, fast.curve);
    // The term stops at two spreads.
    assert_eq!(with(152.0).curve, with(175.0).curve);
    // The audio's features are the same whatever the grid.
    assert_eq!(fast.curve.features, slow.curve.features);
    assert_eq!(
        wreckordbox_intensity::tempo_term(Some(140.0), &fast.method.tempo),
        1.0
    );
    assert_eq!(
        wreckordbox_intensity::tempo_term(Some(80.0), &fast.method.tempo),
        2.0
    );
    assert_eq!(
        wreckordbox_intensity::tempo_term(None, &fast.method.tempo),
        0.0
    );
}

#[test]
fn the_same_audio_measures_the_same_every_time_and_however_it_is_cut_up() {
    let audio = joined(&[quiet_sparse(4.0), loud_busy(5.0)]);
    let whole = measure(&audio);
    assert_eq!(
        serde_json::to_string(&whole).unwrap(),
        serde_json::to_string(&measure(&audio)).unwrap()
    );
    let mut analyser = Analyser::new(RATE);
    for piece in audio.chunks(1_152) {
        analyser.weigh_mono(piece);
    }
    for piece in audio.chunks(977) {
        analyser.spectra(piece);
    }
    let pieces = analyser.finish(&[]).unwrap();
    assert_eq!(
        serde_json::to_string(&whole).unwrap(),
        serde_json::to_string(&pieces).unwrap()
    );
}

#[test]
fn a_second_pass_of_another_length_is_refused() {
    let audio = loud_busy(3.0);
    let mut analyser = Analyser::new(RATE);
    analyser.weigh_mono(&audio);
    analyser.spectra(&audio[..audio.len() - 10]);
    assert!(analyser.finish(&[]).is_err());
}

#[test]
fn a_beat_grid_gives_one_point_per_bar_and_no_grid_gives_only_the_time_curve() {
    let audio = joined(&[soft_dark(7.5, 128.0), hard_bright(7.5, 128.0, 1.0)]);
    let without = measure(&audio);
    assert!(without.bars.is_none());
    assert_eq!(without.curve.intensity.len(), 15);

    // 128 BPM: a bar is 1.875 s. The grid runs on past the audio's end.
    let starts: Vec<f64> = (0..10).map(|bar| f64::from(bar) * 1.875).collect();
    let with = measure_mono(RATE, &audio, &starts).unwrap();
    let bars = with.bars.as_ref().unwrap();
    assert_eq!(
        bars.starts_seconds,
        starts[..8].to_vec(),
        "the bars that begin inside the audio"
    );
    assert_eq!(bars.end_seconds, 15.0);
    assert_eq!(bars.intensity.len(), 8);
    assert_eq!(bars.features.loudness.len(), 8);
    // The change is on a bar line: four quiet bars, four loud ones.
    let highest_quiet = bars.intensity[..4].iter().copied().fold(0.0, f64::max);
    let lowest_loud = bars.intensity[4..].iter().copied().fold(1.0, f64::min);
    assert!(lowest_loud - highest_quiet > 0.3, "{:?}", bars.intensity);
    // At 128 BPM the tempo term is nothing: the time curve is what it was.
    assert_eq!(with.curve, without.curve);
}

#[test]
fn the_stored_features_and_the_recorded_weights_give_back_the_stored_curves() {
    let audio = joined(&[quiet_sparse(3.0), hard_bright(6.0, 136.0, 0.7)]);
    let intensity = measure_mono(RATE, &audio, &bars_at(136.0, 9.0)).unwrap();
    let method = &intensity.method;
    assert_eq!(method.version, 3);
    assert_eq!(method.version, wreckordbox_intensity::METHOD_VERSION);
    assert_eq!(
        method.features,
        ["loudness", "kick", "attack", "bright", "tempo"]
    );
    let w = method.weights;
    assert_eq!(
        (w.loudness, w.kick, w.attack, w.bright, w.tempo),
        (0.30, 0.15, 0.30, 0.15, 0.10)
    );
    let again = |features: &Features<Vec<f64>>, point: usize| {
        wreckordbox_intensity::combine(
            &Features {
                loudness: features.loudness[point],
                kick: features.kick[point],
                attack: features.attack[point],
                bright: features.bright[point],
            },
            intensity.summary.tempo_bpm,
            &method.weights,
            &method.scales,
            &method.tempo,
        )
    };
    let curve = &intensity.curve;
    for point in 0..curve.intensity.len() {
        assert!(
            (again(&curve.features, point) - curve.intensity[point]).abs() < 1e-4,
            "point {point}"
        );
    }
    let bars = intensity.bars.as_ref().unwrap();
    for bar in 0..bars.intensity.len() {
        assert!(
            (again(&bars.features, bar) - bars.intensity[bar]).abs() < 1e-4,
            "bar {bar}"
        );
    }
}

#[test]
fn the_formula_is_the_one_written_down() {
    // Every term at its centre: the squash of nothing.
    let centre = Features {
        loudness: -7.0,
        kick: 20.2,
        attack: 22.6,
        bright: 19.5,
    };
    let method = wreckordbox_intensity::Method::current();
    let of = |features: &Features<f64>, bpm: Option<f64>| {
        wreckordbox_intensity::combine(
            features,
            bpm,
            &method.weights,
            &method.scales,
            &method.tempo,
        )
    };
    let expected = 1.0 / (1.0 + (-0.3_f64 / 0.55).exp());
    assert!((of(&centre, Some(128.0)) - expected).abs() < 1e-12);
    // One spread up in everything, tempo included, is a sum of 1.
    let up = Features {
        loudness: -4.5,
        kick: 24.1,
        attack: 25.0,
        bright: 23.0,
    };
    let expected = 1.0 / (1.0 + (-1.3_f64 / 0.55).exp());
    assert!((of(&up, Some(140.0)) - expected).abs() < 1e-9);
    // Terms stop at four spreads under and two over.
    let floor = Features {
        loudness: -100.0,
        kick: 0.0,
        attack: 0.0,
        bright: 0.0,
    };
    let expected = 1.0 / (1.0 + (-(-0.9 * 4.0 + 0.3_f64) / 0.55).exp());
    assert!((of(&floor, None) - expected).abs() < 1e-12);
}

#[test]
fn silence_measures_next_to_nothing() {
    let intensity = measure(&vec![0.0; RATE as usize * 3]);
    assert!(
        intensity.summary.intensity < 0.01,
        "{:?}",
        intensity.summary
    );
    assert_eq!(intensity.curve.intensity.len(), 3);
    assert!(intensity.curve.intensity.iter().all(|v| *v < 0.01));
    assert_eq!(intensity.summary.loudness_integrated_lufs, -100.0);
}
