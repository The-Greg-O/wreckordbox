//! Intake and Problems: the two queues the DJ prepares tracks from.
//!
//! Neither is a playlist. A track is waiting for Intake while it has no
//! Prep colour, and it is in Problems while its Prep colour is the one the
//! DJ uses for Problem. Both are answered from the Library core's index, in
//! the collection's order, a page at a time like `tracks.query`.
#![allow(
    clippy::doc_markdown,
    reason = "MyTag is the glossary's word for the thing, not a code item"
)]

mod settings;
pub use settings::{set_aside_existing, Settings};

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rbl_index::{Row, SortColumn, TrackFilter, TrackSource, ViewSpec, COLOR_NAMES};
use rbl_library::history::{LibraryEdit, TRACK_EDIT};
use rbl_library::Touched;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wreckordbox_sidecar::{Fact, FactsSnapshot};
pub use wreckordbox_sidecar::{Source, SourceKind};

use crate::library::OpenLibrary;
use crate::projection::Field;
use crate::protocol::{codes as service_codes, LibraryChanged, Request, ServiceError};
use crate::stems::Stems;
use crate::tracks::{TrackRecord, DEFAULT_PAGE_LIMIT};

/// The names of the Intake commands.
pub mod commands {
    /// The tracks with no Prep colour. Takes a [`Page`](super::Page),
    /// answers a [`Queue`](super::Queue).
    pub const INTAKE_LIST: &str = "intake.list";
    /// The tracks whose Prep colour is the one the DJ uses for Problem.
    /// Takes a [`ProblemsPage`](super::ProblemsPage), answers a
    /// [`Queue`](super::Queue).
    pub const INTAKE_PROBLEMS: &str = "intake.problems";
    /// How many tracks wait in each queue, without listing them. Takes a
    /// [`CountsOf`](super::CountsOf), answers a [`Counts`](super::Counts).
    pub const INTAKE_COUNTS: &str = "intake.counts";
    /// Sets or clears one track's Prep colour. Takes a
    /// [`SetPrepColour`](super::SetPrepColour), answers a
    /// [`PrepColourSet`](super::PrepColourSet). The only command here that
    /// changes the Library.
    pub const TRACKS_SET_PREP_COLOUR: &str = "tracks.set_prep_colour";
    /// The Library's eight colour labels with the DJ's names, and which of
    /// them mean Clean and Problem. Takes `{}`, answers a
    /// [`Colours`](super::Colours). Reads only; what the Intake view offers
    /// as Prep colours (wbx-63).
    pub const INTAKE_COLOURS: &str = "intake.colours";
    /// Save the existing colour IDs used for done and Problem beside the Tag schema.
    pub const INTAKE_CONFIGURE: &str = "intake.configure";
}

/// The error codes of the Intake commands, beside the service's own.
pub mod codes {
    /// No colour label in the Library carries the name the DJ uses for
    /// Problem.
    pub const PROBLEM_COLOUR_NOT_FOUND: &str = "problem_colour_not_found";
    /// More than one colour label carries that name.
    pub const PROBLEM_COLOUR_AMBIGUOUS: &str = "problem_colour_ambiguous";
    /// The Prep colour asked for is neither a name the DJ gave a colour
    /// label, nor a colour, nor `none`; or it names two different colours.
    pub const PREP_COLOUR_NOT_FOUND: &str = "prep_colour_not_found";
}

/// The name the DJ gives the colour label that marks a Problem, when
/// neither the command nor [`PROBLEM_LABEL_ENV`] says otherwise.
pub const DEFAULT_PROBLEM_LABEL: &str = "Problem";
/// Names the colour label that marks a Problem, for a DJ who calls it
/// something else. Read by the service on each command.
pub const PROBLEM_LABEL_ENV: &str = "WRECKORDBOX_PROBLEM_LABEL";
/// The name the DJ gives the colour label that marks a track ready: what
/// "mark Clean and next" sets.
pub const CLEAN_LABEL: &str = "Clean";

/// Which part of a queue to answer. Both may be left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Page {
    /// The most tracks to return; [`DEFAULT_PAGE_LIMIT`] when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    /// How many of the queue's tracks to skip: a page's `next_offset`
    /// fetches the page after it.
    pub offset: usize,
}

/// The arguments of `intake.problems`: a [`Page`], and optionally the name
/// of the colour label that marks a Problem.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProblemsPage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    pub offset: usize,
    /// The colour label's name as the DJ wrote it in rekordbox, in any
    /// case. Left out, it is [`PROBLEM_LABEL_ENV`]'s, else
    /// [`DEFAULT_PROBLEM_LABEL`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// The arguments of `intake.counts`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CountsOf {
    /// The name of the colour label that marks a Problem, as for
    /// `intake.problems`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// How many tracks wait in each queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Counts {
    /// Tracks with no Prep colour, those set aside left out.
    pub intake: usize,
    /// Tracks with no Prep colour that the Library already held when it was
    /// first copied, and so do not wait in Intake ([`Configure`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub set_aside: usize,
    /// Those same tracks while the DJ has them wait in Intake: how many of
    /// `intake` they are.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub brought_in: usize,
    /// Tracks marked Problem; `null` when no colour label says which Prep
    /// colour that is, and `problems_unavailable` then says why.
    pub problems: Option<usize>,
    /// The DJ's Problem colour; `null` with `problems`.
    pub problem_colour: Option<PrepColour>,
    /// Why Problems cannot be counted: the error `intake.problems` would
    /// answer. Left out when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problems_unavailable: Option<ServiceError>,
}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "serde's signature")]
fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The arguments of `intake.configure`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configure {
    pub done: u8,
    pub problem: u8,
    /// Whether the tracks the Library already held when it was first copied
    /// wait in Intake too. Left out, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_existing: Option<bool>,
}

