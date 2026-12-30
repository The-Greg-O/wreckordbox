//! An honest way back: the `unwind` hint of a change is a command that
//! works. After a change is made its Run is read back; when `runs unwind`
//! can reverse none of it, the hint is withdrawn and the answer says that
//! an agent cannot undo it, and what a hand needs to put it back.
use serde_json::{json, Value};
use wreckordbox_service::Client;

pub fn call(id: i64) -> String {
    format!("change_run_unwind {}", json!({"id":id}))
}

/// Convert the service's successful plan into a receipt in the past tense.
pub fn applied(result: &mut Value) {
    let mut playlists = Vec::new();
    let mut tracks = std::collections::BTreeSet::new();
    let mut all_track_changes = true;
    let mut kinds = std::collections::BTreeSet::new();
    for entry in result["entries"].as_array_mut().into_iter().flatten() {
        if entry["status"] != "will_reverse" {
            continue;
        }
        entry["status"] = json!("reversed");
        if let Some(kind) = entry["kind"].as_str() {
            kinds.insert(kind.replace('_', " "));
        }
        all_track_changes &= entry["values"].as_array().is_some_and(|v| !v.is_empty());
        for value in entry["values"].as_array().into_iter().flatten() {
            if let Some(id) = crate::guardrails::unwind_track(value) {
                tracks.insert(id);
            } else {
                all_track_changes = false;
            }
            if let Some(entries) = value["before"]["members"].as_array() {
                playlists.push(format!(
                    "restored the playlist’s {} entries in their previous order",
                    entries.len()
                ));
            } else if value["before"]["exists"] == false {
                playlists.push("removed the playlist created by the Run".into());
            }
        }
    }
    let n = result["reversed"].as_u64().unwrap_or_default();
    let (count, unit) = if all_track_changes {
        (json!(tracks.len()), "tracks")
    } else {
        (json!(n), "Ledger entries")
    };
    result["affected_count"] = count;
    result["affected_unit"] = json!(unit);
    result["count_is_upper_bound"] = json!(false);
    let kind = if n == 1 { "change" } else { "changes" };
    let detail = if playlists.is_empty() && !kinds.is_empty() {
        format!(" ({})", kinds.into_iter().collect::<Vec<_>>().join(", "))
    } else if playlists.is_empty() {
        String::new()
    } else {
        format!(" and {}", playlists.join(", "))
    };
    result["summary"] = json!(format!(
        "Put back {n} {kind} from Run {}{detail}.",
        result["original_run"]
    ));
}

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
    (
        "tracks.import",
        "the new tracks stay until the DJ removes them (`wreckordbox tracks remove ID --confirm`, the DJ's decision; the audio files stay where they are)",
    ),
    (
        "tracks.analyze",
        "the earlier BPM and key are in the Run's entries, and the earlier beat grid only in a backup",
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

/// Withdraws the hint of a change no Run of which is ever reversed, without
/// reading its Run, and answers whether it did. An import adds rows with no
/// before-values, and an analysis replaces files it keeps no copy of; and its Run can read as empty, as if there were nothing
/// to say against the hint, while its entry is still waiting to be written
/// (`recording_pending`), which the note then says too.
fn never_reversed(command: &str, id: i64, result: &mut Value) -> bool {
    let (what, shows) = match command {
        "tracks.import" => ("an import", "the tracks added"),
        "tracks.analyze" => ("an analysis", "each track's earlier BPM and key"),
        _ => return false,
    };
    let by_hand = BY_HAND
        .iter()
        .find(|(known, _)| *known == command)
        .map_or_else(String::new, |(_, by_hand)| format!(" By hand: {by_hand}."));
    let pending = if result["recording_pending"] == true {
        format!(
            " The Ledger entry of Run {id} is still waiting to be written: `read_run {{\"id\":{id}}}` lists it \
             under `pending_recording`; tell the DJ before changing the Library again."
        )
    } else {
        String::new()
    };
    result["unwind"] = Value::Null;
    result["unwind_note"] = json!(format!(
        "This cannot be undone by an agent: `change_run_unwind {{\"id\":{id}}}` does not reverse {what}. \
         Undo is the DJ's, in the window; `read_run {{\"id\":{id}}}` lists {shows}.{by_hand}{pending}"
    ));
    true
}

/// Reads the Run a change's `unwind` hint names and keeps the hint only
/// when `runs unwind` can reverse what the Run holds.
pub fn settle(client: &mut Client, command: &str, result: &mut Value) {
    let Some(id) = result["run_id"]
        .as_i64()
        .filter(|&id| result["unwind"] == call(id))
    else {
        return;
    };
    if never_reversed(command, id, result) {
        return;
    }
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
            "This cannot be undone by an agent: `change_run_unwind {{\"id\":{id}}}` does not reverse what Run {id} holds ({}). \
             Undo is the DJ's, in the window; `read_run {{\"id\":{id}}}` lists what was recorded.{by_hand}",
            kinds.join(", ")
        ));
    } else {
        result["unwind_note"] = json!(format!(
            "`change_run_unwind {{\"id\":{id}}}` reverses part of Run {id}; it does not reverse {}: `read_run_unwind {{\"id\":{id}}}` \
             lists what it would and would not take back.{by_hand}",
            kinds.join(", ")
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_import_is_never_offered_an_unwind_and_a_pending_recording_is_said() {
        let mut recorded = json!({"run_id": 7, "unwind": call(7)});
        assert!(never_reversed("tracks.import", 7, &mut recorded));
        assert!(recorded["unwind"].is_null());
        let note = recorded["unwind_note"].as_str().unwrap_or_default();
        assert!(
            note.starts_with("This cannot be undone by an agent"),
            "{note}"
        );
        assert!(note.contains("tracks remove"), "{note}");
        assert!(!note.contains("pending_recording"), "{note}");

        let mut pending = json!({"run_id": 7, "unwind": call(7), "recording_pending": true});
        assert!(never_reversed("tracks.import", 7, &mut pending));
        assert!(pending["unwind"].is_null());
        let note = pending["unwind_note"].as_str().unwrap_or_default();
        assert!(note.contains("pending_recording"), "{note}");

        // Any other change keeps its hint until its Run is read.
        let mut rated = json!({"run_id": 7, "unwind": call(7)});
        assert!(!never_reversed("tracks.rate", 7, &mut rated));
        assert_eq!(rated["unwind"], call(7));
    }
}
