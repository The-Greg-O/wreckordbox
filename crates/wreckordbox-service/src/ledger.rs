//! The Ledger (ADR 0004) as the service keeps it: every edit to the
//! Library, whoever made it, written to the Sidecar with its source, its
//! Run and its exact before and after values; and the `runs.list` and
//! `runs.show` commands that read it back.
//!
//! # Where it attaches
//!
//! The service gives the Library core's edit history a [`Keeper`]
//! (`rbl_library::ledger::Ledger`). The history's one recording point
//! hands it every recorded edit and every Undo and Redo with the payload
//! the history keeps; the core's write path names the edits the history
//! does not keep, and asks before each write whether a change could be
//! recorded. With a window hosting the service that is the window's core,
//! so the window's own edits are recorded by the same code.
//!
//! # Who made it, and in which Run
//!
//! - A client's command: the source and Run its request names
//!   ([`RunArg`], the request's `run`). With no Run named, the command is a
//!   Run of its own, made when its first change is recorded and ended with
//!   the command. With no source named, the source is
//!   `tool:`[`UNNAMED_SOURCE`], never the DJ.
//! - Anything else (an edit in the window, a command the window itself
//!   asks of the service it hosts): the DJ, in the window's Run
//!   ([`WINDOW_RUN`]). That Run starts with the first such edit and ends
//!   when the DJ has made none for [`WINDOW_PAUSE`], or when the service
//!   stops; the next edit starts another. An Undo or Redo in the window is
//!   an entry of the window's Run, whoever made the edit it steps.
//!
//! # What an entry holds
//!
//! [`stored`] is the stable, versioned form of the history's payloads.
//! An entry whose payload is stored is `reversible`: [`stored::restore`]
//! rebuilds the history's own edit from it, to check and to invert.
//! Every other kind of edit is named (its `kind` and `label`), with no
//! payload.
//!
//! # When something fails
//!
//! The Library and the Sidecar have no transaction in common, so the
//! Ledger is written around the Library write, never inside it:
//!
//! 1. Before any write to the Library the core calls [`Keeper::begin`]: it
//!    settles what an earlier service left (below), writes any entry still
//!    waiting, and commits an *intent* to the Sidecar that reserves the
//!    entry's identifier. If any of that fails, the Library write is
//!    refused and nothing changes.
//! 2. The Library write commits. The core then says whether any row
//!    changed ([`Keeper::written`]), before it re-reads anything.
//! 3. The history records the edit, also when the re-read failed; the
//!    entry is appended under its reserved identifier and settles its
//!    intent in the same transaction.
//! 4. If that append fails, the entry, with its identifier, is kept in
//!    memory and in [`SPILL_FILE`] (fsynced), and is written before the
//!    next Library write is let through. Appending it again under the same
//!    identifier changes nothing, so a replay cut short is safe.
//! 5. A write that changed rows and was never recorded (a caller whose
//!    refresh failed before it recorded) gets an entry of kind
//!    [`UNCONFIRMED`] under its identifier when the next write begins or
//!    the service stops.
//!
//! On start and at write admission, the Keeper settles what an earlier
//! service left: its kept entries are written,
//! each intent no entry settled becomes an [`UNCONFIRMED`] entry saying
//! the change was begun and not confirmed (whether the Library committed
//! it is not known), and the Runs it owned (the window's, a command's
//! own) and never ended are ended. A spill file that cannot be read whole
//! is left exactly as it is, and every write and every read of the Ledger
//! is refused, naming it, until the DJ moves it aside.
//!
//! A Run named on a request is admitted for the length of the command:
//! `runs.finish` waits for the commands in it and admits no other
//! meanwhile. When the service stops, no write is begun, the Library's
//! edit gate is taken so the window's edit in progress is over and
//! recorded, and only then is the Ledger taken off the core.
//!
//! Bulk analysis and local-file imports use `rbl_library::bulk::Operation`:
//! one operation intent and lazy Run, with confirmed results flushed in bounded
//! batches. Imported rows and kept replacement history share the initiator's
//! Run without deriving DJ Facts; replacement preparation and transactional
//! Mutant Follows remain on the native history path. See
//! `bulk_ledger.rs` for bounded degradation when recording fails.
//!
//! # Locks
//!
//! The Keeper is called under the Library's edit gate, and for an entry
//! under the edit history's lock. It takes only its own state lock and
//! the Sidecar's, both leaves: it never takes the service's Library lock,
//! the edit gate or the history, and never calls a host or sends an
//! event.

#[path = "spill_binding.rs"]
mod spill_binding;
#[path = "spill_commands.rs"]
mod spill_commands;
#[path = "spill_discard.rs"]
mod spill_discard;
#[path = "spill_lease.rs"]
mod spill_lease;
#[path = "spill_manifest.rs"]
mod spill_manifest;

#[path = "bulk_ledger.rs"]
mod bulk;
#[path = "bulk_spill.rs"]
mod bulk_spill;
#[path = "file_ledger.rs"]
mod files;
#[path = "key_evidence.rs"]
mod key_evidence;
#[path = "player_record.rs"]
mod player_record;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rbl_library::history::LibraryEdit;
use rbl_library::ledger::{Link, Step, Unkept};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wreckordbox_sidecar::ledger::{Action, Count, Intent, NewEntry, Store};
use wreckordbox_sidecar::{Run, RunId, Sidecar, Source, SourceKind};

use crate::facts::SourceArg;
use crate::protocol::{codes as service_codes, Request, ServiceError};
use crate::stems::Stems;

/// Command names.
pub mod commands {
    /// Runs, newest first, with how much each changed.
    pub const RUNS_LIST: &str = "runs.list";
    /// One Run and what it changed.
    pub const RUNS_SHOW: &str = "runs.show";
    /// Read-only inventory of retained accepted-write spills.
    pub const SPILLS_LIST: &str = "runs.spills.list";
    /// Read a spill and one bounded page of its accepted records.
    pub const SPILLS_SHOW: &str = "runs.spills.show";
    /// Explicitly replay a completed spill with its original attribution.
    pub const SPILLS_REPLAY: &str = "runs.spills.replay";
    /// The DJ's explicit, Ledger-recorded discard of retained records.
    pub const SPILLS_DISCARD: &str = "runs.spills.discard";
}

/// The name of the `tool` source a client's edit has when the client names
/// none. A client's edit is never the DJ's unless the client says so.
pub const UNNAMED_SOURCE: &str = "wreckordbox";

/// The description of the Run the DJ's edits in the window are grouped in.
pub const WINDOW_RUN: &str = "Edits in the window";

/// How long the DJ makes no edit in the window before the window's Run
/// ends and the next edit starts another.
pub const WINDOW_PAUSE: Duration = Duration::from_secs(5 * 60);

/// Overrides [`WINDOW_PAUSE`], in seconds; read when the service starts.
pub const WINDOW_PAUSE_ENV: &str = "WRECKORDBOX_WINDOW_RUN_PAUSE_SECS";

/// Entries the Ledger could not take when they were made, one JSON object
/// a line, in the Sidecar's folder. Emptied into the Ledger before the next
/// write to the Library.
pub const SPILL_FILE: &str = "ledger-spill.jsonl";

/// The kind of an entry for an edit the history records nothing for.
pub const UNRECORDED: &str = "unrecorded";
/// The kind of an entry for an edit that removed rows for good.
pub const PERMANENT: &str = "permanent";

/// How many Runs or entries a page holds when the caller does not say.
pub const DEFAULT_PAGE_LIMIT: usize = 50;

/// The Run a command's changes belong to, as its request names it: the
/// request's `run`, beside `command` and `args`.
///
/// `{"id": 7}` joins the open Run 7, which stays open. Without `id` the
/// command is a Run of its own, by `source` and called `description`.
/// `source` beside `id` is the source of this command's changes inside
/// that Run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunArg {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceArg>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// The arguments of `runs.list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListRuns {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
}

/// The arguments of `runs.show`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShowRun {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<usize>,
}

/// A Run and how much it changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSummary {
    #[serde(flatten)]
    pub run: Run,
    /// How many changes it made in all.
    pub changes: u64,
    /// The same by store and kind: the Library's edits by kind of edit,
    /// the Sidecar's by kind of Fact.
    pub counts: Vec<Count>,
}

/// What `runs.list` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunList {
    /// Newest first.
    pub runs: Vec<RunSummary>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
    /// The `offset` of the next page; `null` on the last.
    pub next_offset: Option<usize>,
    /// Unresolved local spills; listing never replays or repairs them.
    #[serde(default)]
    pub recovery: Value,
    #[serde(default)]
    pub pending_recording: Value,
}

/// One value an entry changed, for a person to read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueChange {
    /// What was changed: `track 10003`.
    pub subject: String,
    /// Which of its fields: the Library's column, `MyTags`, a Fact's kind.
    pub field: String,
    pub before: Value,
    pub after: Value,
}

/// One entry of the Ledger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub store: Store,
    /// The entry's identifier; for a recorded Fact (`action: "record"`),
    /// the Fact's.
    pub id: i64,
    pub run: RunId,
    /// Milliseconds since the Unix epoch.
    pub at: i64,
    pub source: Source,
    pub action: Action,
    /// The kind of edit, or the Fact's kind.
    pub kind: String,
    /// The edit's name for a person, as Undo shows it.
    pub label: String,
    /// The operation that made it: `{"name", "args"}`. `files.edit` is a
    /// stored descriptor for a file-only edit, not a callable service command.
    pub command: Option<Value>,
    /// The entry an Undo or Redo steps.
    pub reverses: Option<i64>,
    /// The entry this one carries on: a later slice of one Add Tracks to
    /// Playlist names the first, and is reversed with it.
    pub part_of: Option<i64>,
    /// Whether `payload` is everything needed to take the change back.
    pub reversible: bool,
    /// The version of `payload`'s shape.
    pub format: u32,
    /// The exact before and after values, in the stored form.
    pub payload: Option<Value>,
    /// The same for a person: for an `undo`, as the Undo changed them.
    pub values: Vec<ValueChange>,
    /// For a recorded Fact: the Fact, and the one it took the place of.
    pub fact: Option<crate::facts::Fact>,
    pub replaced: Option<crate::facts::Fact>,
    /// Native judgements skipped without losing or refusing the Library edit.
    #[serde(default)]
    pub facts_not_recorded: Vec<wreckordbox_sidecar::dj_facts::Omission>,
}

/// What `runs.show` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunShown {
    #[serde(default)]
    pub recovery: Value,
    /// Accepted named writes waiting for recording; paging uses the same offset/limit.
    #[serde(default)]
    pub pending_recording: Value,
    pub run: RunSummary,
    /// In the order they were made.
    pub entries: Vec<LedgerEntry>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
    pub next_offset: Option<usize>,
}

/// The stable, versioned form of the edit history's payloads.
///
/// Format 1, by `kind` (a `value` is a SQLite value: `null`, a whole
/// number, text, `{"real": 1.5}` or `{"blob": "<hex>"}`):
///
/// | kind | payload |
/// |---|---|
/// | `track` | `{"edits": [{"track", "column", "before": value, "after": value}]}` |
/// | `track_tags` | `{"tags": [{"track", "before": [tag ids], "after": [tag ids]}], "comments": [as a `track` edit]}` |
/// | `my_tag_order` | `{"parent", "before": [{"id", "seq"}], "after": [{"id", "seq"}]}` |
/// | `reorder_playlist_entries` | `{"playlist", "before": [{"entry", "number"}], "after": [{"entry", "number"}]}` |
///
/// Every other kind is named by [`kind_of`] and has no stored payload yet.
pub mod stored {
    use rbl_db::write::stored::{MyTagOrderParts, TrackEditParts, TrackTagEditParts};
    use rbl_db::write::{MyTagOrder, TrackEdit, TrackTagEdit};
    use rbl_library::history::LibraryEdit;
    use rusqlite::types::Value as Sql;
    use serde_json::{json, Value};

    use super::ValueChange;

    /// The version of the shapes written now.
    pub const FORMAT: u32 = 1;

