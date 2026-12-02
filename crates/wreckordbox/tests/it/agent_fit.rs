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
        lines[1].starts_with("Build: 0.1.0, built 2"),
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
    assert_eq!(status["build"]["version"], "0.1.0");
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