/// The arguments of `tracks.set_prep_colour`: the track, and the Prep
/// colour either by name (`prep_colour`) or by number (`colour_id`), never
/// both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPrepColour {
    /// The track's identifier.
    pub id: String,
    /// The Prep colour, in any case: the DJ's name for a colour label
    /// (`Clean`), the colour itself (`Green`), or `none` to clear it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prep_colour: Option<String>,
    /// The colour label by the Library's number for it, 1 to 8, or 0 to
    /// clear it: what a client that already holds the labels sends, since a
    /// name can be one colour's label and another colour's name (wbx-63).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour_id: Option<u8>,
    /// A deliberate hand set (wbx-26): a track already in that Prep colour
    /// is the DJ's assertion of it, recorded when the command is the DJ's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub assert: bool,
}

/// What `tracks.set_prep_colour` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepColourSet {
    pub id: String,
    pub title: String,
    /// The track's Prep colour now, read back; `null` for none.
    pub prep_colour: Option<PrepColour>,
    /// What it was before.
    pub previous: Option<PrepColour>,
    /// Whether the track was not already in that Prep colour.
    pub changed: bool,
    /// The Library's generation after the edit, as the change event
    /// carries it.
    pub generation: u32,
}

/// What `intake.colours` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Colours {
    /// All eight colour labels, numbered 1 to 8, with the DJ's names.
    pub colours: Vec<PrepColour>,
    /// The one named [`CLEAN_LABEL`] (any case); `null` when none is, or
    /// when several are.
    pub clean: Option<PrepColour>,
    /// The DJ's Problem colour as `intake.problems` finds it; `null` when
    /// it cannot be found, and `problem_unavailable` then says why.
    pub problem: Option<PrepColour>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem_unavailable: Option<ServiceError>,
}

/// A colour label of the Library: one of rekordbox's eight colours, and
/// the name the DJ gave it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrepColour {
    /// The colour label as the Library numbers it, 1 to 8.
    pub id: u8,
    /// The colour itself, as `tracks.get` names it: `Red`.
    pub colour: String,
    /// What the DJ calls it: `Problem`. The colour's own name when the DJ
    /// has not renamed it.
    pub label: String,
}

/// One page of a queue, paged as `tracks.query` pages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Queue {
    /// In the collection's own order.
    pub tracks: Vec<QueuedTrack>,
    /// How many tracks are in the queue, on every page together.
    pub total: usize,
    /// How many of the queue's tracks come before this page.
    pub offset: usize,
    /// The most tracks this page could hold.
    pub limit: usize,
    /// The `offset` that fetches the next page; `null` on the last one.
    pub next_offset: Option<usize>,
    /// The Prep colour every track of the queue has: `null` for Intake,
    /// the DJ's Problem colour for Problems.
    pub prep_colour: Option<PrepColour>,
    /// Why the page's proposed titles and artists could not be read (the
    /// Sidecar is busy, unreadable, or at a schema only the service's own
    /// opening may change); absent when they were. The page is still right
    /// in every other respect; its `suggestions` are then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestions_unavailable: Option<String>,
}

/// A track in a queue: its full record, as `tracks.get` gives it, and
/// what it still needs before it is prepared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueuedTrack {
    #[serde(flatten)]
    pub track: TrackRecord,
    /// What is still empty, by the stable names in [`needs`], always in
    /// that module's order. It informs; nothing is refused because of it.
    pub needs: Vec<String>,
    /// The dimensions reaching the deck in which the track has no tag at
    /// all; the detail of [`needs::TAGS`].
    pub empty_dimensions: Vec<Dimension>,
    /// Where the beat grid stands; the detail of [`needs::GRID`].
    pub grid: GridState,
    /// The waiting Facts that flag the title, the artist or a tag. Newest
    /// first within a field. A tag's `field` is the dimension's id.
    pub suggestions: Vec<Suggestion>,
}

/// A title, an artist or a tag proposed for a track by a waiting Fact:
/// exactly a row `review.waiting` lists for it ([`crate::review_text`],
/// wbx-66; [`crate::review_tags`], wbx-45.26), so one the DJ rejected is
/// not here, and one accepted or rejected in Review is gone. The DJ accepts
/// it here with Review's own `review.accept`, naming the row by `fact_id`
/// and `token`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    /// The field it proposes a value for: `title`, `artist`, or a tag
    /// dimension's id (the kind of that Fact). A tag row in Review is the
    /// field `tag`; here the dimension, so the chip it marks is that one.
    pub field: String,
    /// The Fact, as `facts.of_track` numbers it.
    pub fact_id: i64,
    /// The proposed text: a title, an artist, or a tag's label.
    pub value: String,
    pub source: Source,
    pub confidence: f64,
    /// What the Library holds now, as the row was listed.
    #[serde(default)]
    pub before: String,
    /// The row's own token, the same `review.waiting` gives it in
    /// `row_tokens`: what an accept of this row carries.
    #[serde(default)]
    pub token: String,
    /// A tag's explicit terms. Empty for a title or an artist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub terms: Vec<String>,
}

