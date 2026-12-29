use super::{
    codes, commands, events, facts, inspect, json, service_codes, stems, Deserialize, Request,
    ServiceError, SetPlan, Stems, Store, Value,
};
use std::fmt::Write as _;
use wreckordbox_sidecar::set_plans::PlanChange;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    id: i64,
    source: facts::SourceArg,
    description: Option<String>,
    #[serde(default)]
    dry_run: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rename {
    id: i64,
    source: facts::SourceArg,
    description: Option<String>,
    name: String,
}

pub(super) fn find(stems: &Stems, id: i64) -> Result<SetPlan, ServiceError> {
    inspect(stems, |store| match store {
        Store::Open(sidecar) => sidecar.set_plan(id),
        Store::Snapshot(reader) => reader.set_plan(id),
        Store::Absent => Ok(None),
    })?
    .ok_or_else(|| {
        ServiceError::new(
            codes::SET_PLAN_NOT_FOUND,
            format!("there is no Set plan {id}"),
        )
    })
}

/// Add current diagnostics to the read response without rewriting a saved revision.
pub(super) fn complete_legacy_diagnostics(kept: &mut SetPlan) {
    if kept.plan.get("mean_transition_score").is_some() {
        return;
    }
    let recipe = if kept.recipe.is_empty() {
        super::Recipe::draft(0)
    } else if let Ok(recipe) = super::Recipe::parse_stored(&kept.recipe) {
        recipe
    } else {
        return;
    };
    if let Ok(mut plan) =
        serde_json::from_value::<wreckordbox_setplan::sequence::Plan>(kept.plan.clone())
    {
        if !kept.plan["problems"].is_object() {
            plan.problems.sentences.clone_from(&plan.violations);
        }
        plan.update_diagnostics(&recipe);
        kept.plan["mean_transition_score"] = json!(plan.mean_transition_score);
        kept.plan["problems"] = json!(plan.problems);
        if !plan.pins.is_empty() {
            kept.plan["pins"] = json!(plan.pins);
        }
        if !plan.violations.is_empty() {
            kept.plan["violations"] = json!(plan.violations);
        }
    }
}

/// Older drafts only stored values used by their original scorer. Fill the
/// new display columns from the Library without rewriting that snapshot.
pub(super) fn complete_legacy_tracks(
    kept: &mut SetPlan,
    lookup: &dyn Fn(&super::Build) -> Result<Vec<super::PoolTrack>, ServiceError>,
) -> Result<(), ServiceError> {
    if kept.plan["running_seconds"].is_number() {
        return Ok(());
    }
    let Some(tracks) = kept.plan["tracks"].as_array_mut() else {
        return Ok(());
    };
    let mut durations = Vec::with_capacity(tracks.len());
    for track in tracks {
        let Some(id) = track["id"].as_str() else {
            durations.push(0);
            continue;
        };
        let query = super::Build {
            dry_run: false,
            description: None,
            ids: vec![id.into()],
            recipe: String::new(),
            recipe_file: None,
            selection: None,
            source: facts::SourceArg {
                kind: facts::SourceKind::Tool,
                name: "set-plan show".into(),
            },
        };
        let row = match lookup(&query) {
            Ok(rows) => rows.into_iter().next(),
            Err(why) if why.code == service_codes::TRACK_NOT_FOUND => None,
            Err(why) => return Err(why),
        };
        durations.push(row.as_ref().map_or(0, |r| r.duration_seconds));
        if let Some(row) = row {
            track["artist"] = json!(row.artist);
            track["duration_seconds"] = json!(row.duration_seconds);
            track["energy"] = json!(row.energy);
        }
    }
    let clock = wreckordbox_setplan::clock::timeline(
        &durations,
        kept.plan["transitions"]
            .as_array()
            .map_or(&[][..], Vec::as_slice),
        30,
    );
    kept.plan["running_seconds"] = json!(clock.total);
    kept.plan["overlap_seconds"] = json!(30);
    for (i, start) in clock.starts.iter().enumerate() {
        kept.plan["tracks"][i]["start_seconds"] = json!(start);
    }
    Ok(())
}

/// The playlists that remember this draft's Recipe, with their names.
fn linked_to(
    stems: &Stems,
    id: i64,
    playlist_name: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<Value>, ServiceError> {
    let linked = inspect(stems, |store| match store {
        Store::Open(s) => s.linked_playlists(),
        Store::Snapshot(s) => s.linked_playlists(),
        Store::Absent => Ok(Vec::new()),
    })?;
    Ok(linked
        .into_iter()
        .filter(|link| link.plan_id == id)
        .map(|link| json!({"name": playlist_name(&link.playlist_id), "playlist_id": link.playlist_id}))
        .collect())
}

pub(super) fn change(
    stems: &Stems,
    request: &Request,
    playlist_name: &dyn Fn(&str) -> Option<String>,
) -> Result<Value, ServiceError> {
    let deleting = request.command == commands::SETPLANS_DELETE;
    let (id, name, source, dry_run, description) = if deleting {
        let args: Delete = facts::arguments(request)?;
        (args.id, None, args.source, args.dry_run, args.description)
    } else {
        let args: Rename = facts::arguments(request)?;
        if args.name.trim().is_empty() {
            return Err(ServiceError::new(
                service_codes::BAD_REQUEST,
                "give the Set plan a name",
            ));
        }
        (
            args.id,
            Some(args.name),
            args.source,
            false,
            args.description,
        )
    };
    let source = facts::source(&source)?;
    let before = find(stems, id)?;
    let linked = if deleting {
        linked_to(stems, id, playlist_name)?
    } else {
        Vec::new()
    };
    let change = name
        .as_deref()
        .map_or(PlanChange::Delete, PlanChange::Rename);
    let run = if dry_run {
        None
    } else {
        Some(
            stems
                .sidecar()?
                .change_plan(&before, change, &source, description.as_deref())
                .map_err(|e| stems::sidecar_error(&e))?,
        )
    };
    let tracks = before.plan["tracks"].as_array().map_or(0, Vec::len);
    let mut result = json!({
        "id": id, "name": name.as_ref().unwrap_or(&before.name),
        "tracks": tracks,
        "score": before.plan["score"], "dry_run": dry_run, "run": run
    });
    if deleting {
        // Said as a deletion, with what stays behind and where.
        let mut message = format!(
            "{} the draft {:?} (Set plan {id}, {tracks} tracks). The Library is not changed.",
            if dry_run { "Would delete" } else { "Deleted" },
            before.name
        );
        for link in &linked {
            let playlist = link["playlist_id"].as_str().unwrap_or_default();
            let name = link["name"]
                .as_str()
                .map_or_else(|| "saved from it".to_owned(), |n| format!("{n:?}"));
            let _ = write!(
                message,
                " Its Recipe stays on the playlist {name} ({playlist}), whose Set view still draws the Recipe's target: `wreckordbox set-plan unlink {playlist}` removes it."
            );
        }
        message.push_str(" Deleting a draft cannot be undone.");
        result["deleted"] = json!(!dry_run);
        result["linked_playlists"] = json!(linked);
        result["message"] = json!(message);
    } else {
        result["previous_name"] = json!(before.name);
    }
    if !dry_run {
        stems.publish(events::SET_PLAN_BUILT, result.clone());
    }
    Ok(result)
}
