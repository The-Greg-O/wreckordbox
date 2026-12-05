//! Sound profiles for an agent: the tracks that sound like one, one
//! track's profile in a few numbers, and measuring a bounded batch at a
//! time with the progress in the answer.
//!
//! The model runs in this process, as it does in `wreckordbox sound
//! measure`: the Library service prepares, records and compares, and
//! never loads or fetches a model (ADR 0010).
use super::{boolean, integer, number, text, texts, Builder, Effect, Who, TRACK_ID, WAIT_MS};
use serde_json::{json, Map, Value};
use wreckordbox_service::facts::SourceArg;
use wreckordbox_service::{Client, ServiceError};
use wreckordbox_sound_model::measuring::{self, Wanted};

/// The most tracks one call measures when it does not say.
const DEFAULT_BATCH: u64 = 20;
/// The most tracks one call may measure: a call answers when its batch is
/// done, and a track takes seconds.
const MOST_BATCH: u64 = 50;

pub(super) fn register(b: &mut Builder) {
    b.read(
        "read_sound_similar",
        "sound.similar",
        "The tracks of the Library that sound most like one track, most alike first \
         (`wreckordbox sound similar`): each with its `similarity` (the cosine between the two \
         Sound profiles; 1 is the same sound), its BPM and `bpm_difference_percent` from the \
         track's, its key and `key_compatible`, its Energy and its Intensity. Nothing is left out \
         unless a filter is given: the answer ranks, and the numbers beside each result are for \
         judging it. Similarity is how the audio sounds to a model, not whether two tracks mix: \
         read the BPM and key beside it. Only tracks with a current Sound profile by the same \
         model are compared (`unmeasured` and `not_comparable` count the rest); a track with \
         none is refused with `sound_not_measured`: measure it with `change_sound_measure`.",
        vec![
            ("id", text(TRACK_ID)),
            ("limit", integer("How many results (default 10).")),
            (
                "bpm_within",
                number("Only tracks whose BPM is within this many percent of the track's."),
            ),
            (
                "key_compatible",
                boolean("Only tracks in a compatible key: the same place on the Camelot wheel, one step either way, or the relative major or minor."),
            ),
            (
                "exclude_artist",
                boolean("Leave out tracks that share an artist with the track."),
            ),
            (
                "window_seconds",
                number("Compare one window of the track instead of the whole of it: the ten seconds holding this time, in seconds from the start. Every other track is ranked by its window most like it, and `window_start_seconds` says where that is."),
            ),
        ],
        vec!["id"],
    );
    b.read(
        "read_sound",
        "sound.show",
        "The Sound profile the Sidecar holds for one track, in a few facts (`wreckordbox sound \
         show`): the `model` that made it, its `method_version`, how many `windows` of \
         `window_seconds` it has, and whether it stands; `sound_profile` is null when the track \
         has none. `audio` says whether it was compared with the audio file: `unchecked` means as \
         last recorded, not confirmed. `needs_remeasure` means it is of an older method version \
         or another model and is not compared with current ones. With `vectors: true` the answer \
         also holds the profile as stored (the track's mean vector and every window's, 32-bit \
         floats in base64; about 80 KB a track): ask only to compute with them.",
        vec![
            ("id", text(TRACK_ID)),
            ("wait_ms", integer(WAIT_MS)),
            (
                "vectors",
                boolean("The stored vectors as well, not only the few facts."),
            ),
        ],
        vec!["id"],
    );
    b.add(
        "change_sound_measure",
        "sound.record",
        Effect::Sidecar,
        Who::Starts,
        "Measures the Sound profile of tracks named by `ids`, of a playlist's tracks, or (`all: \
         true`) of every track of the Library, a bounded batch at a time, and keeps each as a \
         Measurement in the Sidecar; the Library is not changed (`wreckordbox sound measure`). A \
         track that has a current Sound profile is not measured again. The answer says how far it \
         got: `total`, `already_measured`, `measured`, `failed`, `remaining` and `done`. While \
         `done` is false, call again with the same arguments and the `next` it gives, until \
         `remaining` is 0. The model runs in this server, about a second or a few a track. Its \
         file (about 280 MB) is not part of wreckordbox: the first call fetches it from the \
         address the DJ configured and checks its SHA-256 (`notes` says what was fetched); with \
         no address configured the call is refused with `sound_model_unavailable`, which is for \
         the DJ to settle. The Run is yours; the Measurements are the measuring tool's.",
        vec![
            ("ids", texts("Tracks by identifier.")),
            ("playlist", text("Every track of this playlist, by name or identifier.")),
            (
                "all",
                boolean("Every track of the Library that has no current Sound profile."),
            ),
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
                boolean("Measure again even where a current Measurement exists (for a track whose audio file changed since it was measured)."),
            ),
        ],
        vec![],
        json!({}),
    );
}

