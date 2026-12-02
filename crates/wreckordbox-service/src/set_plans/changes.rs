use super::{
    codes, commands, events, facts, inspect, json, service_codes, stems, Deserialize, Request,
    ServiceError, SetPlan, Stems, Store, Value,
};
use wreckordbox_sidecar::set_plans::PlanChange;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    id: i64,
    source: facts::SourceArg,
    #[serde(default)]
    dry_run: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rename {
    id: i64,
    source: facts::SourceArg,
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

pub(super) fn change(stems: &Stems, request: &Request) -> Result<Value, ServiceError> {
    let (id, name, source, dry_run) = if request.command == commands::SETPLANS_DELETE {
        let args: Delete = facts::arguments(request)?;
        (args.id, None, args.source, args.dry_run)
    } else {
        let args: Rename = facts::arguments(request)?;
        if args.name.trim().is_empty() {
            return Err(ServiceError::new(
                service_codes::BAD_REQUEST,
                "give the Set plan a name",
            ));
        }
        (args.id, Some(args.name), args.source, false)
    };
    let source = facts::source(&source)?;
    let before = find(stems, id)?;
    let change = name
        .as_deref()
        .map_or(PlanChange::Delete, PlanChange::Rename);
    let run = if dry_run {
        None
    } else {
        Some(
            stems
                .sidecar()?
                .change_plan(&before, change, &source)
                .map_err(|e| stems::sidecar_error(&e))?,
        )
    };
    let result = json!({
        "id": id, "name": name.as_ref().unwrap_or(&before.name), "previous_name": before.name,
        "tracks": before.plan["tracks"].as_array().map_or(0,Vec::len),
        "score": before.plan["score"], "dry_run": dry_run, "run": run
    });
    if !dry_run {
        stems.publish(events::SET_PLAN_BUILT, result.clone());
    }
    Ok(result)
}
