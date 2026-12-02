//! Iterating on a draft (n-fix-core): refill and time spans, suggestions,
//! pins said and held, the revision history, and the links between drafts
//! and playlists. Through the real CLI against a service on a fixture
//! Library.
use crate::common;

use std::path::PathBuf;

use common::Sandbox;
use serde_json::Value;

fn ok(sandbox: &Sandbox, args: &[&str]) -> Value {
    let run = sandbox.cli(args);
    assert!(run.status.success(), "{args:?}: {}", run.stderr);
    run.json()
}

fn recipe(sandbox: &Sandbox, name: &str, text: &str) -> PathBuf {
    let path = sandbox.path().join("recipes").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

fn order(plan: &Value) -> Vec<String> {
    plan["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_owned())
        .collect()
}

fn texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

/// Ten fixture tracks in one key, and a four-track draft built from them.
fn draft(sandbox: &Sandbox, extra: &str) -> (String, Vec<String>, Value) {
    draft_with(sandbox, extra, None)
}

/// As [`draft`], with one track of the pool (`clash`) a tritone away, so
/// it can never be in a plan that keeps the key limit.
fn draft_with(
    sandbox: &Sandbox,
    extra: &str,
    clash: Option<usize>,
) -> (String, Vec<String>, Value) {
    for i in 0..10 {
        let key = if clash == Some(i) { "2A" } else { "8A" };
        sandbox.describe_track(i, &format!("Lantern {i}\u{a0}"), "Fixture Artist", key, 3);
    }
    let ids: Vec<String> = (0..10).map(rbl_db::fixture::track_id).collect();
    let file = recipe(
        sandbox,
        "iterate.toml",
        &format!("version = 1\nname = \"Lanterns\"\ntracks = 4\nstart_clock = '19:00'\n[key]\nmax_moves = 1\n{extra}"),
    );
    let mut args = vec![
        "--json",
        "set-plan",
        "build",
        file.to_str().unwrap(),
        "--source",
        "agent:fixture",
    ];
    args.extend(ids.iter().map(String::as_str));
    let built = ok(sandbox, &args);
    assert_eq!(built["built"], true, "{built}");
    let id = built["set_plan"]["id"].to_string();
    (id, ids, built["set_plan"]["plan"].clone())
}

#[test]
fn a_resequence_that_changes_nothing_says_so_and_a_refill_brings_other_tracks_in() {
    let sandbox = Sandbox::new();
    let (id, _, built) = draft(&sandbox, "");
    let before = order(&built);
    let first = ok(
        &sandbox,
        &["--json", "set-plan", "edit", &id, "--resequence", "1..4"],
    );
    let again = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "edit",
            &id,
            "--resequence",
            "1..4",
            "--dry-run",
        ],
    );
    assert_eq!(order(&again["plan"]), order(&first["plan"]));
    let notes = texts(&again["notes"]);
    assert!(
        notes[0].starts_with("Resequence 1..4 changed nothing: this is already the best order of these tracks under the Recipe."),
        "{notes:?}"
    );
    assert_eq!(again["changes"][0]["changed"], false);
    let said = sandbox.cli(&["set-plan", "edit", &id, "--resequence", "1..4", "--dry-run"]);
    assert!(said.stdout.contains("changed nothing"), "{}", said.stdout);

    // The last two positions, said as a clock time: tracks start every
    // 4:30, so 7:09 pm is where the third starts.
    let current = order(&first["plan"]);
    let preview = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "edit",
            &id,
            "--refill",
            "7:09pm..end",
            "--dry-run",
        ],
    );
    let change = &preview["changes"][0];
    assert_eq!(
        (
            change["op"].as_str(),
            change["from"].as_u64(),
            change["to"].as_u64()
        ),
        (Some("refill"), Some(3), Some(4))
    );
    assert_eq!(change["end"], "7:18 pm");
    assert_eq!(change["left_count"], 2);
    assert_eq!(change["joined_count"], 2);
    let after = order(&preview["plan"]);
    assert_eq!(after[..2], current[..2], "outside the span stays");
    for (left, at) in change["left"].as_array().unwrap().iter().zip(2..) {
        assert_eq!(left["id"], current[at].as_str());
        assert!(left["title"].as_str().unwrap().starts_with("Lantern"));
    }
    for joined in change["joined"].as_array().unwrap() {
        let track = joined["id"].as_str().unwrap();
        assert!(!before.iter().any(|b| b == track) && !current.iter().any(|c| c == track));
        assert!(after.iter().any(|a| a == track));
    }
    assert_eq!(change["joined"].as_array().unwrap().len(), 2);
    assert!(texts(&preview["notes"])[0].starts_with("Refill 3..4: out \"Lantern"));
    assert_eq!(
        preview["plan"]["problems"]["count"], 0,
        "{}",
        preview["plan"]["problems"]
    );
    assert_eq!(
        order(&ok(&sandbox, &["--json", "set-plan", "show", &id])["plan"]),
        current,
        "a dry run keeps nothing"
    );
    let by_time = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "edit",
            &id,
            "--refill",
            "0:09:00..0:13:30",
            "--dry-run",
        ],
    );
    assert_eq!(
        order(&by_time["plan"]),
        after,
        "time into the set names the same span"
    );
    let kept = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "edit",
            &id,
            "--refill",
            "3..4",
            "--source",
            "agent:fixture",
        ],
    );
    assert_eq!(order(&kept["plan"]), after);
    let bad = sandbox.cli(&[
        "--json",
        "set-plan",
        "edit",
        &id,
        "--refill",
        "teatime..end",
    ]);
    assert!(
        bad.error_json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("a wall-clock time such as 9:00pm"),
        "{}",
        bad.stderr
    );
}

