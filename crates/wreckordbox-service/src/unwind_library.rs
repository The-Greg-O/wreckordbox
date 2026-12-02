//! The Library edits an Unwind takes back whole: a playlist saved from a
//! Set plan, a playlist made, tracks added to one, and cues changed.
//!
//! Their stored payloads (format 1), beside the ones in
//! [`crate::ledger::stored`]:
//!
//! | kind | payload |
//! |---|---|
//! | `set_plan_playlist` | `rbl_library::plan_playlist::Edit` as it serialises |
//! | `create_playlist` | `{"playlist", "name", "parent"}` (a playlist; a folder or an intelligent playlist has none) |
//! | `add_playlist_tracks` | `{"playlist", "added": [entry], "before": [{"entry", "number"}], "after": [...]}` |
//! | `cues` | `{"track", "cues": [{"id", "before": {column: value}, "after": {column: value}}]}` |
//!
//! The three playlist kinds are one value to an Unwind, the playlist's
//! state: `{"exists": false}` or `{"exists": true, "members": [{"id",
//! "track", "number"}]}`. So a playlist made and filled in one Run is taken
//! back as one step, and anything else done to it since is seen as a change.
use rbl_db::write::stored::{CueRevisionParts, CueStepParts, CUE_COLUMNS};
use rbl_db::write::CueRevision;
use rbl_db::DbError;
use rbl_library::history::LibraryEdit;
use rbl_library::plan_playlist::{Edit, Member};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Map, Value};

use crate::ledger::stored::{json_sql, sql_json};
use crate::ledger::ValueChange;
use crate::unwind_values::Part;

/// The Unwind value kind of a playlist's state.
pub(crate) const PLAYLIST: &str = "playlist_state";
const CUE: &str = "cue";

/// The stored payload of the edits this module knows.
pub(crate) fn store(edit: &LibraryEdit) -> Option<Value> {
    match edit {
        LibraryEdit::Cues(revision) => {
            let parts = revision.parts();
            let row = |values: &[rusqlite::types::Value]| -> Value {
                CUE_COLUMNS
                    .iter()
                    .zip(values)
                    .map(|(column, value)| ((*column).to_owned(), sql_json(value)))
                    .collect::<Map<String, Value>>()
                    .into()
            };
            Some(json!({
                "track": parts.track,
                "cues": parts.steps.iter().map(|step| json!({
                    "id": step.id, "before": row(&step.before), "after": row(&step.after),
                })).collect::<Vec<_>>(),
            }))
        }
        LibraryEdit::CreatePlaylist(creation) => {
            let parts = creation.parts();
            (parts.attribute == 0)
                .then(|| json!({"playlist": parts.id, "name": parts.name, "parent": parts.parent}))
        }
        LibraryEdit::AddPlaylistTracks { addition, .. } => {
            let (before, after) = (addition.order_before(), addition.order_after());
            let run = |run: &[(String, i64)]| -> Vec<Value> {
                run.iter()
                    .map(|(entry, number)| json!({"entry": entry, "number": number}))
                    .collect()
            };
            Some(json!({
                "playlist": addition.parts().playlist,
                "added": addition.added(),
                "before": run(before),
                "after": run(after),
            }))
        }
        _ => None,
    }
}

