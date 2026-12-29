use super::{
    candidates, changes, codes, commands, events, facts, inspect, read_recipe, resolve_sections,
    service_codes, stems, Build, OpenLibrary, Request, ServiceError, Stems, Store,
};
use rbl_index::TrackSource;
use rbl_library::{history::LibraryEdit, plan_playlist, Touched};
use serde::Deserialize;
use serde_json::{json, Value};
use wreckordbox_setplan::{sequence, Recipe};
use wreckordbox_sidecar::set_plans::NewSetPlan;

fn bad(message: impl Into<String>) -> ServiceError {
    ServiceError::new(service_codes::BAD_REQUEST, message)
}

pub(crate) fn origin(stems: &Stems, id: &str) -> Result<Option<Value>, ServiceError> {
    inspect(stems, |store| match store {
        Store::Open(s) => s.playlist_origin(id),
        Store::Snapshot(s) => s.playlist_origin(id),
        Store::Absent => Ok(None),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Unlink {
    playlist: String,
    source: facts::SourceArg,
    description: Option<String>,
    #[serde(default)]
    dry_run: bool,
}

/// The name of the playlist with this identifier, for an answer.
pub(crate) fn name_of(library: &OpenLibrary, id: &str) -> Option<String> {
    let index = library.index().ok()?;
    let tree = index.playlists();
    let at = (0..tree.len()).find(|&at| tree.ids.get(at).is_some_and(|i| i.to_string() == id))?;
    Some(tree.name(at).to_owned())
}

/// `setplans.unlink`: the playlist forgets the Recipe it was saved with.
/// A Sidecar change; the Library, and the playlist's tracks, are untouched.
pub(crate) fn unlink(
    stems: &Stems,
    request: &Request,
    read_order: impl FnOnce(&str) -> Result<(PlaylistOrder, Option<Value>), ServiceError>,
) -> Result<Value, ServiceError> {
    let args: Unlink = facts::arguments(request)?;
    let source = facts::source(&args.source)?;
    let ((id, name, _), from) = read_order(&args.playlist)?;
    let Some(from) = from else {
        return Err(bad(format!(
            "the playlist {name:?} ({id}) has no Recipe to remove: it is not linked to a Set plan"
        )));
    };
    let run = if args.dry_run {
        None
    } else {
        Some(
            stems
                .sidecar()?
                .set_playlist_origin(
                    &id,
                    &Value::Null,
                    &from,
                    &source,
                    args.description
                        .as_deref()
                        .unwrap_or(&format!("Removed the Recipe from playlist {id}")),
                )
                .map_err(|e| stems::sidecar_error(&e))?,
        )
    };
    let plan = from["id"].as_i64();
    let kept = match plan {
        Some(plan) => changes::find(stems, plan).is_ok(),
        None => false,
    };
    let result = json!({
        "playlist": id, "name": name, "dry_run": args.dry_run, "run": run,
        "unlinked": !args.dry_run,
        "set_plan": {"id": plan, "name": from["name"], "kept": kept},
        "message": format!(
            "{} the Recipe from the playlist {name:?} ({id}): its Set view scores key and tempo with default weights and draws no target. The playlist's tracks are not changed{}.",
            if args.dry_run { "Would remove" } else { "Removed" },
            if kept { ", and the draft it was saved from is still kept" } else { "" }
        ),
    });
    if !args.dry_run {
        stems.publish(events::SET_PLAN_BUILT, result.clone());
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FromPlaylist {
    playlist: String,
    name: Option<String>,
    recipe: Option<String>,
    recipe_file: Option<String>,
    source: facts::SourceArg,
    description: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadPlaylist {
    playlist: String,
}

fn playlist(
    library: &OpenLibrary,
    given: &str,
    ordinary: bool,
) -> Result<(String, String, Vec<String>), ServiceError> {
    let index = library.index()?;
    let source = crate::tracks::playlist_source(&index, given)?;
    if ordinary && !matches!(source, TrackSource::Playlist(_)) {
        return Err(bad("replace needs an ordinary playlist"));
    }
    let (TrackSource::Playlist(at) | TrackSource::SmartPlaylist(at)) = source else {
        return Err(bad("choose a playlist with tracks"));
    };
    let tree = index.playlists();
    let id = tree
        .ids
        .get(at)
        .ok_or_else(|| bad("playlist is unavailable"))?
        .to_string();
    let rows = index.source_rows_unlocked(&tree, &source);
    let ids = rows
        .iter()
        .filter_map(|&i| index.ids.get(i as usize).map(ToString::to_string))
        .collect();
    Ok((id, tree.name(at).to_owned(), ids))
}

type PlaylistOrder = (String, String, Vec<String>);

pub(crate) fn read_order(
    library: &OpenLibrary,
    stems: &Stems,
    given: &str,
) -> Result<(PlaylistOrder, Option<Value>), ServiceError> {
    library.steady(|| {
        let list = playlist(library, given, false)?;
        let from = origin(stems, &list.0)?;
        Ok((list, from))
    })
}

pub(crate) fn view(
    stems: &Stems,
    request: &Request,
    read_order: impl FnOnce(&str) -> Result<(PlaylistOrder, Option<Value>), ServiceError>,
    lookup: &dyn Fn(&Build) -> Result<Vec<super::PoolTrack>, ServiceError>,
) -> Result<Value, ServiceError> {
    let keep = request.command == commands::SETPLANS_FROM_PLAYLIST;
    let args: FromPlaylist = if keep {
        facts::arguments(request)?
    } else {
        let read: ReadPlaylist = facts::arguments(request)?;
        FromPlaylist {
            playlist: read.playlist,
            name: None,
            recipe: None,
            recipe_file: None,
            description: None,
            source: facts::SourceArg {
                kind: facts::SourceKind::Tool,
                name: "set-view".into(),
            },
        }
    };
    let ((id, playlist_name, ids), from) = read_order(&args.playlist)?;
    let recipe_text = if keep {
        args.recipe.as_deref()
    } else {
        from.as_ref().and_then(|v| v["recipe"].as_str())
    };
    let mut recipe = match recipe_text.filter(|s| !s.is_empty()) {
        None => Recipe::draft(ids.len()),
        Some(text) => read_recipe(stems, text, !keep).map_err(|p| {
            ServiceError::new(
                codes::RECIPE_INVALID,
                p.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        })?,
    };
    if !keep {
        if let Some(pins) = from.as_ref().and_then(|origin| origin.get("draft_pins")) {
            recipe.pin = serde_json::from_value(pins.clone())
                .map_err(|e| bad(format!("Invalid saved pins: {e}")))?;
        }
    }
    let wanted = Build {
        dry_run: false,
        description: None,
        recipe: recipe_text.unwrap_or_default().into(),
        recipe_file: args.recipe_file,
        ids: ids.clone(),
        selection: None,
        source: args.source,
    };
    resolve_sections(&mut recipe, &wanted, lookup)?;
    let (found, _, _) = candidates(stems, &recipe, &lookup(&wanted)?)?;
    let by_id: std::collections::BTreeMap<_, _> = found.iter().map(|c| (&c.id, c)).collect();
    let ordered = ids
        .iter()
        .map(|id| {
            by_id
                .get(id)
                .map(|c| (*c).clone())
                .ok_or_else(|| bad(format!("track {id} disappeared")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let as_of = recipe.recency.as_ref().and_then(|r| {
        r.as_of
            .clone()
            .or_else(|| ordered.iter().filter_map(|c| c.added.clone()).max())
    });
    let scored = sequence::rescore(&recipe, &ordered, as_of);
    if !keep {
        return Ok(
            json!({"playlist":id,"name":playlist_name,"origin":from,"recipe":recipe_text,"criteria":recipe,"plan":scored}),
        );
    }
    let source = facts::source(&wanted.source)?;
    let name = args.name.unwrap_or(playlist_name);
    if name.trim().is_empty() {
        return Err(bad("give the Set plan a name"));
    }
    let kept = stems
        .sidecar()?
        .record_set_plan(&NewSetPlan {
            source: &source,
            description: args
                .description
                .as_deref()
                .unwrap_or(&format!("Start Set plan {name:?} from playlist {id}")),
            name: &name,
            recipe: &wanted.recipe,
            recipe_file: wanted.recipe_file.as_deref(),
            pool: &ids,
            plan: &json!(scored).to_string(),
            outcome: &format!("Draft of {} tracks in playlist order", ids.len()),
        })
        .map_err(|e| stems::sidecar_error(&e))?;
    stems.publish(
        events::SET_PLAN_BUILT,
        json!({"id":kept.id,"run":kept.run,"name":name,"tracks":ids.len(),"score":scored.score, "created_by_agent":wanted.source.kind == facts::SourceKind::Agent}),
    );
    Ok(json!(kept))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToPlaylist {
    id: i64,
    expected_run: Option<i64>,
    name: Option<String>,
    folder: Option<String>,
    replace: Option<String>,
    #[serde(default)]
    dry_run: bool,
}

fn difference(a: &[String], b: &[String]) -> Vec<String> {
    let mut counts = std::collections::BTreeMap::new();
    for id in b {
        *counts.entry(id).or_insert(0usize) += 1;
    }
    a.iter()
        .filter(|id| {
            let count = counts.entry(*id).or_default();
            if *count == 0 {
                true
            } else {
                *count -= 1;
                false
            }
        })
        .cloned()
        .collect()
}

pub(crate) fn save(
    library: &OpenLibrary,
    stems: &Stems,
    request: &Request,
) -> Result<(Value, Option<crate::protocol::LibraryChanged>), ServiceError> {
    let args: ToPlaylist = facts::arguments(request)?;
    if args.replace.is_some() && (args.folder.is_some() || args.name.is_some()) {
        return Err(bad("--replace keeps the existing playlist name and folder"));
    }
    let kept = changes::find(stems, args.id)?;
    if args.expected_run.is_some_and(|run| run != kept.run) {
        return Err(bad(
            "The Set plan changed since the preview. Read it again.",
        ));
    }
    let tracks: Vec<String> = kept.plan["tracks"]
        .as_array()
        .ok_or_else(|| bad("no draft order"))?
        .iter()
        .map(|t| {
            t["id"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| bad("draft track has no id"))
        })
        .collect::<Result<_, _>>()?;
    let replacing = args
        .replace
        .as_deref()
        .map(|p| playlist(library, p, true))
        .transpose()?;
    let (replace, name, previous) = match replacing {
        Some((id, name, old)) => (Some(id), name, old),
        None => (
            None,
            args.name.unwrap_or_else(|| kept.name.clone()),
            Vec::new(),
        ),
    };
    if name.trim().is_empty() {
        return Err(bad("give the playlist a name"));
    }
    let parent = if let Some(folder) = args.folder.as_deref().filter(|f| *f != "root") {
        let index = library.index()?;
        let TrackSource::PlaylistFolder(at) = crate::tracks::playlist_source(&index, folder)?
        else {
            return Err(bad("choose a playlist folder"));
        };
        let tree = index.playlists();
        tree.ids
            .get(at)
            .ok_or_else(|| bad("folder unavailable"))?
            .to_string()
    } else {
        "root".into()
    };
    let affected = previous
        .iter()
        .chain(&tracks)
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    crate::mcp_guard::ceiling(affected)?;
    let mut result = json!({"id":args.id,"draft_run":kept.run,"affected_count":affected,"playlist":replace,"name":name,"tracks":tracks.len(),"dry_run":args.dry_run,
        "leaves":difference(&previous,&tracks),"joins":difference(&tracks,&previous)});
    if replace.is_some() {
        let mut positions =
            std::collections::BTreeMap::<&str, std::collections::VecDeque<usize>>::new();
        for (i, track) in previous.iter().enumerate() {
            positions.entry(track).or_default().push_back(i + 1);
        }
        let mut examples = Vec::new();
        let mut count = 0;
        for (to, id) in (1..).zip(&tracks) {
            if let Some(from) = positions
                .get_mut(id.as_str())
                .and_then(std::collections::VecDeque::pop_front)
                .filter(|&from| from != to)
            {
                count += 1;
                if examples.len() < 5 {
                    examples.push(json!({"id":id,"from":from,"to":to}));
                }
            }
        }
        result["moves"] = json!({"count":count,"examples":examples});
        result["message"] = json!(format!(
            "{count} retained {} {} position.",
            if count == 1 { "entry" } else { "entries" },
            if args.dry_run {
                "would change"
            } else {
                "changed"
            }
        ));
    }
    if args.dry_run {
        let index = library.index()?;
        if let Some(id) = tracks.iter().find(|id| index.row_of(id).is_none()) {
            return Err(ServiceError::new(
                service_codes::TRACK_NOT_FOUND,
                format!("track {id} is missing from the Library"),
            ));
        }
        return Ok((result, None));
    }
    let mut draft_origin =
        json!({"id":kept.id,"name":kept.name,"recipe":kept.recipe,"run":kept.run});
    if let Some(pins) = kept.plan.get("draft_pins") {
        draft_origin["draft_pins"] = pins.clone();
    }
    let (id, changed) = library.recorded_edit(
        Touched::Playlists,
        "Save Set plan as playlist",
        move |writer| {
            let previous_origin = replace
                .as_deref()
                .map(|p| origin(stems, p))
                .transpose()
                .map_err(|e| rbl_db::DbError::WriteRefused(e.to_string()))?
                .flatten()
                .unwrap_or(Value::Null);
            let edit = plan_playlist::save(
                writer,
                plan_playlist::Save {
                    replace: replace.as_deref(),
                    name: &name,
                    parent: &parent,
                    tracks: &tracks,
                    previous_origin,
                    origin: draft_origin,
                },
            )?;
            Ok((edit.playlist.clone(), LibraryEdit::PlanPlaylist(edit)))
        },
    )?;
    result["playlist"] = json!(id);
    Ok((result, Some(changed)))
}