#[test]
fn a_refill_with_nothing_else_in_the_pool_says_so_and_a_wider_pool_fills_it() {
    let sandbox = Sandbox::new();
    let playlist = sandbox.create_playlist("Paper boats", &[0, 1, 2]);
    let made = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "from-playlist",
            "Paper boats",
            "--source",
            "agent:fixture",
        ],
    );
    let id = made["id"].to_string();
    let refused = sandbox.cli(&["--json", "set-plan", "edit", &id, "--refill", "2..3"]);
    let message = refused.error_json()["error"]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        message.contains("Cannot refill 2..3")
            && message.contains("0 other usable tracks")
            && message.contains("--pool-all"),
        "{message}"
    );
    let filled = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "edit",
            &id,
            "--refill",
            "2..3",
            "--pool-all",
            "--dry-run",
        ],
    );
    assert_eq!(filled["changes"][0]["joined"].as_array().unwrap().len(), 2);
    let none = ok(&sandbox, &["--json", "set-plan", "suggest", &id, "2"]);
    assert!(none["suggestions"].as_array().unwrap().is_empty());
    assert!(none["note"]
        .as_str()
        .unwrap()
        .contains("--all or --playlist"));
    let some = ok(
        &sandbox,
        &[
            "--json", "set-plan", "suggest", &id, "2", "--all", "--count", "3",
        ],
    );
    assert_eq!(some["suggestions"].as_array().unwrap().len(), 3);
    let _ = playlist;
}

