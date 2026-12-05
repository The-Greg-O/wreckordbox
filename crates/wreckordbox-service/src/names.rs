//! `names.check` and `names.propose`: every departure from the Name style
//! in the Library, and the certain fixes proposed as Facts for Review.
//!
//! The rules are [`crate::name_style`], pure; this module only reads the
//! tracks' texts for them and records what they propose.
//!
//! `names.check` writes nothing: not the Library, not the Sidecar (which it
//! reads as a snapshot when the service has not opened it). `names.propose`
//! records each proposal as a `title` or `artist` Fact (and a `label` Fact
//! where a text kind of that name is declared), so it waits in Review for
//! the DJ; it never changes the Library, and Library Protection does not
//! refuse it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wreckordbox_sidecar::precedence::Rules;
use wreckordbox_sidecar::review::Suggestion;
use wreckordbox_sidecar::{Fact, FactsSnapshot, Kinds, Run, SourceKind, ValueType};

use crate::facts::{self, FactToRecord, RecordFacts, Recorded, SourceArg};
use crate::file_tags::WithLibrary;
use crate::name_style::{self, Code, Field, Finding, Proposal, Track};
use crate::protocol::{codes, Request, ServiceError};
use crate::stems::{self, ParentAudio, Stems};

/// Command names.
pub mod commands {
    /// A [`CheckNames`](super::CheckNames); answers a
    /// [`NamesChecked`](super::NamesChecked). Writes nothing.
    pub const NAMES_CHECK: &str = "names.check";
    /// A [`ProposeNames`](super::ProposeNames); answers a
    /// [`NamesProposed`](super::NamesProposed). Records Facts in the
    /// Sidecar; never changes the Library.
    pub const NAMES_PROPOSE: &str = "names.propose";
}

/// Findings in one answer, unless `limit` says otherwise.
pub const DEFAULT_LIMIT: usize = 100;
/// The most findings one answer holds.
pub const MAX_LIMIT: usize = 500;
/// The most tracks one finding (and one of its spellings) names; its
/// counts say how many there are.
pub const MOST_TRACKS_NAMED: usize = 25;
/// The most proposals `names.check` lists; `proposals_total` counts all.
pub const MOST_PROPOSALS_LISTED: usize = 200;
/// The most Facts one `names.propose` records; `remaining` counts the rest,
/// which the next call proposes.
pub const MOST_PROPOSED: usize = 500;

/// Who proposes when nobody says: the rules themselves.
pub const DEFAULT_SOURCE: &str = "names";

/// The arguments of `names.check`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckNames {
    /// Only what concerns these tracks, checked against the whole Library.
    /// Empty: the whole Library.
    #[serde(default, alias = "tracks", skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    /// The most findings to answer ([`DEFAULT_LIMIT`], at most [`MAX_LIMIT`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    /// How many findings to pass over first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
}

/// What `names.check` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamesChecked {
    /// `library` or `tracks`: what the findings concern. Either way every
    /// track of the Library is the evidence.
    pub scope: String,
    /// How many tracks the Library holds.
    pub library_tracks: usize,
    /// How many findings there are, whatever `limit` is.
    pub total: usize,
    /// How many findings of each code.
    pub counts: BTreeMap<String, usize>,
    /// Most certain first: those with a fix proposed before those only
    /// reported.
    pub findings: Vec<Finding>,
    pub offset: usize,
    pub limit: usize,
    /// The `offset` of the next findings; absent after the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
    /// What `names.propose` would record: one value for each track's field
    /// with every certain fix made (at most [`MOST_PROPOSALS_LISTED`]).
    pub proposals: Vec<Proposal>,
    pub proposals_total: usize,
    /// Whether a text kind `label` is declared, so that a label's fix can
    /// be proposed as a Fact and a track's standing `label` Fact is read
    /// when its Label field is empty.
    pub label_kind: bool,
}

/// The arguments of `names.propose`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposeNames {
    /// Only these tracks' proposals. Empty: the whole Library's.
    #[serde(default, alias = "tracks", skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    /// The open Run to record in. Left out, a Run is made for this command
    /// alone and ended with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<i64>,
    /// Who proposes. Left out: the Run's source, or `tool:names`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceArg>,
    /// What the Run made for this command is called. Not with `run`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Say what would be proposed and record nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
}

