//! Reviewing waiting Facts (wbx-27): the queue of what Projection held back
//! for the DJ, and the DJ's decision on each.
//!
//! - `review.waiting {tracks?, field?, from?, at_least?}` lists the
//!   standing Facts Projection's policy holds back (`held` in a dry run:
//!   the policy waits, or the Fact is below its confidence), with the
//!   track, the field, the value now and the value proposed, the source and
//!   the confidence. It is the dry run's own code, so it is a read: no
//!   Library edit, no Run, no Sidecar made, no event.
//! - `review.accept {facts | filter | all, token, source}` is the DJ's
//!   own hand set of each chosen Fact's value. See [`accept`].
//! - `review.reject {facts | filter | all, source}` is the DJ's rejection
//!   of the SUGGESTIONS the chosen Facts make (track, field, canonical
//!   value, source): one Sidecar Ledger entry in a DJ Run of its own
//!   ([`wreckordbox_sidecar::review`]), no Library write, no event. The
//!   same suggestion recorded again is never offered nor projected.
//! - `review.rejected {filter}` lists the suggestions standing rejected; a
//!   read.
//! - `review.reopen {facts | filter | all | rejection, source}` is the DJ's
//!   reversal of rejections (by the Fact rejected, a filter, everything, or
//!   one earlier `review.reject` as a whole by its Ledger entry): an
//!   append-only Ledger entry; the rejection stays recorded; the reopened
//!   Facts wait again.
//!
//! Every decision is the DJ's alone and declared on every request:
//! `source` must be the DJ, with no default even in the window and none
//! inherited from a joined Run (`review_not_the_djs`).
//!
//! A selection names exactly one of: `facts` (each must be waiting, or
//! nothing is done: `review_not_waiting`), a filter (`tracks`, `field`,
//! `from`, `at_least`: every waiting Fact that matches all given), or
//! `all: true`; for a reopening, also `rejection`.
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use rbl_db::write::checked::{CheckedField, CheckedText, Revision};
use rbl_db::DbError;
use rbl_library::Touched;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wreckordbox_sidecar::review::{Decision, NotRecorded, Offered, Rejected};
use wreckordbox_sidecar::{FactsSnapshot, Source, SourceKind};

use crate::facts::SourceArg;
use crate::library::OpenLibrary;
use crate::projection::{native_number, Field, Held};
use crate::protocol::{codes as service_codes, LibraryChanged, Request, ServiceError};
use crate::stems::Stems;

/// The names of the commands.
pub mod commands {
    /// Lists the waiting Facts; writes nothing.
    pub const REVIEW_WAITING: &str = "review.waiting";
    /// The DJ's acceptance: a hand set through the edit path.
    pub const REVIEW_ACCEPT: &str = "review.accept";
    /// The DJ's rejection: a Sidecar entry; no Library write.
    pub const REVIEW_REJECT: &str = "review.reject";
    /// Lists the suggestions standing rejected; writes nothing.
    pub const REVIEW_REJECTED: &str = "review.rejected";
    /// The DJ's reopening of rejections: a Sidecar entry.
    pub const REVIEW_REOPEN: &str = "review.reopen";
}

/// The error codes.
pub mod codes {
    /// The request does not declare the DJ, or its Run is not the DJ's.
    pub const NOT_THE_DJ: &str = "review_not_the_djs";
    /// A Fact named is not waiting (decided already, applied, kept, or
    /// unknown): nothing was done.
    pub const NOT_WAITING: &str = "review_not_waiting";
    /// What the DJ was shown, or a chosen track, changed before the write:
    /// nothing was written.
    pub const CHANGED: &str = "review_changed";
    /// The accept stopped part-way: what it applied is recorded and named,
    /// with what it did not apply.
    pub const PARTIAL: &str = "review_partial";
    /// The selection holds two proposals for the same track and field
    /// (wbx-66): nothing was written; the DJ chooses one.
    pub const COMPETING: &str = "review_competing";
}

/// What the window's Undo calls an accept.
pub const UNDO_LABEL: &str = "Accept waiting Facts";

/// Test mode only: a folder of hold files. For a point `P` (`selected`,
/// after the selection is checked and before the write; `between`, after
/// the first value is written), `hold-P` makes the accept write `at-P` and
/// wait for `go-P` (at most a minute). A Fact command kept waiting by an
/// accept writes `facts-waiting` there first.
pub const GATE_ENV: &str = "WRECKORDBOX_REVIEW_GATE";
/// Test mode only: the accept's N-th value (from 1) fails as a refused
/// write would.
pub const FAIL_AT_ENV: &str = "WRECKORDBOX_REVIEW_FAIL_AT";

const CHANGED_MARK: &str = "review_changed: ";

/// The arguments of the commands.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Selection {
    /// These Facts, each of which must be waiting (for a reopening: each
    /// rejected).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<i64>,
    /// Filter: only these tracks.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<String>,
    /// Filter: only this field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<Field>,
    /// Filter: only Facts from this source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<SourceArg>,
    /// Filter: only Facts at or above this confidence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_least: Option<f64>,
    /// Every waiting (or, for a reopening, rejected) Fact.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub all: bool,
    /// For `review.reopen`: every suggestion this rejection's Ledger entry
    /// rejected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rejection: Option<i64>,
    /// For `review.accept`: the `token` of the listing the DJ was shown
    /// (`review.waiting`). Required: the accept chooses within exactly that
    /// listing, and is refused if anything in it changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// Who decides: must be the DJ.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceArg>,
    /// For `review.accept` or `review.reject`: exactly these listed rows, each
    /// with its own `row_tokens` entry from `review.waiting`, in place of
    /// `token` and any other selection. Every row is checked as it is now;
    /// a changed row refuses the decision unless `skip_changed` is set.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<RowToken>,
    /// Bulk decisions apply unchanged listed rows and report those skipped.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skip_changed: bool,
}

/// One listed row and the token `review.waiting` gave it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowToken {
    pub fact: i64,
    pub token: String,
}

impl Selection {
    fn filtered(&self) -> bool {
        !self.tracks.is_empty()
            || self.field.is_some()
            || self.from.is_some()
            || self.at_least.is_some()
    }

    fn ways(&self) -> usize {
        usize::from(!self.facts.is_empty())
            + usize::from(self.filtered())
            + usize::from(self.all)
            + usize::from(self.rejection.is_some())
            + usize::from(!self.rows.is_empty())
    }

