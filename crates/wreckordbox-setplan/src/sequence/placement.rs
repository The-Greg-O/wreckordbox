use super::{plan_with, Blocker, Candidate, Plan, Recipe, Unsatisfiable, BEAM};

/// Try track counts in order of their estimated fit. A successful search
/// always checks the actual track durations before accepting its last track.
pub(super) fn by_length(
    recipe: &Recipe,
    pool: &[Candidate],
    length: u32,
) -> Result<Plan, Box<Unsatisfiable>> {
    let known: Vec<_> = pool.iter().filter(|t| t.duration_seconds > 0).collect();
    let maximum = known
        .len()
        .min(usize::try_from(crate::recipe::MOST_TRACKS).unwrap_or(200));
    let mean = known
        .iter()
        .map(|t| f64::from(t.duration_seconds))
        .sum::<f64>()
        / f64::from(u32::try_from(known.len().max(1)).unwrap_or(u32::MAX));
    let overlap = f64::from(recipe.overlap_seconds).min((mean * 0.45).floor());
    let longest = known.iter().map(|t| t.duration_seconds).max().unwrap_or(0);
    let shortest = known.iter().map(|t| t.duration_seconds).min().unwrap_or(0);
    let mut counts: Vec<_> = (1..=maximum)
        .filter(|&n| {
            let count = u64::try_from(n).unwrap_or(0);
            count * u64::from(longest) + u64::from(longest) / 2 >= u64::from(length)
                && count
                    * u64::from(
                        shortest.saturating_sub(recipe.overlap_seconds.min(shortest * 45 / 100)),
                    )
                    <= u64::from(length) + u64::from(longest) / 2
                && recipe
                    .pin
                    .iter()
                    .all(|p| p.position.is_none_or(|pos| pos <= n))
                && recipe.pin.len() <= n
        })
        .collect();
    counts.sort_by(|&a, &b| {
        let delta = |n: usize| {
            (f64::from(u32::try_from(n).unwrap_or(0)) * (mean - overlap) + overlap
                - f64::from(length))
            .abs()
        };
        delta(a).total_cmp(&delta(b))
    });
    let mut last_error = None;
    for n in counts {
        let mut sized = recipe.clone();
        sized.tracks = n;
        match plan_with(&sized, pool, BEAM) {
            Ok(plan) => return Ok(plan),
            Err(why) => last_error = Some(why),
        }
    }
    let mut why = last_error.unwrap_or_else(|| {
        Box::new(Unsatisfiable {
            criterion: Blocker::Tracks,
            in_the_way: Vec::new(),
            message: format!("{} tracks with known durations", known.len()),
            position: None,
            rejected: Vec::new(),
            search_exhausted: false,
            pool: pool.len(),
            usable: known.len(),
            left_out: Vec::new(),
        })
    });
    why.message = format!(
        "No order found within half its last track of the requested length ({length} seconds). {}",
        why.message
    );
    Err(why)
}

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
    recipe.length_seconds.is_some() || recipe.pin.iter().any(|p| p.clock.is_some())
}

pub(super) fn allows(recipe: &Recipe, pool: &[&Candidate], prefix: &[usize], index: usize) -> bool {
    let pos = prefix.len() + 1;
    let here = pool[index];
    if recipe.section.iter().any(|s|s.covers(recipe.at(pos-1)) && !s.members.contains(&here.id)) {return false;}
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
    let clock = timeline(&durations, &[], recipe.overlap_seconds);
    if let Some(target) = recipe.length_seconds.map(f64::from) {
        let half = f64::from(here.duration_seconds) / 2.0;
        if (pos == recipe.tracks && (clock.total - target).abs() > half)
            || (pos < recipe.tracks && *clock.starts.last().unwrap_or(&0.0) > target)
        {
            return false;
        }
    }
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
    let clock = timeline(&durations, &[], recipe.overlap_seconds);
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