/// The stable names of what a queued track can still need.
pub mod needs {
    /// A waiting Fact proposes another title.
    pub const TITLE: &str = "title";
    /// A waiting Fact proposes another artist.
    pub const ARTIST: &str = "artist";
    /// No Energy: the track has no star rating.
    pub const ENERGY: &str = "energy";
    /// No tag in at least one dimension that reaches the deck; which ones
    /// is the track's `empty_dimensions`.
    pub const TAGS: &str = "tags";
    /// No hot cue.
    pub const HOT_CUES: &str = "hot_cues";
    /// The beat grid is not confirmed; the track's `grid` says how far it
    /// got.
    pub const GRID: &str = "grid";
}

/// A dimension of the DJ's tags that reaches the deck. Today that is a
/// MyTag category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dimension {
    /// The MyTag category's identifier.
    pub id: String,
    pub name: String,
    /// What the dimension is: `mytag_category` (no Tag schema), or
    /// `tag_schema_dimension` (a deck category of the Tag schema).
    pub kind: String,
    /// The tags of the dimension, as a track's MyTags are keyed.
    #[serde(skip)]
    tags: Vec<i32>,
}

/// Where a track's beat grid stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridState {
    /// The track has not been analysed, so it has no grid.
    NotAnalysed,
    /// Analysed, and nothing in the Library says the DJ has checked the
    /// grid.
    NotConfirmed,
    /// The DJ has locked the track's analysis (rekordbox's Analysis Lock),
    /// which is how the Library records that a grid is to be left as it is.
    Confirmed,
}

/// The Ledger kind of a change of the Intake colour meanings (review 2.4):
/// payload `{"before": {"done", "problem"}, "after": {...}}`, not reversible.
pub const SETTINGS_KIND: &str = "intake_settings";

pub(crate) fn answers(command: &str) -> bool {
    matches!(
        command,
        commands::INTAKE_LIST
            | commands::INTAKE_PROBLEMS
            | commands::INTAKE_COUNTS
            | commands::TRACKS_SET_PREP_COLOUR
            | commands::INTAKE_COLOURS
            | commands::INTAKE_CONFIGURE
    )
}

/// Answers one of this module's commands, and what to tell every client
/// when it changed the Library.
pub(crate) fn answer(
    library: &OpenLibrary,
    stems: &Stems,
    keeper: &crate::ledger::Keeper,
    request: &Request,
) -> Result<(Value, Option<LibraryChanged>), ServiceError> {
    if request.command == commands::TRACKS_SET_PREP_COLOUR {
        let (set, changed) = set_prep_colour(library, &required_arguments(request)?)?;
        return Ok((to_value(&set)?, Some(changed)));
    }
    if request.command == commands::INTAKE_CONFIGURE {
        let wanted: Configure = required_arguments(request)?;
        let previous = Settings::read(stems.sidecar_dir())?;
        let settings = Settings {
            done: wanted.done,
            problem: wanted.problem,
            include_existing: wanted.include_existing.unwrap_or(previous.include_existing),
        };
        settings.validate()?;
        let labels = labels(library)?;
        let resolved = colours(&labels, &settings);
        if resolved.clean.is_some() && resolved.clean == resolved.problem {
            return Err(ServiceError::new(
                service_codes::BAD_REQUEST,
                "Done and Problem need different colour labels.",
            ));
        }
        settings.write(stems.sidecar_dir())?;
        // Which colours mean done and Problem decides how Intake treats
        // the Library: recorded with the caller's source (review 2.4).
        let mut warning = None;
        if previous != settings {
            let payload = serde_json::json!({"before": previous, "after": settings});
            if let Err(error) =
                keeper.record_setting(SETTINGS_KIND, "Change Intake settings", &payload)
            {
                warning = Some(format!(
                    "The Intake colours were saved, but their Ledger entry could not be recorded: {}",
                    error.message
                ));
            }
        }
        stems.publish(
            crate::stems::events::SIDECAR_CHANGED,
            serde_json::json!({
                "track_id": "", "kind": "intake_settings", "fact_id": null, "stale": []
            }),
        );
        let mut answer = to_value(&resolved)?;
        if let Some(warning) = warning {
            answer["recording_warning"] = serde_json::json!(warning);
        }
        return Ok((answer, None));
    }
    let settings = Settings::read(stems.sidecar_dir())?;
    if request.command == commands::INTAKE_COLOURS {
        let _: Empty = arguments(request)?;
        return Ok((to_value(&colours(&labels(library)?, &settings))?, None));
    }
    let index = library.index()?;
    let list = |rows: &[Row], page: &Page, colour: Option<PrepColour>| {
        let mut queue = queue(rows, page, colour);
        let on_page = rows
            .get(queue.offset..queue.offset + page_len(rows.len(), &queue))
            .unwrap_or(&[]);
        let known = Known::read(library, stems, &index, on_page)?;
        queue
            .suggestions_unavailable
            .clone_from(&known.facts_unavailable);
        queue.tracks = on_page
            .iter()
            .map(|&row| known.describe(&index, row))
            .collect();
        to_value(&queue)
    };
    let answer = match request.command.as_str() {
        commands::INTAKE_LIST => {
            let page: Page = arguments(request)?;
            list(&waiting(&index, stems, &settings)?.0, &page, None)?
        }
        commands::INTAKE_COUNTS => {
            let wanted: CountsOf = arguments(request)?;
            let (rows, before_copy) = waiting(&index, stems, &settings)?;
            let (set_aside, brought_in) = if settings.include_existing {
                (0, before_copy)
            } else {
                (before_copy, 0)
            };
            let intake = rows.len();
            // The tab for Intake still needs its number when nothing says
            // which colour means Problem.
            let counts =
                match configured_problem(&labels(library)?, &settings, wanted.label.as_deref()) {
                    Ok(problem) => Counts {
                        intake,
                        set_aside,
                        brought_in,
                        problems: Some(rows_coloured(&index, problem.id).len()),
                        problem_colour: Some(problem),
                        problems_unavailable: None,
                    },
                    Err(why) => Counts {
                        intake,
                        set_aside,
                        brought_in,
                        problems: None,
                        problem_colour: None,
                        problems_unavailable: Some(why),
                    },
                };
            to_value(&counts)?
        }
        _ => {
            let wanted: ProblemsPage = arguments(request)?;
            let problem =
                configured_problem(&labels(library)?, &settings, wanted.label.as_deref())?;
            let page = Page {
                limit: wanted.limit,
                offset: wanted.offset,
            };
            list(&rows_coloured(&index, problem.id), &page, Some(problem))?
        }
    };
    Ok((answer, None))
}