    /// The stable name of an edit's kind.
    #[must_use]
    pub fn kind_of(edit: &LibraryEdit) -> &'static str {
        match edit {
            LibraryEdit::Unwind(_) => "unwind",
            LibraryEdit::DeletePlaylist(_) => "delete_playlist",
            LibraryEdit::RenamePlaylist(_) => "rename_playlist",
            LibraryEdit::MovePlaylist(_) => "move_playlist",
            LibraryEdit::ReplacePlaylist(_) => "replace_playlist",
            LibraryEdit::ReplacePlaylistContents(_) => "replace_playlist_contents",
            LibraryEdit::SortPlaylists(_) => "sort_playlists",
            LibraryEdit::RemovePlaylistTracks(_) => "remove_playlist_tracks",
            LibraryEdit::AddPlaylistTracks { .. } => "add_playlist_tracks",
            LibraryEdit::ReorderPlaylist(_) => "reorder_playlist",
            LibraryEdit::ReorderEntries(_) => "reorder_playlist_entries",
            LibraryEdit::PlanPlaylist(_) => "set_plan_playlist",
            LibraryEdit::CopyPlaylist(_) => "copy_playlist",
            LibraryEdit::Track(_) => "track",
            LibraryEdit::KeyEdit { .. } => "key_edit",
            LibraryEdit::TrackTags { .. } => "track_tags",
            LibraryEdit::MyTagOrder(_) => "my_tag_order",
            LibraryEdit::Cues(_) => "cues",
            LibraryEdit::CreatePlaylist(_) => "create_playlist",
            LibraryEdit::PlaylistEdit(_) => "playlist_edit",
            LibraryEdit::Relocate(_) => "relocate",
            LibraryEdit::ListRemoval(_) => "list_removal",
            LibraryEdit::Judgements(_) => "dj_judgements",
            // As the file-only grid edits before it (wbx-22): its beats are
            // in the command the intent recorded; Unwind does not reverse it.
            LibraryEdit::Grid(_) => "window_grid",
        }
    }

    /// The stored payload of `edit`, for the kinds that have one.
    #[must_use]
    pub fn store(edit: &LibraryEdit) -> Option<Value> {
        match edit {
            LibraryEdit::Unwind(unwind) => {
                let mut payload = unwind.metadata.clone();
                payload["edits"] = json!(unwind
                    .edits
                    .iter()
                    .map(|edit| json!({"kind":kind_of(edit),"payload":store(edit)}))
                    .collect::<Vec<_>>());
                Some(payload)
            }
            LibraryEdit::PlanPlaylist(edit) => Some(json!(edit)),
            LibraryEdit::Track(edits) => Some(json!({ "edits": track_edits(edits) })),
            LibraryEdit::KeyEdit { tracks, files } => Some(json!({
                "edits":track_edits(tracks),"files":files.ledger_values(),
                "not_reversible_reason":"Unwind does not restore audio key tags; window Undo and Redo retain this edit",
            })),
            LibraryEdit::TrackTags { tags, comments } => Some(json!({
                "tags": tags
                    .iter()
                    .map(|edit| {
                        let parts = edit.parts();
                        json!({"track": parts.track, "before": parts.before, "after": parts.after})
                    })
                    .collect::<Vec<Value>>(),
                "comments": track_edits(comments),
            })),
            LibraryEdit::MyTagOrder(order) => {
                let parts = order.parts();
                let run = |run: &[(String, Option<i64>)]| -> Vec<Value> {
                    run.iter()
                        .map(|(id, seq)| json!({"id": id, "seq": seq}))
                        .collect()
                };
                Some(json!({
                    "parent": parts.parent,
                    "before": run(&parts.before),
                    "after": run(&parts.after),
                }))
            }
            LibraryEdit::ReorderEntries(reorder) => {
                let (playlist, before, after) = reorder.parts();
                let run = |run: &[(String, i64)]| -> Vec<Value> {
                    run.iter()
                        .map(|(entry, number)| json!({"entry": entry, "number": number}))
                        .collect()
                };
                Some(json!({ "playlist": playlist, "before": run(before), "after": run(after) }))
            }
            LibraryEdit::Judgements(judgements) => {
                let value = |text: &str| serde_json::from_str::<Value>(text).unwrap_or(Value::Null);
                Some(json!({
                    "changes": judgements
                        .changes
                        .iter()
                        .map(|change| json!({
                            "track": change.track,
                            "kind": change.kind,
                            "before": value(&change.before),
                            "after": value(&change.after),
                        }))
                        .collect::<Vec<Value>>(),
                }))
            }
            other => crate::unwind_library::store(other),
        }
    }

    /// The history's edit a stored payload was made from: what an Unwind
    /// checks against the Library and inverts. `None` for a kind with no
    /// stored payload, a format this build does not know, or a payload
    /// that is not of its kind's shape.
    #[must_use]
    pub fn restore(kind: &str, format: u32, payload: &Value) -> Option<LibraryEdit> {
        if format != FORMAT {
            return None;
        }
        match kind {
            "unwind" => {
                let edits = payload
                    .get("edits")?
                    .as_array()?
                    .iter()
                    .map(|edit| restore(edit.get("kind")?.as_str()?, FORMAT, edit.get("payload")?))
                    .collect::<Option<Vec<_>>>()?;
                Some(LibraryEdit::Unwind(rbl_library::unwind::Unwind {
                    edits,
                    metadata: payload.clone(),
                }))
            }
            "track" => Some(LibraryEdit::Track(track_edits_from(payload.get("edits")?)?)),
            "track_tags" => {
                let tags = payload
                    .get("tags")?
                    .as_array()?
                    .iter()
                    .map(|edit| {
                        Some(TrackTagEdit::from_parts(TrackTagEditParts {
                            track: edit.get("track")?.as_str()?.to_owned(),
                            before: texts(edit.get("before")?)?,
                            after: texts(edit.get("after")?)?,
                        }))
                    })
                    .collect::<Option<Vec<TrackTagEdit>>>()?;
                let comments = track_edits_from(payload.get("comments")?)?;
                Some(LibraryEdit::TrackTags { tags, comments })
            }
            "my_tag_order" => {
                let run = |run: &Value| -> Option<Vec<(String, Option<i64>)>> {
                    run.as_array()?
                        .iter()
                        .map(|item| {
                            let seq = item.get("seq")?;
                            let seq = if seq.is_null() {
                                None
                            } else {
                                Some(seq.as_i64()?)
                            };
                            Some((item.get("id")?.as_str()?.to_owned(), seq))
                        })
                        .collect()
                };
                Some(LibraryEdit::MyTagOrder(MyTagOrder::from_parts(
                    MyTagOrderParts {
                        parent: payload.get("parent")?.as_str()?.to_owned(),
                        before: run(payload.get("before")?)?,
                        after: run(payload.get("after")?)?,
                    },
                )))
            }
            "reorder_playlist_entries" => {
                let run = |run: &Value| -> Option<Vec<(String, i64)>> {
                    run.as_array()?
                        .iter()
                        .map(|item| {
                            Some((
                                item.get("entry")?.as_str()?.to_owned(),
                                item.get("number")?.as_i64()?,
                            ))
                        })
                        .collect()
                };
                Some(LibraryEdit::ReorderEntries(
                    rbl_library::entry_order::EntryReorder::from_parts(
                        payload.get("playlist")?.as_str()?.to_owned(),
                        run(payload.get("before")?)?,
                        run(payload.get("after")?)?,
                    ),
                ))
            }
            "dj_judgements" => {
                let changes = payload
                    .get("changes")?
                    .as_array()?
                    .iter()
                    .map(|change| {
                        Some(rbl_library::judgements::JudgementChange {
                            track: change.get("track")?.as_str()?.to_owned(),
                            kind: change.get("kind")?.as_str()?.to_owned(),
                            before: change.get("before")?.to_string(),
                            after: change.get("after")?.to_string(),
                        })
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(LibraryEdit::Judgements(
                    rbl_library::judgements::Judgements { changes },
                ))
            }
            _ => crate::unwind_library::restore(kind, payload),
        }
    }

    /// A stored payload's values for a person to read, in the direction
    /// the entry changed them: `undone` swaps before and after.
    #[must_use]
    pub fn values(kind: &str, format: u32, payload: &Value, undone: bool) -> Vec<ValueChange> {
        let mut values = Vec::new();
        if format != FORMAT {
            return values;
        }
        let list = |key: &str| -> Vec<Value> {
            payload
                .get(key)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let track = |edit: &Value| {
            format!(
                "track {}",
                edit.get("track").and_then(Value::as_str).unwrap_or("?")
            )
        };
        let field = |edit: &Value, key: &str| edit.get(key).cloned().unwrap_or(Value::Null);
        let column = |edit: &Value| ValueChange {
            subject: track(edit),
            field: edit
                .get("column")
                .and_then(Value::as_str)
                .unwrap_or("?")
                .to_owned(),
            before: shown(&field(edit, "before")),
            after: shown(&field(edit, "after")),
        };
        match kind {
            "unwind" => {
                for edit in list("edits") {
                    values.extend(self::values(
                        edit["kind"].as_str().unwrap_or(""),
                        FORMAT,
                        &edit["payload"],
                        false,
                    ));
                }
                values.extend(list("fact_changes").iter().map(|change| ValueChange {
                    subject: format!("Fact {}", change["before"]["id"]),
                    field: "visibility".into(),
                    before: change["before"].clone(),
                    after: change["after"].clone(),
                }));
            }
            "track" => values.extend(list("edits").iter().map(column)),
            "key_edit" => {
                values.extend(list("edits").iter().map(column));
                values.extend(list("files").iter().map(|file| ValueChange {
                    subject: format!("file {}", file["path"].as_str().unwrap_or("?")),
                    field: "audio key tag".into(),
                    before: field(file, "before"),
                    after: field(file, "after"),
                }));
            }
            "track_tags" => {
                values.extend(list("tags").iter().map(|edit| ValueChange {
                    subject: track(edit),
                    field: "MyTags".to_owned(),
                    before: field(edit, "before"),
                    after: field(edit, "after"),
                }));
                values.extend(list("comments").iter().map(column));
            }
            "my_tag_order" => {
                let ids = |key: &str| -> Value {
                    list(key)
                        .iter()
                        .map(|item| field(item, "id"))
                        .collect::<Vec<Value>>()
                        .into()
                };
                let parent = payload.get("parent").and_then(Value::as_str).unwrap_or("?");
                values.push(ValueChange {
                    subject: if parent == rbl_db::write::ROOT {
                        "MyTag categories".to_owned()
                    } else {
                        format!("MyTags of category {parent}")
                    },
                    field: "order".to_owned(),
                    before: ids("before"),
                    after: ids("after"),
                });
            }
            "dj_judgements" => values.extend(list("changes").iter().map(|change| {
                ValueChange {
                    subject: track(change),
                    field: change
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                        .to_owned(),
                    before: field(change, "before"),
                    after: field(change, "after"),
                }
            })),
            _ => values.extend(crate::unwind_library::values(kind, payload)),
        }
        if undone {
            for value in &mut values {
                std::mem::swap(&mut value.before, &mut value.after);
            }
        }
        values
    }

    fn track_edits(edits: &[TrackEdit]) -> Vec<Value> {
        edits
            .iter()
            .map(|edit| {
                let parts = edit.parts();
                json!({
                    "track": parts.track,
                    "column": parts.column,
                    "before": sql_json(&parts.before),
                    "after": sql_json(&parts.after),
                })
            })
            .collect()
    }

    fn track_edits_from(edits: &Value) -> Option<Vec<TrackEdit>> {
        edits
            .as_array()?
            .iter()
            .map(|edit| {
                TrackEdit::from_parts(TrackEditParts {
                    track: edit.get("track")?.as_str()?.to_owned(),
                    column: edit.get("column")?.as_str()?.to_owned(),
                    before: json_sql(edit.get("before")?)?,
                    after: json_sql(edit.get("after")?)?,
                })
            })
            .collect()
    }

    fn texts(list: &Value) -> Option<Vec<String>> {
        list.as_array()?
            .iter()
            .map(|text| text.as_str().map(str::to_owned))
            .collect()
    }

    /// A SQLite value, exactly: an integer and a real of the same amount
    /// stay apart.
    pub(crate) fn sql_json(value: &Sql) -> Value {
        match value {
            Sql::Null => Value::Null,
            Sql::Integer(whole) => json!(whole),
            Sql::Real(real) => json!({ "real": real }),
            Sql::Text(text) => json!(text),
            Sql::Blob(bytes) => {
                use std::fmt::Write as _;
                let hex = bytes.iter().fold(String::new(), |mut hex, byte| {
                    let _ = write!(hex, "{byte:02x}");
                    hex
                });
                json!({ "blob": hex })
            }
        }
    }

    pub(crate) fn json_sql(value: &Value) -> Option<Sql> {
        match value {
            Value::Null => Some(Sql::Null),
            Value::Number(number) => number.as_i64().map(Sql::Integer),
            Value::String(text) => Some(Sql::Text(text.clone())),
            Value::Object(tagged) => {
                if let Some(real) = tagged.get("real") {
                    return real.as_f64().map(Sql::Real);
                }
                let hex = tagged.get("blob")?.as_str()?;
                if hex.len() % 2 != 0 {
                    return None;
                }
                (0..hex.len())
                    .step_by(2)
                    .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
                    .collect::<Option<Vec<u8>>>()
                    .map(Sql::Blob)
            }
            _ => None,
        }
    }

    /// A stored value as a person reads it.
    fn shown(value: &Value) -> Value {
        match value {
            Value::Object(tagged) => match (tagged.get("real"), tagged.get("blob")) {
                (Some(real), _) => real.clone(),
                (_, Some(Value::String(hex))) => json!(format!("<{} bytes>", hex.len() / 2)),
                _ => value.clone(),
            },
            other => other.clone(),
        }
    }
}

/// Whether `command` changes the Library, and so takes a Run on its
/// request and answers with the Run its changes are in.
/// The Ledger kind of the DJ's assertion of My Tag assignments (wbx-29):
/// payload `{"assertions": [{"track", "tag", "on"}]}`, not reversible.
pub const TAG_ASSERTION_KIND: &str = wreckordbox_sidecar::mytag_projection::ASSERTION_KIND;

pub(crate) fn takes_run(command: &str) -> bool {
    command == crate::set_plans::commands::SETPLANS_TO_PLAYLIST
        || command == crate::unwind::APPLY
        || command == crate::protocol::commands::TRACKS_RATE
        || command == crate::intake::commands::TRACKS_SET_PREP_COLOUR
        || command == crate::tag_panel::commands::INTAKE_SET_TAGS
        || crate::mytag_edits::answers(command)
        || crate::playlist_edits::answers(command)
        || crate::projection::applies(command)
        || command == crate::review::commands::REVIEW_ACCEPT
        || crate::stick_rebuild::answers(command)
        || command == crate::artwork::TRACKS_ARTWORK_FILL
        || command == crate::date_added::TRACKS_SET_DATE_ADDED
        || command == crate::track_import::TRACKS_IMPORT
        || command == crate::track_analyze::TRACKS_ANALYZE
        || command == crate::track_apply::TRACKS_APPLY
        || command == crate::cues::REMOVE
        // Settings that decide how the Library is treated: recorded with
        // their caller's source in a Run (review 1.2, 2.4).
        || command == crate::protection::commands::SET
        || command == crate::propose_only::commands::SET
        || command == crate::intake::commands::INTAKE_CONFIGURE
}

/// Whether the command currently being answered on this thread is attributed
/// to an `agent:*` source (either directly via `--source agent:*` or by
/// joining an agent's Run). False for the hosting window, `dj`, `tool:*`,
/// `web:*`, or when no command is running.
pub(crate) fn current_is_agent() -> bool {
    CURRENT.with(|current| {
        current
            .borrow()
            .as_ref()
            .is_some_and(|scope| match &scope.target {
                Target::Window => false,
                Target::Joined {
                    source,
                    run_is_agent,
                    ..
                } => source.kind == SourceKind::Agent || *run_is_agent,
                Target::Own { source, .. } => source.kind == SourceKind::Agent,
            })
    })
}

pub(crate) fn answers(command: &str) -> bool {
    spill_commands::answers(command) || matches!(command, commands::RUNS_LIST | commands::RUNS_SHOW)
}

/// Names `tracks` in the command being answered on this thread
/// (`args.ids`), before its write begins: the write's intent, and its entry,
/// then say which tracks it could concern, so a write cut off part-way is a
/// barrier bounded to them (wbx-29). Nothing when no command is answered.
pub(crate) fn name_tracks(tracks: &[String]) {
    CURRENT.with(|current| {
        if let Some(scope) = current.borrow_mut().as_mut() {
            scope.command["args"]["ids"] = json!(tracks);
        }
    });
}

/// Names the tracks the write of the command being answered on this thread
/// added, each with its file's path, once they are made and before the
/// write's entry is: the entry the Ledger then keeps by name carries them
/// (`payload.added`), so `runs show` says which tracks an import added.
/// Evidence only: nothing there can be taken back by an Unwind. Nothing
/// when no command is answered.
pub(crate) fn name_added(added: &[(String, String)]) {
    CURRENT.with(|current| {
        if let Some(scope) = current.borrow_mut().as_mut() {
            scope.evidence = Some(json!({
                "added": added
                    .iter()
                    .map(|(track, path)| json!({"track": track, "path": path}))
                    .collect::<Vec<_>>(),
            }));
        }
    });
}

/// As [`name_added`], what an analysis gave `track` and what its row said
/// before (`payload.analysed`). Evidence only.
pub(crate) fn name_analysed(track: &str, kept: &rbl_library::analysis::Kept) {
    CURRENT.with(|current| {
        if let Some(scope) = current.borrow_mut().as_mut() {
            scope.evidence = Some(json!({
                "analysed": [{"track": track, "before": kept.before, "after": kept.after}],
            }));
        }
    });
}

/// Notes the Run an import operation made for the writes of the command
/// answered on this thread, so the command answers with it (review 3.4).
/// Nothing when no command is answered here (the window's own import).
pub(crate) fn note_bulk_run(run: RunId) {
    CURRENT.with(|current| {
        if let Some(scope) = current.borrow_mut().as_mut() {
            scope.bulk_run = Some(run);
        }
    });
}

/// The Run the command answered on this thread joined (named on its
/// request), or `None` for a command that is a Run of its own, the
/// window's, or none (wbx-25: a large Run is counted whole).
pub(crate) fn joined_run() -> Option<RunId> {
    CURRENT.with(
        |current| match current.borrow().as_ref().map(|scope| &scope.target) {
            Some(Target::Joined { run, .. }) => Some(*run),
            _ => None,
        },
    )
}

/// The Sidecar of the command answered on this thread, when it joined a
/// Run named on its request (wbx-25: each of its writes is counted with
/// the Run's before it is made).
pub(crate) fn joined_sidecar() -> Option<Arc<Stems>> {
    CURRENT.with(|current| {
        current
            .borrow()
            .as_ref()
            .filter(|scope| matches!(scope.target, Target::Joined { .. }))
            .map(|scope| Arc::clone(&scope.stems))
    })
}

/// Puts `value` in the command being answered on this thread
/// (`args.<key>`), before its write begins, so its intent and entries name
/// it (wbx-25: the backup a large Run took first). Nothing when no command
/// is answered.
pub(crate) fn note(key: &str, value: Value) {
    CURRENT.with(|current| {
        if let Some(scope) = current.borrow_mut().as_mut() {
            scope.command["args"][key] = value;
        }
    });
}

/// Answers `runs.list` and `runs.show`. Reading never makes a Sidecar:
/// with none there are no Runs.
pub(crate) fn answer(
    keeper: &Keeper,
    stems: &Stems,
    request: &Request,
) -> Result<Value, ServiceError> {
    // The DJ can always deal with a spill; on a locked Stick these commands
    // write nothing (spill_commands asks the Stick first).
    if spill_commands::answers(&request.command) {
        return spill_commands::answer(keeper, stems, request);
    }
    let (recovery_error, settled) = {
        let state = keeper.state();
        (state.recovery_error.clone(), state.settled)
    };
    // What an earlier service left and this one could not settle is not
    // answered around, open writer or not (wbx-8yh).
    if !settled {
        if let Some(error) = &recovery_error {
            return Err(error.clone());
        }
    }
    let offset = request.args["offset"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0);
    let limit = request.args["limit"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(DEFAULT_PAGE_LIMIT)
        .min(1000);
    let mut recovery = spill_commands::inventory(&stems.bulk_recovery_dir(), offset, limit)
        .unwrap_or_else(|error| json!({"error":error}));
    spill_commands::include_refusals(keeper, &stems.bulk_recovery_dir(), &mut recovery);
    // Complete all disk reads outside the Sidecar's ownership mutex.
    let mut pending = bulk_spill::pending(
        &stems.bulk_recovery_dir(),
        request.args["id"].as_i64(),
        offset,
        limit,
    )
    .unwrap_or_else(|error| json!({"error":error}));
    spill_commands::include_ordinary(
        keeper,
        request.args["id"].as_i64(),
        offset,
        limit,
        &mut pending,
    );
    stems.with_sidecar_wait(|sidecar| {
        if sidecar.is_none() && stems.sidecar_dir().join("sidecar.db").exists() {
            return Err(recovery_error.unwrap_or_else(|| {
                ServiceError::new(
                    crate::stems::codes::SIDECAR_FAILED,
                    "The Sidecar is not open; a Ledger query cannot open or recover it.",
                )
            }));
        }
        let mut answer = read_ledger(sidecar, request)?;
        answer["recovery"] = recovery;
        answer["pending_recording"] = pending;
        Ok(answer)
    })?
}

fn read_ledger(sidecar: Option<&Sidecar>, request: &Request) -> Result<Value, ServiceError> {
    let bad = |e: serde_json::Error| {
        ServiceError::new(
            service_codes::BAD_REQUEST,
            format!("bad arguments to {}: {e}", request.command),
        )
    };
    // Startup and write admission recover. A query never settles active work.
    let answer = if request.command == commands::RUNS_LIST {
        let args: ListRuns = if request.args.is_null() {
            ListRuns::default()
        } else {
            serde_json::from_value(request.args.clone()).map_err(bad)?
        };
        let limit = args.limit.unwrap_or(DEFAULT_PAGE_LIMIT);
        let offset = args.offset.unwrap_or(0);
        let (runs, total) = match &sidecar {
            Some(sidecar) => sidecar.runs(limit, offset).map_err(|e| failed(&e))?,
            None => (Vec::new(), 0),
        };
        let runs: Vec<RunSummary> = runs.into_iter().map(summary).collect();
        serde_json::to_value(RunList {
            recovery: Value::Null,
            pending_recording: Value::Null,
            next_offset: next_offset(offset, runs.len(), total),
            runs,
            total,
            offset,
            limit,
        })
    } else {
        let args: ShowRun = serde_json::from_value(request.args.clone()).map_err(bad)?;
        let not_found = || {
            ServiceError::new(
                crate::facts::codes::RUN_NOT_FOUND,
                format!("there is no Run {}", args.id),
            )
        };
        let sidecar = sidecar.ok_or_else(not_found)?;
        let run = sidecar
            .run_summary(RunId(args.id))
            .map_err(|e| failed(&e))?
            .ok_or_else(not_found)?;
        let limit = args.limit.unwrap_or(DEFAULT_PAGE_LIMIT);
        let offset = args.offset.unwrap_or(0);
        let (entries, total) = sidecar
            .run_entries(RunId(args.id), limit, offset)
            .map_err(|e| failed(&e))?;
        let entries: Vec<LedgerEntry> = entries.into_iter().map(entry).collect();
        serde_json::to_value(RunShown {
            recovery: Value::Null,
            pending_recording: Value::Null,
            run: summary(run),
            next_offset: next_offset(offset, entries.len(), total),
            entries,
            total,
            offset,
            limit,
        })
    };
    answer.map_err(|e| ServiceError::new(service_codes::SERVICE_FAILED, e.to_string()))
}

fn next_offset(offset: usize, shown: usize, total: usize) -> Option<usize> {
    let next = offset.saturating_add(shown);
    (shown > 0 && next < total).then_some(next)
}

fn summary(run: wreckordbox_sidecar::ledger::RunSummary) -> RunSummary {
    RunSummary {
        changes: run.counts.iter().map(|count| count.count).sum(),
        run: run.run,
        counts: run.counts,
    }
}

fn entry(entry: wreckordbox_sidecar::ledger::Entry) -> LedgerEntry {
    let values = match (&entry.fact, &entry.payload) {
        (Some(fact), _) => vec![ValueChange {
            subject: format!("track {}", fact.track_id),
            field: fact.kind.clone(),
            before: entry
                .replaced
                .as_ref()
                .map_or(Value::Null, |replaced| replaced.value.clone()),
            after: fact.value.clone(),
        }],
        (None, Some(payload))
            if matches!(
                entry.kind.as_str(),
                "mutant_change" | "decision" | "decision_answer"
            ) =>
        {
            vec![ValueChange {
                subject: format!("{} {}", entry.kind, payload["row"]["id"]),
                field: "record".into(),
                before: Value::Null,
                after: payload["row"].clone(),
            }]
        }
        (None, Some(payload)) if entry.kind == "ledger_spill_discard" => vec![ValueChange {
            subject: format!("Ledger spill {}", payload["spill"]),
            field: "discard decision".into(),
            before: Value::Null,
            after: payload.clone(),
        }],
        (None, Some(payload)) if entry.store == Store::Library => stored::values(
            &entry.kind,
            entry.format,
            payload,
            entry.action == Action::Undo,
        ),
        _ => Vec::new(),
    };
    LedgerEntry {
        store: entry.store,
        id: entry.id,
        run: entry.run,
        at: entry.at,
        source: entry.source,
        action: entry.action,
        kind: entry.kind,
        label: entry.label,
        command: entry.command,
        reverses: entry.reverses,
        part_of: entry.part_of,
        reversible: entry.reversible,
        format: entry.format,
        facts_not_recorded: entry
            .payload
            .as_ref()
            .and_then(|p| p.get("facts_not_recorded"))
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default(),
        payload: entry.payload,
        values,
        fact: entry.fact.map(Into::into),
        replaced: entry.replaced.map(Into::into),
    }
}

fn failed(error: &wreckordbox_sidecar::SidecarError) -> ServiceError {
    ServiceError::new(
        crate::stems::codes::SIDECAR_FAILED,
        format!("the Sidecar failed: {error}"),
    )
}

/// Who a command's changes are by, and which Run they go in.
#[derive(Debug, Clone)]
enum Target {
    /// The DJ, in the window's Run.
    Window,
    /// A Run that was open before the command and stays open. The command
    /// is admitted to it ([`Keeper::admit`]): the Run cannot end until the
    /// command is over.
    Joined {
        run: RunId,
        source: Source,
        run_is_agent: bool,
    },
    /// A Run of the command's own, made when its first change is recorded.
    Own {
        source: Source,
        description: String,
        made: Option<RunId>,
    },
}

/// The command this thread is answering, for the entries its edits make.
struct Scope {
    target: Target,
    /// `{"name", "args"}`.
    command: Value,
    name: String,
    /// How many entries it has made.
    entries: usize,
    /// The Keeper's Sidecar (wbx-25: [`joined_sidecar`]).
    stems: Arc<Stems>,
    /// The Run an import operation made for this command's writes (a
    /// rebuild from a Stick): the Run answered with the command, which the
    /// operation itself ends (review 3.4).
    bulk_run: Option<RunId>,
    /// What the command's next named entry says it did ([`name_added`]).
    evidence: Option<Value>,
    /// The entries of this command that could not be written when they
    /// were made, by the identifier each had reserved
    /// ([`Keeper::own_recording_pending`]).
    kept_unwritten: Vec<Option<i64>>,
}

thread_local! {
    /// Set for the length of one command, on the thread answering it,
    /// which is the thread its edits are made and recorded on. A thread
    /// with none is not answering a command: the window's own.
    static CURRENT: RefCell<Option<Scope>> = const { RefCell::new(None) };
}

/// An entry that could not be written when it was made.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Spilled {
    /// The identifier reserved for it before the Library was changed;
    /// writing it again under the same one changes nothing.
    #[serde(default)]
    id: Option<i64>,
    /// The Run, when one could be found or made.
    run: Option<i64>,
    source: Source,
    /// What to call the Run that has to be made for it.
    description: String,
    at: i64,
    action: Action,
    kind: String,
    label: String,
    command: Option<Value>,
    reverses: Option<i64>,
    #[serde(default)]
    part_of: Option<i64>,
    reversible: bool,
    format: u32,
    payload: Option<Value>,
    #[serde(default)]
    dj_snapshot: Option<Value>,
    #[serde(default)]
    dj_facts: Option<wreckordbox_sidecar::dj_facts::NativeFacts>,
    /// The Mutants' consequences of the change (wbx-80), applied with it.
    #[serde(default)]
    follow: wreckordbox_sidecar::mutant_follow::Follow,
    /// The consequences could not be worked out when the entry was made:
    /// they are worked out from the Library and `mutant_plan` when it is
    /// written.
    #[serde(default)]
    recover_mutants: bool,
    #[serde(default)]
    mutant_plan: Option<Value>,
}

struct WindowRun {
    run: RunId,
    last_edit: Instant,
}

/// The Library write begun last ([`Keeper::begin`]): its intent is in the
/// Sidecar until an entry settles it.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about one write, each set at its own point"
)]
struct Op {
    /// The intent's identifier, which its entry takes.
    id: i64,
    /// Whether it changed any row, once told.
    wrote: Option<bool>,
    /// Whether its entry was made (written or kept for later).
    recorded: bool,
    /// An unnamed write outside the history: deliberately not recorded
    /// here (bead wbx-14.11).
    unnamed: bool,
    window: bool,
    run: Option<RunId>,
    source: Source,
    description: String,
    command: Option<Value>,
    dj_snapshot: Option<Value>,
    /// What the write planned for Mutants before it was made (wbx-80).
    mutant_plan: Option<Value>,
    /// A hand set whose assertion follows its changes (wbx-26): its intent
    /// stays until the assertion is told, which claims the reserved
    /// identifier and settles it in the same transaction.
    asserting: bool,
    /// A hand set's changes were given an entry (under an intent of their
    /// own), so an assertion with nothing to record may settle the write's.
    changes_recorded: bool,
    /// A change of this hand set whose own intent could not be reserved:
    /// the write's intent must stay for recovery (wbx-8yh).
    changes_unreserved: bool,
}

