//! What an outside agent tripped over (n-agent-fit): knowing which Library
//! and build it is on, and reading the guides in pieces.
//!
//! Every test builds its own fixture Library in a temporary folder and
//! drives the real `wreckordbox` binary.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use crate::common;

use common::Sandbox;

#[test]
fn status_says_first_which_library_build_window_protection_and_guide() {
    let sandbox = Sandbox::new();

    let run = sandbox.cli(&["status"]);

    assert!(run.status.success(), "{}", run.stderr);
    let lines: Vec<&str> = run.stdout.lines().collect();
    assert!(
        lines[0].starts_with("Library: Your Library at ")
            && lines[0].contains(sandbox.master_db().to_str().unwrap())
            && lines[0].ends_with("(40 tracks)"),
        "{}",
        run.stdout
    );
    assert!(
        lines[1].starts_with(concat!("Build: ", env!("CARGO_PKG_VERSION"), ", built 2")),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout
            .contains("Window: no window is open on this Library"),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.contains("Library Protection: off."),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.contains("No backup of this Library was found."),
        "{}",
        run.stdout
    );
    let config = sandbox.config();
    let marker = config
        .socket_path(sandbox.location())
        .with_extension("welcome");
    let showing = std::fs::File::create(&marker).unwrap();
    showing.lock_shared().unwrap();
    let welcome = sandbox.status();
    assert_eq!(welcome["window_showing_welcome"], true);
    assert!(welcome["library_protection"].is_null());
    assert!(sandbox
        .cli(&["status"])
        .stdout
        .contains("the DJ has not opened a Library"));
    drop(showing);
    assert_eq!(sandbox.status()["library_protection"], false);
    let guide = format!("Guide: version {}", wreckordbox_guide_version(&sandbox));
    assert!(run.stdout.contains(&guide), "{}", run.stdout);
    assert!(!run.stdout.contains("practice copy"), "{}", run.stdout);
}

/// The guide version the binary carries, from its own table of contents.
fn wreckordbox_guide_version(sandbox: &Sandbox) -> u64 {
    let run = sandbox.cli(&["--json", "guide"]);
    assert!(run.status.success(), "{}", run.stderr);
    run.json()["version"].as_u64().unwrap()
}

