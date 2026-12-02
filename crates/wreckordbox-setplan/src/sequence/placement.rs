use super::{Candidate, Recipe};
use crate::clock::timeline;

pub(super) fn pin_names(recipe: &Recipe) -> String {
    recipe
        .pin
        .iter()
        .map(|p| p.track.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn timed(recipe: &Recipe) -> bool {
    recipe.pin.iter().any(|p| p.clock.is_some())
}

pub(super) fn allows(recipe: &Recipe, pool: &[&Candidate], prefix: &[usize], index: usize) -> bool {
    let pos = prefix.len() + 1;
    let here = pool[index];
    for p in &recipe.pin {
        if p.slot(recipe.tracks)
            .is_some_and(|s| (s == pos) != (here.id == p.track))
        {
            return false;
        }
    }
    if !timed(recipe) {
        return true;
    }
    let durations: Vec<_> = prefix
        .iter()
        .chain(std::iter::once(&index))
        .map(|&i| pool[i].duration_seconds)
        .collect();
    if durations.contains(&0) {
        return false;
    }
    let clock = timeline(&durations, &[], 30);
    for p in &recipe.pin {
        let Some(target) = p.seconds().map(f64::from) else {
            continue;
        };
        let already = prefix.iter().any(|&i| pool[i].id == p.track);
        if pos >= 2 {
            let midpoint = (clock.starts[pos - 2] + clock.starts[pos - 1]) / 2.0;
            if (target < midpoint && !already) || (target >= midpoint && already) {
                return false;
            }
        }
        if pos == recipe.tracks && ((!already && here.id != p.track) || target >= clock.total) {
            return false;
        }
    }
    true
}

pub(super) fn violations(recipe: &Recipe, tracks: &[Candidate]) -> Vec<String> {
    let durations: Vec<_> = tracks.iter().map(|t| t.duration_seconds).collect();
    let clock = timeline(&durations, &[], 30);
    recipe
        .pin
        .iter()
        .filter_map(|p| {
            let slot = p.slot(tracks.len()).or_else(|| {
                let target = f64::from(p.seconds()?);
                if target >= clock.total {
                    return None;
                }
                clock
                    .starts
                    .iter()
                    .enumerate()
                    .min_by(|(i, a), (j, b)| {
                        (**a - target)
                            .abs()
                            .total_cmp(&(**b - target).abs())
                            .then(j.cmp(i))
                    })
                    .map(|(i, _)| i + 1)
            });
            if slot
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| tracks.get(i))
                .is_some_and(|t| t.id == p.track)
            {
                None
            } else {
                Some(format!(
                    "pin {} needs {}",
                    p.track,
                    slot.map_or_else(
                        || "a clock time inside the set".into(),
                        |n| format!("position {n}")
                    )
                ))
            }
        })
        .collect()
}
