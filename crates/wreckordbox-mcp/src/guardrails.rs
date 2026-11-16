//! MCP presentation and preflight safeguards. Resolve implicit targets to explicit IDs.
use std::collections::BTreeSet;

use serde_json::{json, Map, Value};
use wreckordbox_service::{Client, ServiceError};

use crate::tools::Tool;

pub fn read(
    tool: &Tool,
    mut args: Map<String, Value>,
    client: &mut Client,
) -> Result<Value, ServiceError> {
    let fields: Vec<String> =
        serde_json::from_value(args.remove("fields").unwrap_or_else(|| json!([])))
            .map_err(|e| ServiceError::new("bad_request", e.to_string()))?;
    let full = args
        .remove("full")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    // Validate fields even for an empty result.
    wreckordbox_service::compact::rows(&mut json!({}), &fields, full)?;
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20);
    if limit == 0 || limit > 200 {
        return Err(ServiceError::new(
            "bad_request",
            "MCP page limit must be 1..200",
        ));
    }
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
    args.insert("limit".into(), json!(limit));
    let mut page: Value = if matches!(
        tool.command,
        "tracks.list" | "tracks.query" | "intake.list" | "intake.problems"
    ) {
        if let Some(filter) = args.remove("filter") {
            args.insert("search".into(), filter);
        }
        let command = if tool.command == "tracks.list" {
            "tracks.query"
        } else {
            tool.command
        };
        client.call(command, json!(args))?
    } else {
        args.remove("offset");
        args.insert("limit".into(), json!(offset.saturating_add(limit)));
        let mut page: Value = client.call(tool.command, json!(args))?;
        let total = page["total"].as_u64().unwrap_or(0);
        let offset = offset.min(total);
        let mut rows = Vec::new();
        if let Some(tracks) = page["tracks"].as_array() {
            for track in tracks
                .iter()
                .skip(usize::try_from(offset).unwrap_or(usize::MAX))
            {
                let mut record: Value = client.call("tracks.get", json!({"id": track["id"]}))?;
                for field in ["entry_id", "position"] {
                    if let Some(value) = track.get(field) {
                        record[field] = value.clone();
                    }
                }
                rows.push(record);
            }
        }
        let next = offset.saturating_add(limit);
        page["tracks"] = json!(rows);
        page["offset"] = json!(offset);
        page["limit"] = json!(limit);
        page["next_offset"] = if next < total {
            json!(next)
        } else {
            Value::Null
        };
        page
    };
    wreckordbox_service::compact::rows(&mut page, &fields, full)?;
    Ok(page)
}