    fn matches(&self, track: &str, field: Field, source: &Source, confidence: f64) -> bool {
        (self.tracks.is_empty() || self.tracks.iter().any(|t| t == track))
            && self.field.is_none_or(|f| f == field)
            && self
                .from
                .as_ref()
                .is_none_or(|from| from.kind == source.kind && from.name == source.name)
            && self.at_least.is_none_or(|at| confidence >= at)
    }
}

/// The answer of `review.waiting`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Waiting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds_warning: Option<String>,
    /// In the Library's track order, then field.
    pub waiting: Vec<Held>,
    pub count: usize,
    /// Library Protection is on: accepting would be refused.
    pub library_protected: bool,
    /// Names exactly this listing (its filter and, for each row, the
    /// Fact, its track, field, values, source, confidence and why it
    /// waits): what `review.accept` requires.
    pub token: String,
    /// The Runs the listed Facts were recorded in (wbx-74), each with its
    /// Facts; not covered by the token.
    #[serde(default)]
    pub runs: Vec<crate::review_runs::WaitingRun>,
    /// Each listed Fact's own token (wbx-74), for an accept of chosen rows
    /// (`rows`) that an unrelated arrival does not refuse.
    #[serde(default)]
    pub row_tokens: std::collections::BTreeMap<i64, String>,
    /// The listed Facts that can no longer be accepted as they stand, each
    /// with why (`grid changed since measured`): accepting one is refused.
    /// Whoever proposed it measures again ([`crate::fact_warnings`]).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub stale: std::collections::BTreeMap<i64, String>,
}

/// The answer of `review.accept` and `review.reject`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Decided {
    /// Exact Undo entry for a single accepted row, captured under the edit gate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_entry: Option<i64>,
    /// The large-Run check (wbx-25): tracks counted, the threshold in
    /// force and the backup taken first; only on an apply that wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_run: Option<crate::large_run::Checked>,
    /// The Facts accepted (their values now in the Library) or rejected.
    pub decided: Vec<Held>,
    pub count: usize,
    /// For a rejection: its Ledger entry and Run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rejection: Option<Decision>,
    /// Plain-English notices from accepted edits (for example, an earlier
    /// memory cue before an accepted entry point that the player will still load at).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
}

/// The answer of `review.rejected`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RejectedList {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds_warning: Option<String>,
    pub rejected: Vec<Rejected>,
    pub count: usize,
}

/// The answer of `review.reopen`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reopened {
    pub reopened: Vec<Rejected>,
    pub count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reopening: Option<Decision>,
}

pub(crate) fn answers(command: &str) -> bool {
    matches!(
        command,
        commands::REVIEW_WAITING
            | commands::REVIEW_ACCEPT
            | commands::REVIEW_REJECT
            | commands::REVIEW_REJECTED
            | commands::REVIEW_REOPEN
    )
}

/// The DJ an accept's request declares, for its Run when the request names
/// none; `None` for any other request or declaration.
pub(crate) fn declared(request: &Request) -> Option<Source> {
    if request.command != commands::REVIEW_ACCEPT {
        return None;
    }
    let given: SourceArg = serde_json::from_value(request.args.get("source")?.clone()).ok()?;
    (given.kind == SourceKind::Dj)
        .then(|| crate::facts::source(&given).ok())
        .flatten()
}

/// Keeps Fact commands out while an accept is checked and written. A Fact
/// command kept waiting says so in the test gate folder first.
pub(crate) fn exclude(stems: &Stems) -> parking_lot::ReentrantMutexGuard<'_, ()> {
    let lock = &stems.fact_writes;
    if let Some(guard) = lock.try_lock() {
        return guard;
    }
    if let Some(gate) = gate() {
        let _ = std::fs::write(gate.join("facts-waiting"), b"");
    }
    lock.lock()
}

fn gate() -> Option<PathBuf> {
    rbl_db::test_mode()
        .then(|| std::env::var_os(GATE_ENV).map(PathBuf::from))
        .flatten()
}

