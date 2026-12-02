//! Library Protection through the real `wreckordbox` command and a service
//! the command started by itself, on a throwaway Library: while protection
//! is on nothing that changes the Library is done, and reading is untouched.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use crate::common;

use common::Sandbox;
use rbl_db::fixture;

/// The window's own words for a change refused by Library Protection
/// (`refusal(true)` in `src/lib/menu.ts`).
const MESSAGE: &str =
    "Editing is locked by Library Protection. Turn it off in Preferences to edit.";

fn listed_rating(sandbox: &Sandbox, id: &str) -> serde_json::Value {
    let run = sandbox.cli(&["--json", "tracks", "list"]);
    assert!(run.status.success(), "{}", run.stderr);
    let list = run.json();
    let track = list["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|track| track["id"] == id)
        .expect(&run.stdout);
    track["rating"].clone()
}

/// The identifiers of the MyTags on a track.
fn tags_of(sandbox: &Sandbox, id: &str) -> Vec<String> {
    let run = sandbox.cli(&["--json", "mytags", "show", id]);
    assert!(run.status.success(), "{}", run.stderr);
    run.json()["my_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| tag["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_rating_is_refused_while_protection_is_on_and_nothing_changes() {
    let sandbox = Sandbox::new();
    sandbox.protect(true);

    let run = sandbox.cli(&["--json", "tracks", "rate", "10003", "4"]);

    assert!(!run.status.success());
    assert_eq!(run.stdout, "");
    let error = run.error_json();
    assert_eq!(error["error"]["code"], "library_protected");
    assert_eq!(error["error"]["message"], MESSAGE);
    assert_eq!(listed_rating(&sandbox, "10003"), 0);
}

/// An agent is never told to turn the switch: that is the DJ's decision.
const AGENT_MESSAGE: &str = "Library Protection is on. Turning it off is the DJ's decision: ask him to turn it off in Preferences, then try again.";

#[test]
fn an_agent_is_told_to_ask_the_dj_and_never_to_turn_protection_off() {
    let sandbox = Sandbox::new();
    sandbox.protect(true);

    let run = sandbox.cli(&[
        "--json",
        "tracks",
        "--source",
        "agent:helper",
        "rate",
        "10003",
        "4",
    ]);
    assert!(!run.status.success());
    let error = run.error_json();
    assert_eq!(error["error"]["code"], "library_protected");
    assert_eq!(error["error"]["message"], AGENT_MESSAGE);

    // In an agent's own Run too, whatever source the command names.
    let started = sandbox.cli(&[
        "--json",
        "runs",
        "start",
        "--source",
        "agent:helper",
        "--description",
        "Rate the new arrivals",
    ]);
    assert!(started.status.success(), "{}", started.stderr);
    let id = started.json()["id"].to_string();
    let run = sandbox.cli(&["--json", "tracks", "--run", &id, "rate", "10003", "4"]);
    assert!(!run.status.success());
    assert_eq!(run.error_json()["error"]["message"], AGENT_MESSAGE);
    // By hand as well, with no word of the command that turns it off.
    let run = sandbox.cli(&["tracks", "--source", "agent:helper", "rate", "10003", "4"]);
    assert!(run.stderr.contains(AGENT_MESSAGE), "{}", run.stderr);
    assert!(!run.stderr.contains("protection off"), "{}", run.stderr);

    // A tool, like the DJ, is told in the window's words.
    let run = sandbox.cli(&[
        "--json",
        "tracks",
        "--source",
        "tool:importer",
        "rate",
        "10003",
        "4",
    ]);
    assert_eq!(run.error_json()["error"]["message"], MESSAGE);
    assert_eq!(listed_rating(&sandbox, "10003"), 0);
}

#[test]
fn the_same_rating_succeeds_once_protection_is_off() {
    let sandbox = Sandbox::new();
    sandbox.protect(true);
    assert!(!sandbox
        .cli(&["tracks", "rate", "10003", "4"])
        .status
        .success());

    // The service reads the switch before every edit: no restart.
    sandbox.protect(false);
    let run = sandbox.cli(&["--json", "tracks", "rate", "10003", "4"]);

    assert!(run.status.success(), "{}", run.stderr);
    assert_eq!(run.json()["rating"], 4);
    assert_eq!(listed_rating(&sandbox, "10003"), 4);
}

#[test]
fn a_service_with_nothing_recorded_treats_protection_as_on() {
    // No window has ever run here and nobody has turned protection off.
    let sandbox = Sandbox::untouched();

    let run = sandbox.cli(&["--json", "tracks", "rate", "10003", "4"]);

    assert!(!run.status.success());
    assert_eq!(run.error_json()["error"]["code"], "library_protected");
    assert_eq!(listed_rating(&sandbox, "10003"), 0);
}

#[test]
fn a_switch_file_that_cannot_be_read_counts_as_on() {
    let sandbox = Sandbox::new();
    std::fs::write(sandbox.protection_file(), "not json").unwrap();

    let run = sandbox.cli(&["--json", "tracks", "rate", "10003", "4"]);

    assert_eq!(run.error_json()["error"]["code"], "library_protected");
}

#[test]
fn every_mytag_edit_is_refused_while_protection_is_on_and_nothing_changes() {
    let sandbox = Sandbox::new();
    let (category, peak, warm_up) = (
        fixture::MY_TAG_CATEGORY,
        fixture::MY_TAG_PEAK,
        fixture::MY_TAG_WARM_UP,
    );
    sandbox.detail_track(
        1,
        &common::Details {
            my_tags: &[peak],
            ..Default::default()
        },
    );
    let catalogue = sandbox.cli(&["--json", "mytags", "list"]).json();
    sandbox.protect(true);

    let edits: [&[&str]; 8] = [
        &["mytags", "create", category, "Closing"],
        &["mytags", "rename", peak, "Summit"],
        &["mytags", "move", peak, "2"],
        &["mytags", "reorder", warm_up, peak],
        &["mytags", "merge", peak, warm_up],
        &["mytags", "delete", warm_up],
        &["mytags", "assign", warm_up, "10002"],
        &["mytags", "unassign", peak, "10001"],
    ];
    for edit in edits {
        let mut args = vec!["--json"];
        args.extend_from_slice(edit);
        let run = sandbox.cli(&args);
        assert!(!run.status.success(), "{edit:?} was not refused");
        let error = run.error_json();
        assert_eq!(error["error"]["code"], "library_protected", "{edit:?}");
        assert_eq!(error["error"]["message"], MESSAGE, "{edit:?}");
    }

    assert_eq!(sandbox.cli(&["--json", "mytags", "list"]).json(), catalogue);
    assert_eq!(tags_of(&sandbox, "10001"), [peak]);
    assert_eq!(tags_of(&sandbox, "10002"), Vec::<String>::new());
}

#[test]
fn a_mytag_is_put_on_a_track_once_protection_is_off() {
    let sandbox = Sandbox::new();
    let peak = fixture::MY_TAG_PEAK;
    sandbox.protect(true);
    assert!(!sandbox
        .cli(&["mytags", "assign", peak, "10002"])
        .status
        .success());

    sandbox.protect(false);
    let run = sandbox.cli(&["--json", "mytags", "assign", peak, "10002"]);

    assert!(run.status.success(), "{}", run.stderr);
    assert_eq!(run.json()["changed"], 1);
    assert_eq!(tags_of(&sandbox, "10002"), [peak]);
}

/// The name of a track's Prep colour, `null` when it has none.
fn prep_colour(sandbox: &Sandbox, id: &str) -> serde_json::Value {
    let run = sandbox.cli(&["--json", "tracks", "show", id]);
    assert!(run.status.success(), "{}", run.stderr);
    run.json()["prep_colour"].clone()
}

#[test]
fn a_prep_colour_is_refused_while_protection_is_on_and_nothing_changes() {
    let sandbox = Sandbox::new();
    sandbox.dj_prep_colours();
    sandbox.protect(true);

    let run = sandbox.cli(&["--json", "intake", "colour", "10003", "Clean"]);

    assert!(!run.status.success());
    assert_eq!(run.stdout, "");
    let error = run.error_json();
    assert_eq!(error["error"]["code"], "library_protected");
    assert_eq!(error["error"]["message"], MESSAGE);
    assert_eq!(prep_colour(&sandbox, "10003"), serde_json::Value::Null);
    // Still waiting in Intake, which reads as ever.
    let intake = sandbox.cli(&["--json", "intake", "list"]).json();
    assert!(intake["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|track| track["id"] == "10003"));
}

#[test]
fn the_same_prep_colour_is_set_once_protection_is_off() {
    let sandbox = Sandbox::new();
    sandbox.dj_prep_colours();
    sandbox.protect(true);
    assert!(!sandbox
        .cli(&["intake", "colour", "10003", "Clean"])
        .status
        .success());

    sandbox.protect(false);
    let run = sandbox.cli(&["--json", "intake", "colour", "10003", "Clean"]);

    assert!(run.status.success(), "{}", run.stderr);
    assert_eq!(run.json()["changed"], true);
    assert_eq!(prep_colour(&sandbox, "10003"), "Green");
}

#[test]
fn reading_works_whether_or_not_protection_is_on() {
    let sandbox = Sandbox::new();
    sandbox.protect(true);

    let reads: [&[&str]; 8] = [
        &["status"],
        &["tracks", "list"],
        &["tracks", "show", "10001"],
        &["tracks", "query", "--search", "Track"],
        &["mytags", "list"],
        &["mytags", "show", "10001"],
        &["playlists", "tree"],
        &["history", "list"],
    ];
    for read in reads {
        let run = sandbox.cli(read);
        assert!(run.status.success(), "{read:?}: {}", run.stderr);
    }
}

#[test]
fn the_command_says_whether_protection_is_on_and_turns_it_off_and_on() {
    let sandbox = Sandbox::untouched();

    let shown = sandbox.cli(&["--json", "protection"]);
    assert!(shown.status.success(), "{}", shown.stderr);
    assert_eq!(shown.json()["protect_library"], true);
    assert_eq!(
        sandbox.cli(&["protection"]).stdout,
        "Library Protection is on: nothing can change the Library.\n"
    );

    let off = sandbox.cli(&["--json", "protection", "off"]);
    assert!(off.status.success(), "{}", off.stderr);
    let off = off.json();
    assert_eq!(off["protect_library"], false);
    assert_eq!(off["previous"], true);
    assert!(off["revision"].as_u64().unwrap() > shown.json()["revision"].as_u64().unwrap());
    assert_eq!(
        sandbox.cli(&["protection"]).stdout,
        "Library Protection is off: the Library can be changed.\n"
    );
    // What the window reads when it next starts.
    let recorded: serde_json::Value =
        serde_json::from_slice(&std::fs::read(sandbox.protection_file()).unwrap()).unwrap();
    assert_eq!(recorded["protect_library"], false);
    assert_eq!(recorded["revision"], off["revision"]);
    assert!(sandbox
        .cli(&["tracks", "rate", "10003", "4"])
        .status
        .success());

    // A turn is recorded, so its last line names its Run (review 1.2).
    let on = sandbox.cli(&["protection", "on"]);
    assert_eq!(
        common::without_run(&on.stdout),
        "Library Protection is now on.\n"
    );
    assert_eq!(
        sandbox.cli(&["protection", "on"]).stdout,
        "Library Protection was already on.\n"
    );
    let refused = sandbox.cli(&["tracks", "rate", "10003", "5"]);
    assert!(!refused.status.success());
    assert_eq!(listed_rating(&sandbox, "10003"), 4);
}

#[test]
fn by_hand_a_refusal_says_how_to_turn_protection_off_from_the_command() {
    let sandbox = Sandbox::new();
    sandbox.protect(true);

    let run = sandbox.cli(&["tracks", "rate", "10003", "4"]);

    assert_eq!(
        run.stderr,
        format!("wreckordbox: {MESSAGE}\nOr turn it off here: wreckordbox protection off\n")
    );
}

/// Help text with its line breaks folded, so a phrase can be looked for
/// wherever the terminal's width wrapped it.
fn help(sandbox: &Sandbox, args: &[&str]) -> String {
    let run = sandbox.cli(args);
    assert!(run.status.success(), "{}", run.stderr);
    run.stdout.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_commands_help_states_the_rule_the_default_and_the_loading_wait() {
    let sandbox = Sandbox::new();

    // On when nothing has been recorded, and how to turn it off.
    let protection = help(&sandbox, &["protection", "--help"]);
    assert!(
        protection.contains("on until someone turns it off"),
        "{protection}"
    );
    assert!(
        protection.contains("nothing has been recorded"),
        "{protection}"
    );
    assert!(
        protection.contains("wreckordbox protection off"),
        "{protection}"
    );

    // How long a command waits for a window still reading the Library.
    let top = help(&sandbox, &["--help"]);
    let bound = wreckordbox_service::DEFAULT_LOADING_WAIT.as_secs();
    assert!(top.contains(&format!("up to {bound} seconds")), "{top}");
    assert!(top.contains(wreckordbox_service::LOADING_WAIT_ENV), "{top}");
}

/// The Runs `runs list` shows.
fn runs(sandbox: &Sandbox) -> serde_json::Value {
    let run = sandbox.cli(&["--json", "runs", "list"]);
    assert!(run.status.success(), "{}", run.stderr);
    run.json()
}

/// An edit refused by Library Protection is refused before the Ledger
/// commits an intent for it: no Run, no entry, and no intent left behind
/// that a later service would report as an unconfirmed change. The next
/// edit once protection is off is the Ledger's only entry.
#[test]
fn a_refused_edit_leaves_nothing_in_the_ledger_not_even_an_unconfirmed_trace() {
    let sandbox = Sandbox::new();
    sandbox.dj_prep_colours();
    sandbox.protect(true);
    for args in [
        &[
            "--json",
            "tracks",
            "rate",
            "10001",
            "4",
            "--source",
            "agent:tagger",
            "--description",
            "Rate it",
        ][..],
        &["--json", "tracks", "rate", "10002", "3"][..],
        &["--json", "intake", "colour", "10003", "Clean"][..],
    ] {
        let refused = sandbox.cli(args);
        assert!(!refused.status.success(), "{args:?}");
        assert_eq!(
            refused.error_json()["error"]["code"],
            "library_protected",
            "{args:?}"
        );
    }
    assert_eq!(runs(&sandbox)["total"], 0);
    // No intent was committed for any of them: none is waiting to be
    // settled by the next write.
    let sidecar = wreckordbox_sidecar::Sidecar::open(&sandbox.sidecar_dir()).unwrap();
    assert!(sidecar.open_intents().unwrap().is_empty());
    drop(sidecar);

    // Another service settles what this one left: an intent with no entry
    // would come back now as an unconfirmed change.
    let pid = sandbox.status()["pid"].as_u64().unwrap();
    sandbox.client().stop().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while common::alive(pid) {
        assert!(
            std::time::Instant::now() < deadline,
            "the service did not stop"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let listed = runs(&sandbox);
    assert_eq!(listed["total"], 0, "{listed}");
    assert_eq!(listed["runs"], serde_json::json!([]));

    sandbox.protect(false);
    let rated = sandbox.cli(&[
        "--json",
        "tracks",
        "rate",
        "10001",
        "4",
        "--source",
        "agent:tagger",
        "--description",
        "Rate it",
    ]);
    assert!(rated.status.success(), "{}", rated.stderr);
    let run = rated.json()["run"]["id"].as_i64().unwrap();
    let shown = sandbox.cli(&["--json", "runs", "show", &run.to_string()]);
    assert!(shown.status.success(), "{}", shown.stderr);
    let entries = shown.json()["entries"].as_array().unwrap().clone();
    assert_eq!(entries.len(), 1, "{entries:#?}");
    assert!(
        entries.iter().all(|entry| entry["kind"] != "unconfirmed"),
        "{entries:#?}"
    );
    assert_eq!(runs(&sandbox)["total"], 1);
}

/// Review 1.2: a turn of Library Protection is recorded in the Ledger with
/// who made it, what it was and what it is now; a turn that changes
/// nothing, and reading the switch, record nothing.
#[test]
fn a_turn_of_library_protection_is_recorded_with_its_source() {
    let sandbox = Sandbox::untouched();
    let runs = |sandbox: &Sandbox| -> Vec<serde_json::Value> {
        sandbox
            .client()
            .call::<serde_json::Value>("runs.list", serde_json::json!({}))
            .unwrap()["runs"]
            .as_array()
            .unwrap()
            .clone()
    };
    assert!(sandbox.cli(&["--json", "protection"]).status.success());
    assert!(runs(&sandbox).is_empty(), "reading records nothing");

    let off = sandbox.cli(&["--json", "protection", "--source", "agent:helper", "off"]);
    assert!(off.status.success(), "{}", off.stderr);
    let off = off.json();
    assert_eq!(off["protect_library"], false, "{off}");
    let run = off["run"]["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("the turn's Run: {off}"));
    let listed = runs(&sandbox);
    assert_eq!(listed.len(), 1, "{listed:#?}");
    assert_eq!(listed[0]["id"], run);
    assert_eq!(
        listed[0]["source"],
        serde_json::json!({"kind": "agent", "name": "helper"})
    );
    let shown: serde_json::Value = sandbox
        .client()
        .call("runs.show", serde_json::json!({"id": run, "limit": 10}))
        .unwrap();
    let entries = shown["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{shown}");
    assert_eq!(entries[0]["kind"], "library_protection", "{shown}");
    assert_eq!(entries[0]["label"], "Turn Library Protection off");
    assert_eq!(entries[0]["reversible"], false);
    assert_eq!(entries[0]["payload"]["before"], true, "{shown}");
    assert_eq!(entries[0]["payload"]["after"], false, "{shown}");
    assert_eq!(
        entries[0]["source"],
        serde_json::json!({"kind": "agent", "name": "helper"})
    );

    // Off already: nothing turned, nothing recorded.
    let again = sandbox.cli(&["--json", "protection", "off"]);
    assert!(again.status.success(), "{}", again.stderr);
    assert!(again.json().get("run").is_none(), "{}", again.stdout);
    assert_eq!(runs(&sandbox).len(), 1);

    // Without a source it is the command's own, never the DJ's.
    let on = sandbox.cli(&["--json", "protection", "on"]);
    assert!(on.status.success(), "{}", on.stderr);
    let listed = runs(&sandbox);
    assert_eq!(listed.len(), 2, "{listed:#?}");
    let by: Vec<&serde_json::Value> = listed.iter().map(|run| &run["source"]).collect();
    assert!(
        by.contains(&&serde_json::json!({"kind": "tool", "name": "wreckordbox"})),
        "{listed:#?}"
    );
}

/// A turn of Library Protection is recorded (review 1.2), and that is all:
/// reading the switch, the Runs and the Library after a turn writes nothing
/// to the Sidecar and tells no client anything. (The event barrier is a
/// turn that changes nothing; were it a real turn, it would be recorded
/// here and fail this.)
#[test]
fn reading_after_a_turn_of_library_protection_writes_nothing_and_tells_nobody() {
    let sandbox = Sandbox::new();
    for turn in ["on", "off"] {
        let turned = sandbox.cli(&["--json", "protection", "--source", "agent:helper", turn]);
        assert!(turned.status.success(), "{}", turned.stderr);
        assert!(turned.json()["run"]["id"].is_i64(), "{}", turned.stdout);
    }
    let before = sandbox.sidecar_files();
    assert!(!before.is_empty(), "the turns were recorded in a Sidecar");
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();
    for read in [
        &["--json", "protection"][..],
        &["protection"],
        &["--json", "runs", "list"],
        &["--json", "tracks", "list"],
    ] {
        let run = sandbox.cli(read);
        assert!(run.status.success(), "{read:?}: {}", run.stderr);
    }
    common::barrier::told_nothing(&mut watcher);
    assert_eq!(sandbox.sidecar_files(), before);
}
