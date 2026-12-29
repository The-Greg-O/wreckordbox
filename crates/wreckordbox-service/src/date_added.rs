//! Setting the date added of tracks already in the Library, for a DJ whose
//! tracks were stamped with the day they were imported instead of the day
//! they were first added.
//!
//! One recorded edit through the single edit path (`Track Edit`): all the
//! dates or none, one step of the window's Undo, in the caller's Run, which
//! `runs unwind` takes back. It is refused while Library Protection is on,
//! and joins the backup before a large Run ([`crate::large_run`]).

use std::collections::HashSet;

use rbl_db::write::date_added::day;
use rbl_library::history::{LibraryEdit, TRACK_EDIT};
use rbl_library::Touched;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::library::OpenLibrary;
use crate::protocol::{codes, LibraryChanged, ServiceError};
use crate::stems::Stems;

/// Takes a [`SetDatesAdded`], answers a [`DatesAdded`].
pub const TRACKS_SET_DATE_ADDED: &str = "tracks.set_date_added";

/// The error code for a date that is not a day of the calendar.
pub const INVALID_DATE: &str = "invalid_date";

/// The arguments of [`TRACKS_SET_DATE_ADDED`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDatesAdded {
    /// Each track once.
    pub dates: Vec<TrackDate>,
    /// Only say what would change.
    #[serde(default)]
    pub dry_run: bool,
}

/// One track and the day it was added.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackDate {
    /// The track's identifier.
    pub id: String,
    /// `YYYY-MM-DD`; a time after it is dropped.
    pub date: String,
}

/// What [`TRACKS_SET_DATE_ADDED`] answers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatesAdded {
    pub dry_run: bool,
    /// How many tracks' dates change (or would).
    pub changed: usize,
    /// Every track named, in the order given.
    pub tracks: Vec<TrackDated>,
    /// The Library's generation after the edit; `null` when nothing was
    /// written.
    pub generation: Option<u32>,
}

/// One track's date before and after.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackDated {
    pub id: String,
    pub title: String,
    /// The date as the Library held it, empty when it held none.
    pub previous: String,
    pub date: String,
    /// Whether that is a change.
    pub changed: bool,
}

pub(crate) fn answer(
    library: &OpenLibrary,
    stems: &Stems,
    args: &Value,
) -> Result<(Value, Option<LibraryChanged>), ServiceError> {
    let request: SetDatesAdded = serde_json::from_value(args.clone()).map_err(|e| {
        ServiceError::new(
            codes::BAD_REQUEST,
            format!("bad arguments to {TRACKS_SET_DATE_ADDED}: {e}"),
        )
    })?;
    let tracks = plan(library, &request.dates)?;
    let dates: Vec<(String, String)> = tracks
        .iter()
        .filter(|track| track.changed)
        .map(|track| (track.id.clone(), track.date.clone()))
        .collect();
    let mut answer = DatesAdded {
        dry_run: request.dry_run,
        changed: dates.len(),
        tracks,
        generation: None,
    };
    let mut told = None;
    if !request.dry_run {
        crate::artwork::refuse_writes(library)?;
        if !dates.is_empty() {
            let changed = apply(library, stems, &dates)?;
            answer.generation = Some(changed.generation);
            told = Some(changed);
        }
    }
    let answer = serde_json::to_value(answer)
        .map_err(|e| ServiceError::new(codes::SERVICE_FAILED, e.to_string()))?;
    Ok((answer, told))
}

/// Every track named, checked before anything is written.
fn plan(library: &OpenLibrary, dates: &[TrackDate]) -> Result<Vec<TrackDated>, ServiceError> {
    if dates.is_empty() {
        return Err(ServiceError::new(
            codes::BAD_REQUEST,
            "name at least one track and its date",
        ));
    }
    let index = library.index()?;
    let mut seen = HashSet::new();
    dates
        .iter()
        .map(|asked| {
            let date = day(&asked.date).ok_or_else(|| {
                ServiceError::new(
                    INVALID_DATE,
                    format!(
                        "{:?} is not a date: write YYYY-MM-DD; nothing was changed",
                        asked.date
                    ),
                )
            })?;
            let row = index.row_of(&asked.id).ok_or_else(|| {
                ServiceError::new(
                    codes::TRACK_NOT_FOUND,
                    format!(
                        "there is no track {} in the Library; nothing was changed",
                        asked.id
                    ),
                )
            })?;
            if !seen.insert(row) {
                return Err(ServiceError::new(
                    codes::BAD_REQUEST,
                    format!("track {} is named twice; nothing was changed", asked.id),
                ));
            }
            let previous = index.date_added.get(row as usize).to_owned();
            Ok(TrackDated {
                id: asked.id.clone(),
                title: index.title.get(row as usize).to_owned(),
                changed: day(&previous).as_ref() != Some(&date),
                previous,
                date,
            })
        })
        .collect()
}

fn apply(
    library: &OpenLibrary,
    stems: &Stems,
    dates: &[(String, String)],
) -> Result<LibraryChanged, ServiceError> {
    let ids: Vec<String> = dates.iter().map(|(id, _)| id.clone()).collect();
    crate::mcp_guard::ceiling(ids.len())?;
    crate::ledger::name_tracks(&ids);
    crate::large_run::before_write(library, stems, ids.iter().cloned())?;
    let _gate = crate::large_run::bound(library, stems, &ids)?;
    // The whole index is read again: dates order lists and feed intelligent
    // playlists, which a metadata refresh does not cover.
    let ((), changed) = library.recorded_edit(Touched::Tracks, TRACK_EDIT, |writer| {
        let (_, edits) = writer.set_dates_added_with_undo(dates)?;
        Ok(((), LibraryEdit::Track(edits)))
    })?;
    Ok(changed)
}
