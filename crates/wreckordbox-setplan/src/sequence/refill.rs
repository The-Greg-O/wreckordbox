//! Bringing other tracks into a draft: [`refill`] fills a span afresh from
//! the pool, and [`suggest`] ranks the pool's replacements for one position
//! with what each does to its two transitions and to the Recipe's limits.
//! Both score exactly as a build does and are deterministic.
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    day_number, lacks, rescore_with_mixes, Blocker, Candidate, Limits, Plan, Recipe, Scorer, BEAM,
};

fn scorer<'a>(positioned: &'a Recipe, as_of: Option<&str>) -> Scorer<'a> {
    Scorer {
        recipe: positioned,
        as_of: as_of.and_then(day_number),
        as_of_text: as_of.unwrap_or_default().into(),
    }
}

fn sum(criteria: &[super::Contribution]) -> f64 {
    criteria.iter().map(|c| c.score).sum()
}

/// What a refill did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refill {
    /// Every track identifier, in the new order.
    pub order: Vec<String>,
    /// The tracks that left the span, in their old order.
    pub left: Vec<String>,
    /// The tracks that came in, in their new order.
    pub joined: Vec<String>,
}

/// Fills the positions `start..=end` (from 0) afresh from `pool`.
///
/// The tracks in the span leave and do not come back in the same refill,
/// except a pinned track, which stays where it is. Each position takes a
/// usable track of the pool that is not elsewhere in the draft; the tracks
/// on either side of the span are held, and the transitions into and out of
/// the span are scored and checked like the ones inside it. Fewer broken
/// limits, sections and pins win before score, as in a resequence.
///
/// # Errors
/// The span is outside the order, or the pool has too few other usable
/// tracks to fill it; the message says how many.
pub fn refill(
    recipe: &Recipe,
    tracks: &[Candidate],
    pool: &[Candidate],
    start: usize,
    end: usize,
    as_of: Option<&str>,
    mixes: &[Value],
) -> Result<Refill, String> {
    let target = recipe.length_seconds.map(f64::from);
    refill_span(recipe, tracks, pool, start..=end, as_of, mixes, target)
}

