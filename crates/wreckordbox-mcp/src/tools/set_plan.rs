use super::{boolean, integer, text, texts, Builder, Effect, Who};
use serde_json::{json, Map, Value};
use wreckordbox_service::{Client, ServiceError};

/// Tracks as `read_tracks_query` selects them, for a pool.
fn pool(description: &str) -> Value {
    json!({
        "type": "object",
        "description": description,
        "properties": {
            "search": {"type": "string"},
            "playlist": {"type": "string"},
            "genre": {"type": "string"},
            "energy": {"type": "string"},
            "my_tags": {"type":"array","items":{"type":"string"}}
        },
        "additionalProperties": false
    })
}

pub(super) fn register(b: &mut Builder) {
    b.read("read_playlist_set_view","setplans.playlist","The playlist in Set view: current order, scored transitions, problems, saved Recipe and its source Set plan. A compact `summary` unless `full` (wreckordbox set-plan show for a playlist).",
        vec![("playlist",text("Playlist name or identifier.")),("full",boolean("Return the whole scored plan, the Recipe and its criteria."))],vec!["playlist"]);
    b.read(
        "read_set_plan_suggest",
        "setplans.suggest",
        "The best other tracks for one position of a draft, best first: each with its score, the draft's score change, its two transitions (`from_previous`, `to_next`: score, reasons, and `breaks` naming any hard limit broken), the problems it would add (`new_problems`) and clear, and `fits` (it adds none). Ask before a replace, so a limit such as key.max_moves is not broken blind (wreckordbox set-plan suggest).",
        vec![
            ("id", integer("Set plan identifier.")),
            ("position", json!({"type":"integer","minimum":1,"description":"The position to find other tracks for, from 1."})),
            ("count", json!({"type":"integer","minimum":1,"maximum":50,"description":"How many to answer (default 5)."})),
            ("pool", pool("Draw from these tracks instead of the draft's own pool; `{}` is every track in the Library. A draft started from a playlist has only that playlist as its pool.")),
        ],
        vec!["id", "position"],
    );
    b.read(
        "read_set_plan_history",
        "setplans.history",
        "A draft's revisions, newest first: `revision`, `at`, `source`, `what` changed in one line, tracks and score; `current` marks where the draft is. `change_set_plan_edit` with `restore` goes back to any (wreckordbox set-plan history).",
        vec![("id", integer("Set plan identifier."))],
        vec!["id"],
    );
    b.add(
        "change_set_plan_from_playlist",
        "setplans.from_playlist",
        Effect::Sidecar,
        Who::Starts,
        "Start a draft in playlist order. A compact `summary` unless `full` (wreckordbox set-plan from-playlist).",
        vec![
            ("playlist", text("Playlist name or identifier.")),
            ("recipe", text("Optional Recipe TOML.")),
            ("recipe_file", text("Optional name of the supplied Recipe file.")),
            ("name", text("Draft name.")),
            ("full", boolean("Return the whole scored plan.")),
        ],
        vec!["playlist"],
        json!({}),
    );
    b.add("change_set_plan_to_playlist","setplans.to_playlist",Effect::Library,Who::OwnRun,"Save a Set plan in playlist order through Library Protection (wreckordbox set-plan to-playlist).",
        vec![("id",integer("Set plan identifier.")),("name",text("New playlist name.")),("folder",text("Parent folder.")),("replace",text("Existing playlist to replace.")),("expected_run",integer("Refuse if the draft has changed since this Run.")),("dry_run",boolean("Preview track occurrences that leave, join or move."))],vec!["id"],json!({}));
    b.add(
        "change_set_plan_edit", "setplans.edit", Effect::Sidecar, Who::Starts,
        "Edit a draft in order. Positions are one-based, spans inclusive. `resequence` reorders the tracks in a span, holding both ends; `refill` brings other tracks of the pool into every position of a span (pinned tracks stay). A span is `from`,`to` or `span` \"FROM..TO\" in positions or clock times (\"9:00pm..end\", \"1:55:00..end\"). The answer's `notes` say in plain lines what happened (a resequence that changed nothing, what left and joined, a pinned track moved off its time, what an undo undid); `changes` lists what left and joined. One of: `operations` (optionally with `hold_pins`), `undo`, or `restore` (wreckordbox set-plan edit).",
        vec![("id", integer("Set plan identifier.")), ("full", boolean("Return the whole scored plan.")), ("undo",boolean("Take back the latest edit; the answer says which revision it undid.")),
             ("expected_run",integer("Refuse if the current revision differs.")),
             ("order",texts("A complete replacement order of track identifiers.")),
             ("restore", integer("Go back to the draft as this revision left it (`read_set_plan_history`).")),
             ("keep_count", boolean("Keep the original number of positions when refilling.")),
             ("hold_pins", boolean("After the operations, put pinned tracks back in their places, moving only them.")),
             ("pool", pool("A refill draws from these tracks instead of the draft's own pool; `{}` is every track in the Library.")),
             ("dry_run",boolean("Score the edit without keeping it.")), ("operations",json!({"type":"array","items":{"type":"object","properties":{
                "op":{"enum":["pin","unpin","move","swap","remove","insert","replace","reverse","resequence","refill"]},
                "from":{"type":"integer","minimum":1},"to":{"type":"integer","minimum":1},
                "at":{"type":"string","description":"For pin: a position, wall clock or H:MM:SS into the set."},
                "span":{"type":"string","description":"FROM..TO in positions or clock times, for resequence and refill."},
                "position":{"type":"integer","minimum":1},"track":{"type":"string"}
             },"required":["op"],"additionalProperties":false},"description":"move/swap/reverse use from,to. resequence/refill use from,to or span. remove uses position. insert/replace use position,track."}))],
        vec!["id"],json!({}),
    );
    b.add(
        "change_set_plan_rename",
        "setplans.rename",
        Effect::Sidecar,
        Who::Starts,
        "Rename a kept Set plan in its own Run (wreckordbox set-plan rename).",
        vec![
            ("id", integer("Set plan identifier.")),
            ("name", text("New draft name.")),
        ],
        vec!["id", "name"],
        json!({}),
    );
    b.add(
        "change_set_plan_delete",
        "setplans.delete",
        Effect::Sidecar,
        Who::Starts,
        "Delete a kept draft in its own Run; the Library is not changed. `message` and `linked_playlists` say which playlists still hold its Recipe (wreckordbox set-plan delete).",
        vec![
            ("id", integer("Set plan identifier.")),
            ("dry_run", boolean("Preview what would be removed and what stays linked.")),
        ],
        vec!["id"],
        json!({}),
    );
    b.add(
        "change_set_plan_unlink",
        "setplans.unlink",
        Effect::Sidecar,
        Who::Starts,
        "Remove the Recipe a playlist remembers from the Set plan it was saved from, in its own Run. The playlist's tracks are not changed (wreckordbox set-plan unlink).",
        vec![
            ("playlist", text("Playlist name or identifier.")),
            ("dry_run", boolean("Say what would be removed.")),
        ],
        vec!["playlist"],
        json!({}),
    );
}

