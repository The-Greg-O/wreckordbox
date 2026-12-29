//! Many tracks' MyTags and ratings from one file (`tracks apply`), and a
//! backup asked for by itself (`backup create`): the real CLI and a service
//! on a fixture Library. Never the real Library or real backups.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::time::Duration;

use rbl_db::fixture::{MY_TAG_PEAK, MY_TAG_WARM_UP};
use serde_json::{json, Value};

use crate::common::{self, Details, Sandbox};
use crate::tracks_import::{snapshot, Rig};

/// Track 1 carries Peak, track 2 Peak and Warm-up, track 3 nothing; every
/// track of these three is unrated.
fn prepared() -> Rig {
    let rig = Rig::on(Sandbox::new());
    rig.sandbox.four_categories();
    for (index, tags) in [
        (1, vec![MY_TAG_PEAK]),
        (2, vec![MY_TAG_PEAK, MY_TAG_WARM_UP]),
        (3, vec![]),
    ] {
        rig.sandbox.edit(|writer| {
            let id = rbl_db::fixture::track_id(index);
            let tags: Vec<String> = tags.iter().map(|tag| (*tag).to_owned()).collect();
            writer.set_my_tags(&id, &tags).unwrap();
            writer.set_rating(&id, 0).unwrap();
        });
    }
    rig
}

fn id(index: usize) -> String {
    rbl_db::fixture::track_id(index)
}

fn file(rig: &Rig, changes: &Value) -> String {
    let path = rig.downloads.path().join("changes.json");
    std::fs::write(&path, changes.to_string()).unwrap();
    path.to_string_lossy().into_owned()
}

/// A track's tags, as `Category/Name`, sorted, and its rating.
fn state(rig: &Rig, index: usize) -> (Vec<String>, u64) {
    let tags = rig.ok(&["mytags", "show", &id(index)]);
    let mut names: Vec<String> = tags["my_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| {
            format!(
                "{}/{}",
                tag["category"].as_str().unwrap(),
                tag["name"].as_str().unwrap()
            )
        })
        .collect();
    names.sort();
    let shown = rig.ok(&["tracks", "show", &id(index)]);
    (names, shown["rating"].as_u64().unwrap())
}

fn everything(rig: &Rig) -> Vec<(Vec<String>, u64)> {
    (1..=3).map(|index| state(rig, index)).collect()
}

/// Peak becomes a new tag, one track is warmed down, two are rated.
fn swap() -> Value {
    json!({
        "create_tags": [
            {"category": "Mood", "name": "Dark/Heavy"},
            {"category": "Situation", "name": "Peak"},
        ],
        "tracks": [
            {"id": id(1), "rating": 4, "add_tags": ["Mood/Dark/Heavy", MY_TAG_WARM_UP],
             "remove_tags": ["Situation/Peak"]},
            {"id": id(2), "add_tags": ["Situation/Peak"], "remove_tags": [MY_TAG_WARM_UP]},
            {"id": id(3), "rating": 0, "remove_tags": [MY_TAG_PEAK]},
        ],
    })
}