/// The test hold at `point` ([`GATE_ENV`]); also a Decision's, after its
/// lookup (`decision-found`).
pub(crate) fn hold(point: &str) {
    let Some(gate) = gate() else { return };
    if !gate.join(format!("hold-{point}")).exists() {
        return;
    }
    let _ = std::fs::write(gate.join(format!("at-{point}")), b"");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !gate.join(format!("go-{point}")).exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The test failure of the `n`-th value ([`FAIL_AT_ENV`]).
fn fails_at(n: usize) -> bool {
    rbl_db::test_mode()
        && std::env::var(FAIL_AT_ENV)
            .ok()
            .and_then(|at| at.trim().parse::<usize>().ok())
            == Some(n)
}

/// Answers one of the commands, and what to tell every client when it
/// changed the Library (told even when the answer is a failure part-way).
pub(crate) fn answer(
    library: &OpenLibrary,
    stems: &Stems,
    request: &Request,
) -> (Option<LibraryChanged>, Result<Value, ServiceError>) {
    let asked: Selection = if request.args.is_null() {
        Selection::default()
    } else {
        match crate::facts::arguments(request) {
            Ok(asked) => asked,
            Err(error) => return (None, Err(error)),
        }
    };
    if !asked.rows.is_empty()
        && !matches!(
            request.command.as_str(),
            commands::REVIEW_ACCEPT | commands::REVIEW_REJECT
        )
    {
        return (
            None,
            Err(bad_request(
                "rows are for review.accept or review.reject only",
            )),
        );
    }
    if asked.skip_changed
        && (asked.rows.is_empty()
            || asked.ways() != 1
            || asked.token.is_some()
            || asked.rejection.is_some())
    {
        return (
            None,
            Err(bad_request("skip_changed needs only listed rows")),
        );
    }
    if matches!(
        request.command.as_str(),
        commands::REVIEW_ACCEPT | commands::REVIEW_REJECT | commands::REVIEW_REOPEN
    ) {
        if let Err(error) = crate::facts::declared_kinds(stems) {
            return (None, Err(error));
        }
    }
    let (changed, result) = match request.command.as_str() {
        commands::REVIEW_WAITING => (None, waiting(library, stems, &asked)),
        commands::REVIEW_ACCEPT => {
            let (changed, result) = match accept(library, stems, &asked) {
                Ok((decided, changed)) => (changed, Ok(json!(decided))),
                Err((changed, error)) => (changed, Err(error)),
            };
            (changed, crate::large_run::answered(result))
        }
        commands::REVIEW_REJECT => (None, reject(library, stems, request, &asked)),
        commands::REVIEW_REJECTED => (None, rejected(stems, &asked)),
        _ => (None, reopen(stems, request, &asked)),
    };
    let result = result.map(|mut value| {
        if asked.skip_changed {
            let decided: HashSet<i64> = value["decided"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| row["fact"].as_i64())
                .collect();
            value["skipped"] = json!(asked
                .rows
                .iter()
                .filter(|row| !decided.contains(&row.fact))
                .map(|row| row.fact)
                .collect::<Vec<_>>());
        }
        value
    });
    (changed, result)
}

fn bad_request(why: &str) -> ServiceError {
    ServiceError::new(service_codes::BAD_REQUEST, why)
}

pub(crate) fn not_the_dj(what: &str) -> ServiceError {
    ServiceError::new(
        codes::NOT_THE_DJ,
        format!(
            "{what} is the DJ's own decision: the request must declare the DJ (`--source dj`) every time, and be in no other source's Run; never decide for an agent or a tool"
        ),
    )
}

/// The DJ the request declares, or the refusal.
fn the_dj(asked: &Selection, what: &str) -> Result<Source, ServiceError> {
    match &asked.source {
        Some(given) if given.kind == SourceKind::Dj => crate::facts::source(given),
        _ => Err(not_the_dj(what)),
    }
}

fn waiting(library: &OpenLibrary, stems: &Stems, asked: &Selection) -> Result<Value, ServiceError> {
    if asked.ways() != usize::from(asked.filtered())
        || asked.source.is_some()
        || asked.token.is_some()
    {
        return Err(bad_request(
            "review.waiting takes only a filter: tracks, field, from, at_least",
        ));
    }
    let (waiting, library_protected, _) = listing(library, stems, asked)?;
    Ok(json!(Waiting {
        kinds_warning: crate::facts::declared_kinds(stems).err().map(|e| e.message),
        count: waiting.len(),
        token: token_of(asked, &waiting),
        runs: crate::review_runs::of(stems, &waiting)?,
        row_tokens: waiting.iter().map(|h| (h.fact, row_token(h))).collect(),
        stale: crate::fact_warnings::of_rows(&waiting),
        waiting,
        library_protected,
    }))
}

/// The waiting Facts a listing with `filter` shows, whether Library
/// Protection is on, and the Ledger watermark they were read at.
fn listing(
    library: &OpenLibrary,
    stems: &Stems,
    filter: &Selection,
) -> Result<(Vec<Held>, bool, i64), ServiceError> {
    let (held, library_protected, watermark) = held(library, stems, &filter.tracks)?;
    let rows = held
        .into_iter()
        .filter(|h| filter.matches(&h.track, h.field, &h.source, h.confidence))
        .collect();
    Ok((rows, library_protected, watermark))
}

/// Everything waiting for the DJ on `tracks` (every track when empty): what
/// Projection's dry run holds back, then the proposed titles and artists
/// ([`crate::review_text`], wbx-66), then the proposed tags
/// ([`crate::review_tags`], wbx-45.26); whether Library Protection is on;
/// and the Ledger watermark they were read at.
fn held(
    library: &OpenLibrary,
    stems: &Stems,
    tracks: &[String],
) -> Result<(Vec<Held>, bool, i64), ServiceError> {
    let (report, watermark) = crate::projection::dry_run(library, stems, tracks.to_vec())?;
    let mut rows = report.held;
    rows.extend(crate::review_text::waiting(library, stems, tracks)?);
    rows.extend(crate::review_tags::waiting(library, stems, tracks)?);
    rows.extend(crate::review_first_beat::waiting(library, stems, tracks)?);
    Ok((rows, report.library_protected, watermark))
}

/// Everything waiting for the DJ on `tracks` (every track when empty).
pub(crate) fn waiting_rows(
    library: &OpenLibrary,
    stems: &Stems,
    tracks: &[String],
) -> Result<Vec<Held>, ServiceError> {
    Ok(held(library, stems, tracks)?.0)
}

/// Only the filter of a selection.
fn filter_of(asked: &Selection) -> Selection {
    Selection {
        tracks: asked.tracks.clone(),
        field: asked.field,
        from: asked.from.clone(),
        at_least: asked.at_least,
        ..Selection::default()
    }
}

/// A listing's rows as the token covers them: everything that decides
/// what an accept would do (not the title, which is only shown).
fn digest(rows: &[Held]) -> String {
    let named: Vec<Value> = rows
        .iter()
        .map(|h| {
            json!([
                h.fact,
                h.track,
                h.field,
                h.before,
                h.after,
                h.source,
                h.confidence,
                h.reason,
                h.threshold
            ])
        })
        .collect();
    crate::projection::hash_of(&serde_json::to_vec(&named).unwrap_or_default())
}

/// One row's own token: the digest of that row alone. The Intake queue
/// gives each proposed title or artist this same token (wbx-66).
pub(crate) fn row_token(h: &Held) -> String {
    digest(std::slice::from_ref(h))
}

/// The token of a listing: its filter, hex-encoded, and its rows' digest.
fn token_of(filter: &Selection, rows: &[Held]) -> String {
    let filter = serde_json::to_vec(&filter_of(filter)).unwrap_or_default();
    let hex = filter.iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    });
    format!("{hex}.{}", digest(rows))
}

/// The filter and digest a token names.
fn parse_token(token: &str) -> Result<(Selection, String), ServiceError> {
    let bad = || {
        bad_request(
            "that is not a token of `review waiting`: list the waiting Facts and use the token it gives",
        )
    };
    let (hex, digest) = token.split_once('.').ok_or_else(bad)?;
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|at| {
            hex.get(at..at + 2)
                .and_then(|b| u8::from_str_radix(b, 16).ok())
        })
        .collect::<Option<Vec<u8>>>()
        .ok_or_else(bad)?;
    let filter: Selection = serde_json::from_slice(&bytes).map_err(|_| bad())?;
    Ok((filter, digest.to_owned()))
}

