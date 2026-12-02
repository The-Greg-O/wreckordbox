use super::{
    day_number, lacks, left_out_message, pins, Blocker, Candidate, Criterion, Limits, Plan, Recipe,
    Scorer, BEAM,
};

/// Scores an existing order, including the DJ's deliberate departures from the Recipe.
#[must_use]
pub fn rescore(recipe: &Recipe, tracks: &[Candidate], recency_as_of: Option<String>) -> Plan {
    rescore_with_mixes(recipe, tracks, recency_as_of, &[])
}

/// Retains explicit mix points when the same two tracks still meet.
#[must_use]
pub fn rescore_with_mixes(
    recipe: &Recipe,
    tracks: &[Candidate],
    recency_as_of: Option<String>,
    previous: &[serde_json::Value],
) -> Plan {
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
    let mixes:Vec<_>=plan.transitions.iter_mut().map(|t|{
        let saved=previous.iter().find(|old|old["from_track"]==t.from_track && old["to_track"]==t.to_track);
        t.mix_out_seconds=saved.and_then(|s|s["mix_out_seconds"].as_f64());
        t.mix_in_seconds=saved.and_then(|s|s["mix_in_seconds"].as_f64());
        serde_json::json!({"mix_in_seconds":t.mix_in_seconds,"mix_out_seconds":t.mix_out_seconds})
    }).collect();
    let durations: Vec<_> = tracks.iter().map(|t| t.duration_seconds).collect();
    let clock = crate::clock::timeline(&durations, &mixes, recipe.overlap_seconds);
    for (track, &start) in plan.tracks.iter_mut().zip(&clock.starts) {
        track.start_seconds = start;
        track.wall_clock = crate::clock::wall_time(recipe.start_clock.as_deref(), start);
    }
    plan.running_seconds = clock.total;
    // Each finding twice: the terse violation, and the sentence for the DJ.
    if let Some(target) = recipe.length_seconds {
        if tracks.last().is_none_or(|last| {
            (plan.running_seconds - f64::from(target)).abs()
                > f64::from(last.duration_seconds) / 2.0
        }) {
            plan.violations.push(format!(
                "Recipe length is {target}s; draft runs for {}s",
                plan.running_seconds
            ));
            let off = plan.running_seconds - f64::from(target);
            plan.problems.sentences.push(format!(
                "The set runs {}; the Recipe asks for {} ({} {}).",
                pins::length_words(plan.running_seconds),
                pins::length_words(f64::from(target)),
                pins::length_words(off),
                if off < 0.0 { "short" } else { "long" }
            ));
        }
    } else if recipe.tracks != tracks.len() {
        let said = format!(
            "Recipe asks for {} tracks; the draft holds {}",
            recipe.tracks,
            tracks.len()
        );
        plan.problems.sentences.push(format!("The {said}."));
        plan.violations.push(said);
    }
    pins::note(&mut plan, recipe, &pool, &clock.starts);
    super::shape::note(&mut plan, recipe, &pool, None);
    let limits = Limits::of(recipe);
    for (i, track) in tracks.iter().enumerate() {
        if let Some(s) = recipe
            .section
            .iter()
            .find(|s| s.covers(positioned.at(i)) && !s.members.contains(&track.id))
        {
            plan.violations.push(format!(
                "Position {} ({}): outside section {:?}",
                i + 1,
                track.id,
                s.name
            ));
            plan.problems.sentences.push(format!(
                "Position {}, {:?}: not one of the tracks the section {:?} selects.",
                i + 1,
                track.title,
                s.name
            ));
        }
        let missing = lacks(recipe, track);
        if !missing.is_empty() {
            plan.violations.push(format!(
                "Position {}: {}",
                i + 1,
                left_out_message(recipe, track, &missing)
            ));
            plan.problems.sentences.push(format!(
                "Position {}, {:?}: has {}.",
                i + 1,
                track.title,
                missing
                    .iter()
                    .map(|lack| lack.words())
                    .collect::<Vec<_>>()
                    .join(" and ")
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
            let wanted = match limit {
                Blocker::KeyMoves | Blocker::KeyDetune => Some(Criterion::Key),
                Blocker::TempoChange => Some(Criterion::Tempo),
                _ => None,
            };
            let detail = i
                .checked_sub(1)
                .and_then(|t| plan.transitions.get(t))
                .and_then(|t| t.criteria.iter().find(|c| Some(c.criterion) == wanted))
                .map(|c| format!(": {}", c.reason))
                .or_else(|| {
                    let before = tracks.get(i.checked_sub(1)?)?.intensity?;
                    let here = track.intensity?;
                    (limit == Blocker::IntensityStep)
                        .then(|| format!(": Intensity {before:.2} to {here:.2}"))
                })
                .unwrap_or_default();
            plan.problems.sentences.push(if i > 0 {
                format!(
                    "{} \u{2192} {}, {:?} into {:?}: breaks {}{detail}.",
                    i,
                    i + 1,
                    tracks[i - 1].title,
                    track.title,
                    scorer.name(limit)
                )
            } else {
                format!(
                    "Position 1, {:?}: breaks {}.",
                    track.title,
                    scorer.name(limit)
                )
            });
        }
    }
    plan.problems.count = plan.problems.sentences.len();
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
                    + usize::from(recipe.section.iter().any(|s| {
                        s.covers(positioned.at(position)) && !s.members.contains(&candidate.id)
                    }))
                    + recipe
                        .pin
                        .iter()
                        .filter(|p| {
                            p.slot(tracks.len()).is_some_and(|slot| {
                                (slot == position + 1) != (candidate.id == p.track)
                            })
                        })
                        .count();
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
    // Clock pins and the requested length depend on the whole order. Compare the
    // surviving spans against the original so an iteration can keep a better draft.
    let baseline = rescore(recipe, tracks, as_of.map(str::to_owned));
    let mut best = (baseline.violations.len(), baseline.score);
    let mut ids: Vec<_> = tracks.iter().map(|t| t.id.clone()).collect();
    for (_, _, span) in beam {
        let mut candidate = tracks.to_vec();
        for (slot, &index) in candidate[start..=end].iter_mut().zip(&span) {
            slot.clone_from(&tracks[index]);
        }
        let proposal = rescore(recipe, &candidate, as_of.map(str::to_owned));
        let broken = proposal.violations.len();
        if broken < best.0 || (broken == best.0 && proposal.score > best.1) {
            best = (broken, proposal.score);
            for (id, i) in ids[start..=end].iter_mut().zip(span) {
                id.clone_from(&tracks[i].id);
            }
        }
    }
    Ok(ids)
}
