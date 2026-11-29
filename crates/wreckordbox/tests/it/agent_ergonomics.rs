//! Agent ergonomics: compact selectable reads, Intake-aligned filters on
//! `tracks list`, bulk Intensity reads, and the propose-only switch.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use crate::common;
use crate::review::{fact, ok, policy};

use common::catalogue::catalogue;
use common::Sandbox;
use serde_json::json;

#[test]
fn tracks_show_selects_fields_in_json_and_text_and_validates_names() {
    let library = catalogue();

    let single_json = library.sandbox.cli(&[
        "--json",
        "tracks",
        "show",
        "10003",
        "--fields",
        "id,title,energy,prep_colour",
    ]);
    assert!(single_json.status.success(), "{}", single_json.stderr);
    assert_eq!(
        single_json.json(),
        json!({
            "id": "10003",
            "title": "Midnight Drive",
            "energy": 4,
            "prep_colour": "Green",
        })
    );

    let single_text = library.sandbox.cli(&[
        "tracks",
        "show",
        "10003",
        "--fields",
        "id,title,energy,prep_colour",
    ]);
    assert!(single_text.status.success(), "{}", single_text.stderr);
    let lines: Vec<(&str, &str)> = single_text
        .stdout
        .lines()
        .map(|line| {
            let (name, value) = line.split_once("  ").expect(line);
            (name.trim(), value.trim())
        })
        .collect();
    assert_eq!(
        lines,
        [
            ("ID", "10003"),
            ("Title", "Midnight Drive"),
            ("Energy", "4"),
            ("Prep colour", "Green"),
        ]
    );

    let bad = library
        .sandbox
        .cli(&["--json", "tracks", "show", "10003", "--fields", "id,bogus"]);
    assert!(!bad.status.success());
    let err = bad.error_json();
    assert_eq!(err["error"]["code"], "bad_request");
    let msg = err["error"]["message"].as_str().unwrap();
    assert!(msg.contains("bogus"), "{msg}");
    assert!(msg.contains("prep_colour"), "lists valid fields: {msg}");
    assert!(msg.contains("energy"), "lists valid fields: {msg}");
}

#[test]
fn tracks_show_accepts_several_ids_with_and_without_fields() {
    let library = catalogue();

    let multi_json = library.sandbox.cli(&[
        "--json",
        "tracks",
        "show",
        "10003",
        "10020",
        "--fields",
        "id,title,energy",
    ]);
    assert!(multi_json.status.success(), "{}", multi_json.stderr);
    assert_eq!(
        multi_json.json(),
        json!({
            "tracks": [
                { "id": "10003", "title": "Midnight Drive", "energy": 4 },
                { "id": "10020", "title": "Track 020", "energy": null },
            ]
        })
    );

    let multi_full = library
        .sandbox
        .cli(&["--json", "tracks", "show", "10003", "10020"]);
    assert!(multi_full.status.success(), "{}", multi_full.stderr);
    let tracks = multi_full.json()["tracks"].as_array().unwrap().clone();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0]["id"], "10003");
    assert_eq!(tracks[0]["genre"], "Tech House");
    assert_eq!(tracks[1]["id"], "10020");

    let multi_text = library.sandbox.cli(&[
        "tracks",
        "show",
        "10003",
        "10020",
        "--fields",
        "id,title,energy",
    ]);
    assert!(multi_text.status.success(), "{}", multi_text.stderr);
    let lines: Vec<&str> = multi_text.stdout.lines().collect();
    assert_eq!(lines.len(), 3, "{}", multi_text.stdout);
    assert!(lines[0].starts_with("ID") && lines[0].contains("ENERGY"));
    assert!(lines[1].starts_with("10003") && lines[1].contains("Midnight Drive"));
    assert!(lines[2].starts_with("10020") && lines[2].ends_with('-'));
}

