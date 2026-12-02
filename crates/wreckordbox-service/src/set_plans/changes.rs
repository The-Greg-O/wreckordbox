use super::{codes, commands, events, facts, inspect, json, service_codes, stems, Deserialize, Request, ServiceError, SetPlan, Stems, Store, Value};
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
