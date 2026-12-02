//! Compare the Recipe to the tracks actually playing on the Running time clock.
use super::{level, pins::clock_words, Candidate, Plan, Recipe};

pub(super) fn note(plan: &mut Plan, recipe: &Recipe, pool: Option<&[&Candidate]>) {
    let Some(shape) = &recipe.intensity else {
        return;
    };
    if plan.tracks.is_empty() || plan.running_seconds <= 0.0 {
        return;
    }
    let duration = recipe
        .length_seconds
        .map_or(plan.running_seconds, f64::from);
    let clock = |s| clock_words(recipe.start_clock.as_deref(), s);
    let tolerance = shape.max_step.unwrap_or(0.10);
    // Sample the piecewise-linear shape at its knots and at track changes.
    let times = shape
        .shape
        .iter()
        .map(|p| p.at * duration)
        .chain(plan.tracks.iter().map(|t| t.start_seconds));
    let worst = times
        .filter(|&s| s >= 0.0 && s <= plan.running_seconds)
        .filter_map(|s| {
            let i = plan.tracks.iter().rposition(|t| t.start_seconds <= s)?;
            let target = shape.target((s / duration).min(1.0));
            let track = &plan.tracks[i];
            let (actual, energy) = super::intensity_level(recipe, track.intensity, track.energy)?;
            Some(((target - actual).abs(), s, target, actual, energy))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, s, target, actual, energy)) = worst.filter(|x| x.0 > tolerance + 1e-9) {
        let mut said = format!(
            "The shape asks for {target:.2} at {}, but the set is at {actual:.2} there",
            clock(s)
        );
        if energy.is_some() {
            said.push_str(" using Energy");
        }
        if let Some(pool) = pool {
            let matches = pool
                .iter()
                .filter_map(|c| level(recipe, c))
                .filter(|(v, _)| (v - target).abs() <= tolerance + 1e-9)
                .count();
            if matches == 0 {
                said.push_str(" (no usable track in the pool is within the target tolerance)");
            } else {
                use std::fmt::Write as _;
                let noun = if matches == 1 { "track" } else { "tracks" };
                let _ = write!(
                    said,
                    " ({matches} usable {noun} in the pool within the target tolerance)"
                );
            }
        }
        said.push('.');
        plan.problems.sentences.push(said);
    }
    // Only a distinct interior summit has a single requested peak time.
    if let Some(high) = shape
        .shape
        .iter()
        .max_by(|a, b| a.intensity.total_cmp(&b.intensity))
    {
        if high.at > 0.0
            && high.at < 1.0
            && shape
                .shape
                .iter()
                .filter(|p| p.intensity.total_cmp(&high.intensity).is_eq())
                .count()
                == 1
        {
            let asked = high.at * duration;
            let values: Vec<_> = plan
                .tracks
                .iter()
                .map(|c| super::intensity_level(recipe, c.intensity, c.energy).map(|p| p.0))
                .collect();
            if let Some(peak) = values.iter().flatten().copied().max_by(f64::total_cmp) {
                // Tied peak tracks cover their playing intervals. Pick the closest one.
                let nearest = values
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| **v == Some(peak))
                    .map(|(i, _)| {
                        let start = plan.tracks[i].start_seconds;
                        let end = plan
                            .tracks
                            .get(i + 1)
                            .map_or(plan.running_seconds, |t| t.start_seconds);
                        asked.clamp(start, end.max(start))
                    })
                    .min_by(|a, b| (a - asked).abs().total_cmp(&(b - asked).abs()));
                if let Some(s) = nearest.filter(|s| (s - asked).abs() > duration * 0.10) {
                    plan.problems.sentences.push(format!("The shape peaks at {}, but the nearest track at the set’s peak of {peak:.2} plays {} that time ({} away).", clock(asked), if s < asked { "before" } else { "after" }, super::pins::length_words(s-asked)));
                }
            }
        }
    }
    plan.problems.count = plan.problems.sentences.len();
}
