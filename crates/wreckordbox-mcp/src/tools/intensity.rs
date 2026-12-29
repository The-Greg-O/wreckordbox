//! Intensity for an agent: measuring a bounded batch at a time with the
//! progress in the answer, and reading one track's Intensity in a few
//! numbers instead of every curve.
use super::{boolean, integer, text, texts, Builder, Effect, Who};
use serde_json::{json, Map, Value};
use wreckordbox_service::{Client, ServiceError};

/// The most tracks one call measures when it does not say.
const DEFAULT_BATCH: u64 = 20;
/// The most tracks one call may measure: a call answers when its batch is
/// done, and a track takes seconds.
const MOST_BATCH: u64 = 50;

pub(super) fn register(b: &mut Builder) {
    b.add(
        "change_intensity_measure",
        "intensity.measure",
        Effect::Sidecar,
        Who::Starts,
        "Measures the Intensity of tracks named by `ids`, or of a playlist's tracks, a bounded batch \
         at a time, and keeps each as a Measurement in the Sidecar; the Library is not changed \
         (`wreckordbox intensity measure`). A track already measured by the method version in use \
         is not measured again. The answer says how far it got: `total`, `already_measured`, \
         `measured`, `reused`, `failed`, `remaining` and `done`. While `done` is false, call again \
         with the same arguments and the `next` it gives, until `remaining` is 0. One measuring \
         runs at a time (`intensity_busy`: wait and call again). The Run is yours; the \
         Measurements are the measuring tool's.",
        vec![
            ("ids", texts("Tracks by identifier.")),
            ("playlist", text("Every track of this playlist, by name or identifier.")),
            (
                "max",
                json!({"type": "integer", "minimum": 1, "maximum": MOST_BATCH,
                    "description": "The most tracks to measure in this call (default 20, at most 50)."}),
            ),
            (
                "skip",
                integer("Tracks still needing a measurement to pass over: the tracks that failed in earlier calls. Take it from `next`."),
            ),
            (
                "force",
                boolean("Measure again even where a current Measurement exists (for a track whose audio file changed)."),
            ),
        ],
        vec![],
        json!({}),
    );
}

fn bad(message: impl Into<String>) -> ServiceError {
    ServiceError::new("bad_request", message)
}

/// The identifiers the call is about, in the order asked: `ids`, then the
/// playlist's tracks, each once.
pub(super) fn asked(args: &Map<String, Value>, client: &mut Client) -> Result<Vec<String>, ServiceError> {
    let mut ids: Vec<String> = args
        .get("ids")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect();
    if let Some(playlist) = args.get("playlist").and_then(Value::as_str) {
        let mut offset = 0_u64;
        loop {
            let page: Value = client.call(
                "tracks.query",
                json!({"playlist": playlist, "limit": 500, "offset": offset}),
            )?;
            ids.extend(
                page["tracks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|track| track["id"].as_str().map(str::to_owned)),
            );
            match page["next_offset"].as_u64() {
                Some(next) => offset = next,
                None => break,
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    Ok(ids)
}

/// One bounded batch of a measuring, and how far the whole of it has got.
pub(crate) fn measure(
    client: &mut Client,
    args: &Map<String, Value>,
) -> Result<Value, ServiceError> {
    let max = args
        .get("max")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_BATCH);
    if max == 0 || max > MOST_BATCH {
        return Err(bad(format!("max must be 1..{MOST_BATCH}")));
    }
    let skip = args.get("skip").and_then(Value::as_u64).unwrap_or(0);
    let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
    let ids = asked(args, client)?;
    if ids.is_empty() {
        return Err(bad(
            "name the tracks to measure: `ids`, or a `playlist` that has tracks",
        ));
    }
    // What is stored, without reading any audio: which tracks still need
    // a measurement by the method version in use.
    let listed: Value = client.call("intensity.list", json!({"tracks": ids}))?;
    let version = listed["method_version"].clone();
    let current: std::collections::BTreeSet<&str> = listed["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["intensity"].is_number() && row["method_version"] == version)
        .filter_map(|row| row["id"].as_str())
        .collect();
    let need: Vec<&String> = ids
        .iter()
        .filter(|id| force || !current.contains(id.as_str()))
        .collect();
    let to = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    let batch: Vec<&String> = need.iter().skip(to(skip)).take(to(max)).copied().collect();
    let remaining = need
        .len()
        .saturating_sub(to(skip))
        .saturating_sub(batch.len());
    let mut answer = json!({
        "total": ids.len(),
        "already_measured": ids.len() - need.len(),
        "measured": 0, "reused": 0, "failed": 0,
        "skipped": to(skip).min(need.len()),
        "remaining": remaining,
        "done": remaining == 0,
        "method_version": version,
        "run": null,
        "tracks": [],
    });
    if batch.is_empty() {
        return Ok(answer);
    }
    let mut asked = json!({"ids": batch, "force": force});
    if let Some(source) = args.get("source") {
        asked["source"] = source.clone();
    }
    let measured: Value = client.call("intensity.measure", asked)?;
    for key in ["measured", "reused", "failed", "run"] {
        answer[key] = measured[key].clone();
    }
    if measured["cancelled"] == true {
        answer["cancelled"] = json!(true);
    }
    answer["tracks"] = json!(measured["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|track| {
            let mut row = json!({
                "id": track["track"]["id"],
                "title": track["track"]["title"],
                "status": track["status"],
                "intensity": track["summary"]["intensity"],
            });
            if !track["error"].is_null() {
                row["error"] = track["error"]["message"].clone();
            }
            row
        })
        .collect::<Vec<_>>());
    // A track that failed still needs a measurement: the next call passes
    // over it instead of trying it for ever.
    let failed = measured["failed"].as_u64().unwrap_or(0);
    let cancelled = measured["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|track| track["status"] == "cancelled")
        .count();
    let left = remaining + cancelled;
    answer["remaining"] = json!(left);
    answer["done"] = json!(left == 0);
    if left > 0 {
        answer["next"] = json!({"skip": skip + failed});
    }
    Ok(answer)
}

/// `intensity.show` in a few numbers: the track at its hardest
/// (`intensity`), its `mean` and `low`, the method `version`, and whether
/// it stands. The curves are answered only when asked for.
pub(crate) fn compact(shown: &mut Value) {
    let stored = shown["intensity"].take();
    let value = &stored["value"];
    let summary = &value["summary"];
    let mut out = json!({
        "track": shown["track"],
        "measured": !stored.is_null(),
        "intensity": summary["intensity"],
        "mean": summary["mean"],
        "low": summary["low"],
        "version": value["method"]["version"],
        "method_version": shown["method_version"],
        "needs_remeasure": shown["needs_remeasure"],
        "audio": shown["audio"],
    });
    if !stored.is_null() {
        out["tempo_bpm"] = summary["tempo_bpm"].clone();
        out["loudness_integrated_lufs"] = summary["loudness_integrated_lufs"].clone();
        out["fact_id"] = stored["fact_id"].clone();
        out["recorded_at"] = stored["recorded_at"].clone();
        out["points"] = json!(value["curve"]["intensity"].as_array().map(Vec::len));
        out["bars"] = json!(value["bars"]["intensity"].as_array().map(Vec::len));
    }
    if let Some(note) = shown.get("audio_note").filter(|note| !note.is_null()) {
        out["audio_note"] = note.clone();
    }
    out["previous"] = json!(shown["previous"].as_array().map_or(0, Vec::len));
    *shown = out;
}