fn shown_row(h: &Held) -> String {
    let kind = serde_json::to_value(h.source.kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    format!(
        "Fact {} is now: track {}, {} {} -> {}, from {kind}:{} at {}",
        h.fact,
        h.track,
        h.field.name(),
        h.before,
        h.after,
        h.source.name,
        h.confidence
    )
}

/// The rows of the listing the DJ saw (`token`) that `asked` chooses, and
/// the watermark they were read at. Refused, naming what the selection is
/// now, when anything in that listing changed since it was shown.
fn listed(
    library: &OpenLibrary,
    stems: &Stems,
    asked: &Selection,
) -> Result<(Vec<Held>, i64), ServiceError> {
    if asked.ways() != 1 || asked.rejection.is_some() {
        return Err(bad_request(
            "name exactly one of: the Facts (facts), a filter (tracks, field, from, at_least), or all",
        ));
    }
    if !asked.rows.is_empty() {
        if asked.token.is_some() {
            return Err(bad_request(
                "rows carry their own tokens: no listing token with them",
            ));
        }
        return listed_rows(library, stems, &asked.rows, asked.skip_changed);
    }
    let Some(token) = &asked.token else {
        return Err(bad_request(
            "an accept needs the token of the listing the DJ was shown: list with `wreckordbox review waiting` and pass its token",
        ));
    };
    let (shown_filter, shown) = parse_token(token)?;
    let (rows, _, watermark) = listing(library, stems, &shown_filter)?;
    let pick = |rows: Vec<Held>| -> Vec<Held> {
        rows.into_iter()
            .filter(|h| {
                if asked.facts.is_empty() {
                    // A proposed text field or first beat is
                    // accepted only by name, never by a filter, a confidence
                    // or `all`.
                    !crate::review_text::is_text(h.field)
                        && !crate::review_first_beat::is_first_beat(h.field)
                        && (asked.all || asked.matches(&h.track, h.field, &h.source, h.confidence))
                } else {
                    asked.facts.contains(&h.fact)
                }
            })
            .collect()
    };
    if digest(&rows) != shown {
        let now = pick(rows.clone());
        let mut said: Vec<String> = now.iter().map(shown_row).collect();
        for f in &asked.facts {
            if !now.iter().any(|h| h.fact == *f) {
                said.push(format!("Fact {f} is no longer waiting"));
            }
        }
        let said = if said.is_empty() {
            "the selection is now empty".to_owned()
        } else {
            said.join("; ")
        };
        return Err(ServiceError::new(
            codes::CHANGED,
            format!(
                "the listing the DJ was shown has changed since: {said}; nothing was written; list the waiting Facts again and decide again"
            ),
        ));
    }
    let chosen = pick(rows);
    let found: HashSet<i64> = chosen.iter().map(|h| h.fact).collect();
    let mut missing: Vec<i64> = asked
        .facts
        .iter()
        .copied()
        .filter(|f| !found.contains(f))
        .collect();
    if !missing.is_empty() {
        missing.sort_unstable();
        missing.dedup();
        return Err(ServiceError::new(
            codes::NOT_WAITING,
            format!(
                "Fact(s) {missing:?} are not in the listing the DJ was shown: nothing was done; list them with `wreckordbox review waiting`"
            ),
        ));
    }
    Ok((chosen, watermark))
}

/// The rows the DJ chose (`rows`), each as it was shown (its own token),
/// and the watermark they were read at; refused, naming every row changed
/// or gone, when any is: nothing is applied then (one accept stays one
/// Undo step and one Ledger entry).
fn listed_rows(
    library: &OpenLibrary,
    stems: &Stems,
    asked: &[RowToken],
    skip_changed: bool,
) -> Result<(Vec<Held>, i64), ServiceError> {
    let (rows, _, watermark) = listing(library, stems, &Selection::default())?;
    let mut stale = Vec::new();
    for row in asked {
        match rows.iter().find(|h| h.fact == row.fact) {
            Some(h) if row_token(h) == row.token => {}
            Some(h) => stale.push(shown_row(h)),
            None => stale.push(format!("Fact {} is no longer waiting", row.fact)),
        }
    }
    if !stale.is_empty() && !skip_changed {
        return Err(ServiceError::new(
            codes::CHANGED,
            format!(
                "rows the DJ was shown have changed since: {}; nothing was written; list the waiting Facts again and decide again",
                stale.join("; ")
            ),
        ));
    }
    let named: HashSet<i64> = asked
        .iter()
        .filter(|r| {
            rows.iter()
                .any(|h| h.fact == r.fact && row_token(h) == r.token)
        })
        .map(|r| r.fact)
        .collect();
    let chosen = rows
        .into_iter()
        .filter(|h| named.contains(&h.fact))
        .collect();
    Ok((chosen, watermark))
}

/// The waiting Facts `asked` chooses, in order, and the Ledger watermark
/// they were read at.
fn chosen(
    library: &OpenLibrary,
    stems: &Stems,
    asked: &Selection,
) -> Result<(Vec<Held>, i64), ServiceError> {
    if asked.ways() != 1 || asked.rejection.is_some() {
        return Err(bad_request(
            "name exactly one of: the Facts (facts), a filter (tracks, field, from, at_least), or all",
        ));
    }
    let (waiting, _, watermark) = held(library, stems, &asked.tracks)?;
    if asked.facts.is_empty() {
        let chosen = waiting
            .into_iter()
            .filter(|h| asked.all || asked.matches(&h.track, h.field, &h.source, h.confidence))
            .collect();
        return Ok((chosen, watermark));
    }
    let named: HashSet<i64> = asked.facts.iter().copied().collect();
    let chosen: Vec<Held> = waiting
        .into_iter()
        .filter(|h| named.contains(&h.fact))
        .collect();
    let found: HashSet<i64> = chosen.iter().map(|h| h.fact).collect();
    let mut missing: Vec<i64> = named.difference(&found).copied().collect();
    if !missing.is_empty() {
        missing.sort_unstable();
        return Err(ServiceError::new(
            codes::NOT_WAITING,
            format!(
                "Fact(s) {missing:?} are not waiting for the DJ (decided already, applied, kept, or not known): nothing was done; list them with `wreckordbox review waiting`"
            ),
        ));
    }
    Ok((chosen, watermark))
}

/// A track row as the accept expects it: its revision and its values.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    usn: i64,
    updated_at: String,
    rating: i64,
    colour: i64,
    title: String,
    /// The artist's name.
    artist: String,
    /// The native Genre text.
    genre: String,
    label: String,
}

fn read_row(db: &rbl_db::Library, track: &str) -> Option<Row> {
    db.connection()
        .query_row(
            "SELECT COALESCE(c.rb_local_usn, 0), COALESCE(c.updated_at, ''),
                    COALESCE(c.Rating, 0), COALESCE(CAST(c.ColorID AS INTEGER), 0),
                    COALESCE(c.Title, ''),
                    COALESCE((SELECT a.Name FROM djmdArtist a WHERE a.ID = c.ArtistID), ''),
                    COALESCE((SELECT g.Name FROM djmdGenre g WHERE g.ID = c.GenreID), ''),
                    COALESCE((SELECT l.Name FROM djmdLabel l WHERE l.ID = c.LabelID), '')
             FROM djmdContent c WHERE c.ID = ?1 AND COALESCE(c.rb_local_deleted, 0) = 0",
            [track],
            |r| {
                Ok(Row {
                    usn: r.get(0)?,
                    updated_at: r.get(1)?,
                    rating: r.get(2)?,
                    colour: r.get(3)?,
                    title: r.get(4)?,
                    artist: r.get(5)?,
                    genre: r.get(6)?,
                    label: r.get(7)?,
                })
            },
        )
        .ok()
}

