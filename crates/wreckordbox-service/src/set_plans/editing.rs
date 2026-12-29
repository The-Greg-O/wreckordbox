use super::{
    candidates, changes, codes, events, facts, json, read_recipe, sequence, service_codes, stems,
    to_value, BTreeMap, Build, Candidate, Deserialize, PoolTrack, Recipe, Request, Serialize,
    ServiceError, SetPlan, Stems, TrackSelection, Value,
};
use wreckordbox_sidecar::set_plans::PlanChange;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Pin {
        track: String,
        at: String,
    },
    Unpin {
        track: String,
    },
    Move {
        from: usize,
        to: usize,
    },
    Swap {
        from: usize,
        to: usize,
    },
    Remove {
        position: usize,
    },
    Insert {
        track: String,
        position: usize,
    },
    Replace {
        position: usize,
        track: String,
    },
    Reverse {
        from: usize,
        to: usize,
    },
    /// A new order of the tracks in the span, both ends held.
    Resequence {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<usize>,
        /// `FROM..TO` in positions or clock times, instead of `from`/`to`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<String>,
    },
    /// Other tracks of the pool in every position of the span.
    Refill {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(clippy::struct_excessive_bools)] // Independent flags on the wire.
struct Edit {
    id: i64,
    #[serde(default)]
    operations: Vec<Operation>,
    order: Option<Vec<String>>,
    expected_run: Option<i64>,
    description: Option<String>,
    #[serde(default)]
    undo: bool,
    /// Go back to the plan as this revision (a Run of `setplans.history`) left it.
    restore: Option<i64>,
    /// After the operations, put pinned tracks back in their places.
    #[serde(default)]
    hold_pins: bool,
    #[serde(default)]
    keep_count: bool,
    /// A refill draws from these tracks instead of the draft's own pool.
    pool: Option<TrackSelection>,
    #[serde(default)]
    dry_run: bool,
    source: facts::SourceArg,
}

pub(super) fn invalid(message: impl Into<String>) -> ServiceError {
    ServiceError::new(service_codes::BAD_REQUEST, message)
}

fn index(position: usize, length: usize) -> Result<usize, ServiceError> {
    if position == 0 || position > length {
        return Err(invalid(format!(
            "position {position} is outside 1..{length}"
        )));
    }
    Ok(position - 1)
}

/// The Recipe a kept draft is scored with, its sections resolved.
pub(super) fn recipe_of(
    stems: &Stems,
    kept: &SetPlan,
    source: &facts::SourceArg,
    lookup: &dyn Fn(&Build) -> Result<Vec<PoolTrack>, ServiceError>,
) -> Result<Recipe, ServiceError> {
    let mut recipe = read_recipe(stems, &kept.recipe, true).map_err(|p| {
        ServiceError::new(
            codes::RECIPE_INVALID,
            p.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
        )
    })?;
    let query = Build {
        dry_run: false,
        description: None,
        ids: Vec::new(),
        recipe: kept.recipe.clone(),
        recipe_file: None,
        source: source.clone(),
        selection: None,
    };
    if let Some(pins) = kept.plan.get("draft_pins") {
        recipe.pin = serde_json::from_value(pins.clone())
            .map_err(|e| invalid(format!("invalid draft pins: {e}")))?;
    }
    super::resolve_sections(&mut recipe, &query, lookup)?;
    Ok(recipe)
}

pub(super) fn ids_of(kept: &SetPlan) -> Result<Vec<String>, ServiceError> {
    kept.plan["tracks"]
        .as_array()
        .ok_or_else(|| invalid("draft has no track list"))?
        .iter()
        .map(|t| {
            t["id"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| invalid("draft track has no id"))
        })
        .collect()
}

/// Reads the draft's tracks, and its pool, as the sequencer sees them now.
pub(super) struct Gatherer<'a> {
    pub stems: &'a Stems,
    pub kept: &'a SetPlan,
    pub recipe: Recipe,
    pub source: &'a facts::SourceArg,
    pub lookup: &'a dyn Fn(&Build) -> Result<Vec<PoolTrack>, ServiceError>,
}

