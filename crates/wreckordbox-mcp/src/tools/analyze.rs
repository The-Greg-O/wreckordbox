//! Analysis for an agent: which tracks need one, and analysing a bounded
//! batch of them at a time.
use super::{boolean, text, texts, Builder, Effect, Who};
use serde_json::{json, Value};

/// The most tracks one call analyses: it answers when all are done.
const MOST: usize = wreckordbox_service::track_analyze::MAX_TRACKS;

/// The choices both tools take instead of the window's own settings.
fn choices() -> Vec<(&'static str, Value)> {
    let bpm =
        |what: &str| json!({"type": "number", "minimum": 40, "maximum": 300, "description": what});
    vec![
        (
            "again",
            boolean("Also analyse tracks that are analysed already, replacing their beat grid with any correction the DJ made to it. Only when the DJ asked for that; a locked track is never analysed."),
        ),
        ("min_bpm", bpm("The slowest tempo to look for, instead of the window's setting.")),
        ("max_bpm", bpm("The fastest tempo to look for, instead of the window's setting.")),
        (
            "detect_key",
            boolean("Find the key too, or keep the one each track has, instead of the window's setting."),
        ),
        (
            "first_beat_cue",
            boolean("Add a memory cue on the first beat unless one is there, instead of the window's setting."),
        ),
    ]
}

pub(super) fn register(b: &mut Builder) {
    let mut read = vec![
        ("tracks", texts("The tracks' identifiers.")),
        (
            "unanalysed",
            boolean("Every track in the Library not analysed yet, instead of `tracks`."),
        ),
    ];
    read.extend(choices());
    b.add(
        "read_analyze",
        "tracks.analyze",
        Effect::Read,
        Who::Nobody,
        "Which tracks an analysis would take, per track: `would_analyse`, `already_analysed`, `locked`, or \
         `failed` with a `code` and reason (its file is missing or its disk did not answer); and the \
         `settings` it would use, `settings_from` the window's Preferences or their defaults. Ask with \
         `unanalysed: true` for every track not analysed yet. Decodes nothing and writes nothing \
         (`wreckordbox tracks analyze --dry-run`).",
        read,
        vec![],
        json!({"dry_run": true}),
    );
    let mut change = vec![(
        "tracks",
        json!({"type": "array", "items": text("A track's identifier."), "minItems": 1, "maxItems": MOST,
            "description": format!("The tracks' identifiers, at most {MOST}: several seconds each, so give about ten at a time.")}),
    )];
    change.extend(choices());
    b.add(
        "change_analyze",
        "tracks.analyze",
        Effect::Library,
        Who::Request,
        "Analyses tracks as Track > Analyze Track in the window does: BPM, beat grid, key, length and \
         waveforms, and the file's cover for a track with no artwork. Per track: `analysed` with its `bpm` \
         and `key`, `already_analysed` (left alone without `again`), `locked`, or `failed` with a `code` and \
         reason; one that fails does not stop the others. `warnings` on a track say what is missing, such as \
         a beat grid when no steady tempo was found. The audio files are only read \
         (`wreckordbox tracks analyze`).",
        change,
        vec!["tracks"],
        json!({"dry_run": false}),
    );
}