/// One proposal recorded (or, in a dry run, to be recorded).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposed {
    pub track: String,
    /// The field, which is the Fact's kind.
    pub field: Field,
    pub value: String,
    pub proposed: String,
    pub codes: Vec<Code>,
    pub confidence: f64,
    /// The Fact's reason, as Review shows it.
    pub reason: String,
    /// The Fact recorded; absent in a dry run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact: Option<i64>,
}

/// One proposal not recorded, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    pub track: String,
    pub field: Field,
    pub proposed: String,
    /// `already_proposed`: the same value already waits as a Fact.
    /// `rejected`: the DJ rejected this value for this track.
    /// `no_kind`: there is no kind of Fact for the field (album always; a
    /// label while no text kind `label` is declared): reported only.
    pub because: String,
}

/// What `names.propose` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamesProposed {
    /// The Run the Facts are in; absent when nothing was recorded.
    pub run: Option<Run>,
    /// True when the Run was made for this command (and ended with it).
    pub created_run: bool,
    pub dry_run: bool,
    pub proposed: Vec<Proposed>,
    pub skipped: Vec<Skipped>,
    /// How many proposals were left for the next call, past
    /// [`MOST_PROPOSED`].
    pub remaining: usize,
    pub label_kind: bool,
    /// In words, what was reported and not proposed, when anything was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Whether `command` is one of this module's.
pub(crate) fn answers(command: &str) -> bool {
    matches!(
        command,
        commands::NAMES_CHECK | commands::NAMES_PROPOSE
    )
}

/// Answers one of this module's commands. `with` takes the Library's lock
/// only to read the tracks' texts; `lookup` finds one track, for the
/// recording.
pub(crate) fn answer(
    stems: &Arc<Stems>,
    request: &Request,
    with: &WithLibrary<'_>,
    lookup: &dyn Fn(&str) -> Result<ParentAudio, ServiceError>,
) -> Result<Value, ServiceError> {
    let answer = if request.command == commands::NAMES_CHECK {
        serde_json::to_value(check(stems, &facts::arguments(request)?, with)?)
    } else {
        serde_json::to_value(propose(
            stems,
            request,
            facts::arguments(request)?,
            with,
            lookup,
        )?)
    };
    answer.map_err(|e| ServiceError::new(codes::SERVICE_FAILED, e.to_string()))
}

/// What both commands start from: the rules' answer for the tracks asked
/// about, and what the Sidecar holds that bears on it.
struct Read {
    library_tracks: usize,
    checked: name_style::Checked,
    label_kind: bool,
    sidecar: SidecarRead,
}

/// The Facts of the kinds a proposal is recorded as, and the suggestions
/// standing rejected.
#[derive(Default)]
struct SidecarRead {
    facts: HashMap<&'static str, Vec<Fact>>,
    rejected: std::collections::HashSet<Suggestion>,
}

const KINDS: [&str; 3] = ["title", "artist", "label"];

fn read(stems: &Stems, ids: &[String], with: &WithLibrary<'_>) -> Result<Read, ServiceError> {
    let kinds = Kinds::load(stems.sidecar_dir()).map_err(|e| facts::sidecar_error(&e))?;
    let label_kind = kinds
        .get("label")
        .is_some_and(|kind| kind.value == ValueType::Text && !kind.reserved);
    let sidecar = read_sidecar(stems, label_kind)?;
    let mut tracks = library_tracks(with)?;
    if label_kind {
        fill_labels(stems, &sidecar, &mut tracks)?;
    }
    let mut checked = name_style::check(&tracks);
    if !ids.is_empty() {
        let known: BTreeSet<&str> = tracks.iter().map(|track| track.id.as_str()).collect();
        if let Some(missing) = ids.iter().find(|id| !known.contains(id.as_str())) {
            return Err(ServiceError::new(
                codes::TRACK_NOT_FOUND,
                format!("there is no track {missing} in the Library"),
            ));
        }
        checked = checked.about(&ids.iter().cloned().collect());
    }
    Ok(Read {
        library_tracks: tracks.len(),
        checked,
        label_kind,
        sidecar,
    })
}