#[test]
fn a_file_of_changes_is_previewed_made_as_one_run_and_taken_back() {
    let rig = prepared();
    let before = everything(&rig);
    let changes = file(&rig, &swap());

    // The preview says it all and writes none of it.
    let preview = rig.ok(&["tracks", "apply", &changes, "--dry-run"]);
    assert_eq!(preview["dry_run"], true, "{preview}");
    assert_eq!(preview["created_tags"], json!(["Mood/Dark/Heavy"]));
    assert_eq!(preview["changed"], 2, "{preview}");
    assert_eq!(
        preview["tracks"][0]["added"],
        json!(["Mood/Dark/Heavy", "Situation/Warm-up"])
    );
    assert_eq!(preview["tracks"][0]["removed"], json!(["Situation/Peak"]));
    assert_eq!(preview["tracks"][0]["rating"], json!({"from": 0, "to": 4}));
    // Already so: said, and not counted.
    assert_eq!(preview["tracks"][2]["changed"], false, "{preview}");
    assert_eq!(everything(&rig), before);
    let runs = rig.ok(&["runs", "list"])["total"].clone();

    let mut watcher = rig.sandbox.client();
    watcher.subscribe().unwrap();
    common::barrier::settle(&mut watcher);
    let made = rig.ok(&["tracks", "apply", &changes, "--source", "agent:tagger"]);
    assert_eq!(made["dry_run"], false, "{made}");
    assert_eq!(made["tracks"], preview["tracks"]);
    assert_eq!(
        (
            &made["tags_added"],
            &made["tags_removed"],
            &made["ratings_changed"]
        ),
        (&json!(2), &json!(2), &json!(1)),
        "{made}"
    );
    assert!(made["take_back"].as_str().unwrap().contains("stays"));
    let after = vec![
        (
            vec!["Mood/Dark/Heavy".to_owned(), "Situation/Warm-up".to_owned()],
            4,
        ),
        (vec!["Situation/Peak".to_owned()], 0),
        (vec![], 0),
    ];
    assert_eq!(everything(&rig), after);
    let mut told = Vec::new();
    while let Some(event) = watcher.next_event(Duration::from_millis(500)).unwrap() {
        told.push(event.event);
    }
    assert!(
        told.iter().any(|event| event == "library_changed"),
        "{told:?}"
    );

    // One Run, by its source, whose entries do not repeat the file.
    assert_eq!(
        rig.ok(&["runs", "list"])["total"].as_u64().unwrap(),
        runs.as_u64().unwrap() + 1
    );
    let run = made["run"]["id"].as_i64().unwrap().to_string();
    let shown = rig.ok(&["runs", "show", &run]);
    let entries = shown["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3, "{shown}");
    assert_eq!(entries[1]["command"]["args"]["ids"], json!([id(1), id(2)]));
    assert!(entries[1]["command"]["args"]["tracks"].is_null(), "{shown}");

    // Asked again, there is nothing to do and no Run.
    let again = rig.ok(&["tracks", "apply", &changes]);
    assert_eq!(again["changed"], 0, "{again}");
    assert_eq!(again["created_tags"], json!([]));
    assert!(again["run"].is_null(), "{again}");

    // Unwound: every tag and rating, not the tag made.
    rig.ok(&["runs", "unwind", &run]);
    assert_eq!(everything(&rig), before);
    let tags = rig.ok(&["mytags", "list"]).to_string();
    assert!(tags.contains("Dark/Heavy"), "{tags}");
}

#[test]
fn one_bad_change_refuses_the_whole_file_and_names_every_problem() {
    let rig = prepared();
    let before = everything(&rig);
    let changes = file(
        &rig,
        &json!({
            "create_tags": [{"category": "Nowhere", "name": "Dub"}],
            "tracks": [
                {"id": id(1), "rating": 4, "remove_tags": [MY_TAG_PEAK]},
                {"id": "999999", "rating": 1},
                {"id": id(2), "rating": 6, "add_tags": ["Mood/Missing"]},
                {"id": id(3), "add_tags": [MY_TAG_PEAK], "remove_tags": ["Situation/Peak"]},
                {"id": id(1), "rating": 2},
            ],
        }),
    );
    for extra in [None, Some("--dry-run")] {
        let mut args = vec!["tracks", "apply", &changes];
        args.extend(extra);
        let refused = rig.refused(&args);
        assert_eq!(refused["code"], "invalid_changes", "{refused}");
        let message = refused["message"].as_str().unwrap();
        for part in [
            "6 changes cannot be made",
            "Nowhere",
            "tracks[1] (track 999999)",
            "6 is not a rating",
            "Mood/Missing",
            "both added and removed",
            "tracks[4]",
            "listed more than once",
        ] {
            assert!(message.contains(part), "{part}: {message}");
        }
    }
    assert_eq!(everything(&rig), before);

    // A misspelt field is a mistake, not something to pass over.
    let changes = file(&rig, &json!({"tracks": [{"id": id(1), "stars": 4}]}));
    let refused = rig.refused(&["tracks", "apply", &changes]);
    assert_eq!(refused["code"], "bad_request", "{refused}");
    assert!(refused["message"].as_str().unwrap().contains("stars"));
    let changes = file(&rig, &json!({"tracks": []}));
    assert_eq!(
        rig.refused(&["tracks", "apply", &changes])["code"],
        "bad_request"
    );
}

#[test]
fn a_protected_library_refuses_the_changes_and_still_previews_and_backs_up() {
    let rig = prepared();
    let changes = file(&rig, &swap());
    rig.ok(&["protection", "on"]);
    let library = rig.sandbox.location().share_root.clone();
    let before = snapshot(&library);

    let refused = rig.refused(&["tracks", "apply", &changes, "--backup"]);
    assert_eq!(refused["code"], "library_protected", "{refused}");
    assert_eq!(
        rig.ok(&["tracks", "apply", &changes, "--dry-run"])["changed"],
        2
    );
    assert_eq!(rig.ok(&["backup", "list"])["backups"], json!([]));

    let made = rig.ok(&["backup", "create"])["backup"].clone();
    assert!(std::path::Path::new(made["path"].as_str().unwrap()).is_file());
    assert_eq!(made["sidecar"], true, "{made}");
    assert_eq!(rig.ok(&["backup", "list"])["backups"], json!([made]));
    assert_eq!(snapshot(&library), before);
}

#[test]
fn a_backup_taken_first_puts_back_what_the_changes_did() {
    let rig = prepared();
    let before = everything(&rig);
    let changes = file(&rig, &swap());

    let made = rig.ok(&["tracks", "apply", &changes, "--backup"]);
    let backup = made["large_run"]["backup"]["path"].as_str().unwrap();
    assert_ne!(everything(&rig), before);

    rig.ok(&["stop"]);
    rig.ok(&["backup", "restore", backup, "--yes"]);
    assert_eq!(everything(&rig), before);
    // The tag it created is gone too.
    let tags = rig.ok(&["mytags", "list"]).to_string();
    assert!(!tags.contains("Dark/Heavy"), "{tags}");
}

#[test]
fn comments_follow_the_tags_when_asked_and_standard_input_is_read() {
    use std::io::Write as _;
    use std::process::Stdio;
    let rig = prepared();
    rig.sandbox.detail_track(
        3,
        &Details {
            comment: "good",
            ..Details::default()
        },
    );
    let changes = json!({"tracks": [{"id": id(3), "add_tags": [MY_TAG_PEAK, MY_TAG_WARM_UP]}]});
    let mut child = rig
        .sandbox
        .command()
        .args(["--json", "tracks", "apply", "-", "--comments"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(changes.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    let shown = rig.ok(&["tracks", "show", &id(3)]);
    assert_eq!(shown["comment"], "good /* Peak / Warm-up */", "{shown}");
    let run = answer["run"]["id"].as_i64().unwrap().to_string();
    rig.ok(&["runs", "unwind", &run]);
    assert_eq!(rig.ok(&["tracks", "show", &id(3)])["comment"], "good");
}