#[test]
fn suggestions_come_with_their_two_transitions_and_what_they_break() {
    let sandbox = Sandbox::new();
    // One pool track in a key a tritone away: it can only break the limit.
    let (id, ids, built) = draft_with(&sandbox, "", Some(9));
    let clash = rbl_db::fixture::track_id(9);
    assert!(ids.contains(&clash) && !order(&built).contains(&clash));
    let answer = ok(
        &sandbox,
        &["--json", "set-plan", "suggest", &id, "2", "--count", "10"],
    );
    assert_eq!(answer["position"], 2);
    assert_eq!(answer["current"]["id"], order(&built)[1].as_str());
    assert_eq!(answer["considered"], 6);
    let all = answer["suggestions"].as_array().unwrap();
    assert_eq!(all.len(), 6);
    let first = &all[0];
    assert_eq!(first["fits"], true, "{first}");
    assert_eq!(first["from_previous"]["track"], order(&built)[0].as_str());
    assert_eq!(first["to_next"]["track"], order(&built)[2].as_str());
    assert!(first["from_previous"]["reasons"][0]
        .as_str()
        .unwrap()
        .starts_with("key: 8A to 8A"));
    let last = all.last().unwrap();
    assert_eq!(
        last["id"],
        clash.as_str(),
        "the one that breaks a limit is last"
    );
    assert_eq!(last["fits"], false);
    assert!(last["from_previous"]["breaks"][0]
        .as_str()
        .unwrap()
        .contains("key.max_moves 1"));
    assert!(texts(&last["new_problems"])
        .iter()
        .any(|p| p.contains("1 \u{2192} 2") && p.contains("key.max_moves 1")));
    let said = sandbox.cli(&["set-plan", "suggest", &id, "2", "--count", "10"]);
    assert!(said.status.success());
    assert!(
        said.stdout.contains("fits")
            && said
                .stdout
                .contains("BREAKS the key limit (key.max_moves 1)"),
        "{}",
        said.stdout
    );
    assert_eq!(
        order(&ok(&sandbox, &["--json", "set-plan", "show", &id])["plan"]),
        order(&built),
        "a suggestion changes nothing"
    );
    let outside_draft = sandbox.cli(&["--json", "set-plan", "suggest", &id, "9"]);
    assert_eq!(outside_draft.error_json()["error"]["code"], "bad_request");
}

#[test]
fn a_pin_is_said_where_asked_and_where_it_landed_and_hold_pins_puts_it_back() {
    let sandbox = Sandbox::new();
    let pinned = rbl_db::fixture::track_id(4);
    let (id, _, built) = draft(
        &sandbox,
        &format!("[[pin]]\ntrack = '{pinned}'\nclock = '0:09:00'\n"),
    );
    let pin = &built["pins"][0];
    assert_eq!(
        pin["sentence"],
        "Pin \"Lantern 4\": asked 7:09 pm, starts 7:09 pm (on time)"
    );
    assert_eq!(
        (pin["position"].as_u64(), pin["off"].as_bool()),
        (Some(3), Some(false))
    );
    assert_eq!(built["problems"]["count"], 0);
    let shown = sandbox.cli(&["set-plan", "show", &id]);
    assert!(
        shown
            .stdout
            .contains("Pin \"Lantern 4\": asked 7:09 pm, starts 7:09 pm (on time)"),
        "{}",
        shown.stdout
    );
    // The DJ's edit wins: the pinned track moves, and the answer says so.
    let edited = ok(
        &sandbox,
        &["--json", "set-plan", "edit", &id, "--remove", "1"],
    );
    let moved = "Pin \"Lantern 4\": asked 7:09 pm, starts 7:04 pm (5 min early)";
    assert_eq!(edited["plan"]["pins"][0]["sentence"], moved);
    assert_eq!(edited["plan"]["pins"][0]["off"], true);
    assert!(texts(&edited["plan"]["problems"]["sentences"]).contains(&moved.to_owned()));
    let note = &texts(&edited["notes"])[0];
    assert!(
        note.starts_with("This edit moved a pinned track off its place.")
            && note.contains(moved)
            && note.contains("--hold-pins"),
        "{note}"
    );
    let extra = rbl_db::fixture::track_id(9);
    let held = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "edit",
            &id,
            "--insert",
            &extra,
            "4",
            "--hold-pins",
        ],
    );
    let pin = &held["plan"]["pins"][0];
    assert_eq!(
        (pin["position"].as_u64(), pin["off"].as_bool()),
        (Some(3), Some(false)),
        "{pin}"
    );
    assert!(texts(&held["notes"])[0].starts_with("Hold pins: moved \"Lantern 4\" to position 3"));
}

