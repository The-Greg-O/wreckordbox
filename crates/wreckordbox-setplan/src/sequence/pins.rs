//! Pins and the clock: where each pin was asked and where it landed, said
//! in the DJ's terms; a build's last pass that brings a clock pin within thirty
//! seconds of its time; and putting pinned tracks back after an edit.
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{Candidate, Limits, Plan, Recipe, Scorer};

/// A clock pin further than this from its time is a problem, and said so.
pub const PIN_TOLERANCE_SECONDS: f64 = 30.0;

/// One pin of the Recipe: where it was asked, and where the track is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PinReport {
    pub track: String,
    pub title: String,
    /// Where it was asked, in words: `8:45 pm`, `1:45:00`, `position 3`.
    pub asked: String,
    /// The clock pin's time as seconds into the set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_seconds: Option<f64>,
    /// Where the track is now, from 1; `None` when it is not in the plan.
    pub position: Option<usize>,
    /// When the track starts, in the same words as `asked`.
    pub starts: Option<String>,
    pub start_seconds: Option<f64>,
    /// A clock pin's start minus its time: negative is early.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_seconds: Option<f64>,
    /// Off its place: a clock pin by more than thirty seconds, a position pin at
    /// all, or the track is not in the plan. Also among the plan's problems.
    pub off: bool,
    /// `Pin "Title": asked 8:45 pm, starts 8:42 pm (3 min early)`.
    pub sentence: String,
}