/// Whether `row` holds `value` (a listing's `before`) in `field`.
fn shows(row: &Row, field: Field, value: &Value) -> bool {
    match field {
        Field::Energy => row.rating == native_number(value),
        Field::PrepColour => row.colour == native_number(value),
        Field::Title => value.as_str() == Some(row.title.as_str()),
        Field::Artist => value.as_str() == Some(row.artist.as_str()),
        Field::GenreField => value.as_str() == Some(row.genre.as_str()),
        Field::Label => value.as_str() == Some(row.label.as_str()),
        // A tag's before is the panel selection, already covered by the
        // row token. It is not a column of this content row.
        Field::Tag | Field::FirstBeat => true,
    }
}

type Failure = (Option<LibraryChanged>, ServiceError);

/// `review.accept`: the DJ's own hand set of each chosen Fact's value.
///
/// - Declared: the request names the DJ as its source, and its Run (if it
///   joins one) is the DJ's; nothing is inherited or defaulted.
/// - Bound to the listing the DJ saw: `token` (required) names a listing
///   and its rows; the selection (Facts, filter or `all`) chooses within
///   that listing, and if anything in it changed since (a Fact replaced,
///   moved to another track, no longer waiting, a value changed, a new
///   row) the accept is refused, naming what the selection is now.
/// - Fact commands are kept out from before the check until the write is
///   done ([`exclude`], taken by the caller); the Library's edit gate is
///   held across the selection and the write.
/// - At the write, on the writer's own connection, each row must still be
///   at the revision (USN and `updated_at`) and value read with the
///   selection, so a write from outside the edit gate (a player, rekordbox)
///   is never overwritten: refused, nothing written.
/// - Through the single edit path as ONE asserting edit: one Undo step, one
///   Ledger entry, the DJ's Facts, the host told. Library Protection
///   refuses it.
/// - Should a later value fail, what was written is still recorded (Undo,
///   Ledger, DJ Facts), the index refreshed and the host told, and the
///   answer names what was applied and what was not
///   (`review_partial`). A crash part-way leaves the write's intent with
///   bounded evidence of the chosen tracks (`dj_facts::snapshot`), which
///   recovery reconciles to the DJ's values; its barrier concerns only
///   those tracks.
fn accept(
    library: &OpenLibrary,
    stems: &Stems,
    asked: &Selection,
) -> Result<(Decided, Option<LibraryChanged>), Failure> {
    let early = |error: ServiceError| (None, error);
    the_dj(asked, "accepting a waiting Fact").map_err(early)?;
    if !crate::ledger::by_the_dj() {
        return Err(early(not_the_dj("accepting a waiting Fact")));
    }
    // A large accept is backed up first (wbx-25), outside the edit gate:
    // the selection read here is the one written below, since the listing
    // must still digest to the token the DJ was shown (or each row to its
    // own) under the gate, or nothing is written.
    let (outside, _) = to_accept(library, stems, asked).map_err(early)?;
    let outside: Vec<String> = outside.into_iter().map(|h| h.track).collect();
    if !outside.is_empty() {
        crate::large_run::before_write(library, stems, outside.iter().cloned()).map_err(early)?;
    }
    // The list is read and written under one hold of the edit gate, so no
    // edit made through the edit path comes between them; the backup, if
    // one was taken, is checked still of the moment before (wbx-25).
    let _gate = crate::large_run::bound(library, stems, &outside).map_err(early)?;
    // What Undo would take back before this accept, read under the gate: a
    // single row's Undo receipt is the entry this accept makes, never an
    // older edit's when the accept made none (review 2.2).
    let before = library.latest_ledger_entry();
    let (chosen, watermark) = to_accept(library, stems, asked).map_err(early)?;
    // Tags are applied after the native asserting edit, each as the tag
    // panel's own edit (wbx-45.26): nesting that writer inside this one
    // would be a second history step on a second connection.
    let listed = chosen.clone();
    let tags: Vec<Held> = chosen
        .iter()
        .filter(|held| crate::review_tags::is_tag(held.field))
        .cloned()
        .collect();
    let first_beats: Vec<Held> = chosen
        .iter()
        .filter(|held| crate::review_first_beat::is_first_beat(held.field))
        .cloned()
        .collect();
    let chosen: Vec<Held> = chosen
        .into_iter()
        .filter(|held| {
            !crate::review_tags::is_tag(held.field)
                && !crate::review_first_beat::is_first_beat(held.field)
        })
        .collect();
    if chosen.is_empty() && tags.is_empty() && first_beats.is_empty() {
        return Ok((
            Decided {
                undo_entry: None,
                large_run: None,
                decided: chosen,
                count: 0,
                rejection: None,
                notices: Vec::new(),
            },
            None,
        ));
    }
    let (native_changed, native_applied) = if chosen.is_empty() {
        (None, Vec::new())
    } else {
        accept_natives(library, stems, &chosen, &listed, watermark)?
    };
    settle_tags(
        library,
        stems,
        listed,
        &tags,
        &first_beats,
        native_changed,
        native_applied,
        before,
    )
}