#[test]
fn status_names_a_practice_copy_in_the_windows_words_and_says_protection_is_on() {
    let sandbox = Sandbox::new();
    std::fs::write(
        sandbox.master_db().with_file_name("wreckordbox-copy.json"),
        r#"{"copied_from":"/elsewhere/master.db","copied_at":1}"#,
    )
    .unwrap();
    sandbox.protect(true);

    let text = sandbox.cli(&["status"]);
    let status = sandbox.status();

    assert!(
        text.stdout.starts_with("Library: Copy of your Library at "),
        "{}",
        text.stdout
    );
    assert!(
        text.stdout.contains("This is a practice copy"),
        "{}",
        text.stdout
    );
    assert!(
        text.stdout.contains("Library Protection: on"),
        "{}",
        text.stdout
    );
    assert_eq!(status["library"]["name"], "Copy of your Library");
    assert_eq!(status["library"]["practice_copy"], true);
    assert_eq!(status["library_protection"], true);
    assert_eq!(status["hosted_by_window"], false);
    assert_eq!(status["build"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(status["build"]["built"].as_str().unwrap().len() == 10);
    assert!(status["guide_version"].as_u64().unwrap() >= 1);
    assert!(status["warnings"].is_array());
    // What it answered before is all still there.
    assert_eq!(status["library"]["tracks"], 40);
    assert_eq!(status["running"], true);
}

#[test]
fn the_guide_answers_its_contents_one_section_a_search_and_what_changed_without_a_service() {
    let sandbox = Sandbox::new();

    let contents = sandbox.cli(&["guide"]);
    assert!(contents.status.success(), "{}", contents.stderr);
    assert!(
        contents.stdout.contains("Guide version "),
        "{}",
        contents.stdout
    );
    assert!(
        contents.stdout.contains("\n    tracks-rate\n"),
        "{}",
        contents.stdout
    );
    assert!(contents.stdout.len() < 20_000, "{}", contents.stdout.len());

    let section = sandbox.cli(&["guide", "tracks", "rate"]);
    assert!(
        section.stdout.starts_with("### `wreckordbox tracks rate`"),
        "{}",
        section.stdout
    );
    assert!(!section.stdout.contains("### `wreckordbox tracks remove`"));

    let found = sandbox.cli(&[
        "guide",
        "--search",
        "library protection refused",
        "--limit",
        "2",
    ]);
    assert!(found.status.success(), "{}", found.stderr);
    assert!(found.stdout.starts_with('['), "{}", found.stdout);
    assert!(found.stdout.contains("--offset 2"), "{}", found.stdout);

    let planning = sandbox.cli(&["guide", "--set-planning", "keys"]);
    assert!(
        planning.stdout.starts_with("## 1. Keys"),
        "{}",
        planning.stdout
    );

    let since = sandbox.cli(&["--json", "guide", "--since", "0"]);
    let since = since.json();
    assert_eq!(since["version"], wreckordbox_guide_version(&sandbox));
    assert!(!since["changes"].as_array().unwrap().is_empty());

    let missing = sandbox.cli(&["guide", "no-such-section-anywhere"]);
    assert!(!missing.status.success());
    assert!(missing.stderr.contains("no section"), "{}", missing.stderr);

    // None of it started a service.
    assert!(
        !sandbox.runtime_dir().exists()
            || std::fs::read_dir(sandbox.runtime_dir())
                .unwrap()
                .next()
                .is_none()
    );
}

// A value the DJ rejected, proposed again, no longer vanishes without a word.

fn ok(sandbox: &Sandbox, args: &[&str]) -> serde_json::Value {
    let mut words = vec!["--json"];
    words.extend_from_slice(args);
    let run = sandbox.cli(&words);
    assert!(
        run.status.success(),
        "{args:?}: {}{}",
        run.stdout,
        run.stderr
    );
    run.json()
}

fn first_track(sandbox: &Sandbox) -> String {
    ok(sandbox, &["tracks", "list", "--limit", "1"])["tracks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_rejected_value_proposed_again_is_recorded_with_a_plain_warning_and_a_dry_run_says_so_first() {
    let sandbox = Sandbox::new();
    let track = first_track(&sandbox);
    let propose = |stars: &str, more: &[&str]| {
        let mut args = vec![
            "facts",
            "record",
            &track,
            "energy",
            stars,
            "--source",
            "agent:rater",
            "--confidence",
            "0.6",
        ];
        args.extend_from_slice(more);
        args.iter()
            .map(|s| (*s).to_owned())
            .collect::<Vec<String>>()
    };
    let run = |args: &[String]| {
        ok(
            &sandbox,
            &args.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    };

    // First time: no warning, and it waits for the DJ.
    let first = run(&propose("4", &[]));
    assert!(first.get("warnings").is_none(), "{first}");
    let fact = first["facts"][0]["id"].as_i64().unwrap();
    let waiting = ok(&sandbox, &["review", "waiting"]);
    assert_eq!(waiting["count"], 1, "{waiting}");
    ok(
        &sandbox,
        &["review", "reject", &fact.to_string(), "--source", "dj"],
    );

    // A dry run says it before anything is recorded.
    let facts_before = ok(&sandbox, &["facts", "show", &track, "--all"])["facts"]
        .as_array()
        .unwrap()
        .len();
    let preview = run(&propose("4", &["--dry-run"]));
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["would_record"], 1);
    let message = preview["warnings"][0]["message"].as_str().unwrap();
    assert!(
        message.starts_with("previously rejected on 2")
            && message.ends_with(
                ": it would be recorded but not shown; propose a different value or ask the DJ"
            ),
        "{message}"
    );
    assert_eq!(
        ok(&sandbox, &["facts", "show", &track, "--all"])["facts"]
            .as_array()
            .unwrap()
            .len(),
        facts_before,
        "a dry run records nothing"
    );

    // Recorded again: the answer warns, in JSON and in text.
    let again = run(&propose("4", &[]));
    let warning = &again["warnings"][0];
    assert_eq!(warning["fact"], again["facts"][0]["id"], "{again}");
    assert_eq!(warning["track"], track.as_str());
    assert_eq!(warning["kind"], "energy");
    let message = warning["message"].as_str().unwrap();
    assert!(
        message.starts_with("previously rejected on 2")
            && message
                .ends_with(": recorded but not shown; propose a different value or ask the DJ"),
        "{message}"
    );
    assert_eq!(ok(&sandbox, &["review", "waiting"])["count"], 0);
    let text = sandbox.cli(
        &propose("4", &[])
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    );
    assert!(text.stdout.contains("\nWarning: track "), "{}", text.stdout);
    assert!(
        text.stdout.contains("recorded but not shown"),
        "{}",
        text.stdout
    );

    // Another value, or the same from another source, is not warned about.
    let other = run(&propose("3", &["--dry-run"]));
    assert_eq!(other["warnings"].as_array().unwrap().len(), 0, "{other}");
    let elsewhere = ok(
        &sandbox,
        &[
            "facts",
            "record",
            &track,
            "energy",
            "4",
            "--source",
            "agent:another",
            "--confidence",
            "0.6",
            "--dry-run",
        ],
    );
    assert_eq!(
        elsewhere["warnings"].as_array().unwrap().len(),
        0,
        "{elsewhere}"
    );

    // A dry run makes the checks a recording makes.
    let bad = sandbox.cli(&[
        "--json",
        "facts",
        "record",
        &track,
        "no_such_kind",
        "x",
        "--source",
        "agent:rater",
        "--confidence",
        "0.6",
        "--dry-run",
    ]);
    assert!(!bad.status.success());
    assert_eq!(bad.error_json()["error"]["code"], "kind_not_declared");
}

// Cues can be listed and removed: "get rid of the old first cue point".

/// Gives `track` a memory cue at 1 s, another at 9 s and a hot cue A at 17 s.
fn three_cues(sandbox: &Sandbox, track: &str) {
    sandbox.edit(|writer| {
        writer.add_cue(track, 0, 1_000).unwrap();
        writer.add_cue(track, 0, 9_000).unwrap();
        writer.add_cue(track, 1, 17_000).unwrap();
    });
}

fn cue_ids(list: &serde_json::Value) -> Vec<String> {
    list["cues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cue| cue["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn cues_are_listed_and_removed_as_one_undoable_edit_in_the_agents_run_and_the_window_is_told() {
    let sandbox = Sandbox::new();
    // The fixture's first track; its cues are made before the service starts.
    let track = "10000".to_owned();
    three_cues(&sandbox, &track);

    let list = ok(&sandbox, &["cues", "list", &track]);
    assert_eq!(list["track"], track.as_str());
    let cues = list["cues"].as_array().unwrap();
    assert_eq!(cues.len(), 3, "{list}");
    assert_eq!(
        (
            cues[0]["kind"].as_str(),
            cues[0]["position_ms"].as_u64(),
            cues[0]["time"].as_str()
        ),
        (Some("memory"), Some(1_000), Some("0:01.00"))
    );
    assert_eq!(
        (cues[2]["kind"].as_str(), cues[2]["slot"].as_str()),
        (Some("hot"), Some("A"))
    );
    let text = sandbox.cli(&["cues", "list", &track]);
    assert!(
        text.stdout.contains("3 cue(s)") && text.stdout.contains("hot A"),
        "{}",
        text.stdout
    );
    let ids = cue_ids(&list);

    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();
    let removed = ok(
        &sandbox,
        &[
            "cues",
            "remove",
            &track,
            &ids[0],
            &ids[2],
            "--source",
            "agent:cue-tidier",
            "--description",
            "Remove the old first cue",
        ],
    );

    assert_eq!(removed["removed"].as_array().unwrap().len(), 2, "{removed}");
    assert_eq!(cue_ids(&json_of(&removed, "remaining")), [ids[1].clone()]);
    assert_eq!(
        cue_ids(&ok(&sandbox, &["cues", "list", &track])),
        [ids[1].clone()]
    );
    // One Run, the agent's, with the change in it.
    let run = removed["run"]["id"].as_i64().expect("the edit is in a Run");
    let shown = ok(&sandbox, &["runs", "show", &run.to_string()]);
    assert_eq!(shown["run"]["source"]["kind"], "agent", "{shown}");
    assert_eq!(shown["run"]["source"]["name"], "cue-tidier");
    assert_eq!(shown["run"]["description"], "Remove the old first cue");
    assert!(!shown["entries"].as_array().unwrap().is_empty(), "{shown}");
    // The window and every client are told which track's cues to read
    // again, as after the window's own cue edits.
    let mut events = common::barrier::events_before(&mut watcher);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !events.iter().any(|e| e.event == "cues_changed") && std::time::Instant::now() < deadline
    {
        if let Some(event) = watcher
            .next_event(std::time::Duration::from_millis(200))
            .unwrap()
        {
            events.push(event);
        }
    }
    let told = events
        .iter()
        .find(|e| e.event == "cues_changed")
        .expect("cues_changed");
    assert_eq!(told.data["track_id"], track.as_str());

    // Unwind puts the removed cues back (an agent cannot press Undo).
    let unwound = ok(
        &sandbox,
        &[
            "runs",
            "unwind",
            &run.to_string(),
            "--source",
            "agent:cue-tidier",
        ],
    );
    assert_eq!(unwound["reversed"], 1, "{unwound}");
    assert_eq!(
        unwound["entries"][0]["status"], "will_reverse",
        "{unwound}"
    );
    assert_eq!(cue_ids(&ok(&sandbox, &["cues", "list", &track])), ids);
}

fn json_of(value: &serde_json::Value, key: &str) -> serde_json::Value {
    serde_json::json!({ "cues": value[key] })
}

#[test]
fn removing_cues_honours_library_protection_and_removes_all_or_none() {
    let sandbox = Sandbox::new();
    // The fixture's first track; its cues are made before the service starts.
    let track = "10000".to_owned();
    three_cues(&sandbox, &track);
    let other = "10001".to_owned();
    sandbox.edit(|writer| {
        writer.add_cue(&other, 0, 2_000).unwrap();
    });
    let ids = cue_ids(&ok(&sandbox, &["cues", "list", &track]));
    let others = cue_ids(&ok(&sandbox, &["cues", "list", &other]));

    // One cue named is another track's: nothing is removed.
    let wrong = sandbox.cli(&[
        "--json",
        "cues",
        "remove",
        &track,
        &ids[0],
        &others[0],
        "--source",
        "agent:cue-tidier",
    ]);
    assert!(!wrong.status.success());
    assert_eq!(
        wrong.error_json()["error"]["code"],
        "cue_not_found",
        "{}",
        wrong.stderr
    );
    assert_eq!(cue_ids(&ok(&sandbox, &["cues", "list", &track])).len(), 3);
    assert_eq!(cue_ids(&ok(&sandbox, &["cues", "list", &other])).len(), 1);

    // Library Protection refuses it; listing is still answered.
    sandbox.protect(true);
    let refused = sandbox.cli(&[
        "--json",
        "cues",
        "remove",
        &track,
        &ids[0],
        "--source",
        "agent:cue-tidier",
    ]);
    assert!(!refused.status.success());
    assert_eq!(
        refused.error_json()["error"]["code"],
        "library_protected",
        "{}",
        refused.stderr
    );
    assert_eq!(cue_ids(&ok(&sandbox, &["cues", "list", &track])).len(), 3);

    let missing = sandbox.cli(&["--json", "cues", "list", "no-such-track"]);
    assert_eq!(missing.error_json()["error"]["code"], "track_not_found");
}

#[test]
fn import_embedded_takes_track_ids_as_plain_arguments_as_well_as_with_tracks() {
    let sandbox = Sandbox::new();
    let ids = |report: &serde_json::Value| -> Vec<String> {
        report["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["track"]["id"].as_str().unwrap().to_owned())
            .collect()
    };

    let plain = ok(
        &sandbox,
        &["lyrics", "import-embedded", "--dry-run", "10001", "10002"],
    );
    assert_eq!(ids(&plain), ["10001", "10002"], "{plain}");
    let named = ok(
        &sandbox,
        &[
            "lyrics",
            "import-embedded",
            "--dry-run",
            "--tracks",
            "10001",
            "10002",
        ],
    );
    assert_eq!(ids(&named), ["10001", "10002"]);
    // Both at once are one list.
    let both = ok(
        &sandbox,
        &[
            "lyrics",
            "import-embedded",
            "10003",
            "--dry-run",
            "--tracks",
            "10001",
        ],
    );
    assert_eq!(ids(&both), ["10001", "10003"], "{both}");
}

#[test]
fn a_lyrics_batch_names_the_tracks_it_did_not_reach_and_carries_on_with_the_rest() {
    let sandbox = Sandbox::new();
    // No lyrics source answers here (a closed local port): the track that
    // is in the Library is reported as failed, the one that is not as not
    // reached, and the batch is not refused whole.
    let mut command = sandbox.command();
    command
        .env("WRECKORDBOX_LOOKUP_LRCLIB_URL", "http://127.0.0.1:1")
        .args([
            "--json",
            "lyrics",
            "fetch",
            "--dry-run",
            "10001",
            "99999",
            "10002",
        ]);
    let run = sandbox.run(&mut command);
    assert!(run.status.success(), "{}{}", run.stdout, run.stderr);
    let report = run.json();

    let reached: Vec<&str> = report["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["track"].as_str().unwrap())
        .collect();
    assert_eq!(reached, ["10001", "10002"], "{report}");
    assert_eq!(
        report["not_reached"].as_array().unwrap().len(),
        1,
        "{report}"
    );
    assert_eq!(report["not_reached"][0]["track"], "99999");

    let mut command = sandbox.command();
    command
        .env("WRECKORDBOX_LOOKUP_LRCLIB_URL", "http://127.0.0.1:1")
        .args(["lyrics", "fetch", "--dry-run", "10001", "99999"]);
    let text = sandbox.run(&mut command);
    assert!(
        text.stdout.contains("99999: not reached: ")
            && text
                .stdout
                .contains("1 not reached: 99999. Ask for these again."),
        "{}",
        text.stdout
    );
}

#[test]
fn a_read_that_loses_the_service_is_asked_once_more_before_it_fails() {
    use std::io::BufRead;
    let sandbox = Sandbox::new();
    // Where the service's socket is, something that takes one command and
    // goes away without answering: a window that is restarting.
    let socket = sandbox.config().socket_path(sandbox.location());
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let going = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        let _ = std::io::BufReader::new(&stream).read_line(&mut line);
        drop(listener);
        let _ = std::fs::remove_file(&socket);
        line
    });

    let mut command = sandbox.command();
    command
        .env("WRECKORDBOX_RETRY_WAIT_MS", "300")
        .args(["--json", "tracks", "list", "--limit", "1"]);
    let read = sandbox.run(&mut command);

    assert!(going.join().unwrap().contains("tracks.list"));
    assert!(read.status.success(), "{}{}", read.stdout, read.stderr);
    assert_eq!(read.json()["tracks"].as_array().unwrap().len(), 1);
}