/// Every track's names as the Library holds them, in the Library's order.
fn library_tracks(with: &WithLibrary<'_>) -> Result<Vec<Track>, ServiceError> {
    let mut out: Option<Result<Vec<Track>, ServiceError>> = None;
    with(&mut |library| {
        out = Some(library.with_db(|db| {
            let damaged = |e: rusqlite::Error| {
                ServiceError::new(codes::LIBRARY_DAMAGED, e.to_string())
            };
            let mut statement = db
                .connection()
                .prepare(
                    "SELECT c.ID, COALESCE(c.Title, ''),
                            COALESCE((SELECT a.Name FROM djmdArtist a WHERE a.ID = c.ArtistID), ''),
                            COALESCE((SELECT l.Name FROM djmdLabel l WHERE l.ID = c.LabelID), ''),
                            COALESCE((SELECT b.Name FROM djmdAlbum b WHERE b.ID = c.AlbumID), '')
                     FROM djmdContent c WHERE COALESCE(c.rb_local_deleted, 0) = 0
                     ORDER BY CAST(c.ID AS INTEGER), c.ID",
                )
                .map_err(damaged)?;
            let rows = statement
                .query_map([], |r| {
                    Ok(Track {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        artist: r.get(2)?,
                        label: r.get(3)?,
                        album: r.get(4)?,
                        label_from_fact: false,
                    })
                })
                .map_err(damaged)?
                .collect::<rusqlite::Result<Vec<Track>>>()
                .map_err(damaged)?;
            Ok(rows)
        }));
    })?;
    out.unwrap_or_else(|| {
        Err(ServiceError::new(
            codes::SERVICE_FAILED,
            "the Library was not read",
        ))
    })
}

/// A read: no Sidecar made, migrated or tidied.
fn read_sidecar(stems: &Stems, label_kind: bool) -> Result<SidecarRead, ServiceError> {
    let failed = |why: String| ServiceError::new(stems::codes::SIDECAR_FAILED, why);
    let wanted = || {
        KINDS
            .into_iter()
            .filter(move |kind| label_kind || *kind != "label")
    };
    stems
        .with_sidecar_wait(|open| -> Result<SidecarRead, String> {
            let text = |e: wreckordbox_sidecar::SidecarError| e.to_string();
            let mut read = SidecarRead::default();
            match open {
                Some(sidecar) => {
                    for kind in wanted() {
                        read.facts
                            .insert(kind, sidecar.facts_of_kind(kind).map_err(text)?);
                    }
                    read.rejected = sidecar.rejected_suggestions().map_err(text)?;
                }
                None => match FactsSnapshot::open(stems.sidecar_dir()).map_err(text)? {
                    FactsSnapshot::Absent => {}
                    FactsSnapshot::Unknown(why) => return Err(why),
                    FactsSnapshot::Open(reader) => {
                        for kind in wanted() {
                            read.facts
                                .insert(kind, reader.facts_of_kind(kind).map_err(text)?);
                        }
                        read.rejected = reader.rejected_suggestions().map_err(text)?;
                    }
                },
            }
            Ok(read)
        })?
        .map_err(failed)
}

/// Gives each track whose Label field is empty its standing `label` Fact.
fn fill_labels(
    stems: &Stems,
    sidecar: &SidecarRead,
    tracks: &mut [Track],
) -> Result<(), ServiceError> {
    let Some(labels) = sidecar.facts.get("label").filter(|facts| !facts.is_empty()) else {
        return Ok(());
    };
    let rules = Rules::load(stems.sidecar_dir())
        .map_err(|why| ServiceError::new(crate::standing::RULES_INVALID, why))?;
    let mut by_track: HashMap<&str, Vec<Fact>> = HashMap::new();
    for fact in labels {
        by_track
            .entry(fact.track_id.as_str())
            .or_default()
            .push(fact.clone());
    }
    for track in tracks {
        if !track.label.trim().is_empty() {
            continue;
        }
        let Some(facts) = by_track.get(track.id.as_str()) else {
            continue;
        };
        if let (Some(standing), _) = rules.standing(facts) {
            if let Some(label) = standing.value.as_str() {
                label.clone_into(&mut track.label);
                track.label_from_fact = true;
            }
        }
    }
    Ok(())
}