#[test]
fn a_draft_keeps_its_history_and_any_revision_can_be_restored() {
    let sandbox = Sandbox::new();
    let (id, _, built) = draft(&sandbox, "");
    let start = order(&built);
    let first = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "edit",
            &id,
            "--swap",
            "1",
            "2",
            "--source",
            "agent:fixture",
        ],
    );
    let second = ok(
        &sandbox,
        &["--json", "set-plan", "edit", &id, "--swap", "3", "4"],
    );
    let third = ok(
        &sandbox,
        &["--json", "set-plan", "edit", &id, "--remove", "4"],
    );
    let history = ok(&sandbox, &["--json", "set-plan", "history", &id]);
    let revisions = history["revisions"].as_array().unwrap();
    assert_eq!(revisions.len(), 4);
    assert_eq!(history["revision"], third["run"]);
    let what: Vec<&str> = revisions
        .iter()
        .map(|r| r["what"].as_str().unwrap())
        .collect();
    assert_eq!(
        what[0],
        format!(
            "remove 4 (\"Lantern {}\")",
            title_number(&second["plan"], 3)
        )
    );
    assert_eq!(what[1], "swap 3 and 4");
    assert_eq!(what[2], "swap 1 and 2");
    assert!(
        what[3].starts_with("built a Set plan of 4 tracks"),
        "{}",
        what[3]
    );
    assert_eq!(revisions[0]["current"], true);
    assert_eq!(revisions[2]["revision"], first["run"]);
    assert_eq!(revisions[2]["source"], "agent:fixture");
    assert_eq!(revisions[1]["source"], "tool:wreckordbox");
    assert_eq!(revisions[0]["tracks"], 3);
    assert!(revisions[0]["at"].as_i64().unwrap() > 1_600_000_000_000);
    let said = sandbox.cli(&["set-plan", "history", &id]);
    assert!(
        said.stdout.contains("swap 1 and 2") && said.stdout.contains("(now)"),
        "{}",
        said.stdout
    );

    // Undo is the latest edit, and says which it was.
    let undone = ok(&sandbox, &["--json", "set-plan", "edit", &id, "--undo"]);
    assert_eq!(undone["undid"]["revision"], third["run"]);
    assert_eq!(order(&undone["plan"]), order(&second["plan"]));
    assert!(texts(&undone["notes"])[0]
        .starts_with(&format!("Undid revision {}: remove 4", third["run"])));
    // The earlier one, by its revision.
    let restored = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "edit",
            &id,
            "--restore",
            &first["run"].to_string(),
        ],
    );
    assert_eq!(order(&restored["plan"]), order(&first["plan"]));
    assert_eq!(restored["restored"], first["run"]);
    let back = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "edit",
            &id,
            "--restore",
            &revisions[3]["revision"].to_string(),
        ],
    );
    assert_eq!(order(&back["plan"]), start, "back to the build");
    assert_eq!(
        ok(&sandbox, &["--json", "set-plan", "history", &id])["revisions"]
            .as_array()
            .unwrap()
            .len(),
        7,
        "an undo and a restore are revisions too"
    );
    let missing = sandbox.cli(&["--json", "set-plan", "edit", &id, "--restore", "987654"]);
    assert!(missing.error_json()["error"]["message"]
        .as_str()
        .unwrap()
        .contains(&format!(
            "has no revision 987654: `set-plan history {id}` lists them"
        )));
}