/// The Library's colour labels with the names the DJ gave them
/// (`djmdColor`, whose `Commnt` is the name rekordbox shows and lets the DJ
/// change). The window does not read these: it names the eight colours
/// itself ([`COLOR_NAMES`]).
pub(crate) fn labels(library: &OpenLibrary) -> Result<Vec<PrepColour>, ServiceError> {
    library.with_db(|db| {
        let read = || -> rusqlite::Result<Vec<(String, String)>> {
            db.connection()
                .prepare(
                    "SELECT ID, COALESCE(Commnt, '') FROM djmdColor
                     WHERE COALESCE(rb_local_deleted, 0) = 0 ORDER BY SortKey, ID",
                )?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        };
        let rows = read().map_err(|e| {
            ServiceError::new(
                service_codes::SERVICE_FAILED,
                format!("the Library's colour labels could not be read: {e}"),
            )
        })?;
        // Every colour is there to be named; one the Library does not
        // name goes by the colour's own name.
        Ok((1..=8_u8)
            .zip(COLOR_NAMES)
            .map(|(id, colour)| {
                let name = rows
                    .iter()
                    .find(|(row, _)| row.trim().parse::<u8>() == Ok(id))
                    .map_or("", |(_, name)| name.trim());
                PrepColour {
                    id,
                    colour: colour.to_owned(),
                    label: if name.is_empty() { colour } else { name }.to_owned(),
                }
            })
            .collect())
    })
}

/// Sets one track's Prep colour through the Library's single edit path:
/// the write the window's colour command makes (`set_color_with_undo`),
/// recorded in the edit history as the window records it.
fn set_prep_colour(
    library: &OpenLibrary,
    edit: &SetPrepColour,
) -> Result<(PrepColourSet, LibraryChanged), ServiceError> {
    let labels = labels(library)?;
    let wanted = match (&edit.prep_colour, edit.colour_id) {
        (Some(text), None) => named_colour(&labels, text)?,
        (None, Some(number)) => numbered_colour(&labels, number)?,
        _ => {
            return Err(ServiceError::new(
                service_codes::BAD_REQUEST,
                "say the Prep colour once: by name (prep_colour) or by number (colour_id)",
            ))
        }
    };
    let before = library.index()?;
    let Some(row) = before.row_of(&edit.id) else {
        return Err(ServiceError::new(
            service_codes::TRACK_NOT_FOUND,
            format!("there is no track {} in the Library", edit.id),
        ));
    };
    let colour_of = |index: &rbl_index::Library, row: Row| {
        let id = index.color.get(row as usize).copied().unwrap_or(NO_COLOUR);
        labels.iter().find(|colour| colour.id == id).cloned()
    };
    let previous = colour_of(&before, row);
    let id = before
        .ids
        .get(row as usize)
        .map_or_else(|| edit.id.clone(), u64::to_string);
    let title = before.title.get(row as usize).to_owned();
    let colour = wanted.as_ref().map(|colour| colour.id.to_string());
    let set = |writer: &mut rbl_db::write::Writer| -> Result<_, rbl_db::DbError> {
        let (changed, recorded) = writer.set_color_with_undo(&id, colour.as_deref())?;
        Ok((changed.rows, recorded))
    };
    let touched = Touched::Metadata(vec![id.clone()]);
    let (rows, change) = if edit.assert {
        library.asserting_edit(touched, TRACK_EDIT, |writer| {
            let (rows, recorded) = set(writer)?;
            Ok((rows, vec![recorded]))
        })?
    } else {
        library.recorded_edit(touched, TRACK_EDIT, |writer| {
            let (rows, recorded) = set(writer)?;
            Ok((rows, LibraryEdit::Track(vec![recorded])))
        })?
    };
    // Read back from the index the edit refreshed, not assumed.
    let after = library.index()?;
    let prep_colour = after
        .row_of(&id)
        .map_or(wanted, |row| colour_of(&after, row));
    Ok((
        PrepColourSet {
            id,
            title,
            prep_colour,
            previous,
            changed: rows > 0,
            generation: change.generation,
        },
        change,
    ))
}