#[derive(Default)]
struct State {
    player: Option<WindowRun>,
    key_writer: Option<WindowRun>,
    window: Option<WindowRun>,
    /// Whether what an earlier service left behind has been dealt with:
    /// its kept entries written, its intents settled, its Runs ended.
    settled: bool,
    recovery_error: Option<ServiceError>,
    /// Entries made and not yet in the Ledger, oldest first. Also in the
    /// spill file, when that could be written.
    unwritten: Vec<Spilled>,
    /// Completed bulk spills only: live operation intents must never be settled.
    bulk_waiting: Vec<std::path::PathBuf>,
    /// Why kept spills were not replayed, for the recovery report.
    spill_refusals: Vec<String>,
    op: Option<Op>,
    /// Intents that needed no entry, removed with the next one.
    done: Vec<i64>,
    /// Runs with a command in them still being answered, and how many.
    admitted: HashMap<i64, usize>,
    /// Runs being ended: no command is admitted to them.
    finishing: HashSet<i64>,
    /// The service is stopping: no write is begun.
    closed: bool,
}

/// One entry on its way into the Ledger.
struct Draft<'a> {
    action: Action,
    kind: &'a str,
    label: &'a str,
    reverses: Option<i64>,
    part_of: Option<i64>,
    payload: Option<Value>,
    /// What the change means for the Mutants of its entries (wbx-80), or
    /// why that could not be worked out.
    follow: Result<wreckordbox_sidecar::mutant_follow::Follow, String>,
    /// The plan its write left with the intent, for working it out again.
    plan: Option<Value>,
    /// An explicit assertion of unchanged values (`Ledger::assert`): its
    /// payload's unchanged fields are the DJ's Facts all the same.
    asserted: bool,
}