impl Gatherer<'_> {
    fn query(&self, ids: Vec<String>, selection: Option<TrackSelection>) -> Build {
        Build {
            dry_run: false,
            description: None,
            ids,
            recipe: self.kept.recipe.clone(),
            recipe_file: None,
            source: self.source.clone(),
            selection,
        }
    }

    fn seen(&self, rows: &[PoolTrack]) -> Result<Vec<Candidate>, ServiceError> {
        let (mut found, _, _) = candidates(self.stems, &self.recipe, rows)?;
        // A draft built under an older Intensity version keeps its numbers.
        if self
            .recipe
            .intensity
            .as_ref()
            .is_some_and(|i| i.version != Some(wreckordbox_setplan::recipe::INTENSITY_VERSION))
        {
            for track in &mut found {
                track.intensity = self.kept.plan["tracks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|saved| saved["id"].as_str() == Some(&track.id))
                    .and_then(|saved| saved["intensity"].as_f64());
            }
        }
        Ok(found)
    }

    /// The tracks `ids`, in that order.
    pub fn ordered(&self, ids: &[String]) -> Result<Vec<Candidate>, ServiceError> {
        let found = self.seen(&(self.lookup)(&self.query(ids.into(), None))?)?;
        let by_id: BTreeMap<_, _> = found.iter().map(|c| (c.id.as_str(), c)).collect();
        ids.iter()
            .map(|id| {
                by_id
                    .get(id.as_str())
                    .map(|c| (*c).clone())
                    .ok_or_else(|| invalid(format!("track {id} unavailable")))
            })
            .collect()
    }

    /// The tracks other tracks may come from: `wider` when given, else the
    /// pool the draft was built from. A pool track the Library no longer
    /// has is passed over.
    pub fn pool(&self, wider: Option<&TrackSelection>) -> Result<Vec<Candidate>, ServiceError> {
        let rows = if let Some(selection) = wider {
            (self.lookup)(&self.query(Vec::new(), Some(selection.clone())))?
        } else {
            let wanted: std::collections::BTreeSet<&str> =
                self.kept.pool.iter().map(String::as_str).collect();
            let mut all = (self.lookup)(&self.query(Vec::new(), Some(TrackSelection::default())))?;
            all.retain(|row| wanted.contains(row.id.as_str()));
            all
        };
        self.seen(&rows)
    }
}

/// Seconds into the set for a clock time as the DJ says it: `1:55:00` is
/// time into the set; `9:00pm`, `9pm` and `21:00` are the wall clock,
/// measured from the plan's start clock.
fn clock_seconds(text: &str, start_clock: Option<&str>) -> Result<u32, ServiceError> {
    let bad = || {
        invalid(format!(
            "cannot read {text:?} as a position or a time: give a position (from 1), `start`, `end`, a time into the set as H:MM:SS, or a wall-clock time such as 9:00pm or 21:00"
        ))
    };
    let lower = text.trim().to_ascii_lowercase();
    let parts = |s: &str| -> Option<Vec<u32>> {
        s.split(':').map(|p| p.trim().parse::<u32>().ok()).collect()
    };
    let (body, half) = if let Some(rest) = lower.strip_suffix("pm") {
        (rest.trim(), Some(true))
    } else if let Some(rest) = lower.strip_suffix("am") {
        (rest.trim(), Some(false))
    } else {
        (lower.as_str(), None)
    };
    let numbers = parts(body).ok_or_else(bad)?;
    if half.is_none() && numbers.len() == 3 {
        if numbers[1] >= 60 || numbers[2] >= 60 {
            return Err(bad());
        }
        return numbers[0]
            .checked_mul(3600)
            .and_then(|n| n.checked_add(numbers[1] * 60 + numbers[2]))
            .ok_or_else(bad);
    }
    let (hour, minute) = match (numbers.as_slice(), half) {
        ([h], Some(_)) => (*h, 0),
        ([h, m], _) => (*h, *m),
        _ => return Err(bad()),
    };
    let hour = match half {
        Some(pm) if (1..=12).contains(&hour) => hour % 12 + if pm { 12 } else { 0 },
        None if hour < 24 => hour,
        _ => return Err(bad()),
    };
    if minute >= 60 {
        return Err(bad());
    }
    let started = start_clock
        .and_then(|s| s.split_once(':'))
        .and_then(|(h, m)| Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?))
        .ok_or_else(|| {
            invalid(format!(
                "{text:?} is a wall-clock time and this plan has no start clock (the Recipe's start_clock): give the time into the set as H:MM:SS, or positions"
            ))
        })?;
    Ok((hour * 60 + minute + 1440 - started) % 1440 * 60)
}

