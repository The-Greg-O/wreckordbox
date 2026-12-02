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
