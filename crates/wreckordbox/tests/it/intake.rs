//! `wreckordbox intake`: the Intake and Problems queues, asked of a service
//! on a fixture Library through the real command.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use crate::common;

use common::{Details, Sandbox};
use rbl_db::fixture::{self, Shape};
use serde_json::{json, Value};

fn ok(sandbox: &Sandbox, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend(args);
    let run = sandbox.cli(&all);
    assert!(run.status.success(), "{args:?}: {}", run.stderr);
    run.json()
}

fn text(sandbox: &Sandbox, args: &[&str]) -> String {
    let run = sandbox.cli(args);
    assert!(run.status.success(), "{args:?}: {}", run.stderr);
    run.stdout
}

fn ids(page: &Value) -> Vec<&str> {
    page["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|track| track["id"].as_str().unwrap())
        .collect()
}

/// Four tracks: the first untouched, the second fully prepared but for its
/// Prep colour, the third marked Clean, the fourth marked Problem.
fn prepared() -> Sandbox {
    let sandbox = Sandbox::with_shape(Shape {
        tracks: 4,
        ..Shape::default()
    });
    sandbox.dj_prep_colours();
    sandbox.describe_track(1, "Ready", "Someone", "8A", 4);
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
    sandbox.detail_track(
        2,
        &Details {
            colour_id: Some(5),
            ..Details::default()
        },
    );
    sandbox.detail_track(
        3,
        &Details {
            colour_id: Some(2),
            ..Details::default()
        },
    );
    sandbox
}

#[test]
fn intake_list_shows_the_tracks_with_no_prep_colour_and_what_each_needs() {
    let sandbox = prepared();

    let page = ok(&sandbox, &["intake", "list"]);
    assert_eq!(ids(&page), ["10000", "10001"]);
    assert_eq!(page["total"], 2);
    assert_eq!(
        page["tracks"][0]["needs"],
        json!(["energy", "tags", "hot_cues", "grid"])
    );
    assert_eq!(
        page["tracks"][0]["empty_dimensions"][0]["name"],
        "Situation"
    );
    assert_eq!(page["tracks"][0]["grid"], "not_confirmed");
    assert_eq!(page["tracks"][1]["needs"], json!([]));
    assert_eq!(page["tracks"][1]["artist"], "Someone");

    let table = text(&sandbox, &["intake", "list"]);
    let lines: Vec<Vec<&str>> = table
        .lines()
        .map(|line| {
            line.split("  ")
                .map(str::trim)
                .filter(|cell| !cell.is_empty())
                .collect()
        })
        .collect();
    assert_eq!(
        lines,
        [
            vec!["ID", "TITLE", "ARTIST", "BPM", "KEY", "NEEDS"],
            vec![
                "10000",
                "Track 000",
                "-",
                "128.00",
                "-",
                "energy, tags (Situation), hot_cues, grid (not confirmed)"
            ],
            vec!["10001", "Ready", "Someone", "128.01", "8A", "-"],
        ]
    );
}

#[test]
fn a_queue_is_printed_a_page_at_a_time() {
    let sandbox = Sandbox::with_shape(Shape {
        tracks: 5,
        ..Shape::default()
    });

    let first = ok(&sandbox, &["intake", "list", "--limit", "2"]);
    assert_eq!(ids(&first), ["10000", "10001"]);
    assert_eq!(first["next_offset"], 2);
    let last = ok(
        &sandbox,
        &["intake", "list", "--limit", "2", "--offset", "4"],
    );
    assert_eq!(ids(&last), ["10004"]);
    assert_eq!(last["next_offset"], Value::Null);

    let table = text(&sandbox, &["intake", "list", "--limit", "2"]);
    assert_eq!(
        table.lines().last().unwrap(),
        "Tracks 1 to 2 of 5; next page: --offset 2"
    );
    let table = text(
        &sandbox,
        &["intake", "list", "--limit", "2", "--offset", "4"],
    );
    assert_eq!(table.lines().last().unwrap(), "Tracks 5 to 5 of 5.");
}

#[test]
fn intake_problems_shows_the_tracks_marked_problem() {
    let sandbox = prepared();

    let page = ok(&sandbox, &["intake", "problems"]);
    assert_eq!(ids(&page), ["10003"]);
    assert_eq!(
        page["prep_colour"],
        json!({ "id": 2, "colour": "Red", "label": "Problem" })
    );

    let table = text(&sandbox, &["intake", "problems"]);
    assert!(
        table
            .lines()
            .nth(1)
            .unwrap()
            .starts_with("10003  Track 003"),
        "{table}"
    );
}

#[test]
fn setting_a_prep_colour_moves_a_track_out_of_intake_and_into_problems() {
    let sandbox = prepared();
    let mut watcher = {
        sandbox.status();
        sandbox.client()
    };
    watcher.subscribe().unwrap();

    let line = text(&sandbox, &["intake", "colour", "10000", "clean"]);
    assert_eq!(
        common::without_run(&line).trim_end(),
        "Track 10000 \"Track 000\": Prep colour Clean (Green), was none."
    );
    let event = watcher
        .next_event(std::time::Duration::from_secs(5))
        .unwrap()
        .unwrap();
    assert_eq!(event.event, "library_changed");
    assert_eq!(ids(&ok(&sandbox, &["intake", "list"])), ["10001"]);
    assert_eq!(
        ok(&sandbox, &["tracks", "show", "10000"])["prep_colour"],
        "Green"
    );

    let marked = ok(&sandbox, &["intake", "colour", "10001", "Problem"]);
    assert_eq!(marked["prep_colour"]["colour"], "Red");
    assert_eq!(marked["previous"], Value::Null);
    assert_eq!(ids(&ok(&sandbox, &["intake", "list"])), Vec::<&str>::new());
    assert_eq!(
        ids(&ok(&sandbox, &["intake", "problems"])),
        ["10001", "10003"]
    );

    assert_eq!(
        text(&sandbox, &["intake", "colour", "10001", "red"]).trim_end(),
        "Track 10001 \"Ready\" already has Prep colour Problem (Red)."
    );
    assert_eq!(
        common::without_run(&text(&sandbox, &["intake", "colour", "10001", "none"])).trim_end(),
        "Track 10001 \"Ready\": no Prep colour, was Problem (Red)."
    );
    assert_eq!(
        text(&sandbox, &["intake", "list"]).lines().count(),
        2,
        "the track is back in Intake"
    );
    assert_eq!(
        text(&sandbox, &["intake", "problems", "--offset", "5"]).trim_end(),
        "No tracks that far in: the queue holds 1."
    );
}

#[test]
fn intake_count_says_how_many_wait_in_each_queue() {
    let sandbox = prepared();

    let counts = ok(&sandbox, &["intake", "count"]);
    assert_eq!(counts["intake"], 2);
    assert_eq!(counts["problems"], 1);

    assert_eq!(
        text(&sandbox, &["intake", "count"]).trim_end(),
        "Intake    2\nProblems  1  (Prep colour Problem, Red)"
    );
}

#[test]
fn problems_is_refused_clearly_when_no_colour_label_is_named_problem() {
    let sandbox = Sandbox::with_shape(Shape {
        tracks: 2,
        ..Shape::default()
    });
    sandbox.name_colours(&[(4, "Kaputt")]);
    sandbox.detail_track(
        1,
        &Details {
            colour_id: Some(4),
            ..Details::default()
        },
    );

    let refused = sandbox.cli(&["--json", "intake", "problems"]);
    assert!(!refused.status.success());
    assert_eq!(refused.stdout, "");
    let error = refused.error_json();
    assert_eq!(error["error"]["code"], "problem_colour_not_found");

    let plain = sandbox.cli(&["intake", "problems"]);
    assert!(!plain.status.success());
    assert!(
        plain.stderr.contains("intake configure"),
        "{}",
        plain.stderr
    );

    // Intake is still counted, and the count says why Problems is not.
    let counts = ok(&sandbox, &["intake", "count"]);
    assert_eq!(counts["intake"], 1);
    assert_eq!(counts["problems"], Value::Null);
    let lines = text(&sandbox, &["intake", "count"]);
    assert!(lines.starts_with("Intake    1\nProblems  -  ("), "{lines}");

    // The DJ's own word for it, on the command.
    let page = ok(&sandbox, &["intake", "problems", "--label", "kaputt"]);
    assert_eq!(ids(&page), ["10001"]);
    assert_eq!(
        ok(&sandbox, &["intake", "count", "--label", "Kaputt"])["problems"],
        1
    );

    let unknown = sandbox.cli(&["--json", "intake", "colour", "10000", "Mauve"]);
    assert!(!unknown.status.success());
    assert_eq!(
        unknown.error_json()["error"]["code"],
        "prep_colour_not_found"
    );
    assert_eq!(ok(&sandbox, &["intake", "count"])["intake"], 1);
}

#[test]
fn the_name_that_means_problem_can_be_set_for_the_service() {
    let sandbox = Sandbox::with_shape(Shape {
        tracks: 2,
        ..Shape::default()
    });
    sandbox.name_colours(&[(4, "Kaputt")]);
    sandbox.detail_track(
        0,
        &Details {
            colour_id: Some(4),
            ..Details::default()
        },
    );

    // The first command starts the service, which is what reads it.
    let started = sandbox.run(
        sandbox
            .command()
            .env("WRECKORDBOX_PROBLEM_LABEL", "Kaputt")
            .args(["--json", "intake", "problems"]),
    );
    assert!(started.status.success(), "{}", started.stderr);
    assert_eq!(ids(&started.json()), ["10000"]);
    assert_eq!(ids(&ok(&sandbox, &["intake", "problems"])), ["10000"]);
}

#[test]
fn a_title_an_agent_proposed_shows_as_needed_until_the_dj_records_one() {
    let sandbox = Sandbox::with_shape(Shape {
        tracks: 1,
        ..Shape::default()
    });
    // The DJ declares the kind, as any kind not built in is declared.
    std::fs::create_dir_all(sandbox.sidecar_dir()).unwrap();
    std::fs::write(
        sandbox.sidecar_dir().join("kinds.toml"),
        "[kinds.title]\nnature = \"judgement\"\nvalue = \"text\"\n",
    )
    .unwrap();
    ok(
        &sandbox,
        &[
            "facts",
            "record",
            "10000",
            "title",
            "A Better Title",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.7",
        ],
    );

    let page = ok(&sandbox, &["intake", "list"]);
    assert_eq!(page["tracks"][0]["needs"][0], "title");
    assert_eq!(
        page["tracks"][0]["suggestions"][0]["value"],
        "A Better Title"
    );
    assert!(
        text(&sandbox, &["intake", "list"]).contains("title (\"A Better Title\" proposed), energy"),
    );

    ok(
        &sandbox,
        &[
            "facts",
            "record",
            "10000",
            "title",
            "Track 000",
            "--source",
            "dj",
        ],
    );
    let page = ok(&sandbox, &["intake", "list"]);
    assert_eq!(page["tracks"][0]["needs"][0], "energy");
    assert_eq!(page["tracks"][0]["suggestions"], json!([]));
}

#[test]
fn intake_colours_lists_the_djs_labels_and_which_mean_clean_and_problem() {
    let sandbox = prepared();

    let colours = ok(&sandbox, &["intake", "colours"]);
    assert_eq!(colours["colours"].as_array().unwrap().len(), 8);
    assert_eq!(colours["clean"]["label"], "Clean");
    assert_eq!(colours["problem"]["colour"], "Red");

    assert_eq!(
        text(&sandbox, &["intake", "colours"]).trim_end(),
        "ID  COLOUR  LABEL    MEANS\n\
         1   Pink    Buy\n\
         2   Red     Problem  Problem\n\
         3   Orange  Orange\n\
         4   Yellow  Sample\n\
         5   Green   Clean    Done\n\
         6   Aqua    Aqua\n\
         7   Blue    Blue\n\
         8   Purple  Delete"
    );
}

#[test]
fn intake_colour_takes_the_colour_labels_number_when_names_overlap() {
    let sandbox = Sandbox::with_shape(Shape {
        tracks: 2,
        ..Shape::default()
    });
    // Red is called "Green" and Green is called "Clean".
    sandbox.name_colours(&[(2, "Green"), (5, "Clean")]);
    let id = fixture::track_id(0);

    let ambiguous = sandbox.cli(&["intake", "colour", &id, "Green"]);
    assert!(!ambiguous.status.success());

    let set = ok(&sandbox, &["intake", "colour", &id, "--colour-id", "5"]);
    assert_eq!(set["prep_colour"]["label"], "Clean");
    assert_eq!(set["prep_colour"]["colour"], "Green");

    let both = sandbox.cli(&["intake", "colour", &id, "Clean", "--colour-id", "5"]);
    assert!(
        !both.status.success(),
        "a name and a number together are refused"
    );
    let neither = sandbox.cli(&["intake", "colour", &id]);
    assert!(!neither.status.success(), "one of them is needed");
}

#[test]
fn chosen_colours_are_shared_without_renaming_library_labels() {
    let sandbox = Sandbox::new();
    let before = ok(&sandbox, &["intake", "colours"]);
    assert!(before["clean"].is_null());
    assert!(before["problem"].is_null());
    let mut observer = sandbox.client();
    observer.subscribe().unwrap();
    sandbox.protect(true);
    let set = ok(
        &sandbox,
        &["intake", "configure", "--done", "4", "--problem", "8"],
    );
    let event = observer
        .next_event(std::time::Duration::from_secs(2))
        .unwrap()
        .unwrap();
    assert_eq!(event.event, "sidecar_changed");
    assert_eq!(event.data["kind"], "intake_settings");
    sandbox.protect(false);
    assert_eq!(set["clean"]["id"], 4);
    assert_eq!(set["problem"]["id"], 8);
    assert_eq!(set["colours"], before["colours"]);
    ok(&sandbox, &["stop"]);
    let restarted = ok(&sandbox, &["intake", "colours"]);
    assert_eq!(restarted["clean"]["id"], 4);
    assert_eq!(restarted["problem"]["id"], 8);
    let file = sandbox.sidecar_dir().join("intake.toml");
    assert!(file.exists());
    ok(&sandbox, &["intake", "colour", "10000", "--colour-id", "8"]);
    assert_eq!(ids(&ok(&sandbox, &["intake", "problems"])), ["10000"]);
    assert_eq!(ok(&sandbox, &["intake", "count"])["problems"], 1);
    ok(&sandbox, &["intake", "colour", "10000", "--colour-id", "4"]);
    assert_eq!(ok(&sandbox, &["intake", "count"])["problems"], 0);
    let saved = std::fs::read_to_string(&file).unwrap();
    let bad = sandbox.cli(&["intake", "configure", "--done", "4", "--problem", "4"]);
    assert!(!bad.status.success());
    assert_eq!(std::fs::read_to_string(file).unwrap(), saved);
    // The file is read on every request, including edits made outside the window.
    std::fs::write(
        sandbox.sidecar_dir().join("intake.toml"),
        "done = 3\nproblem = 6\n",
    )
    .unwrap();
    let read = ok(&sandbox, &["intake", "colours"]);
    assert_eq!(read["clean"]["id"], 3);
    assert_eq!(read["problem"]["id"], 6);
}

/// Review 2.4: choosing which colours mean done and Problem leaves a Ledger
/// entry with the caller's source and what they were and are; choosing the
/// same again records nothing.
#[test]
fn choosing_the_intake_colours_is_recorded_with_its_source_and_both_values() {
    let sandbox = Sandbox::new();
    let runs = |sandbox: &Sandbox| -> Vec<Value> {
        sandbox
            .client()
            .call::<Value>("runs.list", serde_json::json!({}))
            .unwrap()["runs"]
            .as_array()
            .unwrap()
            .clone()
    };
    ok(
        &sandbox,
        &["intake", "configure", "--done", "4", "--problem", "8"],
    );
    let first = runs(&sandbox);
    assert_eq!(first.len(), 1, "{first:#?}");
    assert_eq!(
        first[0]["source"],
        serde_json::json!({"kind": "tool", "name": "wreckordbox"}),
        "without a source, the command's own: never the DJ's"
    );

    let set = ok(
        &sandbox,
        &[
            "intake",
            "--source",
            "agent:colours",
            "configure",
            "--done",
            "3",
            "--problem",
            "6",
        ],
    );
    let run = set["run"]["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("the change's Run: {set}"));
    let shown: Value = sandbox
        .client()
        .call("runs.show", serde_json::json!({"id": run, "limit": 10}))
        .unwrap();
    assert_eq!(
        shown["run"]["source"],
        serde_json::json!({"kind": "agent", "name": "colours"}),
        "{shown}"
    );
    let entries = shown["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{shown}");
    assert_eq!(entries[0]["kind"], "intake_settings", "{shown}");
    assert_eq!(
        entries[0]["payload"],
        serde_json::json!({"before": {"done": 4, "problem": 8}, "after": {"done": 3, "problem": 6}}),
        "{shown}"
    );

    // The same again: nothing changed, nothing recorded.
    ok(
        &sandbox,
        &["intake", "configure", "--done", "3", "--problem", "6"],
    );
    assert_eq!(runs(&sandbox).len(), 2);
}

/// A change of the Intake colours is recorded (review 2.4), and that is
/// all: reading the colours and the queues after one writes nothing to the
/// Sidecar and tells no client anything.
#[test]
fn reading_after_choosing_the_intake_colours_writes_nothing_and_tells_nobody() {
    let sandbox = Sandbox::new();
    let set = ok(
        &sandbox,
        &[
            "intake",
            "--source",
            "agent:colours",
            "configure",
            "--done",
            "4",
            "--problem",
            "8",
        ],
    );
    assert!(set["run"]["id"].is_i64(), "{set}");
    let before = sandbox.sidecar_files();
    assert!(!before.is_empty(), "the change was recorded in a Sidecar");
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();
    ok(&sandbox, &["intake", "colours"]);
    ok(&sandbox, &["intake", "list"]);
    ok(&sandbox, &["intake", "problems"]);
    ok(&sandbox, &["intake", "count"]);
    ok(&sandbox, &["runs", "list"]);
    common::barrier::told_nothing(&mut watcher);
    assert_eq!(sandbox.sidecar_files(), before);
}