fn check(
    stems: &Stems,
    asked: &CheckNames,
    with: &WithLibrary<'_>,
) -> Result<NamesChecked, ServiceError> {
    let read = read(stems, &asked.ids, with)?;
    let limit = asked.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let offset = asked.offset.unwrap_or(0);
    let total = read.checked.findings.len();
    let mut counts: BTreeMap<String, usize> = Code::ALL
        .iter()
        .map(|code| (code.name().to_owned(), 0))
        .collect();
    for finding in &read.checked.findings {
        *counts.entry(finding.code.name().to_owned()).or_default() += 1;
    }
    let findings: Vec<Finding> = read
        .checked
        .findings
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|mut finding| {
            finding.tracks.truncate(MOST_TRACKS_NAMED);
            for written in &mut finding.written {
                written.tracks.truncate(MOST_TRACKS_NAMED);
            }
            finding
        })
        .collect();
    let end = offset.saturating_add(findings.len());
    let proposals_total = read.checked.proposals.len();
    let mut proposals = read.checked.proposals;
    proposals.truncate(MOST_PROPOSALS_LISTED);
    Ok(NamesChecked {
        scope: if asked.ids.is_empty() {
            "library"
        } else {
            "tracks"
        }
        .to_owned(),
        library_tracks: read.library_tracks,
        total,
        counts,
        next_offset: (end < total && !findings.is_empty()).then_some(end),
        findings,
        offset,
        limit,
        proposals,
        proposals_total,
        label_kind: read.label_kind,
    })
}

/// The reason a proposal's Fact carries, within what a reason may hold.
fn reason_of(proposal: &Proposal) -> String {
    let reason = format!("Name style: {}", proposal.why);
    if reason.chars().count() <= 480 {
        return reason;
    }
    let mut cut: String = reason.chars().take(477).collect();
    cut.push_str("...");
    cut
}

/// Why `proposal` is not recorded, if it is not.
fn skip(read: &Read, proposal: &Proposal) -> Option<&'static str> {
    let kind = proposal.field.name();
    let has_kind = match proposal.field {
        Field::Title | Field::Artist => true,
        Field::Label => read.label_kind,
        Field::Album => false,
    };
    if !has_kind {
        return Some("no_kind");
    }
    let canonical = crate::review_text::canonical(&proposal.proposed);
    if read.sidecar.rejected.iter().any(|rejected| {
        rejected.track == proposal.track && rejected.field == kind && rejected.canonical == canonical
    }) {
        return Some("rejected");
    }
    let facts = read.sidecar.facts.get(kind)?;
    let of_track = || {
        facts
            .iter()
            .filter(|fact| fact.track_id == proposal.track && fact.is_live())
    };
    // A proposal older than the DJ's own word on the field no longer waits.
    let decided = of_track()
        .filter(|fact| fact.source.kind == SourceKind::Dj)
        .map(|fact| fact.id)
        .max();
    of_track()
        .any(|fact| {
            fact.source.kind != SourceKind::Dj
                && decided.is_none_or(|decision| fact.id > decision)
                && fact.value.as_str() == Some(proposal.proposed.as_str())
        })
        .then_some("already_proposed")
}

