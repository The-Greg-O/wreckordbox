//! What an agent is told about its own proposals, so none goes stale or is
//! hidden without a word:
//!
//! - **Stale.** A waiting Fact that can no longer be accepted as it stands:
//!   a `first_beat` proposal measured against a beat grid that has since
//!   been edited, or a Measurement whose track's audio is no longer the
//!   audio it was made from. `review.waiting` marks each ([`of_rows`]), and
//!   [`STALE`] (`facts.stale`) lists them, for one source when asked, so an
//!   agent re-measures its own. The other fields in Review (Energy, Prep
//!   colour, titles, artists, the Genre field, tags) are compared with the
//!   Library as it is at each listing, so they never go stale.
//! - **Previously rejected.** The DJ's rejection is of a suggestion (track,
//!   field, value, source): the same value from the same source is recorded
//!   but never shown again. `facts.record` says so in `warnings`
//!   ([`annotate`]), and [`PREVIEW`] (`facts.preview`, the dry run) says it
//!   before anything is recorded.
//!
//! Everything here reads; nothing is written.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wreckordbox_sidecar::review::Rejected;
use wreckordbox_sidecar::Source;

use crate::facts::{RecordFacts, SourceArg};
use crate::library::OpenLibrary;
use crate::projection::{Field, Held};
use crate::protocol::{codes, Request, ServiceError};
use crate::stems::{ParentAudio, Stems};

/// `{from?, tracks?}`; answers a [`StaleList`].
pub const STALE: &str = "facts.stale";
/// The arguments of `facts.record`; answers a [`Preview`]. Writes nothing.
pub const PREVIEW: &str = "facts.preview";

/// Why a first-beat proposal can no longer be accepted as it stands.
pub const GRID_CHANGED: &str = "grid changed since measured";
/// Why a Measurement is never projected.
pub const AUDIO_CHANGED: &str = "audio changed since measured";

pub(crate) fn answers(command: &str) -> bool {
    matches!(command, STALE | PREVIEW)
}

/// The arguments of [`STALE`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StaleArgs {
    /// Only Facts from this source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<SourceArg>,
    /// Only these tracks.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<String>,
}

/// One Fact that can no longer be accepted or projected as it stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StaleFact {
    pub fact: i64,
    pub track: String,
    pub title: String,
    /// The field it proposes: `first_beat`, `energy`, ...
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// [`GRID_CHANGED`] or [`AUDIO_CHANGED`].
    pub why: String,
    /// It is listed in Review, where accepting it would be refused.
    pub waiting: bool,
    /// What to do about it.
    pub remedy: String,
}

/// The answer of [`STALE`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StaleList {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds_warning: Option<String>,
    pub stale: Vec<StaleFact>,
    pub count: usize,
}

/// A value the DJ already rejected from this source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warning {
    /// The Fact just recorded; none in a dry run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact: Option<i64>,
    pub track: String,
    pub kind: String,
    pub value: Value,
    /// The day of the rejection, `YYYY-MM-DD` (UTC).
    pub rejected_on: String,
    /// The rejection's Ledger entry.
    pub rejection: i64,
    pub message: String,
}

/// The answer of [`PREVIEW`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    pub dry_run: bool,
    /// How many Facts `facts.record` would record: all of them passed its
    /// checks.
    pub would_record: usize,
    pub warnings: Vec<Warning>,
}

/// Why a first-beat row cannot be accepted as it stands, from the row
/// alone: the grid it was measured against is not the grid now.
fn grid_changed(held: &Held) -> bool {
    held.field == Field::FirstBeat
        && matches!(
            (held.before["grid_hash"].as_str(), held.after["grid_hash"].as_str()),
            (Some(now), Some(measured)) if now != measured
        )
}

/// The listed rows that can no longer be accepted as they stand, by Fact,
/// with why.
pub(crate) fn of_rows(rows: &[Held]) -> BTreeMap<i64, String> {
    rows.iter()
        .filter(|held| grid_changed(held))
        .map(|held| (held.fact, GRID_CHANGED.to_owned()))
        .collect()
}

fn bad_arguments(command: &str, error: &serde_json::Error) -> ServiceError {
    ServiceError::new(
        codes::BAD_REQUEST,
        format!("bad arguments to {command}: {error}"),
    )
}

fn arguments<T: serde::de::DeserializeOwned + Default>(
    request: &Request,
) -> Result<T, ServiceError> {
    if request.args.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(request.args.clone()).map_err(|e| bad_arguments(&request.command, &e))
}

