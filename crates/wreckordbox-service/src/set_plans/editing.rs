use super::{
    candidates, changes, codes, events, facts, json, read_recipe, sequence, service_codes, stems,
    to_value, BTreeMap, Build, Candidate, Deserialize, PoolTrack, Request, Serialize, ServiceError,
    Stems, Value,
};
use wreckordbox_sidecar::set_plans::PlanChange;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Move { from: usize, to: usize },
    Swap { from: usize, to: usize },
    Remove { position: usize },
    Insert { track: String, position: usize },
    Replace { position: usize, track: String },
    Reverse { from: usize, to: usize },
    Resequence { from: usize, to: usize },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    id: i64,
    #[serde(default)]
    operations: Vec<Operation>,
    order: Option<Vec<String>>,
    expected_run: Option<i64>,
    #[serde(default)]
    undo: bool,
    #[serde(default)]
    dry_run: bool,
    source: facts::SourceArg,
}

fn invalid(message: impl Into<String>) -> ServiceError {
    ServiceError::new(service_codes::BAD_REQUEST, message)
}

fn index(position: usize, length: usize) -> Result<usize, ServiceError> {
    if position == 0 || position > length {
        return Err(invalid(format!(
            "position {position} is outside 1..{length}"
        )));
    }
    Ok(position - 1)
}

fn apply(
    ids: &mut Vec<String>,
    op: &Operation,
    reorder: impl FnOnce(&[String], usize, usize) -> Result<Vec<String>, ServiceError>,
) -> Result<(), ServiceError> {
    let n = ids.len();
    match *op {
        Operation::Move { from, to } => {
            let (a, b) = (index(from, n)?, index(to, n)?);
            let id = ids.remove(a);
            ids.insert(b, id);
        }
        Operation::Swap { from, to } => ids.swap(index(from, n)?, index(to, n)?),
        Operation::Remove { position } => {
            ids.remove(index(position, n)?);
        }
        Operation::Insert {
            ref track,
            position,
        } => ids.insert(index(position, n + 1)?, track.clone()),
        Operation::Replace {
            position,
            ref track,
        } => ids[index(position, n)?].clone_from(track),
        Operation::Reverse { from, to } | Operation::Resequence { from, to } => {
            let (a, b) = (index(from, n)?, index(to, n)?);
            if a > b {
                return Err(invalid("span start must precede its end"));
            }
            if matches!(op, Operation::Reverse { .. }) {
                ids[a..=b].reverse();
            } else {
                *ids = reorder(ids, a, b)?;
            }
        }
    }
    Ok(())
}

pub(super) fn edit(
    stems: &Stems,
    request: &Request,
    lookup: &dyn Fn(&Build) -> Result<Vec<PoolTrack>, ServiceError>,
) -> Result<Value, ServiceError> {
    let args: Edit = facts::arguments(request)?;
    let modes = [args.undo, !args.operations.is_empty(), args.order.is_some()];
    if modes.into_iter().filter(|active| *active).count() != 1 {
        return Err(invalid(
            "give edit operations, a complete order, or --undo alone",
        ));
    }
    let source = facts::source(&args.source)?;
    let before = changes::find(stems, args.id)?;
    if args.expected_run.is_some_and(|run| run != before.run) {
        return Err(invalid(
            "The Set plan changed. Read its new order and try again.",
        ));
    }
    let plan = if args.undo {
        super::inspect(stems, |store| match store {
            super::Store::Open(s) => s.previous_plan_order(args.id),
            super::Store::Snapshot(s) => s.previous_plan_order(args.id),
            super::Store::Absent => Ok(None),
        })?
        .ok_or_else(|| invalid("this Set plan has no previous edit to undo"))?
    } else {
        let mut recipe = read_recipe(stems, &before.recipe, true).map_err(|p| {
            ServiceError::new(
                codes::RECIPE_INVALID,
                p.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        })?;
        let mut ids: Vec<String> = before.plan["tracks"]
            .as_array()
            .ok_or_else(|| invalid("draft has no track list"))?
            .iter()
            .map(|t| {
                t["id"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| invalid("draft track has no id"))
            })
            .collect::<Result<_, _>>()?;
        let as_of = before.plan["recency_as_of"].as_str();
        let query = Build {
            ids: Vec::new(),
            recipe: before.recipe.clone(),
            recipe_file: None,
            source: args.source.clone(),
            selection: None,
        };
        super::resolve_sections(&mut recipe, &query, lookup)?;
        let gather =
            |ids: &[String]| -> Result<Vec<Candidate>, ServiceError> {
                let wanted = Build {
                    ids: ids.into(),
                    recipe: before.recipe.clone(),
                    recipe_file: None,
                    source: args.source.clone(),
                    selection: None,
                };
                let rows = lookup(&wanted)?;
                let (mut found, _, _) = candidates(stems, &recipe, &rows)?;
                if recipe.intensity.as_ref().is_some_and(|i| {
                    i.version != Some(wreckordbox_setplan::recipe::INTENSITY_VERSION)
                }) {
                    for track in &mut found {
                        track.intensity = before.plan["tracks"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|saved| saved["id"].as_str() == Some(&track.id))
                            .and_then(|saved| saved["intensity"].as_f64());
                    }
                }
                let by_id: BTreeMap<_, _> = found.iter().map(|c| (c.id.as_str(), c)).collect();
                ids.iter()
                    .map(|id| {
                        by_id
                            .get(id.as_str())
                            .map(|c| (*c).clone())
                            .ok_or_else(|| invalid(format!("track {id} unavailable")))
                    })
                    .collect()
            };
        if let Some(order) = args.order {
            ids = order;
        }
        for op in &args.operations {
            apply(&mut ids, op, |ids, a, b| {
                sequence::resequence(&recipe, &gather(ids)?, a, b, as_of).map_err(invalid)
            })?;
        }
        let ordered = gather(&ids)?;
        if before.recipe.is_empty() {
            recipe.tracks = ids.len();
        }
        to_value(&sequence::rescore_with_mixes(
            &recipe,
            &ordered,
            as_of.map(str::to_owned),
            before.plan["transitions"]
                .as_array()
                .map_or(&[][..], Vec::as_slice),
        ))?
    };
    let run = if args.dry_run {
        None
    } else {
        Some(
            stems
                .sidecar()?
                .change_plan(&before, PlanChange::Edit(&plan), &source)
                .map_err(|e| stems::sidecar_error(&e))?,
        )
    };
    let mut result = to_value(&before)?;
    result["plan"] = plan;
    result["dry_run"] = json!(args.dry_run);
    result["run"] = json!(run);
    if run.is_some() {
        stems.publish(events::SET_PLAN_BUILT,json!({"id":before.id,"name":before.name,"run":run,"tracks":result["plan"]["tracks"].as_array().map_or(0,Vec::len),"score":result["plan"]["score"]}));
    }
    Ok(result)
}