/// Refill a span, optionally choosing its size for the requested Running time.
/// Without a target the old number of positions is held.
///
/// # Errors
/// Returns the same span and pool errors as [`refill`], or a time-fit error.
pub fn refill_span(
    recipe: &Recipe,
    tracks: &[Candidate],
    pool: &[Candidate],
    span: std::ops::RangeInclusive<usize>,
    as_of: Option<&str>,
    mixes: &[Value],
    target: Option<f64>,
) -> Result<Refill, String> {
    let (start, end) = span.into_inner();
    if start > end || end >= tracks.len() {
        return Err("the span must lie within the draft".into());
    }

    let pinned: BTreeSet<&str> = recipe.pin.iter().map(|p| p.track.as_str()).collect();
    let in_draft: BTreeSet<&str> = tracks.iter().map(|t| t.id.as_str()).collect();
    // A pinned track inside the span keeps its position.
    let fixed = |position: usize| position <= end && pinned.contains(tracks[position].id.as_str());
    let open = (start..=end).filter(|&p| !fixed(p)).count();
    let mut seen = BTreeSet::new();
    let eligible: Vec<&Candidate> = pool
        .iter()
        .filter(|c| {
            !in_draft.contains(c.id.as_str())
                && !pinned.contains(c.id.as_str())
                && (target.is_none() || c.duration_seconds > 0)
                && lacks(recipe, c).is_empty()
                && seen.insert(c.id.as_str())
        })
        .collect();
    if open > 0 && (eligible.is_empty() || (target.is_none() && eligible.len() < open)) {
        return Err(format!(
            "the span has {open} {} to fill and the draft's pool has {} other usable {}: every other track of the pool is already in the draft or lacks what the Recipe needs. Name a wider pool, or use replace with a track of your choosing",
            if open == 1 { "position" } else { "positions" },
            eligible.len(),
            if eligible.len() == 1 { "track" } else { "tracks" },
        ));
    }
    let original = end - start + 1;
    let mut sizes = vec![original];
    if let Some(goal) = target.filter(|_| open > 0) {
        let minimum = (start..=end)
            .rfind(|&p| fixed(p))
            .map_or(1, |p| p - start + 1);
        let maximum = (eligible.len() + original - open).min(
            usize::try_from(crate::recipe::MOST_TRACKS)
                .unwrap_or(200)
                .saturating_sub(tracks.len() - original),
        );
        sizes = (minimum..=maximum).collect();
        let baseline = rescore_with_mixes(recipe, tracks, as_of.map(str::to_owned), mixes);
        let mean = eligible
            .iter()
            .map(|c| f64::from(c.duration_seconds))
            .sum::<f64>()
            / f64::from(u32::try_from(eligible.len()).unwrap_or(u32::MAX));
        let contribution = |seconds: f64| {
            seconds - f64::from(recipe.overlap_seconds).min((seconds * 0.45).floor())
        };
        let held = baseline.running_seconds
            - (start..=end)
                .filter(|&i| !fixed(i))
                .map(|i| contribution(f64::from(tracks[i].duration_seconds)))
                .sum::<f64>();
        let estimate = |size: usize| {
            (held
                + f64::from(u32::try_from(size - (original - open)).unwrap_or(0))
                    * contribution(mean)
                - goal)
                .abs()
        };
        sizes.sort_by(|a, b| estimate(*a).total_cmp(&estimate(*b)));
    }
    for size in sizes {
        let mut positioned = recipe.clone();
        positioned.tracks = tracks.len() - original + size;
        let scorer = scorer(&positioned, as_of);
        let limits = Limits::of(recipe);
        // (broken, score, the choice for each position so far: an index into
        // `eligible`, or `None` for a pinned track that stays).
        let mut beam: Vec<(usize, f64, Vec<Option<usize>>)> = vec![(0, 0.0, Vec::new())];
        for position in start..start + size {
            let mut next = Vec::new();
            for (broken, score, chosen) in &beam {
                let before: Option<&Candidate> = match chosen.last() {
                    Some(Some(i)) => Some(eligible[*i]),
                    Some(None) => Some(&tracks[position - 1]),
                    None => position.checked_sub(1).map(|p| &tracks[p]),
                };
                let choices: Vec<Option<usize>> = if fixed(position) {
                    vec![None]
                } else {
                    (0..eligible.len())
                        .filter(|i| !chosen.contains(&Some(*i)))
                        .map(Some)
                        .collect()
                };
                for choice in choices {
                    let here = choice.map_or_else(|| &tracks[position], |i| eligible[i]);
                    let mut violations = match before {
                        Some(before) => scorer.broken(before, here, position, limits).len(),
                        None => usize::from(limits.situations && !scorer.required_here(here, 0)),
                    };
                    violations += usize::from(recipe.section.iter().any(|s| {
                        s.covers(positioned.at(position)) && !s.members.contains(&here.id)
                    }));
                    let mut gain = match before {
                        Some(before) => sum(&scorer.transition(before, here, position)),
                        None => sum(&scorer.at_position(here, 0, None)),
                    };
                    if position + 1 == start + size {
                        if let Some(after) = tracks.get(end + 1) {
                            violations += scorer.broken(here, after, position + 1, limits).len();
                            gain += sum(&scorer.transition(here, after, position + 1));
                        }
                    }
                    let mut extended = chosen.clone();
                    extended.push(choice);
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
        // The clock, the length and the pins depend on the whole order: the
        // surviving fills are compared as whole drafts.
        let mut best: Option<(usize, f64, f64, Vec<Candidate>)> = None;
        for (_, _, chosen) in beam {
            let fill = chosen.iter().enumerate().map(|(offset, choice)| {
                choice.map_or_else(|| tracks[start + offset].clone(), |i| eligible[i].clone())
            });
            let candidate: Vec<_> = tracks[..start]
                .iter()
                .cloned()
                .chain(fill)
                .chain(tracks[end + 1..].iter().cloned())
                .collect();
            let proposal = rescore_with_mixes(recipe, &candidate, as_of.map(str::to_owned), mixes);
            let error = target.map_or(0.0, |goal| (proposal.running_seconds - goal).abs());
            if error > f64::from(candidate[start + size - 1].duration_seconds) / 2.0 {
                continue;
            }
            let rank = (proposal.problems.count, error, -proposal.score);
            if best.as_ref().is_none_or(|b| rank < (b.0, b.1, b.2)) {
                best = Some((rank.0, rank.1, rank.2, candidate));
            }
        }
        if let Some((_, _, _, filled)) = best {
            return Ok(refill_result(tracks, filled, start..=end, size, &pinned));
        }
    }
    Err(
        "no fill was found within half the final replacement track of the requested end time"
            .into(),
    )
}

fn refill_result(
    tracks: &[Candidate],
    filled: Vec<Candidate>,
    span: std::ops::RangeInclusive<usize>,
    size: usize,
    pinned: &BTreeSet<&str>,
) -> Refill {
    let start = *span.start();
    let unpinned = |c: &&Candidate| !pinned.contains(c.id.as_str());
    Refill {
        left: tracks[span]
            .iter()
            .filter(unpinned)
            .map(|c| c.id.clone())
            .collect(),
        joined: filled[start..start + size]
            .iter()
            .filter(unpinned)
            .map(|c| c.id.clone())
            .collect(),
        order: filled.into_iter().map(|c| c.id).collect(),
    }
}

/// One of a position's two transitions with a given track in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transit {
    /// The other track of the transition.
    pub track: String,
    pub title: String,
    pub score: f64,
    /// `key: 8A to 9A, +1, a fifth up`, one per criterion.
    pub reasons: Vec<String>,
    /// Why Set view would flag the hand-over; empty when it would not.
    pub rough: Vec<String>,
    /// The hard limits this transition breaks, by name; empty when none.
    pub breaks: Vec<String>,
}

/// A track for a position, with what it does there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_seconds: u32,
    pub bpm: Option<f64>,
    pub key: String,
    pub intensity: Option<f64>,
    pub energy: Option<u8>,
    /// The sum of its two transitions (at position 1: the opening and the
    /// one transition).
    pub score: f64,
    /// The whole draft's score with this track in the position, and the
    /// change from the draft as it is.
    pub plan_score: f64,
    pub plan_score_change: f64,
    /// From the track before; `None` at position 1.
    pub from_previous: Option<Transit>,
    /// Into the track after; `None` at the last position.
    pub to_next: Option<Transit>,
    /// How many problems the draft would have, the ones this track would
    /// add, and the ones it would clear (the plan's `problems` sentences).
    pub problem_count: usize,
    pub new_problems: Vec<String>,
    pub cleared_problems: Vec<String>,
    /// It adds no problem: no limit, section, pin or length is broken that
    /// is not broken already.
    pub fits: bool,
}

/// What [`suggest`] answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestions {
    /// From 1.
    pub position: usize,
    /// The track in the position now, measured the same way.
    pub current: Suggestion,
    /// The best replacements, best first: fewest problems, then score.
    pub suggestions: Vec<Suggestion>,
    /// How many tracks of the pool were weighed (usable, not in the draft).
    pub considered: usize,
}