#[test]
fn tracks_list_selects_fields_in_json_and_text_and_validates_names() {
    let library = catalogue();

    let listed = library.sandbox.cli(&[
        "--json",
        "tracks",
        "list",
        "--filter",
        "Midnight Drive",
        "--fields",
        "id,title,energy,prep_colour,genre",
    ]);
    assert!(listed.status.success(), "{}", listed.stderr);
    assert_eq!(
        listed.json(),
        json!({
            "total": 1,
            "tracks": [{
                "id": "10003",
                "title": "Midnight Drive",
                "energy": 4,
                "prep_colour": "Green",
                "genre": "Tech House",
            }]
        })
    );

    let table = library.sandbox.cli(&[
        "tracks",
        "list",
        "--filter",
        "Midnight Drive",
        "--fields",
        "id,title,energy,prep_colour",
    ]);
    assert!(table.status.success(), "{}", table.stderr);
    let lines: Vec<&str> = table.stdout.lines().collect();
    assert_eq!(lines.len(), 2, "{}", table.stdout);
    assert!(lines[0].contains("PREP COLOUR"), "{}", lines[0]);
    assert!(lines[1].contains("Green"), "{}", lines[1]);

    let bad = library
        .sandbox
        .cli(&["--json", "tracks", "list", "--fields", "nope"]);
    assert!(!bad.status.success());
    let err = bad.error_json();
    assert_eq!(err["error"]["code"], "bad_request");
    assert!(err["error"]["message"]
        .as_str()
        .unwrap()
        .contains("prep_colour"));
}

#[test]
fn review_waiting_has_compact_text_and_compact_json_while_preserving_default_json() {
    let s = Sandbox::new();
    s.dj_prep_colours();
    policy(&s, "[energy]\napply = 0.8\n");
    let low = fact(&s, "10001", "energy", "4", "agent:tagger", "0.6");

    // Default JSON keeps full structure (runs, row_tokens, library_protected, reason, threshold).
    let full = ok(&s, &["review", "waiting"]);
    assert!(full.get("runs").is_some(), "{full}");
    assert!(full.get("row_tokens").is_some(), "{full}");
    assert!(full.get("library_protected").is_some(), "{full}");
    assert_eq!(full["waiting"][0]["reason"], "below_confidence");
    assert_eq!(full["waiting"][0]["threshold"], 0.8);

    // Compact JSON drops runs, row_tokens, library_protected, reason, threshold.
    let compact = ok(&s, &["review", "waiting", "--compact"]);
    assert_eq!(compact["count"], 1, "{compact}");
    assert_eq!(compact["token"], full["token"]);
    assert!(compact.get("runs").is_none(), "{compact}");
    assert!(compact.get("row_tokens").is_none(), "{compact}");
    assert!(compact.get("library_protected").is_none(), "{compact}");
    let row = &compact["waiting"][0];
    assert_eq!(row["fact"], low);
    assert_eq!(row["track"], "10001");
    assert_eq!(row["field"], "energy");
    assert_eq!(row["before"], json!(null));
    assert_eq!(row["after"], 4);
    assert_eq!(row["source"], "agent:tagger");
    assert_eq!(row["confidence"], 0.6);
    assert!(row.get("reason").is_none(), "{row}");
    assert!(row.get("threshold").is_none(), "{row}");

    // `--compact` without `--json` is refused.
    let bad = s.cli(&["review", "waiting", "--compact"]);
    assert!(!bad.status.success());
    assert!(
        bad.stderr.contains("--compact requires --json"),
        "{}",
        bad.stderr
    );

    // Default text output has one compact line per waiting Fact with all required fields.
    let text = s.cli(&["review", "waiting"]);
    assert!(text.status.success(), "{}", text.stderr);
    let fact_line = text
        .stdout
        .lines()
        .find(|line| line.contains(&format!("Fact {low}:")))
        .expect(&text.stdout);
    for expected in [
        "10001",
        "Track 001",
        "energy",
        "none → 4",
        "agent:tagger",
        "0.6",
    ] {
        assert!(
            fact_line.contains(expected),
            "missing {expected:?} in {fact_line:?}"
        );
    }
}

