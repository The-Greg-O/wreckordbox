//! One name, every command: a playlist is named by its identifier or by
//! its exact name wherever a command takes one, and a name two lists
//! carry is answered with the candidates and their identifiers. The real
//! binary against a service on a throwaway Library.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use crate::common;

use common::Sandbox;
use serde_json::Value;

fn ok(sandbox: &Sandbox, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    let run = sandbox.cli(&all);
    assert!(run.status.success(), "{args:?}: {}", run.stderr);
    run.json()
}

fn refused(sandbox: &Sandbox, args: &[&str]) -> (String, String) {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    let run = sandbox.cli(&all);
    assert!(!run.status.success(), "{args:?}: {}", run.stdout);
    let error = run.error_json();
    (
        error["error"]["code"].as_str().unwrap().to_owned(),
        error["error"]["message"].as_str().unwrap().to_owned(),
    )
}

fn track_ids(listing: &Value) -> Vec<String> {
    listing["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|track| track["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_playlist_is_read_and_edited_by_its_name_as_by_its_identifier() {
    let sandbox = Sandbox::new();
    let id = sandbox.create_playlist("Harbour Lights", &[0, 1, 2]);

    let by_id = ok(&sandbox, &["playlists", "tracks", &id]);
    let by_name = ok(&sandbox, &["playlists", "tracks", "Harbour Lights"]);
    assert_eq!(track_ids(&by_id).len(), 3);
    assert_eq!(by_id, by_name);

    // The commands that change a playlist take the name too, and answer
    // with the identifier.
    let first = track_ids(&by_id)[0].clone();
    let removed = ok(&sandbox, &["playlists", "remove", "Harbour Lights", &first]);
    assert_eq!(removed["playlist"], id.as_str(), "{removed}");
    let renamed = ok(
        &sandbox,
        &["playlists", "rename", "Harbour Lights", "Harbour Dawn"],
    );
    assert_eq!(renamed["playlist"], id.as_str(), "{renamed}");
    let copied = ok(&sandbox, &["playlists", "copy", "Harbour Dawn"]);
    assert_ne!(copied["playlist"], id.as_str(), "{copied}");
    let after = ok(&sandbox, &["playlists", "tracks", "Harbour Dawn"]);
    assert_eq!(track_ids(&after).len(), 2);

    // A folder is named the same way where a command takes a parent.
    let folder = ok(&sandbox, &["playlists", "create-folder", "Weekend Crates"]);
    let moved = ok(
        &sandbox,
        &[
            "playlists",
            "move",
            "Harbour Dawn",
            "--parent",
            "Weekend Crates",
        ],
    );
    assert_eq!(moved["parent"], folder["playlist"], "{moved}");
    let made = ok(
        &sandbox,
        &[
            "playlists",
            "create",
            "Late Shift",
            "--parent",
            "Weekend Crates",
        ],
    );
    assert_eq!(made["parent"], folder["playlist"], "{made}");

    let deleted = ok(&sandbox, &["playlists", "delete", "Late Shift"]);
    assert_eq!(deleted["playlist"], made["playlist"], "{deleted}");
}

#[test]
fn a_name_two_playlists_carry_is_answered_with_the_candidates_and_their_ids() {
    let sandbox = Sandbox::new();
    let first = sandbox.create_playlist("Twin Peaks Hour", &[0]);
    let folder = ok(&sandbox, &["playlists", "create-folder", "Archive Shelf"]);
    let second = ok(
        &sandbox,
        &[
            "playlists",
            "create",
            "Twin Peaks Hour",
            "--parent",
            folder["playlist"].as_str().unwrap(),
        ],
    );
    let second = second["playlist"].as_str().unwrap();

    for args in [
        vec!["playlists", "tracks", "Twin Peaks Hour"],
        vec!["playlists", "delete", "Twin Peaks Hour"],
        vec!["tracks", "query", "--playlist", "Twin Peaks Hour"],
    ] {
        let (code, message) = refused(&sandbox, &args);
        assert_eq!(code, "bad_request", "{args:?}: {message}");
        assert!(message.contains(&first), "{args:?}: {message}");
        assert!(message.contains(second), "{args:?}: {message}");
        assert!(message.contains("in Archive Shelf"), "{args:?}: {message}");
        assert!(message.contains("at the top level"), "{args:?}: {message}");
    }
    // Nothing was deleted, and the identifier still names one of them.
    let listed = ok(&sandbox, &["playlists", "tracks", &first]);
    assert_eq!(track_ids(&listed).len(), 1);
}

#[test]
fn a_name_no_playlist_carries_is_not_found() {
    let sandbox = Sandbox::new();
    let (code, message) = refused(&sandbox, &["playlists", "tracks", "No Such Crate"]);
    assert_eq!(code, "playlist_not_found", "{message}");
}