/// The native rows of one accept, as one asserting edit. `listed` includes
/// any tag rows, so a partial names what was not applied.
fn accept_natives(
    library: &OpenLibrary,
    stems: &Stems,
    chosen: &[Held],
    listed: &[Held],
    watermark: i64,
) -> Result<(Option<LibraryChanged>, Vec<i64>), Failure> {
    let early = |error: ServiceError| (None, error);
    let mut tracks: Vec<String> = chosen.iter().map(|h| h.track.clone()).collect();
    tracks.sort();
    tracks.dedup();
    // Each row as it is with the selection: its revision and its value.
    let rows: HashMap<String, Row> = library
        .with_db(|db| {
            Ok(tracks
                .iter()
                .filter_map(|t| read_row(db, t).map(|row| (t.clone(), row)))
                .collect())
        })
        .map_err(early)?;
    for held in chosen {
        let fine = rows
            .get(&held.track)
            .is_some_and(|row| shows(row, held.field, &held.before));
        if !fine {
            return Err(early(changed_error(&format!(
                "track {} is not as the DJ was shown it",
                held.track
            ))));
        }
    }
    let facts_then = facts_state(stems, chosen).map_err(early)?;
    hold("selected");
    let refused = |why: String| DbError::WriteRefused(format!("{CHANGED_MARK}{why}"));
    let mut applied: Vec<i64> = Vec::new();
    let made = library.asserting_edit_refreshing(
        &Touched::Metadata(tracks.clone()),
        refresh_of(chosen, &tracks),
        UNDO_LABEL,
        |writer| {
            // Something recorded wrote one of these tracks since the list was
            // read (an assertion writes no row, so the row alone cannot say).
            let newer = stems
                .with_sidecar_wait(|open| {
                    open.map_or(Ok(false), |sidecar| {
                        sidecar.written_since(watermark, &tracks)
                    })
                })
                .map_err(|e| DbError::WriteRefused(e.message))?
                .map_err(|e| DbError::WriteRefused(e.to_string()))?;
            if newer {
                return Err(refused(
                    "a track was edited while the accept was being made".into(),
                ));
            }
            // The selected tracks' Facts again, under the same hold of Fact
            // commands: none recorded, replaced, moved or marked since.
            match facts_state(stems, chosen) {
                Ok(now) if now == facts_then => {}
                Ok(_) => {
                    return Err(refused(
                        "a Fact of a chosen track changed while the accept was being made".into(),
                    ))
                }
                Err(e) => return Err(DbError::WriteRefused(e.message)),
            }
            // Each row on the writer's own connection: at the revision and
            // value read with the selection, or nothing is written.
            let mut expected = rows.clone();
            for (track, row) in &expected {
                if read_row(writer.library(), track).as_ref() != Some(row) {
                    return Err(refused(format!(
                        "track {track} was written while the accept was being made"
                    )));
                }
            }
            let mut done = Vec::with_capacity(chosen.len());
            let mut failure: Option<DbError> = None;
            for (at, held) in chosen.iter().enumerate() {
                let wrote = write_one(writer, held, expected.get(&held.track), at + 1);
                match wrote {
                    Ok((_, edit, revision)) => {
                        done.push(edit);
                        applied.push(held.fact);
                        // Test: after this value's commit, before the next
                        // value's expectation is set.
                        hold("committed");
                        // Our own write moved the row on: the next value for it
                        // expects exactly the revision this write committed and
                        // the value it wrote, never a row read back now, which
                        // another connection may have written since.
                        if let Some(row) = expected.get_mut(&held.track) {
                            row.usn = revision.usn;
                            row.updated_at = revision.updated_at;
                            let wrote = native_number(&held.after);
                            let text = || held.after.as_str().unwrap_or_default().to_owned();
                            match held.field {
                                Field::Energy => row.rating = wrote,
                                Field::PrepColour => row.colour = wrote,
                                Field::Title => row.title = text(),
                                Field::Artist => row.artist = text(),
                                Field::GenreField => row.genre = text(),
                                Field::Label => row.label = text(),
                                Field::Tag | Field::FirstBeat => {}
                            }
                        }
                        if done.len() == 1 {
                            hold("between");
                        }
                    }
                    Err(e) if done.is_empty() => return Err(e),
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                }
            }
            Ok((failure, done))
        },
    );
    match made {
        Ok((None, changed)) => Ok((Some(changed), applied)),
        Ok((Some(failure), changed)) => {
            let not: Vec<i64> = listed
                .iter()
                .map(|h| h.fact)
                .filter(|f| !applied.contains(f))
                .collect();
            Err((
                Some(changed),
                ServiceError::new(
                    codes::PARTIAL,
                    format!(
                        "the accept stopped part-way ({failure}); applied: {applied:?}, recorded as the DJ's and undoable in one step; not applied: {not:?}, still waiting"
                    ),
                ),
            ))
        }
        Err(e) if e.message.starts_with(CHANGED_MARK) => Err(early(changed_error(
            e.message.trim_start_matches(CHANGED_MARK),
        ))),
        Err(e) => Err(early(e)),
    }
}

/// Applies the tag and first-beat rows after the natives, and assembles the
/// decision. A failure with nothing applied returns that error unchanged.
#[allow(
    clippy::too_many_arguments,
    reason = "native, tag and first-beat rows settled together in one accept"
)]
fn settle_tags(
    library: &OpenLibrary,
    stems: &Stems,
    listed: Vec<Held>,
    tags: &[Held],
    first_beats: &[Held],
    mut changed: Option<LibraryChanged>,
    mut applied: Vec<i64>,
    before: Option<i64>,
) -> Result<(Decided, Option<LibraryChanged>), Failure> {
    match crate::review_tags::apply(library, stems, tags) {
        Ok(next) => {
            if next.is_some() {
                changed = next;
            }
        }
        Err((applied_tags, next, error)) => {
            if next.is_some() {
                changed = next;
            }
            applied.extend(applied_tags);
            if applied.is_empty() {
                return Err((None, error));
            }
            let not: Vec<i64> = listed
                .iter()
                .map(|held| held.fact)
                .filter(|fact| !applied.contains(fact))
                .collect();
            return Err((
                changed,
                ServiceError::new(
                    codes::PARTIAL,
                    format!(
                        "the accept stopped part-way ({error}); applied: {applied:?}, recorded as the DJ's and undoable; not applied: {not:?}, still waiting"
                    ),
                ),
            ));
        }
    }
    applied.extend(tags.iter().map(|held| held.fact));
    let fb_notices = match crate::review_first_beat::apply(library, stems, first_beats) {
        Ok((next, notices)) => {
            if next.is_some() {
                changed = next;
            }
            notices
        }
        Err((applied_fb, next, error)) => {
            if next.is_some() {
                changed = next;
            }
            applied.extend(applied_fb);
            if applied.is_empty() {
                return Err((None, error));
            }
            let not: Vec<i64> = listed
                .iter()
                .map(|held| held.fact)
                .filter(|fact| !applied.contains(fact))
                .collect();
            return Err((
                changed,
                ServiceError::new(
                    codes::PARTIAL,
                    format!(
                        "the accept stopped part-way ({error}); applied: {applied:?}, recorded as the DJ's and undoable; not applied: {not:?}, still waiting"
                    ),
                ),
            ));
        }
    };
    applied.extend(first_beats.iter().map(|held| held.fact));
    let decided: Vec<Held> = listed
        .into_iter()
        .filter(|held| applied.contains(&held.fact))
        .collect();
    Ok((
        Decided {
            undo_entry: if decided.len() == 1 && changed.is_some() {
                library
                    .latest_ledger_entry()
                    .filter(|entry| Some(*entry) != before)
            } else {
                None
            },
            large_run: None,
            count: decided.len(),
            decided,
            rejection: None,
            notices: fb_notices,
        },
        changed,
    ))
}

