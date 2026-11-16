//! Fill missing Library sleeves from local audio tags, through one recorded edit.
use rbl_library::Touched;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::library::OpenLibrary;
use crate::protocol::{codes, LibraryChanged, ServiceError};

pub const TRACKS_ARTWORK_FILL: &str = "tracks.artwork.fill";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fill {
    #[serde(default)]
    ids: Vec<String>,
    #[serde(default = "yes")]
    dry_run: bool,
}
const fn yes() -> bool {
    true
}

pub(crate) fn answer(
    library: &OpenLibrary,
    args: &Value,
) -> Result<(Value, Option<LibraryChanged>), ServiceError> {
    let request: Fill = serde_json::from_value(args.clone())
        .map_err(|e| ServiceError::new(codes::BAD_REQUEST, e.to_string()))?;
    let tracks = library.with_db(|db| {
        let read = || -> Result<Vec<(String, String, String)>, rusqlite::Error> {
            let mut stmt = db.connection().prepare(
                "SELECT ID, COALESCE(FolderPath, ''), COALESCE(ImagePath, '') FROM djmdContent WHERE rb_local_deleted = 0 ORDER BY ID")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect();
            rows
        };
        read().map_err(|e| ServiceError::new(codes::LIBRARY_DAMAGED, e.to_string()))
    })?;
    for id in &request.ids {
        if !tracks.iter().any(|t| &t.0 == id) {
            return Err(ServiceError::new(
                codes::TRACK_NOT_FOUND,
                format!("track {id} is not in the Library"),
            ));
        }
    }
    let mut results = Vec::new();
    let mut pending = Vec::new();
    for (id, path, image) in tracks {
        if !request.ids.is_empty() && !request.ids.contains(&id) {
            continue;
        }
        let (outcome, reason) = if !image.is_empty() {
            ("kept", None)
        } else {
            match rbl_db::import::read_artwork(std::path::Path::new(&path)) {
                Ok(Some(_)) => {
                    pending.push(id.clone());
                    ("would_fill", None)
                }
                Ok(None) => ("no_cover", None),
                Err(e) => ("failed", Some(e.to_string())),
            }
        };
        results.push(json!({"id": id, "outcome": outcome, "reason": reason}));
    }
    if request.dry_run || pending.is_empty() {
        return Ok((
            json!({"dry_run": request.dry_run, "tracks": results, "filled": 0}),
            None,
        ));
    }
    crate::ledger::name_tracks(&pending);
    let operation = library.import_operation();
    let result = operation.run_many(
        json!({"operation": "artwork_fill"}), pending.len(),
        || library.edit(Touched::Tracks, |writer| {
            let mut records = Vec::new();
            // Re-check ImagePath inside the single edit gate: an earlier dry run
            // or another client must never authorise replacing a custom sleeve.
            for id in &pending {
                let (outcome, reason) = match writer.import_artwork(id) {
                    Ok(true) => ("filled", None),
                    Ok(false) => ("kept_or_no_cover", None),
                    Err(e) => ("failed", Some(e.to_string())),
                };
                records.push(json!({"operation": "artwork_fill", "id": id, "outcome": outcome, "reason": reason}));
            }
            Ok(records)
        }),
        |(records, _)| records.clone(),
    );
    let warning = operation.finish();
    let (records, changed) = result?;
    for record in records {
        if let Some(row) = results.iter_mut().find(|row| row["id"] == record["id"]) {
            *row = record;
        }
    }
    let filled = results.iter().filter(|r| r["outcome"] == "filled").count();
    Ok((
        json!({"dry_run": false, "tracks": results, "filled": filled, "generation": changed.generation,
        "recording_warning": warning}),
        Some(changed),
    ))
}