/// Answers [`STALE`] or [`PREVIEW`].
pub(crate) fn answer(
    library: &OpenLibrary,
    stems: &Arc<Stems>,
    request: &Request,
    lookup: &dyn Fn(&str) -> Result<ParentAudio, ServiceError>,
) -> Result<Value, ServiceError> {
    let answer = if request.command == STALE {
        serde_json::to_value(stale(library, stems, &arguments(request)?)?)
    } else {
        serde_json::to_value(preview(library, stems, arguments(request)?, lookup)?)
    };
    answer.map_err(|e| ServiceError::new(codes::SERVICE_FAILED, e.to_string()))
}

fn stale(
    library: &OpenLibrary,
    stems: &Stems,
    asked: &StaleArgs,
) -> Result<StaleList, ServiceError> {
    let from = asked.from.as_ref().map(crate::facts::source).transpose()?;
    let wanted = |source: Option<&Source>| match (&from, source) {
        (None, _) => true,
        (Some(from), Some(source)) => from == source,
        (Some(_), None) => false,
    };
    let mut found = Vec::new();
    for held in crate::review::waiting_rows(library, stems, &asked.tracks)? {
        if grid_changed(&held) && wanted(Some(&held.source)) {
            found.push(StaleFact {
                fact: held.fact,
                remedy: format!(
                    "measure again against the grid as it is now (`wreckordbox grid first-beat {}`) and \
                     record the new value; it replaces this Fact",
                    held.track
                ),
                track: held.track,
                title: held.title,
                field: held.field.name().to_owned(),
                source: Some(held.source),
                why: GRID_CHANGED.to_owned(),
                waiting: true,
            });
        }
    }
    // A Measurement of other audio than the track's now: Projection lists
    // it as never projected, and it is not offered in Review.
    let (report, _) = crate::projection::dry_run(library, stems, asked.tracks.clone())?;
    let sidecar = stems.sidecar_if_made()?;
    for unusable in report.stale {
        let source = sidecar
            .as_ref()
            .and_then(|sidecar| sidecar.fact(unusable.fact).ok().flatten())
            .map(|fact| fact.source);
        if !wanted(source.as_ref()) {
            continue;
        }
        found.push(StaleFact {
            fact: unusable.fact,
            track: unusable.track,
            title: unusable.title,
            field: unusable.field.name().to_owned(),
            source,
            why: AUDIO_CHANGED.to_owned(),
            waiting: false,
            remedy:
                "the track's audio file changed: measure again from the audio as it is now and \
                     record the new value"
                    .to_owned(),
        });
    }
    Ok(StaleList {
        kinds_warning: crate::facts::declared_kinds(stems).err().map(|e| e.message),
        count: found.len(),
        stale: found,
    })
}

/// The number a rejection of this value from `kind` would be keyed on, and
/// the rejection's field; `None` for a kind that is never offered in
/// Review (it cannot have been rejected).
fn canonical(
    library: &OpenLibrary,
    stems: &Stems,
    kind: &str,
    value: &Value,
) -> Result<Option<(String, i64)>, ServiceError> {
    let field: Option<Field> = serde_json::from_value(json!(kind)).ok();
    Ok(match field {
        Some(Field::FirstBeat) => crate::review_first_beat::parsed_proposal(value).map(|parsed| {
            (
                kind.to_owned(),
                crate::review_first_beat::canonical(parsed.time_ms, parsed.shift_beats),
            )
        }),
        Some(Field::Energy) => value
            .as_i64()
            .filter(|stars| (1..=5).contains(stars))
            .map(|stars| (kind.to_owned(), stars)),
        Some(Field::PrepColour) => value.as_str().and_then(|name| {
            rbl_index::COLOR_NAMES
                .iter()
                .position(|colour| colour.eq_ignore_ascii_case(name.trim()))
                .and_then(|position| i64::try_from(position + 1).ok())
                .map(|id| (kind.to_owned(), id))
        }),
        Some(field)
            if crate::review_text::is_text(field)
                && (field != Field::Label || crate::review_text::native_label_available(stems)) =>
        {
            value
                .as_str()
                .map(|text| (kind.to_owned(), crate::review_text::canonical(text)))
        }
        // A tag: its kind is a dimension of the tag panel.
        _ => {
            let panel = crate::tag_panel::Panel::read(library, stems)?;
            panel
                .dimensions()
                .iter()
                .find(|dimension| dimension.id == kind)
                .and_then(|dimension| {
                    let delta = crate::tag_panel::parse_tag_proposal(dimension, value)?;
                    Some((
                        dimension.id.clone(),
                        crate::review_tags::canonical_delta(
                            &dimension.id,
                            &delta.add,
                            &delta.remove,
                        ),
                    ))
                })
        }
    })
}

