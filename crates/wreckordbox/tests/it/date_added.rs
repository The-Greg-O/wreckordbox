//! `wreckordbox tracks date-added`: setting the day tracks were added,
//! through the real CLI and a service on a throwaway Library.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::time::Duration;

use serde_json::{json, Value};

use crate::common::Sandbox;

fn ok(s: &Sandbox, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    let out = s.cli(&all);
    assert!(out.status.success(), "{args:?}: {}", out.stderr);
    out.json()
}

fn refused(s: &Sandbox, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    let out = s.cli(&all);
    assert!(!out.status.success(), "{args:?}: {}", out.stdout);
    out.error_json()["error"]["code"].clone()
}

fn added(s: &Sandbox, id: &str) -> Value {
    ok(s, &["tracks", "show", id])["date_added"].clone()
}

#[test]
fn dates_are_set_together_in_one_run_that_unwinds() {
    let s = Sandbox::new();
    let stamped = s.import_track("Imported.wav", 2);
    let today = added(&s, &stamped);
    assert!(today.is_string(), "an import stamps its own day");
    let mut watcher = s.client();
    watcher.subscribe().unwrap();

    let first = format!("{stamped}=2021-03-04");
    let dry = ok(
        &s,
        &[
            "tracks",
            "date-added",
            &first,
            "10003=2019-12-31",
            "--dry-run",
        ],
    );
    assert_eq!(
        (&dry["changed"], &dry["generation"]),
        (&json!(2), &json!(null))
    );
    assert_eq!(added(&s, &stamped), today, "a dry run changes nothing");

    let set = ok(&s, &["tracks", "date-added", &first, "10003=2019-12-31"]);
    assert_eq!(set["changed"], 2);
    assert_eq!(set["tracks"][0]["previous"], today);
    assert_eq!(added(&s, &stamped), "2021-03-04");
    assert_eq!(added(&s, "10003"), "2019-12-31");
    let told = watcher
        .next_event(Duration::from_secs(5))
        .unwrap()
        .expect("a change");
    assert_eq!(told.event, "library_changed");
    // What the Library selects by date follows at once.
    let found = ok(&s, &["tracks", "query", "--date-added", "2021-03-04"]);
    assert_eq!(found["tracks"][0]["id"], stamped.as_str());

    // The same again changes nothing and takes no Run.
    let again = ok(&s, &["tracks", "date-added", &first]);
    assert_eq!(
        (&again["changed"], &again["run"]),
        (&json!(0), &json!(null))
    );

    let run = set["run"]["id"].to_string();
    assert_eq!(ok(&s, &["runs", "unwind", &run])["reversed"], 1);
    assert_eq!(added(&s, &stamped), today);
    assert_eq!(added(&s, "10003"), Value::Null, "it had no date");
}

#[test]
fn a_bad_date_an_unknown_or_repeated_track_or_protection_changes_nothing() {
    let s = Sandbox::new();
    for (second, code) in [
        ("10004=2021-02-30", "invalid_date"),
        ("999999=2021-02-03", "track_not_found"),
        ("10003=2021-02-03", "bad_request"),
    ] {
        assert_eq!(
            refused(&s, &["tracks", "date-added", "10003=2020-01-02", second]),
            code
        );
    }
    ok(&s, &["protection", "on"]);
    assert_eq!(
        refused(&s, &["tracks", "date-added", "10003=2020-01-02"]),
        "library_protected"
    );
    assert_eq!(added(&s, "10003"), Value::Null);
}