/// [`listed`] for an accept: refused when it names a title or an artist by
/// a filter, or holds competing proposals (wbx-66 review).
fn to_accept(
    library: &OpenLibrary,
    stems: &Stems,
    asked: &Selection,
) -> Result<(Vec<Held>, i64), ServiceError> {
    by_name(asked)?;
    let (chosen, watermark) = listed(library, stems, asked)?;
    competing(&chosen)?;
    Ok((chosen, watermark))
}

/// Refuses an accept by a filter naming a text field or first beat:
/// those are accepted only by naming their Facts or rows (wbx-66 review).
fn by_name(asked: &Selection) -> Result<(), ServiceError> {
    if asked.facts.is_empty()
        && asked.rows.is_empty()
        && asked.field.is_some_and(|f| {
            crate::review_text::is_text(f) || crate::review_first_beat::is_first_beat(f)
        })
    {
        return Err(bad_request(
            "a proposed text field or first beat is accepted only by naming it: give its Fact (or row), not a filter",
        ));
    }
    Ok(())
}

/// Refuses a selection holding two proposals for one track and field: both
/// cannot be the DJ's value, and writing both would leave the last one
/// written and an Undo step that cannot be taken back (wbx-66 review).
fn competing(chosen: &[Held]) -> Result<(), ServiceError> {
    let mut seen: std::collections::BTreeMap<(String, String), i64> =
        std::collections::BTreeMap::new();
    for h in chosen {
        // Two tag dimensions of one track are different proposals. Two
        // proposals of one dimension are not (wbx-45.26).
        let slot = if crate::review_tags::is_tag(h.field) {
            crate::review_tags::compete_slot(h)
        } else {
            h.field.name().to_owned()
        };
        if let Some(other) = seen.insert((h.track.clone(), slot.clone()), h.fact) {
            return Err(ServiceError::new(
                codes::COMPETING,
                format!(
                    "Facts {other} and {} both propose a {slot} for track {}: choose one; nothing was written",
                    h.fact,
                    h.track
                ),
            ));
        }
    }
    Ok(())
}

/// How the index is refreshed after an accept: a title or an artist is a
/// track column, so the whole index is re-read, while the Ledger's evidence
/// stays the chosen tracks (wbx-66).
fn refresh_of(chosen: &[Held], tracks: &[String]) -> Touched {
    if chosen.iter().any(|h| crate::review_text::is_text(h.field)) {
        Touched::Tracks
    } else {
        Touched::Metadata(tracks.to_vec())
    }
}

/// Writes the `n`-th chosen value through the checked setter: only while
/// its row is at the revision `expected` read, compared again here and
/// then compared and written in one transaction, so a write committed by
/// another connection after the last read is never overwritten.
fn write_one(
    writer: &mut rbl_db::write::Writer,
    held: &Held,
    expected: Option<&Row>,
    n: usize,
) -> Result<(rbl_db::write::Changed, rbl_db::write::TrackEdit, Revision), DbError> {
    let changed = || {
        DbError::WriteRefused(format!(
            "{CHANGED_MARK}track {} was written while the accept was being made",
            held.track
        ))
    };
    let Some(row) = expected else {
        return Err(changed());
    };
    let unchanged = read_row(writer.library(), &held.track).as_ref() == Some(row);
    // Test: after the last comparison, before the write's transaction.
    hold("write");
    if !unchanged {
        return Err(changed());
    }
    if fails_at(n) {
        return Err(DbError::WriteRefused(
            "a test failure (review fail-at)".into(),
        ));
    }
    let after = u8::try_from(native_number(&held.after)).unwrap_or(0);
    let revision = Revision {
        usn: row.usn,
        updated_at: row.updated_at.clone(),
    };
    let text = held.after.as_str().unwrap_or_default();
    let wrote = match held.field {
        Field::Energy => {
            writer.set_track_if_unchanged(&held.track, CheckedField::Rating(after), &revision)
        }
        Field::PrepColour => {
            writer.set_track_if_unchanged(&held.track, CheckedField::Colour(after), &revision)
        }
        Field::Title => {
            writer.set_text_if_unchanged(&held.track, CheckedText::Title, text, &revision)
        }
        Field::Artist => {
            writer.set_text_if_unchanged(&held.track, CheckedText::Artist, text, &revision)
        }
        Field::GenreField => {
            writer.set_text_if_unchanged(&held.track, CheckedText::Genre, text, &revision)
        }
        Field::Label => {
            writer.set_text_if_unchanged(&held.track, CheckedText::Label, text, &revision)
        }
        Field::Tag => Err(DbError::WriteRefused(
            "a tag is applied through the tag panel, not as a track column".into(),
        )),
        Field::FirstBeat => Err(DbError::WriteRefused(
            "a first beat is applied through the beat grid editor, not as a track column".into(),
        )),
    };
    wrote.map_err(|e| match e {
        DbError::Conflict(why) => DbError::WriteRefused(format!("{CHANGED_MARK}{why}")),
        other => other,
    })
}