fn transit(
    scorer: &Scorer<'_>,
    limits: Limits,
    plan: &Plan,
    tracks: &[Candidate],
    transition: usize,
    other: usize,
) -> Option<Transit> {
    let t = plan.transitions.get(transition)?;
    let (a, b) = (&tracks[transition], &tracks[transition + 1]);
    Some(Transit {
        track: tracks[other].id.clone(),
        title: tracks[other].title.clone(),
        score: t.score,
        reasons: t
            .criteria
            .iter()
            .map(|c| {
                let name = serde_json::to_value(c.criterion)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default();
                format!("{name}: {}", c.reason)
            })
            .collect(),
        rough: t.rough.clone(),
        breaks: scorer
            .broken(a, b, transition + 1, limits)
            .into_iter()
            .map(|limit: Blocker| scorer.name(limit))
            .collect(),
    })
}

/// The best `count` tracks of `pool` for position `position` (from 0) of
/// the draft `tracks`.
///
/// # Errors
/// The position is outside the draft.
pub fn suggest(
    recipe: &Recipe,
    tracks: &[Candidate],
    pool: &[Candidate],
    position: usize,
    count: usize,
    as_of: Option<&str>,
    mixes: &[Value],
) -> Result<Suggestions, String> {
    if position >= tracks.len() {
        return Err(format!(
            "position {} is outside 1..{}",
            position + 1,
            tracks.len()
        ));
    }
    let mut positioned = recipe.clone();
    positioned.tracks = tracks.len();
    let scorer = scorer(&positioned, as_of);
    let limits = Limits::of(recipe);
    let baseline = rescore_with_mixes(recipe, tracks, as_of.map(str::to_owned), mixes);
    let measure = |with: &Candidate| -> Suggestion {
        let mut order = tracks.to_vec();
        order[position].clone_from(with);
        let plan = rescore_with_mixes(recipe, &order, as_of.map(str::to_owned), mixes);
        let from_previous = position
            .checked_sub(1)
            .and_then(|t| transit(&scorer, limits, &plan, &order, t, t));
        let to_next = transit(&scorer, limits, &plan, &order, position, position + 1);
        let local = if position == 0 {
            sum(&plan.opening)
        } else {
            from_previous.as_ref().map_or(0.0, |t| t.score)
        } + to_next.as_ref().map_or(0.0, |t| t.score);
        let new_problems: Vec<String> = plan
            .problems
            .sentences
            .iter()
            .filter(|s| !baseline.problems.sentences.contains(s))
            .cloned()
            .collect();
        Suggestion {
            id: with.id.clone(),
            title: with.title.clone(),
            artist: with.artist.clone(),
            duration_seconds: with.duration_seconds,
            bpm: with.bpm,
            key: with.key.map(|k| k.to_string()).unwrap_or_default(),
            intensity: with.intensity,
            energy: with.energy,
            score: super::round4(local),
            plan_score: plan.score,
            plan_score_change: super::round4(plan.score - baseline.score),
            from_previous,
            to_next,
            problem_count: plan.problems.count,
            cleared_problems: baseline
                .problems
                .sentences
                .iter()
                .filter(|s| !plan.problems.sentences.contains(s))
                .cloned()
                .collect(),
            fits: new_problems.is_empty(),
            new_problems,
        }
    };
    let in_draft: BTreeSet<&str> = tracks.iter().map(|t| t.id.as_str()).collect();
    let mut seen = BTreeSet::new();
    let usable: Vec<&Candidate> = pool
        .iter()
        .filter(|c| {
            !in_draft.contains(c.id.as_str())
                && lacks(recipe, c).is_empty()
                && seen.insert(c.id.as_str())
        })
        .collect();
    // First by the two transitions alone, cheaply; the best of those are
    // then measured as whole drafts, for the clock, the length and the pins.
    let mut ranked: Vec<(usize, f64, usize)> =
        usable
            .iter()
            .enumerate()
            .map(|(index, here)| {
                let mut broken =
                    usize::from(recipe.section.iter().any(|s| {
                        s.covers(positioned.at(position)) && !s.members.contains(&here.id)
                    }));
                let mut gain = 0.0;
                if let Some(before) = position.checked_sub(1).map(|p| &tracks[p]) {
                    broken += scorer.broken(before, here, position, limits).len();
                    gain += sum(&scorer.transition(before, here, position));
                } else {
                    broken += usize::from(limits.situations && !scorer.required_here(here, 0));
                    gain += sum(&scorer.at_position(here, 0, None));
                }
                if let Some(after) = tracks.get(position + 1) {
                    broken += scorer.broken(here, after, position + 1, limits).len();
                    gain += sum(&scorer.transition(here, after, position + 1));
                }
                (broken, gain, index)
            })
            .collect();
    ranked.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| b.1.total_cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    ranked.truncate((count * 4).max(24));
    let mut suggestions: Vec<Suggestion> = ranked
        .into_iter()
        .map(|(_, _, index)| measure(usable[index]))
        .collect();
    suggestions.sort_by(|a, b| {
        a.problem_count
            .cmp(&b.problem_count)
            .then_with(|| b.plan_score.total_cmp(&a.plan_score))
            .then_with(|| (a.id.len(), &a.id).cmp(&(b.id.len(), &b.id)))
    });
    suggestions.truncate(count);
    Ok(Suggestions {
        position: position + 1,
        current: measure(&tracks[position]),
        suggestions,
        considered: usable.len(),
    })
}
