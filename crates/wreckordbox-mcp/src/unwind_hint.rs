//! An honest way back: the `unwind` hint of a change is a command that
//! works. After a change is made its Run is read back; when `runs unwind`
//! can reverse none of it, the hint is withdrawn and the answer says that
//! an agent cannot undo it, and what a hand needs to put it back.
use serde_json::{json, Value};
use wreckordbox_service::Client;

const PREFIX: &str = "wreckordbox runs unwind ";

/// The commands whose Library edit the Ledger records by name only, so
/// `runs unwind` cannot reverse it: said in the tool's description and in
/// a dry run, before anything is changed. (The conversation tests check
/// each against what its Run really holds.)
pub const BY_HAND: &[(&str, &str)] = &[
    (
        "playlists.rename",
        "to put it back, rename it again to the old name (read it first)",
    ),
    (
        "playlists.move",
        "to put it back, move it again to the folder and place it had (read `read_playlists` first)",
    ),
    (
        "playlists.remove",
        "to put them back, add the same tracks again at their positions (read the playlist first)",
    ),
    (
        "playlists.copy",
        "the copy stays until the DJ deletes it",
    ),
    (
        "playlists.create_folder",
        "the folder stays until the DJ deletes it",
    ),
];

/// What to say before `command` changes anything, when an agent cannot
/// undo it.
#[must_use]
pub fn beforehand(command: &str) -> Option<String> {
    BY_HAND
        .iter()
        .find(|(known, _)| *known == command)
        .map(|(_, by_hand)| {
            format!(
                "This cannot be undone by an agent: `runs unwind` does not reverse it, and Undo is the DJ's, in the window. By hand: {by_hand}."
            )
        })
}

/// Reads the Run a change's `unwind` hint names and keeps the hint only
/// when `runs unwind` can reverse what the Run holds.
pub fn settle(client: &mut Client, command: &str, result: &mut Value) {
    let Some(id) = result["unwind"]
        .as_str()
        .and_then(|hint| hint.strip_prefix(PREFIX))
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return;
    };
    // The hint is advice: a Run that cannot be read leaves it as it was.
    // A read takes no Run: the change's own is finished by now.
    client.in_run(None);
    let Ok(shown) = client.call::<Value>("runs.show", json!({"id": id, "limit": 500})) else {
        return;
    };
    let entries = shown["entries"].as_array().cloned().unwrap_or_default();
    if entries.is_empty() {
        return;
    }
    let mut kinds: Vec<&str> = entries
        .iter()
        .filter(|entry| entry["reversible"] != true)
        .filter_map(|entry| entry["kind"].as_str())
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    if kinds.is_empty() {
        return;
    }
    let by_hand = BY_HAND
        .iter()
        .find(|(known, _)| *known == command)
        .map_or_else(String::new, |(_, by_hand)| format!(" By hand: {by_hand}."));
    if entries.iter().all(|entry| entry["reversible"] != true) {
        result["unwind"] = Value::Null;
        result["unwind_note"] = json!(format!(
            "This cannot be undone by an agent: `runs unwind {id}` does not reverse what Run {id} holds ({}). \
             Undo is the DJ's, in the window; `wreckordbox runs show {id}` lists what was recorded.{by_hand}",
            kinds.join(", ")
        ));
    } else {
        result["unwind_note"] = json!(format!(
            "`runs unwind {id}` reverses part of Run {id}; it does not reverse {}: `wreckordbox runs unwind {id} --dry-run` \
             lists what it would and would not take back.{by_hand}",
            kinds.join(", ")
        ));
    }
}