/// Every Fact of the chosen fields on the chosen tracks, as it stands:
/// its identity, attachment, value, source, confidence and eligibility.
fn facts_state(stems: &Stems, chosen: &[Held]) -> Result<Vec<Value>, ServiceError> {
    let tracks: HashSet<&str> = chosen.iter().map(|h| h.track.as_str()).collect();
    let mut kinds: Vec<&str> = chosen.iter().map(|h| h.field.name()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let mut state = Vec::new();
    stems
        .with_sidecar_wait(|open| -> Result<(), String> {
            let Some(sidecar) = open else { return Ok(()) };
            for kind in &kinds {
                for f in sidecar.facts_of_kind(kind).map_err(|e| e.to_string())? {
                    if tracks.contains(f.track_id.as_str()) {
                        state.push(json!([
                            f.id,
                            f.track_id,
                            f.kind,
                            f.value,
                            f.source,
                            f.confidence,
                            f.stale_at,
                            f.superseded_at,
                            f.superseded_by
                        ]));
                    }
                }
            }
            Ok(())
        })?
        .map_err(failed)?;
    state.sort_by_key(|v| v[0].as_i64());
    Ok(state)
}

fn changed_error(why: &str) -> ServiceError {
    ServiceError::new(
        codes::CHANGED,
        format!("{why}: nothing was written; list the waiting Facts again"),
    )
}

fn offered(held: &Held) -> Offered {
    Offered {
        fact: held.fact,
        track: held.track.clone(),
        field: if crate::review_tags::is_tag(held.field) {
            crate::review_tags::rejection_of(held).0
        } else {
            held.field.name().to_owned()
        },
        value: held.after.clone(),
        canonical: if crate::review_text::is_text(held.field) {
            crate::review_text::canonical(held.after.as_str().unwrap_or_default())
        } else if crate::review_tags::is_tag(held.field) {
            crate::review_tags::rejection_of(held).1
        } else if crate::review_first_beat::is_first_beat(held.field) {
            crate::review_first_beat::rejection_canonical(held)
        } else {
            native_number(&held.after)
        },
        source: held.source.clone(),
        confidence: held.confidence,
    }
}

fn failed(why: impl std::fmt::Display) -> ServiceError {
    ServiceError::new(crate::stems::codes::SIDECAR_FAILED, why.to_string())
}

fn reject(
    library: &OpenLibrary,
    stems: &Stems,
    request: &Request,
    asked: &Selection,
) -> Result<Value, ServiceError> {
    let source = the_dj(asked, "rejecting a waiting Fact")?;
    if asked.token.is_some() {
        return Err(bad_request("token is for review.accept"));
    }
    let (chosen, _) = if asked.rows.is_empty() {
        chosen(library, stems, asked)?
    } else {
        if asked.ways() != 1 || asked.rejection.is_some() {
            return Err(bad_request(
                "rows cannot be combined with another selection",
            ));
        }
        listed_rows(library, stems, &asked.rows, asked.skip_changed)?
    };
    if chosen.is_empty() {
        return Ok(json!(Decided {
            undo_entry: None,
            large_run: None,
            decided: chosen,
            count: 0,
            rejection: None,
            notices: Vec::new(),
        }));
    }
    let rows: Vec<Offered> = chosen.iter().map(offered).collect();
    let command = json!({"name": request.command, "args": request.args});
    // A Fact is waiting only where a Sidecar holds it.
    let sidecar = stems
        .sidecar_if_made()?
        .ok_or_else(|| failed("there is no Sidecar to record the rejection in"))?;
    match sidecar
        .reject_in_run(&rows, &source, &command, crate::ledger::joined_run())
        .map_err(failed)?
    {
        Ok(rejection) => {
            let facts: Vec<i64> = chosen.iter().map(|h| h.fact).collect();
            crate::review_runs::decided(stems, "rejected", &facts);
            Ok(json!(Decided {
                undo_entry: None,
                large_run: None,
                count: chosen.len(),
                decided: chosen,
                rejection: Some(rejection),
                notices: Vec::new(),
            }))
        }
        Err(NotRecorded::NotTheDj | NotRecorded::Nothing) => {
            Err(not_the_dj("rejecting a waiting Fact"))
        }
    }
}

/// Every suggestion standing rejected, read without making a Sidecar.
pub(crate) fn standing_rejections(stems: &Stems) -> Result<Vec<Rejected>, ServiceError> {
    stems
        .with_sidecar_wait(|open| -> Result<_, String> {
            let text = |e: wreckordbox_sidecar::SidecarError| e.to_string();
            match open {
                Some(sidecar) => sidecar.rejections().map_err(text),
                None => match FactsSnapshot::open(stems.sidecar_dir()).map_err(text)? {
                    FactsSnapshot::Absent => Ok(Vec::new()),
                    FactsSnapshot::Unknown(why) => Err(why),
                    FactsSnapshot::Open(reader) => reader.rejections().map_err(text),
                },
            }
        })?
        .map_err(failed)
}

fn field_of(name: &str) -> Option<Field> {
    serde_json::from_value(json!(name)).ok()
}

fn rejected_matching(stems: &Stems, asked: &Selection) -> Result<Vec<Rejected>, ServiceError> {
    Ok(standing_rejections(stems)?
        .into_iter()
        .filter(|r| {
            let o = &r.offered;
            // The saved tag payload identifies its dimension even if that
            // dimension shares a native field's name.
            let field = if o.value.get("dimension").is_some() {
                Field::Tag
            } else {
                field_of(&o.field).unwrap_or(Field::Tag)
            };
            asked.matches(&o.track, field, &o.source, o.confidence)
        })
        .collect())
}

fn rejected(stems: &Stems, asked: &Selection) -> Result<Value, ServiceError> {
    if asked.ways() != usize::from(asked.filtered())
        || asked.source.is_some()
        || asked.token.is_some()
    {
        return Err(bad_request(
            "review.rejected takes only a filter: tracks, field, from, at_least",
        ));
    }
    let rejected = rejected_matching(stems, asked)?;
    Ok(json!(RejectedList {
        kinds_warning: crate::facts::declared_kinds(stems).err().map(|e| e.message),
        count: rejected.len(),
        rejected,
    }))
}

fn reopen(stems: &Stems, request: &Request, asked: &Selection) -> Result<Value, ServiceError> {
    let source = the_dj(asked, "reopening a rejection")?;
    if asked.ways() != 1 || asked.token.is_some() {
        return Err(bad_request(
            "name exactly one of: the Facts rejected (facts), a filter (tracks, field, from, at_least), all, or one rejection (its Ledger entry)",
        ));
    }
    let standing = standing_rejections(stems)?;
    let chosen: Vec<Rejected> = if !asked.facts.is_empty() {
        let named: HashSet<i64> = asked.facts.iter().copied().collect();
        let chosen: Vec<Rejected> = standing
            .into_iter()
            .filter(|r| named.contains(&r.offered.fact))
            .collect();
        if chosen.len() < named.len() {
            return Err(ServiceError::new(
                codes::NOT_WAITING,
                "a Fact named is not standing rejected: nothing was reopened; list them with `wreckordbox review rejected`",
            ));
        }
        chosen
    } else if let Some(entry) = asked.rejection {
        standing
            .into_iter()
            .filter(|r| r.rejection.entry == entry)
            .collect()
    } else if asked.all {
        standing
    } else {
        rejected_matching(stems, asked)?
    };
    if chosen.is_empty() {
        return Ok(json!(Reopened {
            reopened: chosen,
            count: 0,
            reopening: None,
        }));
    }
    let rows: Vec<Offered> = chosen.iter().map(|r| r.offered.clone()).collect();
    let command = json!({"name": request.command, "args": request.args});
    let sidecar = stems
        .sidecar_if_made()?
        .ok_or_else(|| failed("there is no Sidecar to record the reopening in"))?;
    match sidecar
        .reopen_in_run(&rows, &source, &command, crate::ledger::joined_run())
        .map_err(failed)?
    {
        Ok(reopening) => {
            let facts: Vec<i64> = chosen.iter().map(|r| r.offered.fact).collect();
            crate::review_runs::decided(stems, "reopened", &facts);
            Ok(json!(Reopened {
                count: chosen.len(),
                reopened: chosen,
                reopening: Some(reopening),
            }))
        }
        Err(_) => Err(not_the_dj("reopening a rejection")),
    }
}