/// Failures a test can inject into a service with [`FAULTS_ENV`], honoured
/// only under `RBXPORT_TEST`: a comma-separated list of
/// `abort_after_write` (the process dies once a Library write is made,
/// before its entry), `fail_append=N` (the next N entries are refused by
/// the Sidecar), `abort_in_replay` (the process dies once the first kept
/// entry is written back, before the rest) and `delay_after_begin_ms=N`
/// (every Library write waits N ms once begun) and `hold_after_begin=DIR`
/// (every Library write, once begun, makes `DIR/begun` and waits until
/// `DIR/go` exists, at most a minute: a test's explicit handshake).
pub const FAULTS_ENV: &str = "WRECKORDBOX_LEDGER_FAULTS";

#[derive(Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent test faults, each switched on by name"
)]
struct Faults {
    abort_after_write: bool,
    abort_before_file_publish: bool,
    /// The process dies as a hand set's assertion is about to be recorded:
    /// after its changes (if any) and after its write was told (wbx-26).
    abort_before_assert: bool,
    fail_append: AtomicUsize,
    fail_lease: bool,
    abort_in_replay: bool,
    delay_after_begin: Option<Duration>,
    hold_after_begin: Option<std::path::PathBuf>,
}

impl Faults {
    #[cfg(not(feature = "test-faults"))]
    fn from_env() -> Self {
        Self::default()
    }

    #[cfg(feature = "test-faults")]
    fn from_env() -> Self {
        let mut faults = Self::default();
        if std::env::var("RBXPORT_TEST").as_deref() != Ok("1") {
            return faults;
        }
        let Ok(list) = std::env::var(FAULTS_ENV) else {
            return faults;
        };
        for fault in list.split(',').map(str::trim) {
            let (name, value) = fault.split_once('=').unwrap_or((fault, ""));
            let number = value.parse::<u64>().unwrap_or(1);
            match name {
                "abort_before_file_publish" => faults.abort_before_file_publish = true,
                "abort_before_assert" => faults.abort_before_assert = true,
                "abort_after_write" => faults.abort_after_write = true,
                "fail_append" => {
                    faults.fail_append = AtomicUsize::new(usize::try_from(number).unwrap_or(1));
                }
                "fail_lease" => faults.fail_lease = true,
                "abort_in_replay" => faults.abort_in_replay = true,
                "hold_after_begin" => {
                    faults.hold_after_begin = Some(std::path::PathBuf::from(value));
                }
                "delay_after_begin_ms" => {
                    faults.delay_after_begin = Some(Duration::from_millis(number));
                }
                _ => tracing::warn!(fault, "unknown Ledger fault ignored"),
            }
        }
        faults
    }

    fn refuse_append(&self) -> bool {
        let mut left = self.fail_append.load(Ordering::Acquire);
        while left > 0 {
            match self.fail_append.compare_exchange(
                left,
                left - 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(now) => left = now,
            }
        }
        false
    }
}

/// The label of an entry for a change whose outcome is not known.
pub const UNCONFIRMED: &str = "unconfirmed";
const BEGUN_NOT_CONFIRMED: &str =
    "A change to the Library was begun and not confirmed: wreckordbox stopped before recording it";
const MADE_NOT_RECORDED: &str = "A change to the Library was made and its entry was not recorded";

/// Keeps the Ledger for one service: the `Ledger` its Library core tells.
pub(crate) struct Keeper {
    weak: std::sync::Weak<Keeper>,
    stopping: std::sync::atomic::AtomicBool,
    stems: Arc<Stems>,
    location: rbl_db::LibraryLocation,
    pause: Duration,
    state: Mutex<State>,
    /// Signalled when a command leaves a Run.
    left: Condvar,
    faults: Faults,
}

impl Keeper {
    /// Settles the intent a hand set kept for its assertion when there is
    /// nothing to assert (or the assertion is not the DJ's). Not a write that
    /// changed rows and recorded nothing: that stays for the next write to
    /// record as unconfirmed.
    fn settle_unasserted(&self) {
        let _ledger = crate::sidecar_stick::ledger_scope();
        let mut state = self.state();
        if let Some(op) = state.op.as_mut().filter(|op| {
            op.asserting
                && !op.recorded
                && (op.wrote != Some(true) || (op.changes_recorded && !op.changes_unreserved))
        }) {
            op.recorded = true;
            if let Ok(sidecar) = self.stems.sidecar() {
                if let Err(error) = sidecar.settle_intents(&[op.id]) {
                    tracing::error!(%error, "could not settle a hand set's intent");
                }
            }
        }
    }

    pub(crate) fn new(stems: Arc<Stems>, location: rbl_db::LibraryLocation) -> Arc<Self> {
        let pause = std::env::var(WINDOW_PAUSE_ENV)
            .ok()
            .and_then(|secs| secs.parse::<u64>().ok())
            .map_or(WINDOW_PAUSE, Duration::from_secs);
        Arc::new_cyclic(|weak| Self {
            weak: weak.clone(),
            stopping: std::sync::atomic::AtomicBool::new(false),
            stems,
            location,
            pause,
            state: Mutex::new(State::default()),
            left: Condvar::new(),
            faults: Faults::from_env(),
        })
    }