pub(crate) fn preview_count(
    args: &mut Map<String, Value>,
    client: &mut Client,
    dry: bool,
) -> Result<usize, ServiceError> {
    let mut preview = json!(args);
    preview["dry_run"] = json!(true);
    let plan: Value = client.call("setplans.to_playlist", preview)?;
    args.insert("expected_run".into(), plan["draft_run"].clone());
    args.insert("dry_run".into(), json!(dry));
    plan["affected_count"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| ServiceError::new("service_failed", "Playlist preview has no track count"))
}

/// [`summarize`], when [`compact`] said so.
pub(crate) fn summarize_if(wanted: bool, command: &str, result: &mut Value) {
    if wanted {
        summarize(command, result);
    }
}

/// Whether the answer of `command` is to be [`summarize`]d: a Set plan
/// answer, unless the caller passed `full: true` (taken out of `args`).
pub(crate) fn compact(command: &str, args: &mut serde_json::Map<String, Value>) -> bool {
    matches!(
        command,
        "setplans.show"
            | "setplans.build"
            | "setplans.edit"
            | "setplans.from_playlist"
            | "setplans.playlist"
    ) && args.remove("full").as_ref().and_then(Value::as_bool) != Some(true)
}

pub(crate) fn summarize(command: &str, result: &mut Value) {
    let kept = if command == "setplans.build" {
        &mut result["set_plan"]
    } else {
        &mut *result
    };
    if kept["plan"].is_object() {
        kept["summary"] = json!(wreckordbox_service::set_plans::summary::compact(kept));
        // What an agent acts on stays structured beside the text.
        for key in ["problems", "pins", "score", "mean_transition_score"] {
            if !kept["plan"][key].is_null() {
                kept[key] = kept["plan"][key].clone();
            }
        }
        if let Some(obj) = kept.as_object_mut() {
            for key in ["plan", "pool", "recipe", "recipe_file", "criteria"] {
                obj.remove(key);
            }
        }
    }
}