fn propose(
    stems: &Arc<Stems>,
    request: &Request,
    asked: ProposeNames,
    with: &WithLibrary<'_>,
    lookup: &dyn Fn(&str) -> Result<ParentAudio, ServiceError>,
) -> Result<NamesProposed, ServiceError> {
    if asked.run.is_some() && asked.description.is_some() {
        return Err(ServiceError::new(
            codes::BAD_REQUEST,
            "give a Run to record in or a description for a new one, not both",
        ));
    }
    // Refused before anything is read: a source with no name, a Run that
    // has ended.
    if let Some(source) = &asked.source {
        facts::source(source)?;
    }
    if let Some(run) = asked.run {
        facts::open_run(stems, run)?;
    }
    let read = read(stems, &asked.ids, with)?;
    let mut proposed = Vec::new();
    let mut skipped = Vec::new();
    let mut remaining = 0;
    for proposal in &read.checked.proposals {
        if let Some(because) = skip(&read, proposal) {
            skipped.push(Skipped {
                track: proposal.track.clone(),
                field: proposal.field,
                proposed: proposal.proposed.clone(),
                because: because.to_owned(),
            });
        } else if proposed.len() == MOST_PROPOSED {
            remaining += 1;
        } else {
            proposed.push(Proposed {
                track: proposal.track.clone(),
                field: proposal.field,
                value: proposal.value.clone(),
                proposed: proposal.proposed.clone(),
                codes: proposal.codes.clone(),
                confidence: proposal.confidence,
                reason: reason_of(proposal),
                fact: None,
            });
        }
    }
    let note = note(&read, &skipped);
    let mut answer = NamesProposed {
        run: None,
        created_run: false,
        dry_run: asked.dry_run,
        proposed,
        skipped,
        remaining,
        label_kind: read.label_kind,
        note,
    };
    if asked.dry_run || answer.proposed.is_empty() {
        return Ok(answer);
    }
    let count = answer.proposed.len();
    let record = RecordFacts {
        run: asked.run,
        description: asked.run.is_none().then(|| {
            asked.description.clone().unwrap_or_else(|| {
                format!(
                    "Name style: propose {count} {}",
                    if count == 1 { "fix" } else { "fixes" }
                )
            })
        }),
        // A Run's own source when it is joined and none is given.
        source: asked.source.clone().or_else(|| {
            asked.run.is_none().then(|| SourceArg {
                kind: SourceKind::Tool,
                name: DEFAULT_SOURCE.to_owned(),
            })
        }),
        confidence: None,
        reason: None,
        facts: answer
            .proposed
            .iter()
            .map(|one| FactToRecord {
                track: one.track.clone(),
                kind: one.field.name().to_owned(),
                value: json!(one.proposed),
                confidence: Some(one.confidence),
                source: None,
                reason: Some(one.reason.clone()),
            })
            .collect(),
    };
    let recorded = facts::answer(
        stems,
        &Request {
            id: request.id,
            command: facts::commands::FACTS_RECORD.to_owned(),
            args: json!(record),
            run: None,
        },
        lookup,
    )?;
    let recorded: Recorded = serde_json::from_value(recorded)
        .map_err(|e| ServiceError::new(codes::SERVICE_FAILED, e.to_string()))?;
    for (one, fact) in answer.proposed.iter_mut().zip(&recorded.facts) {
        one.fact = Some(fact.id);
    }
    answer.created_run = recorded.created_run;
    answer.run = Some(recorded.run);
    Ok(answer)
}

/// In words, what was reported and not proposed.
fn note(read: &Read, skipped: &[Skipped]) -> Option<String> {
    let without = |field: Field| {
        skipped
            .iter()
            .filter(|one| one.field == field && one.because == "no_kind")
            .count()
    };
    let mut notes = Vec::new();
    let labels = without(Field::Label);
    if labels > 0 && !read.label_kind {
        notes.push(format!(
            "{labels} label {} reported and not proposed: no text kind `label` is declared, so there is no Fact to record it as",
            if labels == 1 { "fix was" } else { "fixes were" }
        ));
    }
    let albums = without(Field::Album);
    if albums > 0 {
        notes.push(format!(
            "{albums} album {} reported and not proposed: there is no kind of Fact for an album",
            if albums == 1 { "fix was" } else { "fixes were" }
        ));
    }
    let unproposed = read
        .checked
        .findings
        .iter()
        .filter(|finding| finding.proposed.is_none())
        .count();
    if unproposed > 0 {
        notes.push(format!(
            "{unproposed} {} no certain fix and {} reported by `names check` only",
            if unproposed == 1 {
                "finding has"
            } else {
                "findings have"
            },
            if unproposed == 1 { "is" } else { "are" }
        ));
    }
    (!notes.is_empty()).then(|| notes.join(". "))
}
