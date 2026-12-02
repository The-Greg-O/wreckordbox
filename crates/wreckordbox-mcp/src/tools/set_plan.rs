use super::{boolean, integer, text, Builder, Effect, Who};
use serde_json::{json, Map, Value};
use wreckordbox_service::{Client, ServiceError};

pub(super) fn register(b: &mut Builder) {
    b.read("read_playlist_set_view","setplans.playlist","The playlist in Set view: current order, scored transitions, saved Recipe and its source Set plan.",
        vec![("playlist",text("Playlist name or identifier."))],vec!["playlist"]);
    b.add(
        "change_set_plan_from_playlist",
        "setplans.from_playlist",
        Effect::Sidecar,
        Who::Starts,
        "Start a draft in playlist order (wreckordbox set-plan from-playlist).",
        vec![
            ("playlist", text("Playlist name or identifier.")),
            ("recipe", text("Optional Recipe TOML.")),
            ("name", text("Draft name.")),
        ],
        vec!["playlist"],
        json!({}),
    );
    b.add("change_set_plan_to_playlist","setplans.to_playlist",Effect::Library,Who::OwnRun,"Save a Set plan in playlist order through Library Protection (wreckordbox set-plan to-playlist).",
        vec![("id",integer("Set plan identifier.")),("name",text("New playlist name.")),("folder",text("Parent folder.")),("replace",text("Existing playlist to replace.")),("dry_run",boolean("Preview track occurrences that leave and join."))],vec!["id"],json!({}));
    b.add(
        "change_set_plan_edit", "setplans.edit", Effect::Sidecar, Who::Starts,
        "Edit a draft in order. Positions are one-based, spans inclusive. Re-sequencing holds both endpoints (wreckordbox set-plan edit).",
        vec![("id", integer("Set plan identifier.")), ("full", boolean("Return the whole scored plan.")), ("undo",boolean("Restore the previous scored order.")),
             ("dry_run",boolean("Score the edit without keeping it.")), ("operations",json!({"type":"array","items":{"type":"object","properties":{
                "op":{"enum":["move","swap","remove","insert","replace","reverse","resequence"]},
                "from":{"type":"integer","minimum":1},"to":{"type":"integer","minimum":1},
                "position":{"type":"integer","minimum":1},"track":{"type":"string"}
             },"required":["op"],"additionalProperties":false},"description":"move/swap/reverse/resequence use from,to. remove uses position. insert/replace use position,track."}))],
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
        "Remove a kept Set plan in its own Run (wreckordbox set-plan delete).",
        vec![
            ("id", integer("Set plan identifier.")),
            ("dry_run", boolean("Preview what would be removed.")),
        ],
        vec!["id"],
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

pub(crate) fn summarize(command: &str, result: &mut Value) {
    let kept = if command == "setplans.build" {
        &mut result["set_plan"]
    } else {
        &mut *result
    };
    if kept["plan"].is_object() {
        kept["summary"] = json!(wreckordbox_service::set_plans::summary::compact(kept));
        if let Some(obj) = kept.as_object_mut() {
            for key in ["plan", "pool", "recipe", "recipe_file"] {
                obj.remove(key);
            }
        }
    }
}