fn title_number(plan: &Value, position: usize) -> u32 {
    plan["tracks"][position]["title"]
        .as_str()
        .unwrap()
        .rsplit(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn deleting_a_draft_says_what_stays_linked_and_unlink_removes_the_recipe() {
    let sandbox = Sandbox::new();
    let (id, _, _) = draft(&sandbox, "");
    let saved = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "to-playlist",
            &id,
            "--name",
            "Harbour lights",
            "--source",
            "agent:fixture",
        ],
    );
    let playlist = saved["playlist"].as_str().unwrap().to_owned();
    let preview = ok(
        &sandbox,
        &["--json", "set-plan", "delete", &id, "--dry-run"],
    );
    assert_eq!(preview["deleted"], false);
    assert!(
        preview.get("previous_name").is_none(),
        "a deletion is not a rename"
    );
    assert_eq!(
        preview["linked_playlists"][0]["playlist_id"],
        playlist.as_str()
    );
    assert_eq!(preview["linked_playlists"][0]["name"], "Harbour lights");
    let message = preview["message"].as_str().unwrap();
    assert!(
        message.starts_with("Would delete the draft \"Lanterns\"")
            && message.contains("Its Recipe stays on the playlist \"Harbour lights\"")
            && message.contains(&format!(
                "`wreckordbox set-plan unlink {playlist}` removes it"
            )),
        "{message}"
    );
    let listed = ok(&sandbox, &["--json", "set-plan", "list"]);
    assert_eq!(listed["linked_playlists"][0]["plan_exists"], true);
    let deleted = sandbox.cli(&["set-plan", "delete", &id, "--source", "agent:fixture"]);
    assert!(
        deleted.stdout.starts_with("Deleted the draft \"Lanterns\""),
        "{}",
        deleted.stdout
    );
    let listed = ok(&sandbox, &["--json", "set-plan", "list"]);
    let link = &listed["linked_playlists"][0];
    assert_eq!(link["playlist_id"], playlist.as_str());
    assert_eq!(
        link["plan_exists"], false,
        "a link to a deleted draft is not listed as if it were kept"
    );
    assert_eq!(link["plan_name"], "Lanterns");
    assert!(ok(&sandbox, &["--json", "playlists", "tracks", &playlist])["set_plan"].is_object());

    ok(&sandbox, &["--json", "protection", "on"]);
    let would = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "unlink",
            "Harbour lights",
            "--dry-run",
        ],
    );
    assert_eq!(
        (
            would["unlinked"].as_bool(),
            would["set_plan"]["kept"].as_bool()
        ),
        (Some(false), Some(false))
    );
    let unlinked = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "unlink",
            "Harbour lights",
            "--source",
            "agent:fixture",
        ],
    );
    assert_eq!(unlinked["playlist"], playlist.as_str());
    assert_eq!(unlinked["unlinked"], true);
    assert!(
        unlinked["run"].as_i64().is_some(),
        "a Sidecar change in its own Run, with Library Protection on"
    );
    assert!(
        ok(&sandbox, &["--json", "set-plan", "list"])["linked_playlists"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let shown = ok(&sandbox, &["--json", "playlists", "tracks", &playlist]);
    assert!(shown.get("set_plan").is_none(), "{}", shown["set_plan"]);
    assert_eq!(
        shown["tracks"].as_array().unwrap().len(),
        4,
        "the playlist keeps its tracks"
    );
    let again = sandbox.cli(&["--json", "set-plan", "unlink", &playlist]);
    assert!(again.error_json()["error"]["message"]
        .as_str()
        .unwrap()
        .contains("has no Recipe to remove"));
}

#[test]
fn set_plan_commands_take_a_playlist_by_name_and_name_the_candidates_when_two_share_it() {
    let sandbox = Sandbox::new();
    let playlist = sandbox.create_playlist("Harbour lights", &[2, 0, 3]);
    let from = ok(
        &sandbox,
        &["--json", "set-plan", "from-playlist", "Harbour lights"],
    );
    let id = from["id"].to_string();
    ok(
        &sandbox,
        &["--json", "set-plan", "edit", &id, "--swap", "1", "2"],
    );
    let preview = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "to-playlist",
            &id,
            "--replace",
            "Harbour lights",
            "--dry-run",
        ],
    );
    assert_eq!(preview["moves"]["count"], 2);
    assert_eq!(preview["moves"]["examples"][0]["from"], 2);
    let saved = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "to-playlist",
            &id,
            "--replace",
            "Harbour lights",
        ],
    );
    assert_eq!(saved["playlist"], playlist, "{saved}");
    let unlinked = ok(
        &sandbox,
        &["--json", "set-plan", "unlink", "Harbour lights"],
    );
    assert_eq!(unlinked["playlist"], playlist);
    assert_eq!(unlinked["unlinked"], true);

    let folder = ok(
        &sandbox,
        &["--json", "playlists", "create-folder", "Quay shelf"],
    );
    let twin = ok(
        &sandbox,
        &[
            "--json",
            "playlists",
            "create",
            "Harbour lights",
            "--parent",
            folder["playlist"].as_str().unwrap(),
        ],
    )["playlist"]
        .as_str()
        .unwrap()
        .to_owned();
    let refused = sandbox.cli(&["--json", "set-plan", "from-playlist", "Harbour lights"]);
    assert!(!refused.status.success());
    assert!(
        refused.stderr.contains("2 playlists are named")
            && refused.stderr.contains(&playlist)
            && refused.stderr.contains(&twin),
        "{}",
        refused.stderr
    );
}