    /// Answers one command with its changes attributed: runs `answer` on
    /// this thread and gives back its result beside the Run the command's
    /// changes are in, when it changed anything or joined a Run.
    ///
    /// `from_client` is whether a client asked (a connection) or the
    /// process hosting the service did. A Run named on the request is
    /// checked before anything is done, and cannot end until the command
    /// is over.
    pub(crate) fn attributed<T>(
        &self,
        from_client: bool,
        request: &Request,
        answer: impl FnOnce() -> Result<T, ServiceError>,
    ) -> (Result<T, ServiceError>, Option<Run>) {
        // The Run's bookkeeping is the edits' own record (wbx-8yh); the
        // command itself is not.
        let ledger = crate::sidecar_stick::ledger_scope();
        let target = match self.target(from_client, request) {
            Ok(Some(target)) => target,
            Ok(None) => {
                drop(ledger);
                let result = answer();
                return if crate::protection::agent_in_arguments(&request.args) {
                    (result.map_err(crate::protection::said_to_agent), None)
                } else {
                    (result, None)
                };
            }
            Err(refused) => return (Err(refused), None),
        };
        // An agent is never told to turn Library Protection off (the one
        // place the refusal's words depend on who is asking).
        let by_agent = match &target {
            Target::Window => false,
            Target::Joined {
                source,
                run_is_agent,
                ..
            } => *run_is_agent || source.kind == SourceKind::Agent,
            Target::Own { source, .. } => source.kind == SourceKind::Agent,
        } || crate::protection::agent_in_arguments(&request.args);
        let admitted = match &target {
            Target::Joined { run, .. } => Some(*run),
            _ => None,
        };
        let scope = Scope {
            target,
            command: json!({"name": request.command, "args": request.args}),
            name: request.command.clone(),
            entries: 0,
            stems: Arc::clone(&self.stems),
            bulk_run: None,
            evidence: None,
            kept_unwritten: Vec::new(),
        };
        CURRENT.with(|current| *current.borrow_mut() = Some(scope));
        drop(ledger);
        let result = if by_agent {
            answer().map_err(crate::protection::said_to_agent)
        } else {
            answer()
        };
        let _ledger = crate::sidecar_stick::ledger_scope();
        let scope = CURRENT.with(|current| current.borrow_mut().take());
        if let Some(run) = admitted {
            self.leave(run);
        }
        let Some(scope) = scope else {
            return (result, None);
        };
        let run = match scope.target {
            Target::Window => None,
            Target::Joined { run, .. } => Some(run),
            Target::Own { made, .. } => {
                // Do not open a writer for a refused or unchanged command.
                if let Some((run, sidecar)) =
                    made.and_then(|run| self.stems.sidecar().ok().map(|sidecar| (run, sidecar)))
                {
                    let outcome = match scope.entries {
                        1 => "1 change".to_owned(),
                        count => format!("{count} changes"),
                    };
                    if let Err(error) = sidecar.finish_run(run, &outcome) {
                        tracing::warn!(%error, run = run.0, "could not end a command's Run");
                    }
                }
                // Else the Run its import operation made, and ended.
                made.or(scope.bulk_run)
            }
        };
        let run = run.and_then(|run| self.stems.sidecar().ok()?.run(run).ok()?);
        (result, run)
    }

    /// Where `request`'s changes go. `None` for a command that changes
    /// nothing in the Library: it takes no Run.
    fn target(&self, from_client: bool, request: &Request) -> Result<Option<Target>, ServiceError> {
        use crate::review::commands::{REVIEW_ACCEPT, REVIEW_REJECT, REVIEW_REOPEN};
        let joining_review = matches!(request.command.as_str(), REVIEW_REJECT | REVIEW_REOPEN)
            && request.run.as_ref().is_some_and(|run| run.id.is_some());
        if !joining_review && !takes_run(&request.command) {
            return match &request.run {
                Some(_) => Err(ServiceError::new(
                    service_codes::BAD_REQUEST,
                    format!(
                        "{} takes no Run on its request: it is not a command that edits the Library",
                        request.command
                    ),
                )),
                None => Ok(None),
            };
        }
        let named = request.run.clone().unwrap_or_default();
        if request.command == crate::unwind::APPLY && named.id.is_some() {
            return Err(ServiceError::new(
                service_codes::BAD_REQUEST,
                "An Unwind is a Run of its own; do not join an existing Run.",
            ));
        }
        // A rebuild is recorded by an import operation in a Run that
        // operation makes: joined to another Run, its changes would be in
        // one Run and its answer name another (review 3.4).
        if crate::stick_rebuild::answers(&request.command) && named.id.is_some() {
            return Err(ServiceError::new(
                service_codes::BAD_REQUEST,
                "A rebuild from a Stick is an import Run of its own; do not join an existing Run.",
            ));
        }
        let source = named
            .source
            .as_ref()
            .map(crate::facts::source)
            .transpose()?;
        if let Some(id) = named.id {
            if named.description.is_some() {
                return Err(ServiceError::new(
                    service_codes::BAD_REQUEST,
                    "a Run that exists has its description already: name the Run or describe a new one, not both",
                ));
            }
            let run = self.admit(id)?;
            // A projection never joins the DJ's Run, whatever source it names.
            if let Err(refused) = crate::projection::attribution(&request.command, &run.source)
                .and_then(|()| match &source {
                    Some(source) => crate::projection::attribution(&request.command, source),
                    None => Ok(()),
                })
            {
                self.leave(run.id);
                return Err(refused);
            }
            if matches!(
                request.command.as_str(),
                REVIEW_ACCEPT | REVIEW_REJECT | REVIEW_REOPEN
            ) && (run.source.kind != SourceKind::Dj
                || source.as_ref().is_some_and(|s| s.kind != SourceKind::Dj))
            {
                self.leave(run.id);
                return Err(crate::review::not_the_dj("deciding a Fact in Review"));
            }
            let run_is_agent = run.source.kind == SourceKind::Agent;
            return Ok(Some(Target::Joined {
                run: run.id,
                source: source.unwrap_or(run.source),
                run_is_agent,
            }));
        }
        // A projection is never the DJ's, even asked for by the window: it
        // is a tool's (or the named agent's) in a Run of its own.
        // Review's accept is by the DJ its request declares (wbx-27).
        let projection = crate::projection::default_source(&request.command)
            .or_else(|| crate::review::declared(request));
        if !from_client
            && request.run.is_none()
            && projection.is_none()
            && request.command != crate::unwind::APPLY
        {
            return Ok(Some(Target::Window));
        }
        if let Some(source) = &source {
            crate::projection::attribution(&request.command, source)?;
        }
        let unnamed = crate::projection::description(request).unwrap_or_else(|| described(request));
        let description =
            match named.description.as_deref().map(str::trim) {
                Some("") => return Err(ServiceError::new(
                    service_codes::BAD_REQUEST,
                    "a Run's description cannot be empty: say what the work is, or leave it out",
                )),
                Some(description) => description.to_owned(),
                None => unnamed,
            };
        Ok(Some(Target::Own {
            source: source
                .or(projection)
                .unwrap_or_else(|| Source::new(SourceKind::Tool, UNNAMED_SOURCE)),
            description,
            made: None,
        }))
    }

    /// Admits a command to open Run `id`: checked open and counted in one
    /// step under the Keeper's lock, so a Run being ended
    /// ([`Self::finishing`]) admits nothing and is not ended while a
    /// command is in it.
    fn admit(&self, id: i64) -> Result<Run, ServiceError> {
        let not_found = || {
            ServiceError::new(
                crate::facts::codes::RUN_NOT_FOUND,
                format!("there is no Run {id}"),
            )
        };
        let ended = || {
            ServiceError::new(
                crate::facts::codes::RUN_FINISHED,
                format!("Run {id} has ended; start another to change more"),
            )
        };
        let sidecar = self.stems.sidecar_if_made()?.ok_or_else(not_found)?;
        let mut state = self.state();
        if state.finishing.contains(&id) {
            return Err(ended());
        }
        let run = sidecar
            .run(RunId(id))
            .map_err(|e| failed(&e))?
            .ok_or_else(not_found)?;
        if run.is_finished() {
            return Err(ended());
        }
        *state.admitted.entry(id).or_default() += 1;
        Ok(run)
    }

    fn leave(&self, run: RunId) {
        let mut state = self.state();
        if let Some(count) = state.admitted.get_mut(&run.0) {
            *count -= 1;
            if *count == 0 {
                state.admitted.remove(&run.0);
            }
        }
        drop(state);
        self.left.notify_all();
    }

