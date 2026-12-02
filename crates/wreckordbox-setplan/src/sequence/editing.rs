use super::{
    day_number, lacks, left_out_message, Blocker, Candidate, Limits, Plan, Recipe, Scorer, BEAM,
};

/// Scores an existing order, including the DJ's deliberate departures from the Recipe.
#[must_use]
pub fn rescore(recipe: &Recipe, tracks: &[Candidate], recency_as_of: Option<String>) -> Plan {
    let mut positioned = recipe.clone();
    positioned.tracks = tracks.len();
    let scorer = Scorer {
        recipe: &positioned,
        as_of: recency_as_of.as_deref().and_then(day_number),
        as_of_text: recency_as_of.clone().unwrap_or_default(),
    };
    let pool: Vec<_> = tracks.iter().collect();
    let order: Vec<_> = (0..tracks.len()).collect();
    let mut plan = scorer.write(&order, &pool, pool.len(), Vec::new(), recency_as_of);
    if let Some(target) = recipe.length_seconds {
        if tracks.last().is_none_or(|last| {
            (plan.running_seconds - f64::from(target)).abs()
                > f64::from(last.duration_seconds) / 2.0
        }) {
            plan.violations.push(format!(
                "Recipe length is {target}s; draft runs for {}s",
                plan.running_seconds
            ));
        }
    } else if recipe.tracks != tracks.len() {
        plan.violations.push(format!(
            "Recipe asks for {} tracks; the draft holds {}",
            recipe.tracks,
            tracks.len()
        ));
    }
    plan.violations
        .extend(super::placement::violations(recipe, tracks));
    let limits = Limits::of(recipe);
    for (i, track) in tracks.iter().enumerate() {
        if let Some(s)=recipe.section.iter().find(|s|s.covers(positioned.at(i)) && !s.members.contains(&track.id)) {
            plan.violations.push(format!("Position {} ({}): outside section {:?}",i+1,track.id,s.name));
        }
        let missing = lacks(recipe, track);
        if !missing.is_empty() {
            plan.violations.push(format!(
                "Position {}: {}",
                i + 1,
                left_out_message(recipe, track, &missing)
            ));
        }
        let broken = if i > 0 {
            scorer.broken(&tracks[i - 1], track, i, limits)
        } else if !scorer.required_here(track, i) {
            vec![Blocker::Situations]
        } else {
            Vec::new()
        };
        for limit in broken {
            plan.violations.push(format!(
                "Position {} ({}): {}",
                i + 1,
                track.id,
                scorer.name(limit)
            ));
        }
    }
    plan
}

/// Orders the interior of an inclusive span using the same beam width, positions,
/// transition scores and limits as a build. The two endpoint tracks are held.
/// Fewer broken limits win before score, so the DJ can iterate on an imperfect draft.
///
/// # Errors
/// The span is outside the given order.
pub fn resequence(
    recipe: &Recipe,
    tracks: &[Candidate],
    start: usize,
    end: usize,
    as_of: Option<&str>,
) -> Result<Vec<String>, String> {
    if start > end || end >= tracks.len() {
        return Err("the span must lie within the draft".into());
    }
    let mut positioned = recipe.clone();
    positioned.tracks = tracks.len();
    let scorer = Scorer {
        recipe: &positioned,
        as_of: as_of.and_then(day_number),
        as_of_text: as_of.unwrap_or_default().into(),
    };
    let limits = Limits::of(recipe);
    let mut beam = vec![(0usize, 0.0, vec![start])];
    for position in start + 1..=end {
        let mut next = Vec::new();
        for (broken, score, order) in beam {
            let last = &tracks[*order.last().unwrap_or(&start)];
            for (i, candidate) in tracks.iter().enumerate().take(end + 1).skip(start + 1) {
                if (position == end) != (i == end) || order.contains(&i) {
                    continue;
                }
                let violations = scorer.broken(last, candidate, position, limits).len()
                    + usize::from(recipe.section.iter().any(|s|s.covers(positioned.at(position)) && !s.members.contains(&candidate.id)))
                    + recipe.pin.iter().filter(|p|p.slot(tracks.len()).is_some_and(|slot|(slot==position+1)!=(candidate.id==p.track))).count();
                let gain: f64 = scorer
                    .transition(last, candidate, position)
                    .iter()
                    .map(|c| c.score)
                    .sum();
                let mut extended = order.clone();
                extended.push(i);
                next.push((broken + violations, score + gain, extended));
            }
        }
        next.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.total_cmp(&a.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        next.truncate(BEAM);
        beam = next;
    }
    let mut ids: Vec<_> = tracks.iter().map(|t| t.id.clone()).collect();
    if let Some((_, _, best)) = beam.first() {
        for (id, &i) in ids[start..=end].iter_mut().zip(best) {
            id.clone_from(&tracks[i].id);
        }
    }
    Ok(ids)
}