/// One end of a span against the draft's start times: `first` picks the
/// first track starting at or after a time, otherwise the last starting at
/// or before it (each with a minute's grace).
fn end_of(
    text: &str,
    starts: &[f64],
    start_clock: Option<&str>,
    first: bool,
) -> Result<usize, ServiceError> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("start") {
        return Ok(0);
    }
    if text.eq_ignore_ascii_case("end") {
        return Ok(starts.len().saturating_sub(1));
    }
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        return index(text.parse().unwrap_or(0), starts.len());
    }
    let at = f64::from(clock_seconds(text, start_clock)?);
    let found = if first {
        starts.iter().position(|s| *s >= at - 60.0)
    } else {
        starts.iter().rposition(|s| *s <= at + 60.0)
    };
    found.ok_or_else(|| invalid(format!("no track of the draft starts {} {text}", if first { "at or after" } else { "at or before" })))
}

/// A span as positions from 0, both ends included.
fn span_of(
    from: Option<usize>,
    to: Option<usize>,
    span: Option<&str>,
    starts: &[f64],
    start_clock: Option<&str>,
) -> Result<(usize, usize), ServiceError> {
    let n = starts.len();
    let (a, b) = match (from, to, span) {
        (Some(from), Some(to), None) => (index(from, n)?, index(to, n)?),
        (None, None, Some(text)) => {
            let (a, b) = text
                .split_once("..")
                .ok_or_else(|| invalid(format!("a span is FROM..TO; got {text:?}")))?;
            (
                end_of(a, starts, start_clock, true)?,
                end_of(b, starts, start_clock, false)?,
            )
        }
        _ => return Err(invalid("give a span as from and to, or as span \"FROM..TO\"")),
    };
    if a > b {
        return Err(invalid("span start must precede its end"));
    }
    Ok((a, b))
}

/// What an edit did besides the new order: lines for the DJ, the record of
/// what left and joined, and one line for the draft's history.
#[derive(Default)]
struct Told {
    notes: Vec<String>,
    changes: Vec<Value>,
    what: Vec<String>,
}

