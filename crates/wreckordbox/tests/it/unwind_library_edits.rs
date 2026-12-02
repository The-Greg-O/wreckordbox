//! `runs unwind` takes back a playlist saved from a Set plan, a playlist
//! made, and cues removed: through the real CLI on a disposable Library.
use crate::common::Sandbox;
use serde_json::Value;

fn ok(s: &Sandbox, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    let out = s.cli(&all);
    assert!(out.status.success(), "{args:?}: {}", out.stderr);
    out.json()
}

fn run_of(answer: &Value) -> String {
    answer["run"]["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("no Run in {answer}"))
        .to_string()
}

/// The playlist's entries as (entry id, track id), in order.
fn entries(s: &Sandbox, playlist: &str) -> Vec<(String, String)> {
    ok(s, &["playlists", "tracks", playlist])["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["entry_id"].as_str().unwrap_or_default().to_owned(),
                t["id"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn listed(s: &Sandbox, playlist: &str) -> bool {
    ok(s, &["playlists", "tree"])["playlists"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == playlist)
}

fn draft_of(s: &Sandbox, playlist: &str) -> String {
    ok(
        s,
        &[
            "set-plan",
            "from-playlist",
            playlist,
            "--name",
            "Lantern draft",
            "--source",
            "agent:fixture",
        ],
    )["id"]
        .to_string()
}

#[test]
fn a_replaced_playlist_gets_its_order_and_contents_back() {
    let s = Sandbox::new();
    let playlist = s.create_playlist("Lantern", &[2, 0, 3]);
    let before = entries(&s, &playlist);
    let id = draft_of(&s, &playlist);
    let fourth = rbl_db::fixture::track_id(4);
    ok(
        &s,
        &[
            "set-plan", "edit", &id, "--remove", "1", "--insert", &fourth, "1", "--swap", "2", "3",
        ],
    );
    let saved = ok(
        &s,
        &[
            "set-plan",
            "to-playlist",
            &id,
            "--replace",
            &playlist,
            "--source",
            "agent:fixture",
        ],
    );
    assert_ne!(entries(&s, &playlist), before);
    let run = run_of(&saved);

    let plan = ok(&s, &["runs", "unwind", &run, "--dry-run"]);
    assert_eq!(plan["entries"][0]["status"], "will_reverse", "{plan}");
    assert_eq!(entries(&s, &playlist).len(), 3);

    // Protection refuses it like any Library edit.
    ok(&s, &["protection", "on"]);
    let refused = s.cli(&["--json", "runs", "unwind", &run]);
    assert_eq!(refused.error_json()["error"]["code"], "library_protected");
    ok(&s, &["protection", "off"]);

    let applied = ok(&s, &["runs", "unwind", &run]);
    assert_eq!(applied["reversed"], 1, "{applied}");
    // The same entries (ids kept for the ones that stayed), the same order.
    assert_eq!(entries(&s, &playlist), before);

    // And the Unwind itself can be unwound.
    let again = ok(&s, &["runs", "unwind", &run_of(&applied)]);
    assert_eq!(again["reversed"], 1, "{again}");
    let tracks: Vec<String> = entries(&s, &playlist).into_iter().map(|e| e.1).collect();
    assert_eq!(tracks[0], fourth);
}

#[test]
fn a_replaced_playlist_changed_since_is_kept_unless_forced() {
    let s = Sandbox::new();
    let playlist = s.create_playlist("Lantern", &[2, 0, 3]);
    let before = entries(&s, &playlist);
    let id = draft_of(&s, &playlist);
    ok(&s, &["set-plan", "edit", &id, "--swap", "1", "3"]);
    let saved = ok(
        &s,
        &["set-plan", "to-playlist", &id, "--replace", &playlist],
    );
    let run = run_of(&saved);
    let fifth = rbl_db::fixture::track_id(5);
    ok(&s, &["playlists", "add", &playlist, &fifth]);
    let after_add = entries(&s, &playlist);

    let kept = ok(&s, &["runs", "unwind", &run]);
    assert_eq!(kept["reversed"], 0, "{kept}");
    assert_eq!(kept["entries"][0]["status"], "changed_since");
    assert_eq!(entries(&s, &playlist), after_add);

    let forced = ok(&s, &["runs", "unwind", &run, "--force"]);
    assert_eq!(forced["reversed"], 1, "{forced}");
    assert_eq!(entries(&s, &playlist), before);
}

#[test]
fn a_playlist_saved_from_a_set_plan_is_deleted_by_unwind_and_comes_back() {
    let s = Sandbox::new();
    let source = s.create_playlist("Lantern", &[2, 0, 3]);
    let id = draft_of(&s, &source);
    let saved = ok(
        &s,
        &["set-plan", "to-playlist", &id, "--name", "Harbour lights"],
    );
    let made = saved["playlist"].as_str().unwrap().to_owned();
    let run = run_of(&saved);
    assert!(listed(&s, &made));
    let contents = entries(&s, &made);

    let applied = ok(&s, &["runs", "unwind", &run]);
    assert_eq!(applied["reversed"], 1, "{applied}");
    assert!(!listed(&s, &made));
    assert!(listed(&s, &source));

    let again = ok(&s, &["runs", "unwind", &run_of(&applied)]);
    assert!(listed(&s, &made), "{again}");
    assert_eq!(entries(&s, &made), contents);
}

#[test]
fn a_playlist_an_agent_made_and_filled_is_deleted_by_unwinding_its_run() {
    let s = Sandbox::new();
    let run = ok(
        &s,
        &[
            "runs",
            "start",
            "--source",
            "agent:fixture",
            "--description",
            "Make a playlist",
        ],
    )["id"]
        .to_string();
    let (a, b) = (rbl_db::fixture::track_id(1), rbl_db::fixture::track_id(2));
    let made = ok(
        &s,
        &["playlists", "create", "Night ferry", "--run", &run, &a],
    );
    let playlist = made["playlist"].as_str().unwrap().to_owned();
    ok(&s, &["playlists", "add", &playlist, &b, "--run", &run]);
    ok(&s, &["runs", "finish", &run]);
    assert_eq!(entries(&s, &playlist).len(), 2);

    let plan = ok(&s, &["runs", "unwind", &run, "--dry-run"]);
    assert!(
        plan["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["status"] == "will_reverse"),
        "{plan}"
    );
    let applied = ok(&s, &["runs", "unwind", &run]);
    assert!(!listed(&s, &playlist), "{applied}");

    // An empty playlist made alone goes the same way.
    let alone = ok(&s, &["playlists", "create", "Quiet pier"]);
    let id = alone["playlist"].as_str().unwrap().to_owned();
    ok(&s, &["runs", "unwind", &run_of(&alone)]);
    assert!(!listed(&s, &id));
}

#[test]
fn a_made_playlist_filled_since_is_kept() {
    let s = Sandbox::new();
    let made = ok(&s, &["playlists", "create", "Night ferry"]);
    let playlist = made["playlist"].as_str().unwrap().to_owned();
    ok(
        &s,
        &["playlists", "add", &playlist, &rbl_db::fixture::track_id(1)],
    );
    let kept = ok(&s, &["runs", "unwind", &run_of(&made)]);
    assert_eq!(kept["reversed"], 0, "{kept}");
    assert_eq!(kept["entries"][0]["status"], "changed_since");
    assert!(listed(&s, &playlist));
}

#[test]
fn removed_cues_come_back_with_their_positions_and_slots() {
    let s = Sandbox::new();
    let track = rbl_db::fixture::track_id(0);
    s.edit(|writer| {
        writer.add_cue(&track, 0, 1_000).unwrap();
        writer.add_cue(&track, 0, 9_000).unwrap();
        writer.add_cue(&track, 1, 17_000).unwrap();
    });
    let before = ok(&s, &["cues", "list", &track]);
    let ids: Vec<String> = before["cues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect();
    let removed = ok(
        &s,
        &[
            "cues",
            "remove",
            &track,
            &ids[0],
            &ids[2],
            "--source",
            "agent:fixture",
        ],
    );
    let run = run_of(&removed);
    assert_eq!(
        ok(&s, &["cues", "list", &track])["cues"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let plan = ok(&s, &["runs", "unwind", &run, "--dry-run"]);
    assert_eq!(plan["entries"][0]["status"], "will_reverse", "{plan}");
    let applied = ok(&s, &["runs", "unwind", &run]);
    assert_eq!(applied["reversed"], 1, "{applied}");
    assert_eq!(ok(&s, &["cues", "list", &track])["cues"], before["cues"]);

    // Unwinding the Unwind removes them again.
    ok(&s, &["runs", "unwind", &run_of(&applied)]);
    assert_eq!(
        ok(&s, &["cues", "list", &track])["cues"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_hot_cue_slot_taken_since_refuses_the_whole_unwind() {
    let s = Sandbox::new();
    let track = rbl_db::fixture::track_id(0);
    s.edit(|writer| {
        writer.add_cue(&track, 1, 17_000).unwrap();
    });
    let list = ok(&s, &["cues", "list", &track]);
    let cue = list["cues"][0]["id"].as_str().unwrap().to_owned();
    let removed = ok(&s, &["cues", "remove", &track, &cue]);
    // Stop the service so the fixture can take pad A meanwhile.
    let mut client = s.client();
    let _ = client.stop();
    std::thread::sleep(std::time::Duration::from_millis(300));
    s.edit(|writer| {
        writer.add_cue(&track, 1, 30_000).unwrap();
    });
    let refused = s.cli(&["--json", "runs", "unwind", &run_of(&removed)]);
    assert!(!refused.status.success(), "{}", refused.stdout);
    assert!(
        refused.stderr.contains("Hot Cue A has been set since"),
        "{}",
        refused.stderr
    );
    assert_eq!(
        ok(&s, &["cues", "list", &track])["cues"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

fn linked(s: &Sandbox, playlist: &str) -> bool {
    ok(s, &["set-plan", "list"])["linked_playlists"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["playlist_id"] == playlist)
}

#[test]
fn unwinding_a_save_also_takes_back_the_recipe_the_playlist_remembers() {
    let s = Sandbox::new();
    let playlist = s.create_playlist("Lantern", &[2, 0, 3]);
    let id = draft_of(&s, &playlist);
    ok(&s, &["set-plan", "edit", &id, "--swap", "1", "2"]);
    assert!(!linked(&s, &playlist), "a hand-built playlist has no Recipe");
    let saved = ok(
        &s,
        &["set-plan", "to-playlist", &id, "--replace", &playlist],
    );
    assert!(linked(&s, &playlist));
    let undone = ok(&s, &["runs", "unwind", &run_of(&saved)]);
    assert_eq!(undone["links_restored"][0]["playlist"], playlist, "{undone}");
    assert!(
        !linked(&s, &playlist),
        "the playlist is as it was: no Recipe"
    );
    // And the link change is not something a later unwind chokes on.
    let again = ok(&s, &["runs", "unwind", &run_of(&saved), "--dry-run"]);
    assert_eq!(again["reversed"], 0, "{again}");
}