fn bad(message: impl Into<String>) -> ServiceError {
    ServiceError::new("bad_request", message)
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
    let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
    let ids = super::intensity::asked(args, client)?;
    if ids.is_empty() && !all {
        return Err(bad(
            "name the tracks to measure: `ids`, a `playlist` that has tracks, or `all: true`",
        ));
    }
    if all && !ids.is_empty() {
        return Err(bad("`all` goes with neither `ids` nor `playlist`"));
    }
    let source: Option<SourceArg> = match args.get("source") {
        Some(source) => {
            Some(serde_json::from_value(source.clone()).map_err(|e| bad(format!("source: {e}")))?)
        }
        None => None,
    };
    // What is stored, without reading any audio: which tracks have no
    // Sound profile that stands.
    let listed: Value = client.call("sound.list", json!({"tracks": ids}))?;
    let rows: Vec<&Value> = listed["tracks"].as_array().into_iter().flatten().collect();
    let total = rows.len();
    let need: Vec<String> = rows
        .iter()
        .filter(|row| force || row["state"] != "measured")
        .filter_map(|row| row["id"].as_str().map(str::to_owned))
        .collect();
    let to = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    let batch: Vec<String> = need.iter().skip(to(skip)).take(to(max)).cloned().collect();
    let remaining = need
        .len()
        .saturating_sub(to(skip))
        .saturating_sub(batch.len());
    let mut answer = json!({
        "total": total,
        "already_measured": total - need.len(),
        "measured": 0, "failed": 0,
        "skipped": to(skip).min(need.len()),
        "remaining": remaining,
        "done": remaining == 0,
        "method_version": listed["method_version"],
        "run": null,
        "tracks": [],
    });
    if batch.is_empty() {
        return Ok(answer);
    }
    let mut notes: Vec<String> = Vec::new();
    let mut embedder = measuring::embedder(&mut |line| notes.push(line.to_owned()))?;
    let wanted = Wanted {
        ids: batch,
        force,
        source,
    };
    let measured = measuring::measure(client, &mut embedder, &wanted, &mut |_| {})?;
    answer["model"] = json!(measured.model);
    answer["measured"] = json!(measured.measured);
    // A track measured by another client since the list was read.
    answer["already_measured"] = json!(total - need.len() + measured.current);
    answer["failed"] = json!(measured.failed);
    answer["run"] = json!(measured.run);
    answer["tracks"] = json!(measured
        .tracks
        .iter()
        .map(|track| {
            let mut row = json!({
                "id": track.track.id,
                "title": track.track.title,
                "status": track.status.name(),
                "windows": track.windows,
            });
            if let Some(error) = &track.error {
                row["error"] = json!(error.message);
            }
            row
        })
        .collect::<Vec<_>>());
    if !notes.is_empty() {
        answer["notes"] = json!(notes);
    }
    // A track that failed still needs a measurement: the next call passes
    // over it instead of trying it for ever.
    if remaining > 0 {
        answer["next"] = json!({"skip": skip + measured.failed as u64});
    }
    Ok(answer)
}