fn names(ids: &[String], titles: &BTreeMap<String, String>) -> String {
    ids.iter()
        .map(|id| format!("{:?}", titles.get(id).unwrap_or(id).trim()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn listed(ids: &[String], order: &[String], titles: &BTreeMap<String, String>) -> Vec<Value> {
    ids.iter()
        .map(|id| {
            json!({
                "id": id,
                "title": titles.get(id),
                "position": order.iter().position(|o| o == id).map(|p| p + 1),
            })
        })
        .collect()
}

struct Editing<'a> {
    gatherer: Gatherer<'a>,
    as_of: Option<&'a str>,
    mixes: &'a [Value],
    keep_count: bool,
    wider: Option<&'a TrackSelection>,
    titles: BTreeMap<String, String>,
    told: Told,
}

impl Editing<'_> {
    fn learn(&mut self, tracks: &[Candidate]) {
        for track in tracks {
            self.titles
                .entry(track.id.clone())
                .or_insert_with(|| track.title.clone());
        }
    }

    fn title(&self, id: &str) -> String {
        format!(
            "{:?}",
            self.titles.get(id).map_or(id, String::as_str).trim()
        )
    }

    /// The span of a resequence or refill against the order as it is now.
    fn span(
        &mut self,
        ids: &[String],
        from: Option<usize>,
        to: Option<usize>,
        span: Option<&str>,
    ) -> Result<(usize, usize, Vec<Candidate>), ServiceError> {
        let tracks = self.gatherer.ordered(ids)?;
        self.learn(&tracks);
        let recipe = &self.gatherer.recipe;
        let scored = sequence::rescore_with_mixes(
            recipe,
            &tracks,
            self.as_of.map(str::to_owned),
            self.mixes,
        );
        let starts: Vec<f64> = scored.tracks.iter().map(|t| t.start_seconds).collect();
        let (a, b) = span_of(from, to, span, &starts, recipe.start_clock.as_deref())?;
        Ok((a, b, tracks))
    }

    fn refill(
        &mut self,
        ids: &mut Vec<String>,
        from: Option<usize>,
        to: Option<usize>,
        span: Option<&str>,
    ) -> Result<(), ServiceError> {
        let (a, b, tracks) = self.span(ids, from, to, span)?;
        let pool = self.gatherer.pool(self.wider)?;
        self.learn(&pool);
        let recipe = &self.gatherer.recipe;
        let time_span = span.is_some_and(|s| {
            s.contains(':')
                || s.to_ascii_lowercase().contains("pm")
                || s.to_ascii_lowercase().contains("am")
        });
        let target = if self.keep_count {
            None
        } else if let Some(length) = recipe.length_seconds {
            Some(f64::from(length))
        } else if time_span {
            Some(
                sequence::rescore_with_mixes(
                    recipe,
                    &tracks,
                    self.as_of.map(str::to_owned),
                    self.mixes,
                )
                .running_seconds,
            )
        } else {
            None
        };
        let filled = sequence::refill_span(
            recipe,
            &tracks,
            &pool,
            a..=b,
            self.as_of,
            self.mixes,
            target,
        )
        .map_err(|why| {
            invalid(format!(
                "Cannot refill {}..{}: {why} (--pool-all or --pool-playlist; over MCP `pool`).",
                a + 1,
                b + 1
            ))
        })?;
        let (from, to) = (a + 1, b + 1);
        if filled.joined.is_empty() {
            self.told.notes.push(format!(
                "Refill {from}..{to} changed nothing: every position in the span holds a pinned track."
            ));
        } else {
            self.told.notes.push(format!(
                "Refill {from}..{to}: out {}; in {}.",
                names(&filled.left, &self.titles),
                names(&filled.joined, &self.titles)
            ));
        }
        self.told.what.push(format!(
            "refill {from}..{to} ({} out, {} in)",
            filled.left.len(),
            filled.joined.len()
        ));
        self.told.changes.push(json!({
            "op": "refill", "from": from, "to": to,
            "left": listed(&filled.left, ids, &self.titles),
            "joined": listed(&filled.joined, &filled.order, &self.titles),
        }));
        let ordered = self.gatherer.ordered(&filled.order)?;
        let seconds = sequence::rescore_with_mixes(
            recipe,
            &ordered,
            self.as_of.map(str::to_owned),
            self.mixes,
        )
        .running_seconds;
        let end = sequence::clock_words(recipe.start_clock.as_deref(), seconds);
        if let Some(change) = self.told.changes.last_mut() {
            change["left_count"] = json!(filled.left.len());
            change["joined_count"] = json!(filled.joined.len());
            change["end"] = json!(end);
        }
        self.told.notes.push(format!(
            "{} left, {} joined. The set ends at {end}.",
            filled.left.len(),
            filled.joined.len()
        ));
        *ids = filled.order;
        Ok(())
    }

    fn apply(&mut self, ids: &mut Vec<String>, op: &Operation) -> Result<(), ServiceError> {
        let n = ids.len();
        match op {
            Operation::Pin { track, at } => {
                if !ids.contains(track) {
                    ids.push(track.clone());
                }
                let recipe = &mut self.gatherer.recipe;
                let (position, clock) = if let Ok(pos) = at.parse::<usize>() {
                    index(pos, ids.len())?;
                    if recipe
                        .pin
                        .iter()
                        .any(|p| p.track != *track && p.position == Some(pos))
                    {
                        return Err(invalid(format!("position {pos} already holds another pin")));
                    }
                    (Some(pos), None)
                } else {
                    let s = clock_seconds(at, recipe.start_clock.as_deref())?;
                    (
                        None,
                        Some(format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)),
                    )
                };
                recipe.pin.retain(|p| p.track != *track);
                recipe.pin.push(wreckordbox_setplan::recipe::Pin {
                    track: track.clone(),
                    position,
                    clock,
                    at: None,
                });
                let ordered = self.gatherer.ordered(ids)?;
                *ids = sequence::hold_pins(&self.gatherer.recipe, &ordered);
                self.told.what.push(format!("pin {track} at {at}"));
            }
            Operation::Unpin { track } => {
                let pins = &mut self.gatherer.recipe.pin;
                if !pins.iter().any(|p| p.track == *track) {
                    return Err(invalid(format!("track {track} has no pin on this draft")));
                }
                pins.retain(|p| p.track != *track);
                self.told.what.push(format!("unpin {track}"));
            }
            Operation::Move { from, to } => {
                let (a, b) = (index(*from, n)?, index(*to, n)?);
                let id = ids.remove(a);
                self.told.what.push(format!("move {from} to {to}"));
                ids.insert(b, id);
            }
            Operation::Swap { from, to } => {
                ids.swap(index(*from, n)?, index(*to, n)?);
                self.told.what.push(format!("swap {from} and {to}"));
            }
            Operation::Remove { position } => {
                let id = ids.remove(index(*position, n)?);
                self.told
                    .what
                    .push(format!("remove {position} ({})", self.title(&id)));
            }
            Operation::Insert { track, position } => {
                ids.insert(index(*position, n + 1)?, track.clone());
                self.told.what.push(format!("insert {track} at {position}"));
            }
            Operation::Replace { position, track } => {
                let at = index(*position, n)?;
                self.told.what.push(format!(
                    "replace {position} ({}) with {track}",
                    self.title(&ids[at])
                ));
                ids[at].clone_from(track);
            }
            Operation::Reverse { from, to } => {
                let (a, b) = (index(*from, n)?, index(*to, n)?);
                if a > b {
                    return Err(invalid("span start must precede its end"));
                }
                ids[a..=b].reverse();
                self.told.what.push(format!("reverse {from}..{to}"));
            }
            Operation::Resequence { from, to, span } => {
                let (a, b, tracks) = self.span(ids, *from, *to, span.as_deref())?;
                let next = sequence::resequence(&self.gatherer.recipe, &tracks, a, b, self.as_of)
                    .map_err(invalid)?;
                let (from, to) = (a + 1, b + 1);
                if next == *ids {
                    self.told.notes.push(format!(
                        "Resequence {from}..{to} changed nothing: this is already the best order of these tracks under the Recipe. To bring other tracks in, use refill."
                    ));
                    self.told.what.push(format!("resequence {from}..{to} (no change)"));
                } else {
                    let moved = next.iter().zip(ids.iter()).filter(|(x, y)| x != y).count();
                    self.told.what.push(format!(
                        "resequence {from}..{to} ({moved} positions changed)"
                    ));
                }
                self.told.changes.push(json!({
                    "op": "resequence", "from": from, "to": to, "changed": next != *ids,
                }));
                *ids = next;
            }
            Operation::Refill { from, to, span } => {
                self.refill(ids, *from, *to, span.as_deref())?;
            }
        }
        Ok(())
    }
}