pub fn bulk(
    tool: &Tool,
    args: &mut Map<String, Value>,
    client: &mut Client,
) -> Result<Option<(usize, bool)>, ServiceError> {
    if !tool.changes()
        || (!crate::tools::bulk_tracks(tool.command) && !crate::tools::bulk_other(tool.command))
    {
        return Ok(None);
    }
    let all = args
        .remove("all")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let max = args.remove("max").and_then(|v| v.as_u64());
    let dry = args
        .remove("dry_run")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if tool.command == "library.rebuild_from_stick" {
        args.insert("dry_run".into(), json!(false));
    }
    let mut selection = args.remove("selection");
    let had_selection = selection.is_some();
    if tool.command == "setplans.build" {
        let mut ids = args
            .get("ids")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(mut query) = selection.take() {
            query["limit"] = json!(usize::MAX);
            query["offset"] = json!(0);
            let page: Value = client.call("tracks.query", query)?;
            ids.extend(
                page["tracks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|t| t["id"].clone()),
            );
        }
        args.insert("ids".into(), json!(ids));
    }
    if selection.is_some() && args.contains_key("tracks") {
        return Err(ServiceError::new(
            "bad_request",
            "give tracks or selection, not both",
        ));
    }
    let implicit = matches!(tool.command, "projection.apply" | "lyrics.import_embedded")
        && args
            .get("tracks")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty);
    if selection.is_some() || implicit {
        let mut selection = selection.unwrap_or_else(|| json!({}));
        selection["limit"] = json!(usize::MAX);
        selection["offset"] = json!(0);
        let page: Value = client.call("tracks.query", selection)?;
        let ids: Vec<Value> = page["tracks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| t["id"].clone())
            .collect();
        args.insert("tracks".into(), json!(ids));
    }
    let indirect: Option<Value> = if matches!(tool.command, "playlists.copy" | "playlists.reorder")
    {
        Some(client.call(
            "playlists.tracks",
            json!({"id":args["playlist"], "limit":usize::MAX}),
        )?)
    } else {
        None
    };
    let ids: BTreeSet<String> = if let Some(page) = &indirect {
        page["tracks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["id"].as_str().map(str::to_owned))
            .collect()
    } else if tool.command == "facts.record" {
        args.get("facts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|fact| fact["track"].as_str().map(str::to_owned))
            .collect()
    } else {
        args.get(if tool.command == "setplans.build" {
            "ids"
        } else {
            "tracks"
        })
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect()
    };
    let count = special_count(tool.command, args, client)?.unwrap_or(ids.len());
    if count == 0
        && (had_selection
            || (crate::tools::bulk_tracks(tool.command) && tool.command != "playlists.create"))
    {
        return Err(ServiceError::new(
            "empty_selection",
            "No tracks selected; nothing was written",
        ));
    }
    let library: Value = client.call("tracks.query", json!({"limit": 0}))?;
    let total = library["total"].as_u64().unwrap_or(0);
    if count > 0
        && count as u64 >= total
        && !all
        && !matches!(
            tool.command,
            "runs.unwind" | "library.rebuild_from_stick" | "mytags.rename"
        )
    {
        return Err(ServiceError::new("whole_library_refused", format!("affected_count={count}; selection may touch the whole Library ({total}); explicitly set all=true")));
    }
    if max.is_some_and(|max| count as u64 > max) {
        return Err(ServiceError::new(
            "max_exceeded",
            format!("affected_count={count} exceeds max={}", max.unwrap_or(0)),
        ));
    }
    Ok(Some((count, dry)))
}

pub fn receipt(tool: &Tool, args: &Map<String, Value>, result: &mut Value) {
    let id = result["run"]["id"]
        .as_i64()
        .or_else(|| result["run"].as_i64())
        .or_else(|| result["set_plan"]["run"].as_i64())
        .or_else(|| {
            (tool.command == "runs.start")
                .then(|| result["id"].as_i64())
                .flatten()
        })
        .or_else(|| {
            (tool.command == "runs.finish")
                .then(|| args.get("id").and_then(Value::as_i64))
                .flatten()
        });
    result["run_id"] = json!(id);
    result["unwind"] = id.map_or_else(
        || Value::Null,
        |id| json!(format!("wreckordbox runs unwind {id}")),
    );
    if id.is_none() {
        result["unwind_note"] = json!("No Ledger Run was created. Library Protection is a switch, not an unwindable Library edit; no-op results may also have no Run.");
    }
}

// Named operations count their planned targets. Non-track inverses retain a
// conservative Library-wide bound because their footprint is not a list of tracks.
fn special_count(
    command: &str,
    args: &Map<String, Value>,
    client: &mut Client,
) -> Result<Option<usize>, ServiceError> {
    if command == "mytags.rename" {
        let tags: Value = client.call("mytags.list", json!({}))?;
        let mut tag_ids = Vec::new();
        for category in tags["categories"].as_array().into_iter().flatten() {
            for tag in category["tags"].as_array().into_iter().flatten() {
                if category["id"] == args["id"] || tag["id"] == args["id"] {
                    tag_ids.push(tag["id"].clone());
                }
            }
        }
        let mut tracks = BTreeSet::new();
        for id in tag_ids {
            let page: Value = client.call("mytags.tracks", json!({"id":id,"limit":usize::MAX}))?;
            for track in page["tracks"].as_array().into_iter().flatten() {
                if let Some(id) = track["id"].as_str() {
                    tracks.insert(id.to_owned());
                }
            }
        }
        return Ok(Some(tracks.len()));
    }
    if command == "runs.unwind" {
        let plan: Value = client.call("runs.unwind.plan", json!(args))?;
        let mut tracks = BTreeSet::new();
        let mut non_track = false;
        for entry in plan["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|entry| entry["status"] == "will_reverse")
        {
            let values = entry["values"].as_array();
            non_track |= values.is_none_or(Vec::is_empty);
            for value in values.into_iter().flatten() {
                if let Some(track) = unwind_track(value) {
                    tracks.insert(track);
                } else {
                    non_track = true;
                }
            }
        }
        let count = if non_track {
            let library: Value = client.call("tracks.query", json!({"limit":0}))?;
            usize::try_from(library["total"].as_u64().unwrap_or(0))
                .unwrap_or(usize::MAX)
                .max(tracks.len())
        } else {
            tracks.len()
        };
        return Ok(Some(count));
    }
    if command == "library.rebuild_from_stick" {
        let mut preview = args.clone();
        preview.insert("dry_run".into(), json!(true));
        let plan: Value = client.call(command, json!(preview))?;
        return Ok(Some(plan["matched"].as_array().map_or(0, Vec::len)));
    }
    Ok(None)
}

fn unwind_track(value: &Value) -> Option<String> {
    // Fact reports carry the track on either the recorded Fact or its visibility target.
    if let Some(track) = value["fact"]["track_id"]
        .as_str()
        .or_else(|| value["after"]["track_id"].as_str())
    {
        return Some(track.to_owned());
    }
    let subject = value["subject"].as_str()?;
    let encoded = if let Some(track) = subject.strip_prefix("track:") {
        track.rsplit_once(':')?.0
    } else {
        subject.strip_prefix("tags:")?
    };
    serde_json::from_str(encoded).ok()
}
