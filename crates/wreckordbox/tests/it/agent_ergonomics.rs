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
    assert!(bad.stderr.contains("--compact requires --json"), "{}", bad.stderr);

    // Default text output has one compact line per waiting Fact with all required fields.
    let text = s.cli(&["review", "waiting"]);
    assert!(text.status.success(), "{}", text.stderr);
    let fact_line = text
        .stdout
        .lines()
        .find(|line| line.contains(&format!("Fact {low}:")))
        .expect(&text.stdout);
    for expected in ["10001", "Track 001", "energy", "none → 4", "agent:tagger", "0.6"] {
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