fn store<T: Clone>(
    stems: &Stems,
    read: impl Fn(Reader<'_>) -> Result<T, wreckordbox_sidecar::SidecarError>,
    absent: T,
) -> Result<T, ServiceError> {
    super::inspect(stems, |store| match store {
        super::Store::Open(s) => read(Reader::Open(s)),
        super::Store::Snapshot(s) => read(Reader::Snapshot(s)),
        super::Store::Absent => Ok(absent.clone()),
    })
}

/// The Sidecar's draft history through whichever handle is at hand.
pub(super) enum Reader<'a> {
    Open(&'a wreckordbox_sidecar::Sidecar),
    Snapshot(&'a wreckordbox_sidecar::FactsReader),
}

impl Reader<'_> {
    pub fn history(
        &self,
        id: i64,
    ) -> Result<Vec<wreckordbox_sidecar::set_plans::PlanRevision>, wreckordbox_sidecar::SidecarError>
    {
        match self {
            Self::Open(s) => s.plan_history(id),
            Self::Snapshot(s) => s.plan_history(id),
        }
    }
    fn at_revision(
        &self,
        id: i64,
        revision: i64,
    ) -> Result<Option<Value>, wreckordbox_sidecar::SidecarError> {
        match self {
            Self::Open(s) => s.plan_at_revision(id, revision),
            Self::Snapshot(s) => s.plan_at_revision(id, revision),
        }
    }
    fn last_edit(
        &self,
        id: i64,
    ) -> Result<Option<wreckordbox_sidecar::set_plans::LastEdit>, wreckordbox_sidecar::SidecarError>
    {
        match self {
            Self::Open(s) => s.last_plan_edit(id),
            Self::Snapshot(s) => s.last_plan_edit(id),
        }
    }
}

/// `setplans.history`: the draft's revisions, newest first.
pub(super) fn history(stems: &Stems, request: &Request) -> Result<Value, ServiceError> {
    let show: super::Show = facts::arguments(request)?;
    let kept = changes::find(stems, show.id)?;
    let revisions = store(stems, |r| r.history(show.id), Vec::new())?;
    Ok(json!({
        "id": kept.id,
        "name": kept.name,
        "revision": kept.run,
        "revisions": revisions,
    }))
}

#[allow(
    clippy::too_many_lines,
    reason = "one edit: read the draft, apply its mode, score, keep, answer"
)]
pub(super) fn edit(
    stems: &Stems,
    request: &Request,
    lookup: &dyn Fn(&Build) -> Result<Vec<PoolTrack>, ServiceError>,
) -> Result<Value, ServiceError> {
    let args: Edit = facts::arguments(request)?;
    let modes = [
        args.undo,
        args.restore.is_some(),
        !args.operations.is_empty() || (args.hold_pins && args.order.is_none()),
        args.order.is_some(),
    ];
    if modes.into_iter().filter(|active| *active).count() != 1 {
        return Err(invalid(
            "give edit operations (or --hold-pins), a complete order, --restore REVISION, or --undo alone",
        ));
    }
    let source = facts::source(&args.source)?;
    let before = changes::find(stems, args.id)?;
    if args.expected_run.is_some_and(|run| run != before.run) {
        return Err(invalid(
            "The Set plan changed. Read its new order and try again.",
        ));
    }
    let mut told = Told::default();
    let mut undid = Value::Null;
    let plan = if args.undo {
        let last = store(stems, |r| r.last_edit(args.id), None)?
            .ok_or_else(|| invalid("this Set plan has no previous edit to undo"))?;
        told.notes.push(format!(
            "Undid revision {}: {}. `set-plan history {}` lists every revision; `set-plan edit {} --restore REVISION` goes back to any of them.",
            last.revision, last.what, args.id, args.id
        ));
        told.what.push(format!("undo of revision {}: {}", last.revision, last.what));
        undid = json!({"revision": last.revision, "what": last.what});
        last.before
    } else if let Some(revision) = args.restore {
        let plan = store(stems, |r| r.at_revision(args.id, revision), None)?
            .ok_or_else(|| {
                invalid(format!(
                    "Set plan {} has no revision {revision}: `set-plan history {}` lists them",
                    args.id, args.id
                ))
            })?;
        told.notes.push(format!("Restored revision {revision}."));
        told.what.push(format!("restore revision {revision}"));
        plan
    } else {
        let recipe = recipe_of(stems, &before, &args.source, lookup)?;
        let mut ids = ids_of(&before)?;
        let as_of = before.plan["recency_as_of"].as_str();
        let mixes = before.plan["transitions"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        let gatherer = Gatherer {
            stems,
            kept: &before,
            recipe,
            source: &args.source,
            lookup,
        };
        let mut editing = Editing {
            gatherer,
            as_of,
            mixes,
            keep_count: args.keep_count,
            wider: args.pool.as_ref(),
            titles: before.plan["tracks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| Some((t["id"].as_str()?.to_owned(), t["title"].as_str()?.to_owned())))
                .collect(),
            told: Told::default(),
        };
        if let Some(order) = args.order {
            ids = order;
            editing.told.what.push("a new order".to_owned());
        }
        for op in &args.operations {
            editing.apply(&mut ids, op)?;
        }
        let mut ordered = editing.gatherer.ordered(&ids)?;
        editing.learn(&ordered);
        let mut recipe = editing.gatherer.recipe.clone();
        if args.hold_pins {
            let held = sequence::hold_pins(&recipe, &ordered);
            let moved: Vec<String> = held
                .iter()
                .enumerate()
                .filter(|(at, id)| {
                    ids[*at] != **id && recipe.pin.iter().any(|p| p.track == **id)
                })
                .map(|(at, id)| format!("{} to position {}", editing.title(id), at + 1))
                .collect();
            editing.told.notes.push(if moved.is_empty() {
                "Hold pins: every pinned track is already as near its place as it can be.".to_owned()
            } else {
                format!("Hold pins: moved {}.", moved.join(", "))
            });
            editing.told.what.push("hold pins".to_owned());
            ids = held;
            ordered = editing.gatherer.ordered(&ids)?;
        }
        told = editing.told;
        if before.recipe.is_empty() {
            recipe.tracks = ids.len();
        }
        let scored =
            sequence::rescore_with_mixes(&recipe, &ordered, as_of.map(str::to_owned), mixes);
        if !args.hold_pins {
            let was_off = |track: &str| {
                before.plan["pins"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|p| p["track"] == track && p["off"] == true)
            };
            for pin in scored.pins.iter().filter(|p| p.off && !was_off(&p.track)) {
                if args
                    .operations
                    .iter()
                    .any(|op| matches!(op, Operation::Pin { track, .. } if *track == pin.track))
                {
                    told.notes.push(format!(
                        "Placed the pin as close as this order allows. {}.",
                        pin.sentence
                    ));
                    continue;
                }
                told.notes.push(format!(
                    "This edit moved a pinned track off its place. {}. Add --hold-pins (over MCP `hold_pins`) to put pinned tracks back, moving only them.",
                    pin.sentence
                ));
            }
        }
        let mut plan = to_value(&scored)?;
        if before.plan.get("draft_pins").is_some()
            || args
                .operations
                .iter()
                .any(|op| matches!(op, Operation::Pin { .. } | Operation::Unpin { .. }))
        {
            plan["draft_pins"] = to_value(&recipe.pin)?;
        }
        plan
    };
    let what = told.what.join("; ");
    let run = if args.dry_run {
        None
    } else {
        Some(
            stems
                .sidecar()?
                .change_plan(
                    &before,
                    PlanChange::Edit {
                        plan: &plan,
                        what: &what,
                    },
                    &source,
                    args.description.as_deref(),
                )
                .map_err(|e| stems::sidecar_error(&e))?,
        )
    };
    let mut result = to_value(&before)?;
    result["plan"] = plan;
    result["dry_run"] = json!(args.dry_run);
    result["run"] = json!(run);
    result["what"] = json!(what);
    result["notes"] = json!(told.notes);
    result["changes"] = json!(told.changes);
    if !undid.is_null() {
        result["undid"] = undid;
    }
    if let Some(revision) = args.restore {
        result["restored"] = json!(revision);
    }
    if run.is_some() {
        stems.publish(events::SET_PLAN_BUILT,json!({"id":before.id,"name":before.name,"run":run,"tracks":result["plan"]["tracks"].as_array().map_or(0,Vec::len),"score":result["plan"]["score"]}));
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Suggest {
    id: i64,
    position: usize,
    #[serde(default = "five")]
    count: usize,
    /// Draw from these tracks instead of the draft's own pool.
    pool: Option<TrackSelection>,
}

fn five() -> usize {
    5
}

/// `setplans.suggest`: the best replacements for one position. Reads only.
pub(super) fn suggest(
    stems: &Stems,
    request: &Request,
    lookup: &dyn Fn(&Build) -> Result<Vec<PoolTrack>, ServiceError>,
) -> Result<Value, ServiceError> {
    let args: Suggest = facts::arguments(request)?;
    if !(1..=50).contains(&args.count) {
        return Err(invalid("count is from 1 to 50"));
    }
    let kept = changes::find(stems, args.id)?;
    let source = facts::SourceArg {
        kind: facts::SourceKind::Tool,
        name: "set-plan suggest".into(),
    };
    let mut recipe = recipe_of(stems, &kept, &source, lookup)?;
    let ids = ids_of(&kept)?;
    let at = index(args.position, ids.len())?;
    if kept.recipe.is_empty() {
        recipe.tracks = ids.len();
    }
    let gatherer = Gatherer {
        stems,
        kept: &kept,
        recipe: recipe.clone(),
        source: &source,
        lookup,
    };
    let tracks = gatherer.ordered(&ids)?;
    let pool = gatherer.pool(args.pool.as_ref())?;
    let answer = sequence::suggest(
        &recipe,
        &tracks,
        &pool,
        at,
        args.count,
        kept.plan["recency_as_of"].as_str(),
        kept.plan["transitions"]
            .as_array()
            .map_or(&[][..], Vec::as_slice),
    )
    .map_err(invalid)?;
    let mut result = to_value(&answer)?;
    result["id"] = json!(kept.id);
    result["name"] = json!(kept.name);
    result["revision"] = json!(kept.run);
    if answer.suggestions.is_empty() {
        result["note"] = json!(if args.pool.is_some() {
            "No usable track in that pool is outside the draft."
        } else {
            "The draft's own pool has no other usable track: every track of it is already in the draft (a draft started from a playlist has only that playlist). Name a wider pool: --all or --playlist (over MCP `pool`)."
        });
    }
    Ok(result)
}