#[test]
fn draft_pin_joins_places_survives_refill_and_unpin_can_be_undone() {
    let sandbox = Sandbox::new();
    let (id, pool, built) = draft(&sandbox, "");
    let track = pool.iter().find(|t| !order(&built).contains(t)).unwrap();
    let pin = format!("{track}@7:09pm");
    let edit = |ops: &[&str]| {
        let mut args = vec![
            "--json",
            "set-plan",
            "edit",
            &id,
            "--source",
            "agent:fixture",
        ];
        args.extend_from_slice(ops);
        ok(&sandbox, &args)
    };
    let preview = edit(&["--pin", &pin, "--dry-run"]);
    assert_eq!(preview["plan"]["pins"][0]["asked"], "7:09 pm");
    assert_eq!(
        order(&ok(&sandbox, &["--json", "set-plan", "show", &id])["plan"]),
        order(&built)
    );
    let placed = edit(&["--pin", &pin, "--description", "Hold the sunset"]);
    let run = placed["run"].to_string();
    let recorded = ok(&sandbox, &["--json", "runs", "show", &run]);
    assert_eq!(recorded["run"]["description"], "Hold the sunset");
    assert_eq!(placed["plan"]["tracks"][2]["id"], track.as_str());
    assert_eq!(order(&placed["plan"]).len(), 5);
    let filled = edit(&["--refill", "2..4", "--hold-pins"]);
    assert_eq!(filled["plan"]["pins"][0]["off"], false);
    assert_eq!(filled["plan"]["tracks"][2]["id"], track.as_str());
    let early = edit(&["--pin", &format!("{track}@0:09:42")]);
    assert_eq!(early["plan"]["pins"][0]["off_seconds"], -42.0);
    assert_eq!(early["plan"]["pins"][0]["off"], true);
    let moved = edit(&["--pin", &format!("{track}@1")]);
    assert_eq!(moved["plan"]["tracks"][0]["id"], track.as_str());
    let saved = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "to-playlist",
            &id,
            "--name",
            "Sunset study",
        ],
    );
    let view: Value = sandbox
        .client()
        .call(
            "setplans.playlist",
            serde_json::json!({"playlist":saved["playlist"]}),
        )
        .unwrap();
    assert_eq!(view["plan"]["pins"][0]["asked"], "position 1");
    let removed = edit(&["--unpin", track]);
    assert!(removed["plan"]["pins"].as_array().is_none_or(Vec::is_empty));
    assert_eq!(edit(&["--undo"])["plan"]["pins"][0]["asked"], "position 1");
}