fn elapsed(seconds: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = seconds.max(0.0).floor() as u64;
    format!("{}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60)
}

/// A moment of the set as the DJ says it: the wall clock when the Recipe
/// has a start clock, else the time into the set.
#[must_use]
pub fn clock_words(start_clock: Option<&str>, seconds: f64) -> String {
    crate::clock::wall_time(start_clock, seconds).unwrap_or_else(|| elapsed(seconds))
}

/// `3 min early`, `40 s late`, `on time`.
fn off_words(off: f64) -> String {
    let size = off.abs().round();
    let way = if off < 0.0 { "early" } else { "late" };
    if size < 1.0 {
        "on time".to_owned()
    } else if size < 60.0 {
        format!("{size:.0} s {way}")
    } else {
        format!("{:.0} min {way}", (size / 60.0).round())
    }
}

/// A span of seconds as the DJ says it: `2 h 24 min`, `6 min`.
pub(super) fn length_words(seconds: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let minutes = (seconds.abs() / 60.0).round() as u64;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// Each pin's report against an order and its start times.
pub(super) fn report(recipe: &Recipe, tracks: &[&Candidate], starts: &[f64]) -> Vec<PinReport> {
    recipe
        .pin
        .iter()
        .map(|pin| {
            let at = tracks.iter().position(|t| t.id == pin.track);
            let title = at.map_or_else(|| pin.track.clone(), |i| tracks[i].title.clone());
            let start = at.and_then(|i| starts.get(i).copied());
            let clock = recipe.start_clock.as_deref();
            let (asked, asked_seconds, off_seconds, off, landed) =
                if let Some(target) = pin.seconds() {
                    let target = f64::from(target);
                    let off_by = start.map(|s| s - target);
                    (
                        clock_words(clock, target),
                        Some(target),
                        off_by,
                        off_by.is_none_or(|o| o.abs() > PIN_TOLERANCE_SECONDS),
                        start.zip(off_by).map(|(s, o)| {
                            format!("starts {} ({})", clock_words(clock, s), off_words(o))
                        }),
                    )
                } else {
                    let slot = pin.slot(tracks.len()).unwrap_or_default();
                    (
                        format!("position {slot}"),
                        None,
                        None,
                        at.is_none_or(|i| i + 1 != slot),
                        at.map(|i| format!("is at position {}", i + 1)),
                    )
                };
            let landed = landed.unwrap_or_else(|| "is not in the plan".to_owned());
            PinReport {
                sentence: format!("Pin {title:?}: asked {asked}, {landed}"),
                track: pin.track.clone(),
                title,
                asked,
                asked_seconds,
                position: at.map(|i| i + 1),
                starts: start.map(|s| clock_words(clock, s)),
                start_seconds: start,
                off_seconds,
                off,
            }
        })
        .collect()
}

/// Writes the pins' reports into the plan; a pin off its place is also a
/// violation and a problem, in the same sentence.
pub(super) fn note(plan: &mut Plan, recipe: &Recipe, tracks: &[&Candidate], starts: &[f64]) {
    plan.pins = report(recipe, tracks, starts);
    for pin in plan.pins.iter().filter(|p| p.off) {
        plan.violations.push(pin.sentence.clone());
        plan.problems.sentences.push(pin.sentence.clone());
    }
    plan.problems.count = plan.problems.sentences.len();
}

/// A found order as a plan: its clock pins settled, and every pin reported.
pub(super) fn built(
    scorer: &Scorer<'_>,
    usable: &[&Candidate],
    limits: Limits,
    order: Vec<usize>,
    (pool_size, left_out, as_of): (usize, Vec<super::LeftOut>, Option<String>),
) -> Plan {
    let order = settle(scorer, usable, limits, order);
    let mut plan = scorer.write(&order, usable, pool_size, left_out, as_of);
    let starts: Vec<f64> = plan.tracks.iter().map(|t| t.start_seconds).collect();
    let placed: Vec<&Candidate> = order.iter().map(|&i| usable[i]).collect();
    note(&mut plan, scorer.recipe, &placed, &starts);
    super::shape::note(&mut plan, scorer.recipe, Some(usable));
    plan
}

fn starts_of(recipe: &Recipe, durations: &[u32]) -> (Vec<f64>, f64) {
    let clock = crate::clock::timeline(durations, &[], recipe.overlap_seconds);
    (clock.starts, clock.total)
}

/// A build's last pass (the DJ said "right at 8:45"). While a clock pin
/// starts more than thirty seconds off its time, try the changes that move it:
/// another usable track of the pool in the place of one before it, or two
/// tracks changing places across it. A change is taken only when the order
/// still keeps every hard limit, section, pin slot and the length, and the
/// pins are closer for it; the best-scoring of the closest wins.
/// Deterministic: ties go to the first found, in position and pool order.
fn settle(
    scorer: &Scorer<'_>,
    pool: &[&Candidate],
    limits: Limits,
    mut order: Vec<usize>,
) -> Vec<usize> {
    let recipe = scorer.recipe;
    let targets: Vec<(usize, f64)> = recipe
        .pin
        .iter()
        .filter_map(|p| {
            let target = p.seconds()?;
            let index = pool.iter().position(|c| c.id == p.track)?;
            Some((index, f64::from(target)))
        })
        .collect();
    if targets.is_empty() {
        return order;
    }
    let pinned: BTreeSet<usize> = recipe
        .pin
        .iter()
        .filter_map(|p| pool.iter().position(|c| c.id == p.track))
        .collect();
    let excess = |order: &[usize]| -> f64 {
        let durations: Vec<u32> = order.iter().map(|&i| pool[i].duration_seconds).collect();
        let (starts, _) = starts_of(recipe, &durations);
        targets
            .iter()
            .map(|&(track, target)| {
                order
                    .iter()
                    .position(|&i| i == track)
                    .map_or(f64::INFINITY, |at| {
                        ((starts[at] - target).abs() - PIN_TOLERANCE_SECONDS).max(0.0)
                    })
            })
            .sum()
    };
    let valid = |order: &[usize]| -> bool {
        let durations: Vec<u32> = order.iter().map(|&i| pool[i].duration_seconds).collect();
        if durations.contains(&0) {
            return false;
        }
        let (starts, total) = starts_of(recipe, &durations);
        if let Some(length) = recipe.length_seconds.map(f64::from) {
            let last = f64::from(durations.last().copied().unwrap_or_default());
            if (total - length).abs() * 2.0 > last
                || starts[..starts.len() - 1].iter().any(|&s| s > length)
            {
                return false;
            }
        }
        order.iter().enumerate().all(|(at, &index)| {
            let here = pool[index];
            let in_section = !recipe
                .section
                .iter()
                .any(|s| s.covers(recipe.at(at)) && !s.members.contains(&here.id));
            let in_slot = recipe.pin.iter().all(|p| {
                p.slot(order.len())
                    .is_none_or(|slot| (slot == at + 1) == (here.id == p.track))
            });
            let keeps = if at == 0 {
                !limits.situations || scorer.required_here(here, 0)
            } else {
                scorer
                    .broken(pool[order[at - 1]], here, at, limits)
                    .is_empty()
            };
            in_section && in_slot && keeps
        })
    };
    let score = |order: &[usize]| -> f64 {
        let opening: f64 = scorer
            .at_position(pool[order[0]], 0, None)
            .iter()
            .map(|c| c.score)
            .sum();
        opening
            + order
                .windows(2)
                .enumerate()
                .map(|(i, pair)| {
                    scorer
                        .transition(pool[pair[0]], pool[pair[1]], i + 1)
                        .iter()
                        .map(|c| c.score)
                        .sum::<f64>()
                })
                .sum::<f64>()
    };
    for _ in 0..2 * targets.len() + 2 {
        let now = excess(&order);
        if now <= 0.0 {
            break;
        }
        let mut best: Option<(f64, f64, Vec<usize>)> = None;
        let mut consider = |trial: Vec<usize>| {
            let off = excess(&trial);
            if off > now - 0.5 || best.as_ref().is_some_and(|b| off > b.0 + 1e-9) {
                return;
            }
            if !valid(&trial) {
                return;
            }
            let total = score(&trial);
            if best
                .as_ref()
                .is_none_or(|b| off < b.0 - 1e-9 || total > b.1 + 1e-12)
            {
                best = Some((off, total, trial));
            }
        };
        let used: BTreeSet<usize> = order.iter().copied().collect();
        for at in 0..order.len() {
            if pinned.contains(&order[at]) {
                continue;
            }
            for index in (0..pool.len()).filter(|i| !used.contains(i)) {
                let mut trial = order.clone();
                trial[at] = index;
                consider(trial);
            }
            for other in at + 1..order.len() {
                if pinned.contains(&order[other]) {
                    continue;
                }
                let mut trial = order.clone();
                trial.swap(at, other);
                consider(trial);
            }
        }
        match best {
            Some((_, _, better)) => order = better,
            None => break,
        }
    }
    order
}

/// Puts pinned tracks back in their places after an edit, moving only the
/// pinned tracks: a position pin to its position, a clock pin to the place
/// where it starts nearest its time (the nearer move on a tie). A pinned
/// track that is not in the order is left for the plan's problems to name.
/// Returns the track identifiers in the new order.
#[must_use]
pub fn hold_pins(recipe: &Recipe, tracks: &[Candidate]) -> Vec<String> {
    let mut order: Vec<usize> = (0..tracks.len()).collect();
    let slots: Vec<(usize, usize)> = recipe
        .pin
        .iter()
        .filter_map(|p| {
            let slot = p.slot(tracks.len())?.clamp(1, tracks.len().max(1)) - 1;
            let track = tracks.iter().position(|t| t.id == p.track)?;
            Some((track, slot))
        })
        .collect();
    // One pass: every position pin takes its place (the first pin named
    // keeps a place two pins ask for), and the other tracks fill the holes
    // in the order they had. Moving pins one at a time would shift a pin
    // already placed.
    let mut placed: Vec<Option<usize>> = vec![None; order.len()];
    let mut taken: Vec<usize> = Vec::new();
    for &(track, slot) in &slots {
        if placed[slot].is_none() && !taken.contains(&track) {
            placed[slot] = Some(track);
            taken.push(track);
        }
    }
    let mut rest = order.iter().copied().filter(|i| !taken.contains(i));
    order = placed
        .into_iter()
        .map(|held| held.or_else(|| rest.next()))
        .collect::<Option<Vec<usize>>>()
        .unwrap_or(order);
    let in_slots = |order: &[usize]| {
        slots
            .iter()
            .all(|&(track, slot)| order.get(slot) == Some(&track))
    };
    let mut clocks: Vec<(usize, f64)> = recipe
        .pin
        .iter()
        .filter_map(|p| {
            let target = f64::from(p.seconds()?);
            let track = tracks.iter().position(|t| t.id == p.track)?;
            Some((track, target))
        })
        .collect();
    clocks.sort_by(|a, b| a.1.total_cmp(&b.1));
    // Each pin is placed where it and the pins placed before it are, in
    // sum, nearest their times: a later pin never pushes an earlier one off.
    for placed in 1..=clocks.len() {
        let (track, _) = clocks[placed - 1];
        let Some(at) = order.iter().position(|&i| i == track) else {
            continue;
        };
        let mut best: Option<(f64, usize, Vec<usize>)> = None;
        for to in 0..order.len() {
            let mut trial = order.clone();
            trial.remove(at);
            trial.insert(to, track);
            if !in_slots(&trial) {
                continue;
            }
            let durations: Vec<u32> = trial.iter().map(|&i| tracks[i].duration_seconds).collect();
            let (starts, _) = starts_of(recipe, &durations);
            let off: f64 = clocks[..placed]
                .iter()
                .filter_map(|&(pinned, target)| {
                    let place = trial.iter().position(|&i| i == pinned)?;
                    Some((starts[place] - target).abs())
                })
                .sum();
            let moved = to.abs_diff(at);
            if best
                .as_ref()
                .is_none_or(|b| off < b.0 - 1e-9 || ((off - b.0).abs() <= 1e-9 && moved < b.1))
            {
                best = Some((off, moved, trial));
            }
        }
        if let Some((_, _, better)) = best {
            order = better;
        }
    }
    order.into_iter().map(|i| tracks[i].id.clone()).collect()
}