    /// Ends a Run with `finish` once no command is in it: commands already
    /// admitted are waited for, and no other is admitted meanwhile.
    /// `args` are `runs.finish`'s.
    pub(crate) fn finishing<T>(
        &self,
        args: &Value,
        finish: impl FnOnce() -> Result<T, ServiceError>,
    ) -> Result<T, ServiceError> {
        let Some(id) = args.get("id").and_then(Value::as_i64) else {
            return finish();
        };
        let mut state = self.state();
        state.finishing.insert(id);
        while state.admitted.get(&id).is_some_and(|count| *count > 0) {
            state = self
                .left
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let finished = finish();
        state.finishing.remove(&id);
        finished
    }

    /// Settles what an earlier service left, when there is a Sidecar:
    /// asked as the service starts. Queries never call this or open a writer.
    pub(crate) fn recover(&self) -> Result<(), ServiceError> {
        // Settling intents into entries is the Ledger's own housekeeping:
        // kept on a Stick while it is unlocked (wbx-8yh). On a locked one
        // the writer is not opened, so nothing is begun; the first edit
        // after an unlock settles first.
        let _ledger = crate::sidecar_stick::ledger_scope();
        let result = (|| {
            // Neither the Sidecar nor the Library on a locked Stick: the
            // writer is not even opened, so nothing is begun (wbx-8yh).
            if self.stems.sidecar_dir().join("sidecar.db").is_file()
                || bulk_spill::exists(&self.stems.bulk_recovery_dir())
            {
                crate::sidecar_stick::refuse_while_locked(&self.stems)?;
            }
            let sidecar = if bulk_spill::exists(&self.stems.bulk_recovery_dir()) {
                Some(self.stems.sidecar()?)
            } else {
                self.stems.sidecar_if_made()?
            };
            let Some(sidecar) = sidecar else {
                self.state().settled = true;
                return Ok(());
            };
            let mut state = self.state();
            self.settle(&sidecar, &mut state).map_err(|why| {
                ServiceError::new(
                    crate::stems::codes::SIDECAR_FAILED,
                    format!("the Ledger could not be brought up to date: {why}"),
                )
            })
        })();
        if let Err(error) = &result {
            self.state().recovery_error = Some(error.clone());
        }
        result.and_then(|()| self.state().recovery_error.clone().map_or(Ok(()), Err))
    }

    /// Whether accepted entries still await recording. Inspection never replays them.
    pub(crate) fn recording_pending(&self) -> bool {
        let state = self.state();
        !state.unwritten.is_empty() || !state.bulk_waiting.is_empty()
    }

    /// Whether an entry made by the command being answered on this thread
    /// still awaits recording: one of its own, found by the identifier it
    /// reserved, whatever other commands' entries are waiting. (An entry
    /// that could reserve none is told from other such entries only by
    /// there being one.) `false` when no command is answered here.
    pub(crate) fn own_recording_pending(&self) -> bool {
        let own = CURRENT.with(|current| {
            current
                .borrow()
                .as_ref()
                .map(|scope| scope.kept_unwritten.clone())
                .unwrap_or_default()
        });
        !own.is_empty()
            && self
                .state()
                .unwritten
                .iter()
                .any(|waiting| own.contains(&waiting.id))
    }

    /// Bulk starts share recovery/catch-up admission. New recording failures
    /// remain separate from accepted writes; earlier unresolved work does not.
    fn admit_bulk(&self) -> Result<(), String> {
        let mut state = self.state();
        if state.closed {
            return Err("wreckordbox is stopping".into());
        }
        if !state.settled
            || !state.unwritten.is_empty()
            || !state.bulk_waiting.is_empty()
            || state.op.is_some()
        {
            let sidecar = self.stems.sidecar().map_err(|e| e.message)?;
            self.settle(&sidecar, &mut state)?;
            self.write_waiting(&sidecar, &mut state)?;
            self.close_op(&sidecar, &mut state);
        }
        Ok(())
    }

    /// The service is stopping: no further write is begun. Writes already
    /// begun finish and are recorded.
    pub(crate) fn shut(&self) {
        self.stopping.store(true, Ordering::Release);
        self.state().closed = true;
    }

    /// Ends the window's Run and settles the last write's intent: the
    /// service has stopped and every write it saw is over. Entries still
    /// waiting stay in the spill file for the next service.
    pub(crate) fn close(&self) {
        let _ledger = crate::sidecar_stick::ledger_scope();
        self.stopping.store(true, Ordering::Release);
        let mut state = self.state();
        state.closed = true;
        let Ok(Some(sidecar)) = self.stems.sidecar_if_made() else {
            return;
        };
        self.close_op(&sidecar, &mut state);
        let done = std::mem::take(&mut state.done);
        if let Err(error) = sidecar.settle_intents(&done) {
            tracing::warn!(%error, "could not settle the Ledger's last intents");
        }
        for run in [
            state.window.take(),
            state.player.take(),
            state.key_writer.take(),
        ]
        .into_iter()
        .flatten()
        {
            let _ = sidecar.finish_run(run.run, "wreckordbox stopped");
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Deals once with what an earlier service left: its kept entries are
    /// written (each once, under its own identifier), every intent no entry
    /// settled becomes an entry saying its change was begun and not
    /// confirmed, and the Runs it owned and never ended are ended. A
    /// damaged spill file stops here, untouched, until the DJ deals with
    /// it. Bulk batches missing their manifest are kept and reported, but
    /// cannot prevent unrelated work from settling.
    fn settle(&self, sidecar: &Sidecar, state: &mut State) -> Result<(), String> {
        if state.settled {
            return Ok(());
        }
        let file = spill_file(sidecar);
        if file.is_file() && state.unwritten.is_empty() {
            state.unwritten = read_spill(&file)?;
        }
        self.write_waiting(sidecar, state)?;
        for error in bulk_spill::replay_all(&self.stems.bulk_recovery_dir(), sidecar)? {
            Self::bulk_recovery_error(&error);
            state.spill_refusals.push(error);
        }
        for open in sidecar.open_intents().map_err(|e| e.to_string())? {
            // What the unconfirmed write did to entries: the Library as it
            // is, and what it planned. A failed read keeps it unsettled.
            let follow =
                crate::mutant_follow::recover(&self.location, sidecar, open.mutant_plan.as_ref())
                    .map_err(|why| {
                    format!("the Mutants of an unconfirmed change could not be recovered: {why}")
                })?;
            let run = match open.run {
                Some(run) => run,
                None => late_run(sidecar, &open.source, &open.description)?,
            };
            let facts =
                crate::dj_facts::recover(&self.location, &self.stems, open.dj_snapshot.as_ref());
            let (_, followed) = sidecar
                .append_following(
                    &NewEntry {
                        id: Some(open.id),
                        run,
                        store: Store::Library,
                        source: &open.source,
                        at: Some(open.at),
                        action: Action::Write,
                        kind: UNCONFIRMED,
                        label: &files::recovery_label(
                            &self.location,
                            open.command.as_ref(),
                            BEGUN_NOT_CONFIRMED,
                        ),
                        command: open.command.as_ref(),
                        reverses: None,
                        part_of: None,
                        reversible: false,
                        format: stored::FORMAT,
                        payload: recovered_tracks(open.dj_snapshot.as_ref()).as_ref(),
                    },
                    &facts,
                    true,
                    &follow,
                )
                .map_err(|e| e.to_string())?;
            crate::mutant_follow::announce(&self.stems, &followed);
        }
        sidecar
            .finish_owned_runs("wreckordbox stopped without ending it")
            .map_err(|e| e.to_string())?;
        state.settled = true;
        // A start that found its Stick locked is over once this is done.
        if state
            .recovery_error
            .as_ref()
            .is_some_and(|error| error.code == service_codes::STICK_PROTECTED)
        {
            state.recovery_error = None;
        }
        Ok(())
    }

    fn bulk_recovery_error(error: &str) {
        tracing::error!(%error, "accepted writes await explicit spill recovery; inspect runs.spills.list");
    }

    /// Writes every entry still waiting into the Ledger, oldest first, and
    /// removes the spill file. An entry already there under its identifier
    /// (a replay cut short) is not written twice.
    fn write_waiting(&self, sidecar: &Sidecar, state: &mut State) -> Result<(), String> {
        while let Some(dir) = state.bulk_waiting.first() {
            if let Some(error) = bulk_spill::recover(dir, sidecar)? {
                Self::bulk_recovery_error(&error);
                state.spill_refusals.push(error);
            }
            state.bulk_waiting.remove(0);
        }
        while let Some(waiting) = state.unwritten.first() {
            let run = match waiting.run {
                Some(run) => RunId(run),
                None => RunId(0),
            };
            let reconciled = waiting.dj_facts.is_none();
            let facts = match &waiting.dj_facts {
                Some(facts) => facts.clone(),
                None => crate::dj_facts::recover(
                    &self.location,
                    &self.stems,
                    waiting.dj_snapshot.as_ref(),
                ),
            };
            let recovered;
            let follow = if waiting.recover_mutants {
                recovered = crate::mutant_follow::recover(
                    &self.location,
                    sidecar,
                    waiting.mutant_plan.as_ref(),
                )?;
                &recovered
            } else {
                &waiting.follow
            };
            let (_, followed) = sidecar
                .append_recovered_following(
                    &NewEntry {
                        id: waiting.id,
                        run,
                        store: Store::Library,
                        source: &waiting.source,
                        at: Some(waiting.at),
                        action: waiting.action,
                        kind: &waiting.kind,
                        label: &waiting.label,
                        command: waiting.command.as_ref(),
                        reverses: waiting.reverses,
                        part_of: waiting.part_of,
                        reversible: waiting.reversible,
                        format: waiting.format,
                        payload: waiting.payload.as_ref(),
                    },
                    &facts,
                    reconciled,
                    follow,
                    waiting
                        .run
                        .is_none()
                        .then_some(waiting.description.as_str()),
                )
                .map_err(|e| e.to_string())?;
            crate::mutant_follow::announce(&self.stems, &followed);
            state.unwritten.remove(0);
            if self.faults.abort_in_replay {
                std::process::abort();
            }
        }
        let file = spill_file(sidecar);
        if file.is_file() {
            std::fs::remove_file(&file)
                .map_err(|e| format!("{} could not be removed: {e}", file.display()))?;
        }
        Ok(())
    }

    /// The last write begun is over and the next is about to begin: a
    /// write that changed the Library and was neither recorded nor
    /// deliberately left out gets an entry saying so, under its intent's
    /// identifier; one that needed no entry has its intent removed with
    /// the next. When even that entry cannot be written, the intent stays,
    /// and the next service reports the change as begun and not confirmed.
    fn close_op(&self, sidecar: &Sidecar, state: &mut State) {
        let Some(op) = state.op.take() else {
            return;
        };
        if op.recorded {
            return;
        }
        if op.unnamed || op.wrote != Some(true) {
            state.done.push(op.id);
            return;
        }
        let follow = match crate::mutant_follow::recover(
            &self.location,
            sidecar,
            op.mutant_plan.as_ref(),
        ) {
            Ok(follow) => follow,
            Err(error) => {
                // Left as an open intent: the next service recovers it.
                tracing::error!(%error, intent = op.id, "a change's Mutants could not be recovered; the next service tries again");
                return;
            }
        };
        let run = if op.window {
            self.window_run(sidecar, state)
        } else {
            op.run
                .map_or_else(|| late_run(sidecar, &op.source, &op.description), Ok)
        };
        let appended = run.and_then(|run| {
            let facts =
                crate::dj_facts::recover(&self.location, &self.stems, op.dj_snapshot.as_ref());
            sidecar
                .append_following(
                    &NewEntry {
                        id: Some(op.id),
                        run,
                        store: Store::Library,
                        source: &op.source,
                        at: None,
                        action: Action::Write,
                        kind: UNCONFIRMED,
                        label: &files::recovery_label(
                            &self.location,
                            op.command.as_ref(),
                            MADE_NOT_RECORDED,
                        ),
                        command: op.command.as_ref(),
                        reverses: None,
                        part_of: None,
                        reversible: false,
                        format: stored::FORMAT,
                        payload: recovered_tracks(op.dj_snapshot.as_ref()).as_ref(),
                    },
                    &facts,
                    true,
                    &follow,
                )
                .map(|(_, followed)| crate::mutant_follow::announce(&self.stems, &followed))
                .map_err(|e| e.to_string())
        });
        if let Err(error) = appended {
            tracing::error!(%error, intent = op.id, "a change to the Library was made and could not be recorded; the next service reports it");
        }
    }

    /// Before a write that replaces or copies playlist entries: what its
    /// Mutants need should the write never be confirmed, kept with the
    /// write's intent (wbx-80). Best effort, as recovery evidence is: it
    /// never refuses a write, and a write it could not plan is recovered
    /// by detaching, without carrying.
    fn plan_mutants(&self, db: &rbl_db::Library, targets: &rbl_library::ledger::Preparation) {
        let Ok(sidecar) = self.stems.sidecar() else {
            return;
        };
        let plan = match crate::mutant_follow::plan_before(db, &sidecar, targets.replaces_entries) {
            Ok(Some(plan)) => plan,
            Ok(None) => return,
            Err(error) => {
                tracing::warn!(%error, "the Mutants of a replacement or copy could not be planned");
                return;
            }
        };
        let id = {
            let mut state = self.state();
            let Some(op) = state.op.as_mut() else {
                return;
            };
            op.mutant_plan = Some(plan.clone());
            op.id
        };
        if let Err(error) = sidecar.capture_mutant_plan(id, &plan) {
            tracing::warn!(%error, "a Mutant plan could not be kept with its intent");
        }
    }

    /// Records a change to a setting that decides how wreckordbox treats
    /// the Library (the Intake colour meanings, Library Protection) as a
    /// Sidecar entry of the command answered on this thread (review 1.2,
    /// 2.4): in the Run it joined, else a Run of its own under the caller's
    /// source (answered with the command, as an edit's is), else, for the
    /// window's own request, the window's Run as the DJ's. `payload` says
    /// what it was and what it is now; the entry is not reversible: the
    /// setting is turned back by setting it again.
    pub(crate) fn record_setting(
        &self,
        kind: &str,
        label: &str,
        payload: &Value,
    ) -> Result<i64, ServiceError> {
        let _ledger = crate::sidecar_stick::ledger_scope();
        let failed = |why: String| ServiceError::new(crate::stems::codes::SIDECAR_FAILED, why);
        let sidecar = self.stems.sidecar()?;
        let mut state = self.state();
        CURRENT.with(|current| {
            let mut current = current.borrow_mut();
            let (run, source) = match current.as_mut().map(|scope| &mut scope.target) {
                Some(Target::Joined { run, source, .. }) => (*run, source.clone()),
                Some(Target::Own {
                    source,
                    description,
                    made,
                }) => {
                    let run = if let Some(run) = *made {
                        run
                    } else {
                        let run = sidecar
                            .begin_owned_run(source, description)
                            .map_err(|e| failed(e.to_string()))?;
                        *made = Some(run);
                        run
                    };
                    (run, source.clone())
                }
                Some(Target::Window) | None => (
                    self.window_run(&sidecar, &mut state).map_err(failed)?,
                    Source::new(SourceKind::Dj, "dj"),
                ),
            };
            let command = current.as_ref().map(|scope| scope.command.clone());
            let id = sidecar
                .append(&NewEntry {
                    id: None,
                    run,
                    store: Store::Sidecar,
                    source: &source,
                    at: None,
                    action: Action::Edit,
                    kind,
                    label,
                    command: command.as_ref(),
                    reverses: None,
                    part_of: None,
                    reversible: false,
                    format: 1,
                    payload: Some(payload),
                })
                .map_err(|e| failed(e.to_string()))?;
            if let Some(scope) = current.as_mut() {
                scope.entries += 1;
            }
            Ok(id)
        })
    }

    /// The window's Run: the one open, or a new one when there is none or
    /// the DJ has paused since its last edit.
    fn window_run(&self, sidecar: &Sidecar, state: &mut State) -> Result<RunId, String> {
        if let Some(window) = &mut state.window {
            if window.last_edit.elapsed() < self.pause {
                window.last_edit = Instant::now();
                return Ok(window.run);
            }
            let _ = sidecar.finish_run(window.run, "the DJ paused");
            state.window = None;
        }
        let run = sidecar
            .begin_owned_run(&Source::new(SourceKind::Dj, "dj"), WINDOW_RUN)
            .map_err(|e| e.to_string())?;
        state.window = Some(WindowRun {
            run,
            last_edit: Instant::now(),
        });
        Ok(run)
    }

    fn player_run(&self, sidecar: &Sidecar, state: &mut State) -> Result<RunId, String> {
        if let Some(player) = &mut state.player {
            if player.last_edit.elapsed() < self.pause {
                player.last_edit = Instant::now();
                return Ok(player.run);
            }
            let _ = sidecar.finish_run(player.run, "the player paused");
        }
        let run = sidecar
            .begin_owned_run(&Source::new(SourceKind::Tool, "link"), files::PLAYER_RUN)
            .map_err(|e| e.to_string())?;
        state.player = Some(WindowRun {
            run,
            last_edit: Instant::now(),
        });
        Ok(run)
    }

    /// Appends one entry for a change already made, attributed to the
    /// command this thread is answering or else to the DJ in the window.
    /// Answers the entry's identifier: the one reserved for the write it
    /// records, which it keeps even when it has to be written later.
    fn append(&self, draft: Draft) -> Option<i64> {
        let imported = bulk::active(self)
            .filter(|active| active.imports())
            .map(|active| active.import_target());
        CURRENT.with(|current| {
            let mut current = current.borrow_mut();
            let mut state = self.state();
            let sidecar = self.stems.sidecar();
            let dj = Source::new(SourceKind::Dj, "dj");
            // An operation descriptor and evidence belong only to the entry
            // claiming that operation's reserved identifier.
            let fresh = state.op.as_ref().filter(|op| !op.recorded);
            let command = fresh.and_then(|op| op.command.clone())
                .or_else(|| current.as_ref().map(|scope| scope.command.clone()));
            let dj_snapshot = fresh.and_then(|op| op.dj_snapshot.clone());
            let player = fresh.is_some_and(|op| files::is_link(op.command.as_ref()));
            // Which Run and whose change, as far as can be told even when
            // the Sidecar cannot be written.
            let (run, source, description) = if let Some(target) = imported.clone() {
                target
            } else if player {
                let run = match &sidecar {
                    Ok(sidecar) => self.player_run(sidecar, &mut state),
                    Err(error) => Err(error.message.clone()),
                };
                (run, Source::new(SourceKind::Tool, "link"), files::PLAYER_RUN.to_owned())
            } else { match (current.as_mut().map(|scope| &mut scope.target), &sidecar) {
                (Some(Target::Joined { run, source, .. }), _) => {
                    (Ok(*run), source.clone(), String::new())
                }
                (Some(Target::Own { source, description, made }), sidecar) => {
                    let run = match (*made, sidecar) {
                        (Some(run), _) => Ok(run),
                        (None, Ok(sidecar)) => sidecar
                            .begin_owned_run(source, description)
                            .map_err(|e| e.to_string())
                            .inspect(|run| *made = Some(*run)),
                        (None, Err(error)) => Err(error.message.clone()),
                    };
                    (run, source.clone(), description.clone())
                }
                (Some(Target::Window) | None, Ok(sidecar)) => (
                    self.window_run(sidecar, &mut state),
                    dj,
                    WINDOW_RUN.to_owned(),
                ),
                (Some(Target::Window) | None, Err(error)) => {
                    (Err(error.message.clone()), dj, WINDOW_RUN.to_owned())
                }
            }};
            if let Some(scope) = current.as_mut() {
                scope.entries += 1;
            }
            // The identifier its write reserved, for the first entry of
            // that write; another (there should be none) takes the next.
            let id = state
                .op
                .as_mut()
                .and_then(|op| claim(op, sidecar.as_deref().ok(), draft.asserted));
            let mut dj_facts = if imported.is_none() && source.kind == SourceKind::Dj && draft.action != Action::Undo {
                crate::dj_facts::derive(&self.location, &self.stems, draft.kind, draft.payload.as_ref(), draft.asserted)
            } else { wreckordbox_sidecar::dj_facts::NativeFacts::default() };
            if source.kind == SourceKind::Dj {
                if draft.action == Action::Undo { dj_facts.undo_of = draft.reverses; }
                if draft.action == Action::Redo { dj_facts.redo_of = draft.reverses; }
            }
            let at = now();
            // An assertion of MyTags changed nothing: nothing to take back.
            let reversible = draft.payload.is_some()
                && !matches!(
                    draft.kind,
                    "key_edit" | "audio_key_tag_partial" | TAG_ASSERTION_KIND | UNRECORDED | PERMANENT
                );
            let (follow, unworked) = match draft.follow {
                Ok(follow) => (follow, None),
                Err(why) => (wreckordbox_sidecar::mutant_follow::Follow::default(), Some(why)),
            };
            let written = match (&sidecar, &run) {
                (Ok(_), Ok(_)) if unworked.is_some() => Err(format!(
                    "the Mutants' consequences could not be worked out: {}",
                    unworked.clone().unwrap_or_default()
                )),
                (Ok(_), Ok(_)) if self.faults.refuse_append() => {
                    Err("the Sidecar refused the entry (injected)".to_owned())
                }
                (Ok(sidecar), Ok(run)) if state.unwritten.is_empty() => sidecar
                    .append_following(&NewEntry {
                        id,
                        run: *run,
                        store: Store::Library,
                        source: &source,
                        at: Some(at),
                        action: draft.action,
                        kind: draft.kind,
                        label: draft.label,
                        command: command.as_ref(),
                        reverses: draft.reverses,
                        part_of: draft.part_of,
                        reversible,
                        format: stored::FORMAT,
                        payload: draft.payload.as_ref(),
                    }, &dj_facts, false, &follow)
                    .map(|(id, followed)| {
                        crate::mutant_follow::announce(&self.stems, &followed);
                        id
                    })
                    .map_err(|e| e.to_string()),
                (Ok(_), Ok(_)) => Err("earlier entries are still waiting to be written".to_owned()),
                (Err(error), _) => Err(error.message.clone()),
                (_, Err(error)) => Err(error.clone()),
            };
            match written {
                Ok(id) => Some(id),
                Err(error) => {
                    // The Library has changed. Keep the entry: here, and on
                    // disk in case this process ends before it is written.
                    // Its intent stays in the Sidecar until it is.
                    let spilled = Spilled {
                        id,
                        run: run.ok().map(|run| run.0),
                        source,
                        description,
                        at,
                        action: draft.action,
                        kind: draft.kind.to_owned(),
                        label: draft.label.to_owned(),
                        command,
                        reverses: draft.reverses,
                        part_of: draft.part_of,
                        reversible,
                        format: stored::FORMAT,
                        payload: draft.payload,
                        dj_snapshot,
                        dj_facts: Some(dj_facts),
                        recover_mutants: unworked.is_some(),
                        mutant_plan: draft.plan,
                        follow,
                    };
                    let on_disk = sidecar
                        .as_ref()
                        .map_err(|e| e.message.clone())
                        .and_then(|sidecar| {
                            // Beside the Sidecar, so it passes its admission
                            // (wbx-8yh): a locked Stick keeps it in memory.
                            sidecar.admit_write().map_err(|e| e.to_string())?;
                            spill(&spill_file(sidecar), &spilled)
                        });
                    tracing::error!(
                        %error,
                        kept_on_disk = on_disk.is_ok(),
                        kind = %spilled.kind,
                        "a change to the Library could not be written to the Ledger; it is kept and no further change is made until it is"
                    );
                    state.unwritten.push(spilled);
                    if let Some(scope) = current.as_mut() {
                        scope.kept_unwritten.push(id);
                    }
                    id
                }
            }
        })
    }
}

impl Keeper {
    fn begin_operation(&self, file: Option<Value>) -> Result<(), String> {
        let imported = bulk::active(self)
            .filter(|active| active.imports())
            .map(|active| active.import_target());
        let sidecar = self.stems.sidecar().map_err(|e| e.message)?;
        let mut state = self.state();
        if state.closed {
            return Err("wreckordbox is stopping".to_owned());
        }
        self.settle(&sidecar, &mut state)?;
        if !state.unwritten.is_empty() || !state.bulk_waiting.is_empty() {
            self.write_waiting(&sidecar, &mut state)
                .map_err(|e| format!("an earlier change is still not recorded ({e})"))?;
        }
        self.close_op(&sidecar, &mut state);
        // Whose change it will be, as far as is known before it is made.
        let (window, run, source, description, command) = CURRENT.with(|current| {
            let current = current.borrow();
            let command = file.or_else(|| current.as_ref().map(|scope| scope.command.clone()));
            if let Some((run, source, description)) = imported {
                return (false, run.ok(), source, description, command);
            }
            if files::is_link(command.as_ref()) {
                return (
                    false,
                    state.player.as_ref().map(|player| player.run),
                    Source::new(SourceKind::Tool, "link"),
                    files::PLAYER_RUN.to_owned(),
                    command,
                );
            }
            match current.as_ref().map(|scope| &scope.target) {
                Some(Target::Joined { run, source, .. }) => {
                    (false, Some(*run), source.clone(), String::new(), command)
                }
                Some(Target::Own {
                    source,
                    description,
                    made,
                }) => (false, *made, source.clone(), description.clone(), command),
                Some(Target::Window) | None => (
                    true,
                    state.window.as_ref().map(|window| window.run),
                    Source::new(SourceKind::Dj, "dj"),
                    WINDOW_RUN.to_owned(),
                    command,
                ),
            }
        });
        let done = std::mem::take(&mut state.done);
        let dj_snapshot = None;
        let id = sidecar.begin_intent_with_snapshot(
            &Intent {
                source: &source,
                run,
                description: &description,
                command: command.as_ref(),
                at: now(),
            },
            &done,
            dj_snapshot.as_ref(),
        );
        let id = match id {
            Ok(id) => id,
            Err(error) => {
                // Still to be removed with the next intent.
                state.done = done;
                return Err(error.to_string());
            }
        };
        state.op = Some(Op {
            id,
            wrote: None,
            recorded: false,
            unnamed: false,
            window,
            run,
            source,
            description,
            command,
            dj_snapshot,
            mutant_plan: None,
            asserting: false,
            changes_recorded: false,
            changes_unreserved: false,
        });
        drop(state);
        if let Some(delay) = self.faults.delay_after_begin {
            std::thread::sleep(delay);
        }
        if let Some(dir) = &self.faults.hold_after_begin {
            let _ = std::fs::write(dir.join("begun"), b"");
            let deadline = std::time::Instant::now() + Duration::from_secs(60);
            while !dir.join("go").exists() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Ok(())
    }
}

impl rbl_library::ledger::Ledger for Keeper {
    fn prepare_key_evidence(
        &self,
        file: &rbl_db::key_tag::prepared::Prepared,
        tracks: &[String],
    ) -> Result<Option<Box<dyn rbl_library::key_evidence::KeyEvidence>>, String> {
        key_evidence::prepare(self, file, tracks)
    }

    fn bulk(&self, kind: rbl_library::bulk::Kind) -> Option<Arc<dyn rbl_library::bulk::Recorder>> {
        let _ledger = crate::sidecar_stick::ledger_scope();
        Some(bulk::make(self, kind))
    }

    fn begin(&self) -> Result<(), String> {
        let _ledger = crate::sidecar_stick::ledger_scope();
        if let Some(active) = bulk::active(self) {
            active.set_bulk(false);
            if active.imports() {
                active.begin()?;
            }
        }
        self.begin_operation(None)
    }

    fn begin_unkept(&self) -> Result<(), String> {
        let _ledger = crate::sidecar_stick::ledger_scope();
        if let Some(active) = bulk::active(self) {
            active.set_bulk(true);
            return active.begin();
        }
        self.begin_operation(None)
    }

    fn begin_file(&self, kind: &str, track: &str, values: &Value) -> Result<(), String> {
        let _ledger = crate::sidecar_stick::ledger_scope();
        if let Some(active) = bulk::active(self) {
            active.set_bulk(true);
            return active.begin();
        }
        let mut args = values.as_object().cloned().unwrap_or_default();
        args.insert("kind".to_owned(), Value::from(kind));
        args.insert("track".to_owned(), Value::from(track));
        self.begin_operation(Some(
            serde_json::json!({"name": "files.edit", "args": args}),
        ))?;
        if self.faults.abort_before_file_publish {
            std::process::abort();
        }
        Ok(())
    }

    fn files_unrestored(&self, values: &Value, why: &str) {
        let _ledger = crate::sidecar_stick::ledger_scope();
        let mut payload = values.clone();
        payload["not_reversible_reason"] = Value::from("An audio publication could not be rolled back after the native step failed; inspect the named files before editing again");
        self.append(Draft {
            action: Action::Write,
            kind: "audio_key_tag_partial",
            label: why,
            reverses: None,
            part_of: None,
            payload: Some(payload),
            follow: Ok(wreckordbox_sidecar::mutant_follow::Follow::default()),
            plan: None,
            asserted: false,
        });
    }

    fn file_written(&self, kind: &str, track: &str) {
        let _ledger = crate::sidecar_stick::ledger_scope();
        if bulk::active(self).is_some_and(|active| active.is_bulk()) {
            // FileRecord has already called written(true).
            return;
        }
        let command = self.state().op.as_ref().and_then(|op| op.command.clone());
        let args = command.as_ref().and_then(|command| command.get("args"));
        let reason =
            if let Some(reason) = args.and_then(|args| args["not_reversible_reason"].as_str()) {
                reason
            } else if args.is_some_and(|args| args.get("before").is_some()) {
                "Unwind does not yet reverse analysis file edits"
            } else {
                "previous analysis bytes were not retained"
            };
        let label = format!("{kind}: track {track}. Cannot reverse: {reason}.");
        let action = match args.and_then(|args| args["step"].as_str()) {
            Some("undo") => Action::Undo,
            Some("redo") => Action::Redo,
            _ => Action::Write,
        };
        self.append(Draft {
            action,
            kind,
            label: &label,
            reverses: None,
            part_of: None,
            payload: None,
            // A file edit moves no playlist entry.
            follow: Ok(wreckordbox_sidecar::mutant_follow::Follow::default()),
            plan: None,
            asserted: false,
        });
    }

    fn prepare(&self, db: &rbl_db::Library, targets: &rbl_library::ledger::Preparation) {
        let _ledger = crate::sidecar_stick::ledger_scope();
        self.plan_mutants(db, targets);
        if bulk::active(self).is_some_and(|active| active.imports()) {
            return;
        }
        let mut state = self.state();
        if targets.asserting {
            if let Some(op) = state.op.as_mut() {
                op.asserting = true;
            }
        }
        let Some(op) = state
            .op
            .as_mut()
            .filter(|op| op.source.kind == SourceKind::Dj)
        else {
            return;
        };
        let snapshot = crate::dj_facts::snapshot(db, targets, op.command.as_ref());
        if snapshot.is_null() {
            return;
        }
        op.dj_snapshot = Some(snapshot.clone());
        if let Ok(sidecar) = self.stems.sidecar() {
            if let Err(error) = sidecar.capture_dj_intent(op.id, &snapshot) {
                tracing::warn!(%error, "bounded DJ recovery evidence could not be saved; normal recording continues");
            }
        }
    }

    fn written(&self, wrote: bool) {
        let _ledger = crate::sidecar_stick::ledger_scope();
        if let Some(active) = bulk::active(self).filter(|active| active.is_bulk()) {
            active.written(wrote);
            if wrote && self.faults.abort_after_write {
                std::process::abort();
            }
            return;
        }
        if let Some(active) = bulk::active(self).filter(|active| active.imports()) {
            active.written(wrote);
        }
        let settle = {
            let mut state = self.state();
            state.op.as_mut().and_then(|op| {
                op.wrote = Some(wrote);
                (!wrote && !op.asserting).then_some(op.id)
            })
        };
        if let Some(id) = settle {
            if let Ok(sidecar) = self.stems.sidecar() {
                if let Err(error) = sidecar.settle_intents(&[id]) {
                    tracing::error!(%error, "could not clear a failed Library write's intent");
                }
            }
        }
        if wrote && self.faults.abort_after_write {
            std::process::abort();
        }
    }

    fn assert(&self, edit: &LibraryEdit, label: &str) -> Option<i64> {
        let _ledger = crate::sidecar_stick::ledger_scope();
        // Test mode only: before the assertion is told or settled.
        crate::review::hold("ledger-assert");
        if self.faults.abort_before_assert {
            std::process::abort();
        }
        // An assertion is the DJ's or nothing: a tool's or an agent's set to
        // the value a field holds changes nothing and is not recorded. With
        // nothing to record, the hand set's intent kept for this is settled.
        // (An assertion's edits are all unchanged, so `is_empty` is no test.)
        let nothing = matches!(edit, LibraryEdit::Track(edits) if edits.is_empty());
        if !by_the_dj() || nothing {
            self.settle_unasserted();
            return None;
        }
        self.append(Draft {
            action: Action::Edit,
            kind: stored::kind_of(edit),
            label,
            reverses: None,
            part_of: None,
            payload: stored::store(edit),
            follow: Ok(wreckordbox_sidecar::mutant_follow::Follow::default()),
            plan: None,
            asserted: true,
        })
    }

    fn assert_tags(
        &self,
        assertions: &[rbl_library::ledger::TagAssertion],
        label: &str,
    ) -> Option<i64> {
        let _ledger = crate::sidecar_stick::ledger_scope();
        if self.faults.abort_before_assert {
            std::process::abort();
        }
        // As for fields: the DJ's or nothing (wbx-29).
        if !by_the_dj() || assertions.is_empty() {
            self.settle_unasserted();
            return None;
        }
        let listed: Vec<Value> = assertions
            .iter()
            .map(|a| serde_json::json!({"track": a.track, "tag": a.tag, "on": a.on}))
            .collect();
        self.append(Draft {
            action: Action::Edit,
            kind: TAG_ASSERTION_KIND,
            label,
            reverses: None,
            part_of: None,
            payload: Some(serde_json::json!({ "assertions": listed })),
            follow: Ok(wreckordbox_sidecar::mutant_follow::Follow::default()),
            plan: None,
            asserted: true,
        })
    }

    fn hold_unwind(
        &self,
        payload: &Value,
        undo: bool,
    ) -> Result<Box<dyn rbl_library::unwind::Hold + '_>, rbl_library::unwind::HoldRefused> {
        use rbl_library::unwind::HoldRefused;
        // History already holds the Library gate. Never wait for a Fact writer
        // which might itself be waiting for that gate.
        let held = self.stems.fact_writes.try_lock().ok_or_else(|| {
            HoldRefused::Busy(
                "Facts are being changed; retry Undo after that command finishes".into(),
            )
        })?;
        self.stems
            .with_sidecar_wait(|sidecar| {
                let sidecar =
                    sidecar.ok_or_else(|| HoldRefused::Busy("The Sidecar is not open".into()))?;
                sidecar
                    .check_unwind_history(payload, undo)
                    .map_err(|e| match e {
                        wreckordbox_sidecar::SidecarError::Invalid(reason) => {
                            HoldRefused::Conflict(reason)
                        }
                        other => HoldRefused::Busy(other.to_string()),
                    })
            })
            .map_err(|e| HoldRefused::Busy(e.message))??;
        Ok(Box::new(held))
    }

    fn record(&self, step: Step, edit: &LibraryEdit, label: &str, link: Link) -> Option<i64> {
        let _ledger = crate::sidecar_stick::ledger_scope();
        // Test mode only: after the Library write, before its record.
        crate::review::hold("ledger-record");
        let sidecar = self.stems.sidecar().ok();
        // The plan the write left with its intent, before it was made.
        let plan = self
            .state()
            .op
            .as_ref()
            .filter(|op| !op.recorded)
            .and_then(|op| op.mutant_plan.clone());
        let follow = crate::mutant_follow::of_edit(
            &self.location,
            sidecar.as_deref(),
            step,
            edit,
            plan.as_ref(),
        );
        self.append(Draft {
            action: match step {
                Step::Edit => Action::Edit,
                Step::Undo => Action::Undo,
                Step::Redo => Action::Redo,
            },
            kind: stored::kind_of(edit),
            label,
            reverses: link.reverses,
            part_of: link.part_of,
            payload: stored::store(edit),
            follow,
            plan,
            asserted: false,
        })
    }

    fn note(&self, kept: Unkept, name: Option<&str>) {
        let _ledger = crate::sidecar_stick::ledger_scope();
        if bulk::active(self).is_some_and(|active| active.is_bulk()) {
            return;
        }
        // Named by the caller, else by the command being answered. A write
        // with neither is not an edit (analysis, an import, a player): not
        // recorded here (bead wbx-14.11), and its intent needs no entry.
        let (command, evidence) = CURRENT.with(|current| {
            let mut current = current.borrow_mut();
            (
                current.as_ref().map(|scope| scope.name.clone()),
                current.as_mut().and_then(|scope| scope.evidence.take()),
            )
        });
        let Some(label) = name.map(str::to_owned).or(command) else {
            if let Some(op) = self.state().op.as_mut() {
                op.unnamed = true;
                if let Ok(sidecar) = self.stems.sidecar() {
                    if let Err(error) = sidecar.settle_intents(&[op.id]) {
                        tracing::error!(%error, "could not settle unnamed write");
                    }
                }
            }
            return;
        };
        // Rows removed for good (Remove from Collection) name no entries:
        // the Mutants are brought into line with the Library instead.
        let follow = match kept {
            Unkept::Permanent => self
                .stems
                .sidecar()
                .map_err(|error| error.message)
                .and_then(|sidecar| crate::mutant_follow::reconcile(&self.location, &sidecar)),
            Unkept::Unrecorded => Ok(wreckordbox_sidecar::mutant_follow::Follow::default()),
        };
        self.append(Draft {
            action: Action::Edit,
            kind: match kept {
                Unkept::Unrecorded => UNRECORDED,
                Unkept::Permanent => PERMANENT,
            },
            label: &label,
            reverses: None,
            part_of: None,
            payload: evidence,
            follow,
            plan: None,
            asserted: false,
        });
    }
}

/// The reserved identifier an entry of `op` takes, if any. The first entry
/// claims the write's own. A hand set's changes leave that for the assertion
/// that follows (wbx-26) and take one reserved for them, so a kept entry is
/// still written once when replayed.
fn claim(op: &mut Op, sidecar: Option<&Sidecar>, asserted: bool) -> Option<i64> {
    if op.recorded {
        return None;
    }
    if !op.asserting || asserted {
        op.recorded = true;
        return Some(op.id);
    }
    // Covered only once its own intent is durably reserved: until then the
    // write's intent is what recovery has, and it is kept (wbx-8yh).
    let reserved = sidecar.and_then(|sidecar| {
        sidecar
            .begin_intent(
                &Intent {
                    source: &op.source,
                    run: op.run,
                    description: &op.description,
                    command: op.command.as_ref(),
                    at: now(),
                },
                &[],
            )
            .ok()
    });
    if reserved.is_some() {
        op.changes_recorded = true;
    } else {
        op.changes_unreserved = true;
    }
    reserved
}

/// What an unconfirmed entry keeps of the tracks its write was about, from
/// its bounded recovery evidence (`{"tracks": [...]}`), so the write stays
/// a barrier for exactly those tracks once the evidence is gone (wbx-26).
/// `None` when there is no evidence.
fn recovered_tracks(snapshot: Option<&Value>) -> Option<Value> {
    let mut tracks: Vec<&str> = snapshot?["values"]
        .as_array()?
        .iter()
        .filter_map(|value| value["track"].as_str())
        .collect();
    tracks.sort_unstable();
    tracks.dedup();
    (!tracks.is_empty()).then(|| serde_json::json!({ "tracks": tracks }))
}

/// Whether the edit being recorded on this thread is the DJ's: the
/// window's (no command), or a command attributed to the DJ.
pub(crate) fn by_the_dj() -> bool {
    CURRENT.with(|current| {
        let current = current.borrow();
        match current.as_ref().map(|scope| &scope.target) {
            None | Some(Target::Window) => true,
            Some(Target::Own { source, .. } | Target::Joined { source, .. }) => {
                source.kind == SourceKind::Dj
            }
        }
    })
}

/// A Run, ended at once, for an entry written after the Run it was made
/// in could be known.
fn late_run(sidecar: &Sidecar, source: &Source, description: &str) -> Result<RunId, String> {
    let description = if description.is_empty() {
        "Changes recorded late"
    } else {
        description
    };
    let run = sidecar
        .begin_run(source, description)
        .map_err(|e| e.to_string())?;
    sidecar
        .finish_run(run, "recorded late")
        .map_err(|e| e.to_string())?;
    Ok(run)
}

/// Reads every kept entry in `file`, or none: a line that is not a whole
/// entry stops recovery with the file left as it is.
fn read_spill(file: &std::path::Path) -> Result<Vec<Spilled>, String> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("{} could not be read: {e}", file.display()))?;
    let mut read = Vec::new();
    for (number, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let spilled: Spilled = serde_json::from_str(line).map_err(|e| {
            format!(
                "{} holds, at line {}, something that is not a kept entry ({e}). It is left as it is and nothing is changed until it is dealt with: once the changes it records are known, move it aside",
                file.display(),
                number + 1
            )
        })?;
        read.push(spilled);
    }
    Ok(read)
}

/// Where entries the Ledger could not take wait.
fn spill_file(sidecar: &Sidecar) -> PathBuf {
    sidecar.dir().join(SPILL_FILE)
}

/// What a command's own Run is called when the caller did not say.
fn described(request: &Request) -> String {
    const LONGEST: usize = 160;
    let mut text = format!("{} {}", request.command, request.args);
    if text.chars().count() > LONGEST {
        text = text.chars().take(LONGEST - 1).collect();
        text.push('…');
    }
    text
}

/// Adds one entry to the spill file and waits for it to reach the disk.
fn spill(file: &std::path::Path, entry: &Spilled) -> Result<(), String> {
    let mut line = serde_json::to_string(entry).map_err(|e| e.to_string())?;
    line.push('\n');
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .map_err(|e| e.to_string())?;
    out.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    out.sync_all().map_err(|e| e.to_string())
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}