fn cue_revision(payload: &Value) -> Option<CueRevision> {
    let row = |row: &Value| -> Option<Vec<rusqlite::types::Value>> {
        let row = row.as_object()?;
        (row.len() == CUE_COLUMNS.len()).then_some(())?;
        CUE_COLUMNS
            .iter()
            .map(|column| json_sql(row.get(*column)?))
            .collect()
    };
    let steps = payload
        .get("cues")?
        .as_array()?
        .iter()
        .map(|cue| {
            Some(CueStepParts {
                id: cue.get("id")?.as_str()?.to_owned(),
                before: row(cue.get("before")?)?,
                after: row(cue.get("after")?)?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    CueRevision::from_parts(CueRevisionParts {
        track: payload.get("track")?.as_str()?.to_owned(),
        steps,
    })
}

fn entries(run: &Value) -> Option<Vec<Value>> {
    run.as_array()?
        .iter()
        .map(|item| {
            item.get("number")?.as_i64()?;
            Some(json!({"id": item.get("entry")?.as_str()?, "track": null, "number": item["number"]}))
        })
        .collect()
}

/// The playlist a payload is about, and its state before and after.
fn states(kind: &str, payload: &Value) -> Option<(String, Value, Value)> {
    let there = |members: Value| json!({"exists": true, "members": members});
    let gone = || json!({"exists": false});
    let playlist = payload.get("playlist")?.as_str()?.to_owned();
    let (before, after) = match kind {
        "set_plan_playlist" => {
            let edit: Edit = serde_json::from_value(payload.clone()).ok()?;
            let (before, after) = (json!(edit.before), json!(edit.after));
            match (edit.created, edit.removes) {
                (false, _) => (there(before), there(after)),
                (true, false) => (gone(), there(after)),
                (true, true) => (there(after), gone()),
            }
        }
        "create_playlist" => {
            payload.get("name")?.as_str()?;
            (gone(), there(json!([])))
        }
        "add_playlist_tracks" => (
            there(json!(entries(payload.get("before")?)?)),
            there(json!(entries(payload.get("after")?)?)),
        ),
        _ => return None,
    };
    Some((playlist, before, after))
}

/// The history's edit a stored payload stands for, or `None` when the kind
/// is not this module's or the payload is not of its shape. A playlist made
/// or added to comes back as the same step on its state.
pub(crate) fn restore(kind: &str, payload: &Value) -> Option<LibraryEdit> {
    match kind {
        "cues" => cue_revision(payload).map(LibraryEdit::Cues),
        "set_plan_playlist" => serde_json::from_value::<Edit>(payload.clone())
            .ok()
            .map(LibraryEdit::PlanPlaylist),
        "create_playlist" | "add_playlist_tracks" => states(kind, payload)
            .and_then(|(playlist, before, after)| step(&playlist, &before, &after))
            .map(LibraryEdit::PlanPlaylist),
        _ => None,
    }
}

/// A playlist's entries, or `None` when the state says it is not there.
fn members(state: &Value) -> Option<Vec<Member>> {
    state["members"]
        .as_array()?
        .iter()
        .map(|m| {
            Some(Member::new(
                m.get("id")?.as_str()?.to_owned(),
                m.get("track")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                m.get("number").and_then(Value::as_i64),
            ))
        })
        .collect()
}

fn step(playlist: &str, from: &Value, to: &Value) -> Option<Edit> {
    let state = |state: &Value| -> Option<Option<Vec<Member>>> {
        if state.get("exists")?.as_bool()? {
            members(state).map(Some)
        } else {
            Some(None)
        }
    };
    Edit::between(playlist, state(from)?, state(to)?)
}

/// The values an Unwind compares for a payload of this module's kinds.
pub(crate) fn parts(kind: &str, payload: &Value) -> Option<Vec<Part>> {
    if kind == "cues" {
        cue_revision(payload)?;
        let track = payload["track"].clone();
        return Some(
            payload["cues"]
                .as_array()?
                .iter()
                .map(|cue| Part {
                    key: format!("cue:{}", cue["id"].as_str().unwrap_or_default()),
                    kind: CUE.into(),
                    shape: json!({"track": track, "id": cue["id"]}),
                    before: cue["before"].clone(),
                    after: cue["after"].clone(),
                })
                .collect(),
        );
    }
    let (playlist, before, after) = states(kind, payload)?;
    Some(vec![Part {
        key: format!("playlist:{playlist}"),
        kind: PLAYLIST.into(),
        shape: json!({"playlist": playlist}),
        before,
        after,
    }])
}

/// Fills in the track of each entry a payload named by its row alone.
fn hydrate(db: &Connection, part: &mut Part) -> Result<(), DbError> {
    if part.kind != PLAYLIST {
        return Ok(());
    }
    for state in [&mut part.before, &mut part.after] {
        let members = state.get_mut("members").and_then(Value::as_array_mut);
        for member in members.into_iter().flatten() {
            if member["track"].is_null() {
                let track: Option<String> = db
                    .query_row(
                        "SELECT ContentID FROM djmdSongPlaylist WHERE ID=?1",
                        [member["id"].as_str().unwrap_or_default()],
                        |r| r.get(0),
                    )
                    .optional()?;
                member["track"] = json!(track);
            }
        }
    }
    Ok(())
}

/// What the Library holds now for one of this module's values; `Ok(None)`
/// when its row is not there at all; `None` when the value is not this module's.
pub(crate) fn current(db: &Connection, part: &Part) -> Option<Result<Option<Value>, DbError>> {
    match part.kind.as_str() {
        PLAYLIST => Some(playlist_now(
            db,
            part.shape["playlist"].as_str().unwrap_or_default(),
        )),
        CUE => Some(cue_now(db, part.shape["id"].as_str().unwrap_or_default())),
        _ => None,
    }
}

fn playlist_now(db: &Connection, playlist: &str) -> Result<Option<Value>, DbError> {
    let deleted: Option<bool> = db
        .query_row(
            "SELECT rb_local_deleted FROM djmdPlaylist WHERE ID=?1 AND Attribute=0",
            [playlist],
            |r| r.get(0),
        )
        .optional()?;
    let Some(deleted) = deleted else {
        return Ok(None);
    };
    if deleted {
        return Ok(Some(json!({"exists": false})));
    }
    let mut q = db.prepare(
        "SELECT ID,ContentID,TrackNo FROM djmdSongPlaylist WHERE PlaylistID=?1 AND rb_local_deleted=0 ORDER BY TrackNo,rowid",
    )?;
    let rows = q
        .query_map([playlist], |r| {
            Ok(json!({"id": r.get::<_, String>(0)?, "track": r.get::<_, Option<String>>(1)?, "number": r.get::<_, Option<i64>>(2)?}))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(json!({"exists": true, "members": rows})))
}

fn cue_now(db: &Connection, cue: &str) -> Result<Option<Value>, DbError> {
    let sql = format!("SELECT {} FROM djmdCue WHERE ID=?1", CUE_COLUMNS.join(", "));
    Ok(db
        .query_row(&sql, [cue], |r| {
            let mut row = Map::new();
            for (i, column) in CUE_COLUMNS.iter().enumerate() {
                row.insert(
                    (*column).to_owned(),
                    sql_json(&r.get::<_, rusqlite::types::Value>(i)?),
                );
            }
            Ok(Value::Object(row))
        })
        .optional()?)
}

/// Whether a value is one of this module's.
pub(crate) fn is_ours(part: &Part) -> bool {
    matches!(part.kind.as_str(), PLAYLIST | CUE)
}

/// The edit that takes one of this module's values from `before` (what the
/// Library holds) to `after` (what the Unwind puts back).
pub(crate) fn edit(part: &Part) -> Option<LibraryEdit> {
    match part.kind.as_str() {
        PLAYLIST => step(part.shape["playlist"].as_str()?, &part.before, &part.after)
            .map(LibraryEdit::PlanPlaylist),
        CUE => cue_revision(&json!({
            "track": part.shape["track"],
            "cues": [{"id": part.shape["id"], "before": part.before, "after": part.after}],
        }))
        .map(LibraryEdit::Cues),
        _ => None,
    }
}

/// The playlist whose Recipe link a reversed `set_plan_playlist` entry
/// leaves to put back, and the link it had before that entry.
pub(crate) fn link_before(
    kind: &str,
    undone: bool,
    payload: Option<&Value>,
) -> Option<(String, Value)> {
    let payload = payload.filter(|_| kind == "set_plan_playlist")?;
    // An entry that was itself an Undo left `origin` standing.
    let back = if undone { "origin" } else { "previous_origin" };
    Some((
        payload["playlist"].as_str()?.to_owned(),
        payload[back].clone(),
    ))
}

/// [`hydrate`] for every value of an entry.
pub(crate) fn hydrated(
    db: &Connection,
    parts: &mut [Part],
) -> Result<(), crate::protocol::ServiceError> {
    parts.iter_mut().try_for_each(|part| {
        hydrate(db, part)
            .map_err(|e| crate::protocol::ServiceError::new("service_failed", e.to_string()))
    })
}

/// A payload's values for a person to read (`runs show`): what a hand
/// would need to put them back.
pub(crate) fn values(kind: &str, payload: &Value) -> Vec<ValueChange> {
    if kind == "cues" {
        let track = payload["track"].as_str().unwrap_or("?");
        return payload["cues"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|cue| {
                // Only the columns that changed, so a removal reads as one.
                let changed = |side: &str, other: &str| -> Value {
                    cue[side]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .filter(|(column, value)| cue[other][column.as_str()] != **value)
                        .map(|(column, value)| (column.clone(), value.clone()))
                        .collect::<Map<String, Value>>()
                        .into()
                };
                let removed = cue["after"]["rb_local_deleted"] == 1;
                ValueChange {
                    subject: format!("track {track}"),
                    field: format!("cue {}", cue["id"].as_str().unwrap_or("?")),
                    before: if removed {
                        cue["before"].clone()
                    } else {
                        changed("before", "after")
                    },
                    after: if removed {
                        json!("removed")
                    } else {
                        changed("after", "before")
                    },
                }
            })
            .collect();
    }
    let Some((playlist, before, after)) = states(kind, payload) else {
        return Vec::new();
    };
    let shown = |state: &Value| -> Value {
        if state["exists"] == true {
            state["members"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|m| {
                    if m["track"].is_null() {
                        json!({"entry": m["id"]})
                    } else {
                        m["track"].clone()
                    }
                })
                .collect::<Vec<Value>>()
                .into()
        } else {
            json!("no playlist")
        }
    };
    vec![ValueChange {
        subject: format!("playlist {playlist}"),
        field: "tracks".to_owned(),
        before: shown(&before),
        after: shown(&after),
    }]
}