/// The standing rejection of exactly this suggestion, when there is one.
fn rejected_before<'a>(
    library: &OpenLibrary,
    stems: &Stems,
    rejections: &'a [Rejected],
    track: &str,
    kind: &str,
    value: &Value,
    source: &Source,
) -> Result<Option<&'a Rejected>, ServiceError> {
    // Most tracks have no rejection: nothing is resolved for them.
    if !rejections
        .iter()
        .any(|r| r.offered.track == track && &r.offered.source == source)
    {
        return Ok(None);
    }
    let Some((field, number)) = canonical(library, stems, kind, value)? else {
        return Ok(None);
    };
    Ok(rejections.iter().find(|r| {
        r.offered.track == track
            && r.offered.field == field
            && r.offered.canonical == number
            && &r.offered.source == source
    }))
}

fn warning(
    rejected: &Rejected,
    fact: Option<i64>,
    track: &str,
    kind: &str,
    value: &Value,
) -> Warning {
    let rejected_on =
        crate::whereabouts::date(u64::try_from(rejected.rejection.at / 1000).unwrap_or(0));
    let recorded = if fact.is_some() {
        "recorded but not shown"
    } else {
        "it would be recorded but not shown"
    };
    Warning {
        fact,
        track: track.to_owned(),
        kind: kind.to_owned(),
        value: value.clone(),
        message: format!(
            "previously rejected on {rejected_on}: {recorded}; propose a different value or ask the DJ"
        ),
        rejected_on,
        rejection: rejected.rejection.entry,
    }
}

/// Adds `warnings` to what `facts.record` answered: one for each Fact just
/// recorded whose value the DJ already rejected from its source. A failure
/// to read the rejections is not the recording's failure: it is left out.
pub(crate) fn annotate(library: &OpenLibrary, stems: &Stems, recorded: &mut Value) {
    let Ok(rejections) = crate::review::standing_rejections(stems) else {
        return;
    };
    if rejections.is_empty() {
        return;
    }
    let Ok(facts) = serde_json::from_value::<Vec<crate::facts::Fact>>(recorded["facts"].clone())
    else {
        return;
    };
    let mut warnings = Vec::new();
    for fact in &facts {
        if let Ok(Some(rejected)) = rejected_before(
            library,
            stems,
            &rejections,
            &fact.track_id,
            &fact.kind,
            &fact.value,
            &fact.source,
        ) {
            warnings.push(warning(
                rejected,
                Some(fact.id),
                &fact.track_id,
                &fact.kind,
                &fact.value,
            ));
        }
    }
    if !warnings.is_empty() {
        recorded["warnings"] = json!(warnings);
    }
}

/// `facts.record` without the recording: every check it makes, and the
/// warnings it would give.
fn preview(
    library: &OpenLibrary,
    stems: &Arc<Stems>,
    record: RecordFacts,
    lookup: &dyn Fn(&str) -> Result<ParentAudio, ServiceError>,
) -> Result<Preview, ServiceError> {
    if record.facts.is_empty() {
        return Err(ServiceError::new(
            codes::BAD_REQUEST,
            "there are no Facts to record",
        ));
    }
    let given = record
        .source
        .as_ref()
        .map(crate::facts::source)
        .transpose()?;
    let of_run = record
        .run
        .map(|id| crate::facts::open_run(stems, id))
        .transpose()?
        .map(|run| run.source);
    let default = given.or(of_run);
    let rejections = crate::review::standing_rejections(stems)?;
    let many = record.facts.len() > 1;
    let mut warnings = Vec::new();
    let would_record = record.facts.len();
    for (at, fact) in record.facts.into_iter().enumerate() {
        let numbered = |error: ServiceError| {
            if many {
                ServiceError::new(&error.code, format!("Fact {}: {}", at + 1, error.message))
            } else {
                error
            }
        };
        let source = fact
            .source
            .as_ref()
            .map(crate::facts::source)
            .transpose()
            .map_err(numbered)?
            .or_else(|| default.clone())
            .ok_or_else(|| {
                ServiceError::new(
                    crate::facts::codes::INVALID_SOURCE,
                    "say who the Facts are from: a source (dj, agent, tool or web, with a name), or a Run to record in",
                )
            })?;
        let confidence = fact.confidence.or(record.confidence).unwrap_or(1.0);
        let (track, kind, value) = (fact.track.clone(), fact.kind.clone(), fact.value.clone());
        let checked =
            crate::facts::checked(stems, fact, &source, confidence, lookup).map_err(numbered)?;
        if let Some(rejected) = rejected_before(
            library,
            stems,
            &rejections,
            &checked.track_id,
            &kind,
            &checked.value,
            &source,
        )? {
            warnings.push(warning(rejected, None, &track, &kind, &value));
        }
    }
    Ok(Preview {
        dry_run: true,
        would_record,
        warnings,
    })
}