#[test]
fn tracks_list_missing_and_unrated_filters_match_intake_needs() {
    use common::Details;
    use rbl_db::fixture::{self, Shape};

    let sandbox = Sandbox::with_shape(Shape {
        tracks: 4,
        ..Shape::default()
    });
    sandbox.dj_prep_colours();
    // 10000: untouched (missing energy, prep-colour, tags, hot-cues, grid).
    // 10001: fully prepared except no prep-colour.
    sandbox.describe_track(1, "Prepared No Colour", "Artist A", "8A", 4);
    sandbox.detail_track(
        1,
        &Details {
            my_tags: &[fixture::MY_TAG_PEAK],
            ..Details::default()
        },
    );
    sandbox.edit(|writer| {
        let ready = fixture::track_id(1);
        writer.add_cue(&ready, 1, 12_000).unwrap();
        writer.set_analysis_lock(&ready, true).unwrap();
    });
    // 10002: rated + coloured, missing tags/hot-cues/grid.
    sandbox.describe_track(2, "Rated And Coloured", "Artist B", "9A", 3);
    sandbox.detail_track(
        2,
        &Details {
            colour_id: Some(5),
            ..Details::default()
        },
    );
    // 10003: coloured only (unrated).
    sandbox.detail_track(
        3,
        &Details {
            colour_id: Some(2),
            ..Details::default()
        },
    );

    let ids = |args: &[&str]| -> Vec<String> {
        let out = ok(&sandbox, args);
        out["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap().to_owned())
            .collect()
    };

    assert_eq!(ids(&["tracks", "list", "--unrated"]), ["10000", "10003"]);
    assert_eq!(
        ids(&["tracks", "list", "--missing", "energy"]),
        ["10000", "10003"]
    );
    assert_eq!(
        ids(&["tracks", "list", "--missing", "prep-colour"]),
        ["10000", "10001"]
    );
    assert_eq!(
        ids(&["tracks", "list", "--missing", "tags"]),
        ["10000", "10002", "10003"]
    );
    assert_eq!(
        ids(&["tracks", "list", "--missing", "hot-cues"]),
        ["10000", "10002", "10003"]
    );
    assert_eq!(
        ids(&["tracks", "list", "--missing", "grid"]),
        ["10000", "10002", "10003"]
    );
    // Multiple values in `--missing` match tracks missing ANY of them.
    assert_eq!(
        ids(&["tracks", "list", "--missing", "energy,prep-colour"]),
        ["10000", "10001", "10003"]
    );
    // Combined with `--fields` and `--filter`.
    let narrowed = ok(
        &sandbox,
        &[
            "tracks",
            "list",
            "--missing",
            "prep-colour",
            "--filter",
            "Prepared",
            "--fields",
            "id,title,energy,prep_colour",
        ],
    );
    assert_eq!(
        narrowed,
        json!({
            "total": 1,
            "tracks": [{
                "id": "10001",
                "title": "Prepared No Colour",
                "energy": 4,
                "prep_colour": null,
            }]
        })
    );

    // Unknown `--missing` name is rejected with the valid list.
    let bad = sandbox.cli(&["--json", "tracks", "list", "--missing", "mood"]);
    assert!(!bad.status.success());
    let err = bad.error_json();
    assert_eq!(err["error"]["code"], "bad_request");
    let msg = err["error"]["message"].as_str().unwrap();
    assert!(msg.contains("mood"), "{msg}");
    assert!(msg.contains("prep-colour"), "{msg}");
    assert!(msg.contains("hot-cues"), "{msg}");
}

#[test]
fn intensity_list_and_calibration_read_stored_facts_without_audio_and_never_mix_versions() {
    use rbl_db::fixture::Shape;
    use wreckordbox_sidecar::{Fingerprint, Kind, NewFact, Sidecar, Source, SourceKind};

    let sandbox = Sandbox::with_shape(Shape {
        tracks: 7,
        ..Shape::default()
    });
    // Empty sidecar: neither command creates a Sidecar file.
    let empty = ok(&sandbox, &["intensity", "list"]);
    assert_eq!(empty["total"], 0);
    assert_eq!(empty["unmeasured"], 7);
    assert!(
        !sandbox.sidecar_dir().join("sidecar.db").exists(),
        "reading intensity list must not create a Sidecar"
    );
    ok(&sandbox, &["stop"]);

    // Rate tracks 0..=4 (10000..10004); leave 10005 unrated and 10006 rated but unmeasured.
    sandbox.describe_track(0, "Quiet Opener", "Artist A", "8A", 2);
    sandbox.describe_track(1, "Mid Groove", "Artist B", "8A", 3);
    sandbox.describe_track(2, "Driving", "Artist C", "9A", 3);
    sandbox.describe_track(3, "Peak Roller", "Artist D", "9A", 3);
    sandbox.describe_track(4, "V3 Track", "Artist E", "10A", 3);
    sandbox.describe_track(5, "Unrated Measured", "Artist F", "10A", 0);
    sandbox.describe_track(6, "Rated Unmeasured", "Artist G", "11A", 4);

    // Record stored Intensity Measurements directly in the Sidecar (no audio files exist at fixture paths!).
    let sidecar = Sidecar::open(&sandbox.sidecar_dir()).unwrap();
    let source = Source::new(SourceKind::Tool, "wreckordbox-intensity");
    let run = sidecar
        .begin_run(&source, "Test stored Intensity fixtures")
        .unwrap();
    let fp = Fingerprint::from_stored("blake3:0123456789abcdef0123456789abcdef".to_owned());
    let record_intensity = |track_id: &str, intensity: f64, version: u32| {
        sidecar
            .record(&NewFact {
                track_id,
                fingerprint: Some(&fp),
                kind: Kind::measurement("intensity"),
                value: json!({
                    "method": { "name": "wreckordbox-intensity", "version": version },
                    "summary": { "intensity": intensity, "low": 0.1, "high": 0.9 }
                }),
                source: &source,
                confidence: 1.0,
                run,
            })
            .unwrap();
    };
    record_intensity("10000", 0.30, 2);
    record_intensity("10001", 0.40, 2);
    record_intensity("10002", 0.50, 2);
    record_intensity("10003", 0.80, 2);
    // Version 3 measurement on a rated Energy=3 track — must NOT mix into v2 calibration!
    record_intensity("10004", 0.99, 3);
    // Version 2 measurement on an unrated track.
    record_intensity("10005", 0.65, 2);
    sidecar.finish_run(run, "done").unwrap();
    drop(sidecar);

    // `intensity list` returns all 6 measured tracks, reporting 1 unmeasured.
    let all = ok(&sandbox, &["intensity", "list"]);
    assert_eq!(all["total"], 6, "{all}");
    assert_eq!(all["unmeasured"], 1, "{all}");
    assert_eq!(all["tracks"][0]["id"], "10000");
    assert_eq!(all["tracks"][0]["energy"], 2);
    assert_eq!(all["tracks"][0]["intensity"], 0.3);
    assert_eq!(all["tracks"][0]["method_version"], 2);
    assert_eq!(all["tracks"][4]["id"], "10004");
    assert_eq!(all["tracks"][4]["method_version"], 3);
    assert_eq!(all["tracks"][5]["id"], "10005");
    assert_eq!(all["tracks"][5]["energy"], json!(null));

    // `--rated` excludes 10005; `--limit 2` caps rows while preserving `total`.
    let rated = ok(&sandbox, &["intensity", "list", "--rated", "--limit", "2"]);
    assert_eq!(rated["total"], 5, "{rated}");
    assert_eq!(rated["unmeasured"], 1, "{rated}");
    assert_eq!(rated["tracks"].as_array().unwrap().len(), 2);

    // `--track` lists exact tracks including unmeasured (intensity: null).
    let picked = ok(
        &sandbox,
        &["intensity", "list", "--track", "10006", "--track", "10000"],
    );
    assert_eq!(picked["total"], 2);
    assert_eq!(picked["unmeasured"], 1);
    assert_eq!(picked["tracks"][0]["id"], "10006");
    assert_eq!(picked["tracks"][0]["intensity"], json!(null));
    assert_eq!(picked["tracks"][0]["method_version"], json!(null));
    assert_eq!(picked["tracks"][1]["id"], "10000");
    assert_eq!(picked["tracks"][1]["intensity"], 0.3);

    // The list says which version this build measures with, and how many
    // rows hold another version's value.
    assert_eq!(all["method_version"], 3, "{all}");
    assert_eq!(all["waiting_remeasure"], 5, "{all}");

    // `intensity calibration` defaults to the current method version (3)
    // and leaves version 2 out.
    let cal_now = ok(&sandbox, &["intensity", "calibration"]);
    assert_eq!(cal_now["method_version"], 3, "{cal_now}");
    assert_eq!(cal_now["total"], 1, "{cal_now}");
    assert_eq!(cal_now["skipped_other_versions"], 4, "{cal_now}");
    assert_eq!(cal_now["other_versions"], json!([2]));

    // Asked for version 2, it calibrates over version 2 only.
    let cal = ok(
        &sandbox,
        &["intensity", "calibration", "--method-version", "2"],
    );
    assert_eq!(cal["method_version"], 2, "{cal}");
    assert_eq!(cal["total"], 4, "{cal}");
    assert_eq!(cal["skipped_other_versions"], 1, "{cal}");
    assert_eq!(cal["other_versions"], json!([3]));
    let levels = cal["levels"].as_array().unwrap();
    assert_eq!(levels.len(), 5);
    assert_eq!(
        levels[0],
        json!({ "energy": 1, "count": 0, "q1": null, "median": null, "q3": null })
    );
    assert_eq!(
        levels[1],
        json!({ "energy": 2, "count": 1, "q1": 0.3, "median": 0.3, "q3": 0.3 })
    );
    // Energy 3 has [0.40, 0.50, 0.80]: Q1 = 0.45, median = 0.50, Q3 = 0.65.
    assert_eq!(
        levels[2],
        json!({ "energy": 3, "count": 3, "q1": 0.45, "median": 0.5, "q3": 0.65 })
    );
    assert_eq!(levels[3]["count"], 0);
    assert_eq!(levels[4]["count"], 0);

    // Explicit `--method-version 3` calibrates over v3 only.
    let cal_v3 = ok(
        &sandbox,
        &["intensity", "calibration", "--method-version", "3"],
    );
    assert_eq!(cal_v3["method_version"], 3, "{cal_v3}");
    assert_eq!(cal_v3["total"], 1);
    assert_eq!(cal_v3["skipped_other_versions"], 4);
    assert_eq!(cal_v3["other_versions"], json!([2]));
    assert_eq!(cal_v3["levels"][2]["median"], 0.99);

    // Text output renders clean tables.
    let list_text = sandbox.cli(&["intensity", "list", "--rated"]);
    assert!(list_text.status.success(), "{}", list_text.stderr);
    assert!(list_text.stdout.contains("INTENSITY") && list_text.stdout.contains("0.300"));
    assert!(
        list_text
            .stdout
            .contains("4 of 5 are waiting to be measured again"),
        "{}",
        list_text.stdout
    );
    let cal_text = sandbox.cli(&["intensity", "calibration", "--method-version", "2"]);
    assert!(cal_text.status.success(), "{}", cal_text.stderr);
    assert!(cal_text.stdout.contains("MEDIAN") && cal_text.stdout.contains("0.500"));
    assert!(cal_text.stdout.contains("Skipped 1 rated track"));
}

#[test]
fn assistants_propose_only_refuses_agent_library_edits_while_allowing_sidecar_and_dj_and_tools() {
    use crate::review::refused;
    use std::time::Duration;

    let sandbox = Sandbox::new();
    sandbox.dj_prep_colours();

    // Default is off.
    let initial = ok(&sandbox, &["assistants", "propose-only"]);
    assert_eq!(initial["propose_only"], false, "{initial}");

    // Subscribe a second client to verify `propose_only_changed` event delivery.
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();

    // Turn it on.
    let turned_on = ok(&sandbox, &["assistants", "propose-only", "on"]);
    assert_eq!(turned_on["propose_only"], true, "{turned_on}");
    assert_eq!(turned_on["previous"], false, "{turned_on}");
    assert!(
        sandbox
            .state_dir()
            .join(wreckordbox_service::propose_only::FILE)
            .is_file(),
        "state file kept under state_dir beside Library Protection"
    );

    let event = watcher
        .next_event(Duration::from_secs(5))
        .unwrap()
        .expect("propose_only_changed event");
    assert_eq!(event.event, "propose_only_changed");
    assert_eq!(event.data["propose_only"], true);
    assert_eq!(event.data["revision"], turned_on["revision"]);

    // State persists across a service restart.
    drop(watcher);
    ok(&sandbox, &["stop"]);
    let after_restart = ok(&sandbox, &["assistants", "propose-only"]);
    assert_eq!(after_restart["propose_only"], true, "{after_restart}");

    // Start an agent Run (Sidecar write: allowed!).
    let agent_run = ok(
        &sandbox,
        &[
            "runs",
            "start",
            "--source",
            "agent:claude",
            "--description",
            "Propose Intake metadata",
        ],
    )["id"]
        .as_i64()
        .unwrap()
        .to_string();

    // Sidecar writes from agent:* are allowed: Facts and Decisions succeed.
    let fact_res = ok(
        &sandbox,
        &[
            "facts",
            "record",
            "10001",
            "energy",
            "4",
            "--run",
            &agent_run,
            "--confidence",
            "0.8",
        ],
    );
    assert_eq!(fact_res["facts"].as_array().unwrap().len(), 1);

    let decision = ok(
        &sandbox,
        &[
            "decisions",
            "create",
            "--type",
            "yes-no",
            "--question",
            "Peak time?",
            "--track",
            "10001",
            "--source",
            "agent:claude",
        ],
    );
    let decision_id = decision["id"].as_i64().unwrap().to_string();
    ok(
        &sandbox,
        &[
            "decisions",
            "answer",
            &decision_id,
            "yes",
            "--decider",
            "agent:claude",
            "--probability",
            "0.8",
        ],
    );

    // Every direct Library edit from agent:* (explicit --source OR via agent --run)
    // is refused with `propose_only` and tells the agent to record a Fact for Review.
    let check_refused = |args: &[&str]| {
        let err = refused(&sandbox, args);
        assert_eq!(err["code"], "propose_only", "{args:?}: {err}");
        let msg = err["message"].as_str().unwrap();
        assert!(
            msg.contains("Fact") && msg.contains("Review"),
            "{args:?}: message should direct to Facts/Review: {msg}"
        );
    };

    check_refused(&["tracks", "--source", "agent:claude", "rate", "10001", "4"]);
    check_refused(&["tracks", "--run", &agent_run, "rate", "10001", "4"]);
    check_refused(&[
        "intake",
        "--source",
        "agent:claude",
        "colour",
        "10001",
        "Green",
    ]);
    check_refused(&[
        "mytags",
        "--source",
        "agent:claude",
        "assign",
        "700002",
        "10001",
    ]);
    check_refused(&[
        "playlists",
        "--source",
        "agent:claude",
        "create",
        "Agent Set",
        "10001",
    ]);
    check_refused(&[
        "intake",
        "--source",
        "agent:claude",
        "tag",
        "10001",
        "700001",
        "700002",
    ]);
    check_refused(&[
        "tracks",
        "--source",
        "agent:claude",
        "artwork",
        "fill",
        "10001",
        "--apply",
    ]);
    check_refused(&[
        "tracks",
        "--source",
        "agent:claude",
        "remove",
        "10001",
        "--confirm",
    ]);
    // Projection apply from agent:* is also refused when it would write.
    policy(&sandbox, "[energy]\napply = 0.5\n");
    check_refused(&["project", "--source", "agent:claude"]);

    // Nothing in the Library changed from those refused attempts.
    let track = ok(&sandbox, &["tracks", "show", "10001"]);
    assert_eq!(track["rating"], 0);
    assert_eq!(track["prep_colour"], json!(null));
    assert_eq!(track["my_tags"], json!([]));

    // Finish the agent Run (Sidecar write: allowed!).
    ok(
        &sandbox,
        &["runs", "finish", &agent_run, "--outcome", "recorded facts"],
    );

    // Edits by `dj`, `tool:*`, and unnamed CLI (`tool:wreckordbox`) are unaffected!
    ok(
        &sandbox,
        &["tracks", "--source", "dj", "rate", "10001", "4"],
    );
    let tool_edit = ok(
        &sandbox,
        &[
            "intake",
            "--source",
            "tool:prep",
            "colour",
            "10001",
            "Green",
        ],
    );
    let tool_run = tool_edit["run"]["id"].as_i64().unwrap().to_string();
    // Unwind by agent:* is refused with propose_only too!
    check_refused(&["runs", "unwind", &tool_run, "--source", "agent:claude"]);
    ok(&sandbox, &["tracks", "rate", "10002", "3"]);
    let track1 = ok(&sandbox, &["tracks", "show", "10001"]);
    assert_eq!(track1["rating"], 4);
    assert_eq!(track1["prep_colour"], "Green");
    let track2 = ok(&sandbox, &["tracks", "show", "10002"]);
    assert_eq!(track2["rating"], 3);

    // Turning it off re-allows agent:* Library edits.
    let turned_off = ok(&sandbox, &["assistants", "propose-only", "off"]);
    assert_eq!(turned_off["propose_only"], false, "{turned_off}");
    assert_eq!(turned_off["previous"], true, "{turned_off}");
    ok(
        &sandbox,
        &["tracks", "--source", "agent:claude", "rate", "10003", "5"],
    );
    assert_eq!(ok(&sandbox, &["tracks", "show", "10003"])["rating"], 5);
}
