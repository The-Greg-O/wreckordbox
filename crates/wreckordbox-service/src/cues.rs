//! A track's cues, listed and removed for an agent or a script
//! (n-agent-fit): "get rid of the old first cue point and leave only the
//! new one" had no command.
//!
//! [`LIST`] reads the memory cues, hot cues and loops of one track from the
//! loaded index, each with the identifier [`REMOVE`] takes. [`REMOVE`] is a
//! Library edit through the single edit path: refused while Library
//! Protection is on, one step of the window's Undo (the same cue-rows
//! revision the window's own cue edits keep), recorded in the Ledger in the
//! caller's Run, and told to every client and the hosting window as the
//! window's own cue edits are: `cues_changed` names the track, whose cues
//! alone are read again (a cue edit does not make every open list stale,
//! so there is no `library_changed`). All the cues named are removed, or
//! none.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use rbl_db::write::CueRevision;
use rbl_library::history::LibraryEdit;
use rbl_library::Touched;

use crate::library::OpenLibrary;
use crate::protocol::{codes, LibraryChanged, Request, ServiceError};
use crate::stems::Stems;

/// A [`TrackArg`]; answers a [`CueList`].
pub const LIST: &str = "cues.list";
/// A [`RemoveCues`]; answers a [`Removed`].
pub const REMOVE: &str = "cues.remove";

/// The error code when a cue named is not a cue of that track.
pub const CUE_NOT_FOUND: &str = "cue_not_found";

/// The entry's name in the window's Edit menu.
pub const UNDO_LABEL: &str = "Remove cues";

pub(crate) fn answers(command: &str) -> bool {
    matches!(command, LIST | REMOVE)
}

/// The arguments of [`LIST`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackArg {
    /// The track's identifier.
    #[serde(alias = "id")]
    pub track: String,
}

/// The arguments of [`REMOVE`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveCues {
    pub track: String,
    /// The cues to remove, by the identifiers [`LIST`] gives.
    pub cues: Vec<String>,
}

/// One cue as [`LIST`] answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cue {
    /// What [`REMOVE`] takes.
    pub id: String,
    /// `memory` or `hot`.
    pub kind: String,
    /// A hot cue's pad, `A` to `P`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
    pub position_ms: u32,
    /// The position as `m:ss.cc`.
    pub time: String,
    /// Where a loop ends; left out for a plain cue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_out_ms: Option<u32>,
    /// A memory loop set as the track's Active Loop.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active_loop: bool,
}

/// The answer of [`LIST`]: memory cues first, then hot cues by pad, each
/// by position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CueList {
    pub track: String,
    pub title: String,
    pub cues: Vec<Cue>,
}

/// The answer of [`REMOVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removed {
    pub track: String,
    pub title: String,
    /// The cues removed, as they were.
    pub removed: Vec<Cue>,
    /// The cues the track has now.
    pub remaining: Vec<Cue>,
    pub generation: u32,
}

fn time(ms: u32) -> String {
    let hundredths = (u64::from(ms) + 5) / 10;
    format!(
        "{}:{:02}.{:02}",
        hundredths / 6000,
        hundredths % 6000 / 100,
        hundredths % 100
    )
}

fn shown(cue: &rbl_index::Cue) -> Cue {
    let slot = cue.hot_letter();
    Cue {
        id: cue.id.to_string(),
        kind: if slot.is_some() { "hot" } else { "memory" }.to_owned(),
        slot: slot.map(String::from),
        position_ms: cue.position_ms,
        time: time(cue.position_ms),
        loop_out_ms: (cue.out_ms > 0).then_some(cue.out_ms),
        active_loop: cue.kind == rbl_index::Cue::ACTIVE_LOOP,
    }
}

/// The track's title and cues, in the order they are listed.
fn listed(library: &OpenLibrary, track: &str) -> Result<(String, Vec<Cue>), ServiceError> {
    let index = library.index()?;
    let row = index.row_of(track).ok_or_else(|| {
        ServiceError::new(
            codes::TRACK_NOT_FOUND,
            format!("there is no track {track} in the Library"),
        )
    })?;
    let mut cues: Vec<Cue> = index.cues_of(row).iter().map(shown).collect();
    cues.sort_by(|a, b| {
        (a.slot.is_some(), &a.slot, a.position_ms).cmp(&(b.slot.is_some(), &b.slot, b.position_ms))
    });
    Ok((index.title.get(row as usize).to_owned(), cues))
}

fn arguments<T: serde::de::DeserializeOwned>(request: &Request) -> Result<T, ServiceError> {
    serde_json::from_value(request.args.clone()).map_err(|e| {
        ServiceError::new(
            codes::BAD_REQUEST,
            format!("bad arguments to {}: {e}", request.command),
        )
    })
}

/// Answers [`LIST`] or [`REMOVE`]. A removal is told to every client and
/// the hosting window here, by `cues_changed`.
pub(crate) fn answer(
    library: &OpenLibrary,
    stems: &Stems,
    request: &Request,
) -> Result<Value, ServiceError> {
    let failed = |e: serde_json::Error| ServiceError::new(codes::SERVICE_FAILED, e.to_string());
    if request.command == LIST {
        let asked: TrackArg = arguments(request)?;
        let (title, cues) = listed(library, &asked.track)?;
        let list = CueList {
            track: asked.track,
            title,
            cues,
        };
        return serde_json::to_value(list).map_err(failed);
    }
    let asked: RemoveCues = arguments(request)?;
    let (removed, _) = remove(library, &asked)?;
    stems.publish(
        crate::review_first_beat::CUES_CHANGED_EVENT,
        json!({ "track_id": removed.track }),
    );
    serde_json::to_value(removed).map_err(failed)
}

fn remove(
    library: &OpenLibrary,
    asked: &RemoveCues,
) -> Result<(Removed, LibraryChanged), ServiceError> {
    if asked.cues.is_empty() {
        return Err(ServiceError::new(
            codes::BAD_REQUEST,
            "name the cues to remove, by the identifiers `cues list` prints",
        ));
    }
    // Every cue named must be this track's, before anything is written.
    let (title, before) = listed(library, &asked.track)?;
    let mut removed = Vec::new();
    for id in &asked.cues {
        let Some(cue) = before.iter().find(|cue| &cue.id == id) else {
            return Err(ServiceError::new(
                CUE_NOT_FOUND,
                format!(
                    "track {} has no cue {id}: `cues list {}` prints its cues; nothing was removed",
                    asked.track, asked.track
                ),
            ));
        };
        if !removed.contains(cue) {
            removed.push(cue.clone());
        }
    }
    let track = asked.track.clone();
    let ids: Vec<String> = removed.iter().map(|cue| cue.id.clone()).collect();
    let ((), changed) =
        library.recorded_edit(Touched::Cues(track.clone()), UNDO_LABEL, |writer| {
            let was = writer.cue_rows(&track)?;
            for id in &ids {
                // Checked again under the edit gate: it is this track's cue.
                if writer.cue_owner(id)?.as_deref() != Some(track.as_str()) {
                    return Err(rbl_db::DbError::WriteRefused(format!(
                        "Cue {id} is no longer a cue of track {track}; nothing was removed."
                    )));
                }
            }
            for id in &ids {
                writer.delete_cue(id)?;
            }
            let now = writer.cue_rows(&track)?;
            Ok((
                (),
                LibraryEdit::Cues(CueRevision::between(&track, &was, &now)),
            ))
        })?;
    let (_, remaining) = listed(library, &asked.track)?;
    Ok((
        Removed {
            track: asked.track.clone(),
            title,
            removed,
            remaining,
            generation: changed.generation,
        },
        changed,
    ))
}