/// The colour label numbered `number`; `None` for 0.
fn numbered_colour(labels: &[PrepColour], number: u8) -> Result<Option<PrepColour>, ServiceError> {
    if number == NO_COLOUR {
        return Ok(None);
    }
    labels
        .iter()
        .find(|colour| colour.id == number)
        .cloned()
        .map(Some)
        .ok_or_else(|| {
            ServiceError::new(
                codes::PREP_COLOUR_NOT_FOUND,
                format!(
                    "there is no colour label {number}: they are numbered 1 to 8, or 0 for none"
                ),
            )
        })
}

/// The colour label `text` names: by the DJ's name for it or by the colour
/// itself, in any case. `None` for `none`.
fn named_colour(labels: &[PrepColour], text: &str) -> Result<Option<PrepColour>, ServiceError> {
    let wanted = text.trim().to_lowercase();
    if wanted == "none" {
        return Ok(None);
    }
    let named: Vec<&PrepColour> = labels
        .iter()
        .filter(|colour| {
            colour.label.to_lowercase() == wanted || colour.colour.to_lowercase() == wanted
        })
        .collect();
    let choices = || {
        labels
            .iter()
            .map(|colour| {
                if colour.label == colour.colour {
                    colour.colour.clone()
                } else {
                    format!("{} ({})", colour.label, colour.colour)
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    match named.as_slice() {
        [one] => Ok(Some((*one).clone())),
        [] => Err(ServiceError::new(
            codes::PREP_COLOUR_NOT_FOUND,
            format!(
                "{text:?} is not a Prep colour: it is one of {}, or none",
                choices()
            ),
        )),
        several => Err(ServiceError::new(
            codes::PREP_COLOUR_NOT_FOUND,
            format!(
                "{text:?} names {} Prep colours, one by its label and another by its colour ({}); say which by the other name",
                several.len(),
                several
                    .iter()
                    .map(|colour| format!("{} ({})", colour.label, colour.colour))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )),
    }
}

/// The name the DJ uses for Problem: the command's, else the
/// environment's, else [`DEFAULT_PROBLEM_LABEL`].
fn problem_label(asked: Option<&str>) -> String {
    asked
        .map(str::to_owned)
        .or_else(|| std::env::var(PROBLEM_LABEL_ENV).ok())
        .map(|label| label.trim().to_owned())
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| DEFAULT_PROBLEM_LABEL.to_owned())
}

/// The colour label the DJ uses for Problem: the one whose name is the
/// Problem label, whatever its case. Never a particular colour.
fn problem_colour(labels: &[PrepColour], asked: Option<&str>) -> Result<PrepColour, ServiceError> {
    let wanted = problem_label(asked);
    let named: Vec<&PrepColour> = labels
        .iter()
        .filter(|colour| colour.label.to_lowercase() == wanted.to_lowercase())
        .collect();
    match named.as_slice() {
        [one] => Ok((*one).clone()),
        [] => {
            Err(ServiceError::new(
                codes::PROBLEM_COLOUR_NOT_FOUND,
                "Choose the colour label that means Problem in Intake or Preferences, or with wreckordbox intake configure.",
            ))
        }
        several => Err(ServiceError::new(
            codes::PROBLEM_COLOUR_AMBIGUOUS,
            format!(
                "{} colour labels are named {wanted:?} ({}); only one can mean Problem",
                several.len(),
                several
                    .iter()
                    .map(|colour| colour.colour.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )),
    }
}

/// `intake.colours` takes no arguments.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

/// The eight labels, and which mean Clean and Problem.
fn configured_problem(
    labels: &[PrepColour],
    settings: &Settings,
    asked: Option<&str>,
) -> Result<PrepColour, ServiceError> {
    // Explicit query overrides remain available; saved intent wins over the legacy environment default.
    if asked.is_none() && settings.problem != 0 {
        return Ok(labels[usize::from(settings.problem - 1)].clone());
    }
    problem_colour(labels, asked)
}

fn colours(labels: &[PrepColour], settings: &Settings) -> Colours {
    let clean: Vec<&PrepColour> = labels
        .iter()
        .filter(|colour| colour.label.to_lowercase() == CLEAN_LABEL.to_lowercase())
        .collect();
    let (problem, problem_unavailable) = match configured_problem(labels, settings, None) {
        Ok(problem) => (Some(problem), None),
        Err(why) => (None, Some(why)),
    };
    Colours {
        colours: labels.to_vec(),
        clean: if settings.done != 0 {
            Some(labels[usize::from(settings.done - 1)].clone())
        } else {
            match clean.as_slice() {
                [one] => Some((*one).clone()),
                _ => None,
            }
        },
        problem,
        problem_unavailable,
    }
}

/// The colour label of a track with no Prep colour.
const NO_COLOUR: u8 = 0;

/// The collection's tracks carrying the colour label `colour`, as the
/// window's Track Filter picks them.
fn rows_coloured(index: &Arc<rbl_index::Library>, colour: u8) -> Vec<Row> {
    index
        .open_view(&ViewSpec {
            source: TrackSource::Collection,
            sort: SortColumn::TrackNo,
            descending: false,
            query: String::new(),
            filter: TrackFilter {
                colors: Some(vec![colour]),
                ..TrackFilter::default()
            },
        })
        .rows
}

/// The tracks waiting for Intake, and how many tracks with no Prep colour
/// the Library already held when it was first copied: left out of the first
/// unless `settings.include_existing`.
fn waiting(
    index: &Arc<rbl_index::Library>,
    stems: &Stems,
    settings: &Settings,
) -> Result<(Vec<Row>, usize), ServiceError> {
    let mut rows = rows_coloured(index, NO_COLOUR);
    let existing = settings::existing(stems.sidecar_dir())?;
    if existing.is_empty() {
        return Ok((rows, 0));
    }
    let added = |row: &Row| {
        index
            .ids
            .get(*row as usize)
            .is_none_or(|id| !existing.contains(id))
    };
    let before_copy = rows.iter().filter(|row| !added(row)).count();
    if !settings.include_existing {
        rows.retain(added);
    }
    Ok((rows, before_copy))
}

/// The page of `rows` asked for, with its tracks still to be filled in.
fn queue(rows: &[Row], page: &Page, prep_colour: Option<PrepColour>) -> Queue {
    let limit = page.limit.unwrap_or(DEFAULT_PAGE_LIMIT);
    let total = rows.len();
    let offset = page.offset.min(total);
    let end = offset.saturating_add(limit).min(total);
    Queue {
        tracks: Vec::new(),
        total,
        offset,
        limit,
        next_offset: (end < total && end > offset).then_some(end),
        prep_colour,
        suggestions_unavailable: None,
    }
}

/// How many tracks the page holds.
fn page_len(total: usize, queue: &Queue) -> usize {
    queue.limit.min(total.saturating_sub(queue.offset))
}

/// What is read once for a page, beside the index, to say what each of its
/// tracks still needs.
struct Known {
    dimensions: Vec<Dimension>,
    /// The identifiers of the page's tracks whose analysis is locked.
    locked: HashSet<String>,
    /// The page's `title` and `artist` Facts, by track and kind, newest
    /// first: where waiting proposals are.
    facts: PageFacts,
    /// The suggestions the DJ rejected in Review.
    rejected: crate::review_text::Rejected,
    /// Why those could not be read, when they could not.
    facts_unavailable: Option<String>,
    /// Proposed tags for the page, the same rows Review lists.
    tag_rows: Vec<crate::projection::Held>,
}

impl Known {
    fn read(
        library: &OpenLibrary,
        stems: &Stems,
        index: &rbl_index::Library,
        on_page: &[Row],
    ) -> Result<Self, ServiceError> {
        let ids: Vec<String> = on_page
            .iter()
            .filter_map(|&row| index.ids.get(row as usize).map(u64::to_string))
            .collect();
        let (my_tags, locked) = library.with_db(|db| {
            let failed = |e: &dyn std::fmt::Display| {
                ServiceError::new(
                    service_codes::SERVICE_FAILED,
                    format!("the Library could not be read: {e}"),
                )
            };
            let my_tags = rbl_db::export_info::my_tags(db.connection()).map_err(|e| failed(&e))?;
            let locked = locked(db.connection(), &ids).map_err(|e| failed(&e))?;
            Ok((my_tags, locked))
        })?;
        let (facts, rejected, mut facts_unavailable) = match page_facts(stems, &ids) {
            Ok((facts, rejected)) => (facts, rejected, None),
            Err(why) => (HashMap::new(), HashSet::new(), Some(why)),
        };
        // An empty page has no proposals; to `waiting`, no ids is every track.
        let tag_rows = if ids.is_empty() {
            Ok(Vec::new())
        } else {
            crate::review_tags::waiting(library, stems, &ids)
        };
        let tag_rows = match tag_rows {
            Ok(rows) => rows,
            Err(error) => {
                let why = error.message;
                facts_unavailable = Some(match facts_unavailable {
                    Some(earlier) => format!("{earlier}; {why}"),
                    None => why,
                });
                Vec::new()
            }
        };
        Ok(Self {
            dimensions: dimensions_reaching_the_deck(&my_tags, stems.sidecar_dir()),
            locked,
            facts,
            rejected,
            facts_unavailable,
            tag_rows,
        })
    }

    fn describe(&self, index: &rbl_index::Library, row: Row) -> QueuedTrack {
        let track = crate::tracks::record(index, row);
        let mut suggestions = Vec::new();
        for (field, held) in [(Field::Title, &track.title), (Field::Artist, &track.artist)] {
            if let Some(facts) = self.facts.get(&(track.id.clone(), field.name())) {
                let rows = crate::review_text::of_track(
                    facts,
                    &track.id,
                    &track.title,
                    field,
                    held,
                    &self.rejected,
                );
                suggestions.extend(rows.iter().map(|row| Suggestion {
                    field: field.name().to_owned(),
                    fact_id: row.fact,
                    value: row.after.as_str().unwrap_or_default().to_owned(),
                    source: row.source.clone(),
                    confidence: row.confidence,
                    before: held.clone(),
                    token: crate::review::row_token(row),
                    terms: Vec::new(),
                }));
            }
        }
        for row in self.tag_rows.iter().filter(|row| row.track == track.id) {
            let terms = crate::review_tags::terms_of(&row.after);
            let value = crate::review_tags::summary_label(&row.after);
            suggestions.push(Suggestion {
                field: crate::review_tags::dimension_of(row).unwrap_or_default(),
                fact_id: row.fact,
                value,
                source: row.source.clone(),
                confidence: row.confidence,
                before: row
                    .before
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                token: crate::review::row_token(row),
                terms,
            });
        }
        let empty_dimensions = empty_dimensions_of(index, row, &self.dimensions);
        let grid = grid_state(track.analysed, &self.locked, &track.id);
        let mut needs = Vec::new();
        for field in [needs::TITLE, needs::ARTIST] {
            if suggestions
                .iter()
                .any(|suggestion| suggestion.field == field)
            {
                needs.push(field);
            }
        }
        if has_missing_energy(index, row) {
            needs.push(needs::ENERGY);
        }
        if !empty_dimensions.is_empty() {
            needs.push(needs::TAGS);
        }
        if has_missing_hot_cues(index, row) {
            needs.push(needs::HOT_CUES);
        }
        if grid != GridState::Confirmed {
            needs.push(needs::GRID);
        }
        QueuedTrack {
            track,
            needs: needs.into_iter().map(str::to_owned).collect(),
            empty_dimensions,
            grid,
            suggestions,
        }
    }
}

/// Valid `--missing` filter names on `tracks.list`.
pub const VALID_MISSING: &[&str] = &["energy", "prep-colour", "tags", "hot-cues", "grid"];

/// One Intake need a track can be filtered for in `tracks.list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MissingNeed {
    Energy,
    PrepColour,
    Tags,
    HotCues,
    Grid,
}

pub(crate) fn parse_missing(raw: &[String]) -> Result<Vec<MissingNeed>, ServiceError> {
    let mut parsed = Vec::with_capacity(raw.len());
    for word in raw {
        let need = match word.trim().to_ascii_lowercase().as_str() {
            "energy" => MissingNeed::Energy,
            "prep-colour" | "prep_colour" | "prep-color" | "prep_color" => MissingNeed::PrepColour,
            "tags" => MissingNeed::Tags,
            "hot-cues" | "hot_cues" => MissingNeed::HotCues,
            "grid" => MissingNeed::Grid,
            _ => {
                return Err(ServiceError::new(
                    service_codes::BAD_REQUEST,
                    format!(
                        "unknown missing filter {word:?}; valid values: {}",
                        VALID_MISSING.join(", ")
                    ),
                ));
            }
        };
        if !parsed.contains(&need) {
            parsed.push(need);
        }
    }
    Ok(parsed)
}

/// Narrows `rows` using the exact same checks `intake.list` uses for what a
/// track still needs. `unrated` requires no Energy; `missing` matches a track
/// missing any of the named needs.
pub(crate) fn filter_missing(
    library: &OpenLibrary,
    stems: &Stems,
    index: &rbl_index::Library,
    mut rows: Vec<Row>,
    missing: &[MissingNeed],
    unrated: bool,
) -> Result<Vec<Row>, ServiceError> {
    if unrated {
        rows.retain(|&row| has_missing_energy(index, row));
    }
    if missing.is_empty() || rows.is_empty() {
        return Ok(rows);
    }
    let need_tags = missing.contains(&MissingNeed::Tags);
    let need_grid = missing.contains(&MissingNeed::Grid);
    let (dimensions, locked_ids) = if need_tags || need_grid {
        library.with_db(|db| {
            let failed = |e: &dyn std::fmt::Display| {
                ServiceError::new(
                    service_codes::SERVICE_FAILED,
                    format!("the Library could not be read: {e}"),
                )
            };
            let dimensions = if need_tags {
                let my_tags =
                    rbl_db::export_info::my_tags(db.connection()).map_err(|e| failed(&e))?;
                dimensions_reaching_the_deck(&my_tags, stems.sidecar_dir())
            } else {
                Vec::new()
            };
            let locked_ids = if need_grid {
                if rows.len() > 200 {
                    all_locked(db.connection()).map_err(|e| failed(&e))?
                } else {
                    let ids: Vec<String> = rows
                        .iter()
                        .filter_map(|&row| index.ids.get(row as usize).map(u64::to_string))
                        .collect();
                    locked(db.connection(), &ids).map_err(|e| failed(&e))?
                }
            } else {
                HashSet::new()
            };
            Ok((dimensions, locked_ids))
        })?
    } else {
        (Vec::new(), HashSet::new())
    };
    rows.retain(|&row| {
        missing.iter().any(|need| match need {
            MissingNeed::Energy => has_missing_energy(index, row),
            MissingNeed::PrepColour => has_missing_prep_colour(index, row),
            MissingNeed::Tags => has_missing_tags(index, row, &dimensions),
            MissingNeed::HotCues => has_missing_hot_cues(index, row),
            MissingNeed::Grid => {
                let analysed = index.analysed.get(row as usize).copied().unwrap_or(0) != 0;
                let id = index
                    .ids
                    .get(row as usize)
                    .map(u64::to_string)
                    .unwrap_or_default();
                grid_state(analysed, &locked_ids, &id) != GridState::Confirmed
            }
        })
    });
    Ok(rows)
}

fn has_missing_energy(index: &rbl_index::Library, row: Row) -> bool {
    index.rating.get(row as usize).copied().unwrap_or(0) == 0
}

fn has_missing_prep_colour(index: &rbl_index::Library, row: Row) -> bool {
    index.color.get(row as usize).copied().unwrap_or(NO_COLOUR) == NO_COLOUR
}

fn empty_dimensions_of(
    index: &rbl_index::Library,
    row: Row,
    dimensions: &[Dimension],
) -> Vec<Dimension> {
    let carried = index.my_tag_keys(row as usize);
    dimensions
        .iter()
        .filter(|dimension| !dimension.tags.iter().any(|tag| carried.contains(tag)))
        .cloned()
        .collect()
}

fn has_missing_tags(index: &rbl_index::Library, row: Row, dimensions: &[Dimension]) -> bool {
    let carried = index.my_tag_keys(row as usize);
    dimensions
        .iter()
        .any(|dimension| !dimension.tags.iter().any(|tag| carried.contains(tag)))
}

fn has_missing_hot_cues(index: &rbl_index::Library, row: Row) -> bool {
    index.cues().hot_letters_of(row).is_empty()
}

fn grid_state(analysed: bool, locked: &HashSet<String>, id: &str) -> GridState {
    if !analysed {
        GridState::NotAnalysed
    } else if locked.contains(id) {
        GridState::Confirmed
    } else {
        GridState::NotConfirmed
    }
}

/// Every track ID in the Library whose analysis is locked (bit 7 of `Analysed`).
fn all_locked(connection: &rusqlite::Connection) -> rusqlite::Result<HashSet<String>> {
    connection
        .prepare("SELECT ID FROM djmdContent WHERE (COALESCE(Analysed, 0) & 128) != 0")?
        .query_map([], |row| row.get(0))?
        .collect()
}

/// A page's `title` and `artist` Facts, by track and kind, newest first.
type PageFacts = HashMap<(String, &'static str), Vec<Fact>>;
/// One track's Facts of one kind, from wherever they are read.
type FactsOf<'a> = &'a dyn Fn(&str, &str) -> Result<Vec<Fact>, String>;

/// The `title` and `artist` Facts of the page's tracks, read without ever
/// being what creates, migrates or tidies a Sidecar (wbx-62 review): through
/// the service's writer when it is already open, else through a read-only
/// snapshot of the file, with the Sidecar slot held throughout so the writer
/// cannot open under the read. `Err` says why they could not be read; the
/// queue is still listed without them.
fn page_facts(
    stems: &Stems,
    ids: &[String],
) -> Result<(PageFacts, crate::review_text::Rejected), String> {
    let read = |facts: FactsOf<'_>| -> Result<PageFacts, String> {
        let mut out = HashMap::new();
        for id in ids {
            for field in [needs::TITLE, needs::ARTIST] {
                let found = facts(id, field)?;
                if !found.is_empty() {
                    out.insert((id.clone(), field), found);
                }
            }
        }
        Ok(out)
    };
    let text = |e: wreckordbox_sidecar::SidecarError| e.to_string();
    stems
        .with_current_sidecar(|open| match open {
            Some(sidecar) => Ok((
                read(&|id, kind| sidecar.facts(id, kind).map_err(|e| e.to_string()))?,
                sidecar.rejected_suggestions().map_err(text)?,
            )),
            None => match FactsSnapshot::open(stems.sidecar_dir()) {
                Ok(FactsSnapshot::Absent) => Ok((HashMap::new(), HashSet::new())),
                Ok(FactsSnapshot::Unknown(why)) => Err(why),
                Ok(FactsSnapshot::Open(reader)) => Ok((
                    read(&|id, kind| reader.facts(id, kind).map_err(|e| e.to_string()))?,
                    reader.rejected_suggestions().map_err(text)?,
                )),
                Err(error) => Err(format!("the Sidecar could not be read: {error}")),
            },
        })
        .unwrap_or_else(|| Err("the Sidecar is being opened; try again".to_owned()))
}

/// The dimensions of the DJ's tags that reach the deck, in the order the
/// deck lists them: the tag panel's own resolution (wbx-65), so the queue
/// asks for tags in exactly the dimensions the panel offers as deck-facing:
/// the Tag schema's deck categories when there is a valid schema, else the
/// Library's MyTag categories that hold tags. A schema category with no
/// MyTags in the Library yet is empty for every track.
fn dimensions_reaching_the_deck(
    my_tags: &[rbl_db::export_info::MyTagRow],
    sidecar_dir: &std::path::Path,
) -> Vec<Dimension> {
    crate::tag_panel::deck_dimensions(my_tags, sidecar_dir)
        .into_iter()
        .map(|(id, name, kind, tags)| Dimension {
            id,
            name,
            kind: kind.to_owned(),
            tags,
        })
        .collect()
}

/// Which of `ids` have their analysis locked: rekordbox's Analysis Lock,
/// bit 7 of `djmdContent.Analysed`, the bit the window's grid lock sets.
/// The index keeps only whether a track is analysed at all.
fn locked(connection: &rusqlite::Connection, ids: &[String]) -> rusqlite::Result<HashSet<String>> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let marks = vec!["?"; ids.len()].join(", ");
    connection
        .prepare(&format!(
            "SELECT ID FROM djmdContent
             WHERE ID IN ({marks}) AND (COALESCE(Analysed, 0) & 128) != 0"
        ))?
        .query_map(rusqlite::params_from_iter(ids), |row| row.get(0))?
        .collect()
}

fn arguments<T: serde::de::DeserializeOwned + Default>(
    request: &Request,
) -> Result<T, ServiceError> {
    if request.args.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(request.args.clone()).map_err(|e| {
        ServiceError::new(
            service_codes::BAD_REQUEST,
            format!("bad arguments to {}: {e}", request.command),
        )
    })
}

fn required_arguments<T: serde::de::DeserializeOwned>(
    request: &Request,
) -> Result<T, ServiceError> {
    serde_json::from_value(request.args.clone()).map_err(|e| {
        ServiceError::new(
            service_codes::BAD_REQUEST,
            format!("bad arguments to {}: {e}", request.command),
        )
    })
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, ServiceError> {
    serde_json::to_value(value)
        .map_err(|e| ServiceError::new(service_codes::SERVICE_FAILED, e.to_string()))
}
