//! Richer Review proposals (ticket/h-proposals):
//! - a bounded plain-text `--reason` on any Fact, shown by `facts show` and
//!   `review waiting`;
//! - tag proposals that remove or replace named terms (`--add` / `--remove`),
//!   including tree dimensions where a child implies its parents, applied as
//!   one Run entry that Unwind takes back, rejected independently of plain
//!   additions, omitted when already true, and refused when stale;
//! - the `genre_field` Fact kind for the Library's native Genre text column
//!   (distinct from the Tag schema's `genre` dimension), reviewed and accepted
//!   by its own line like `title` and `artist`.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use crate::common;

use common::Sandbox;
use rbl_db::write::TrackField;
use serde_json::{json, Value};

use super::review::{ok, refused};

const TRACK: &str = "10001";

const SCHEMA: &str = r#"version = 1

[genre]
terms = [
  { id = "house", name = "House" },
  { id = "prog", name = "Progressive", parent = "house" },
  { id = "deep", name = "Deep", parent = "house" },
  { id = "downtempo", name = "Downtempo" },
]

[dimensions.situation]
terms = [
  { id = "peak", name = "Peak" },
  { id = "warm-up", name = "Warm-up" },
]

[dimensions.texture]
terms = [
  { id = "gritty", name = "Gritty" },
  { id = "smooth", name = "Smooth" },
]

[dimensions.vocals]
terms = [
  { id = "male", name = "Male" },
  { id = "female", name = "Female" },
]

[deck]
categories = [
  { dimension = "situation", label = "Situation" },
]
"#;

fn write_schema(s: &Sandbox) {
    std::fs::create_dir_all(s.sidecar_dir()).unwrap();
    std::fs::write(s.sidecar_dir().join("tag-schema.toml"), SCHEMA).unwrap();
}

fn set_native_genre(s: &Sandbox, track: &str, genre: &str) {
    s.edit(|writer| {
        writer.set_field(track, TrackField::Genre, genre).unwrap();
    });
}

fn accept(s: &Sandbox, facts: &[i64]) -> Value {
    let token = ok(s, &["review", "waiting"])["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut args = vec!["review".to_owned(), "accept".to_owned()];
    args.extend(facts.iter().map(ToString::to_string));
    args.extend([
        "--token".to_owned(),
        token,
        "--source".to_owned(),
        "dj".to_owned(),
    ]);
    let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
    ok(s, &borrowed)
}

fn my_tags(s: &Sandbox, track: &str) -> Vec<String> {
    let mut tags: Vec<String> = ok(s, &["mytags", "show", track])["my_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| {
            format!(
                "{}: {}",
                tag["category"].as_str().unwrap(),
                tag["name"].as_str().unwrap()
            )
        })
        .collect();
    tags.sort();
    tags
}

fn waiting_rows(s: &Sandbox) -> Vec<Value> {
    ok(s, &["review", "waiting"])["waiting"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn reason_is_recorded_validated_shown_and_returned_in_review_waiting() {
    let s = Sandbox::new();
    s.describe_track(1, "Cut Short", "Fixture Artist", "8A", 0);

    let energy_why = "Intensity 0.71 sits on the median of your Energy 2 tracks";
    let energy_id = ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "energy",
            "2",
            "--source",
            "agent:meter",
            "--confidence",
            "0.82",
            "--reason",
            energy_why,
        ],
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();

    let title_why = "The title is the file name cut short; another track has the full title";
    let title_id = ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "title",
            "Cut Short (Extended Mix)",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.78",
            "--reason",
            title_why,
        ],
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();

    // `facts show` returns `reason` in JSON and prints it in plain text.
    let shown = ok(&s, &["facts", "show", TRACK]);
    let facts = shown["facts"].as_array().unwrap();
    let energy_fact = facts.iter().find(|f| f["id"] == energy_id).unwrap();
    assert_eq!(energy_fact["reason"], energy_why);
    let title_fact = facts.iter().find(|f| f["id"] == title_id).unwrap();
    assert_eq!(title_fact["reason"], title_why);

    let shown_text = s.cli(&["facts", "show", TRACK]);
    assert!(shown_text.status.success(), "{}", shown_text.stderr);
    assert!(
        shown_text.stdout.contains(energy_why),
        "{}",
        shown_text.stdout
    );

    // `review waiting` returns `fact_reason` in JSON and prints it in plain text.
    let rows = waiting_rows(&s);
    assert_eq!(
        rows.iter().find(|r| r["fact"] == energy_id).unwrap()["fact_reason"],
        energy_why
    );
    assert_eq!(
        rows.iter().find(|r| r["fact"] == title_id).unwrap()["fact_reason"],
        title_why
    );
    let review_text = s.cli(&["review", "waiting"]);
    assert!(review_text.status.success(), "{}", review_text.stderr);
    assert!(
        review_text
            .stdout
            .contains(&format!("reason: {energy_why}")),
        "{}",
        review_text.stdout
    );

    // `facts record-many` accepts per-fact and default `--reason`.
    let many_file = s.sidecar_dir().parent().unwrap().join("many.jsonl");
    std::fs::write(
        &many_file,
        concat!(
            r#"{"track":"10002","kind":"energy","value":3,"reason":"Per-fact note"}"#,
            "\n",
            r#"{"track":"10003","kind":"energy","value":4}"#,
            "\n",
        ),
    )
    .unwrap();
    let many = ok(
        &s,
        &[
            "facts",
            "record-many",
            "--file",
            many_file.to_str().unwrap(),
            "--source",
            "agent:meter",
            "--confidence",
            "0.8",
            "--reason",
            "Batch fallback note",
        ],
    );
    assert_eq!(many["facts"][0]["reason"], "Per-fact note");
    assert_eq!(many["facts"][1]["reason"], "Batch fallback note");

    // Overlong and control-character reasons are refused.
    let too_long = "a".repeat(wreckordbox_sidecar::MAX_REASON_CHARS + 1);
    let err = refused(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "energy",
            "3",
            "--source",
            "agent:meter",
            "--confidence",
            "0.7",
            "--reason",
            &too_long,
        ],
    );
    assert_eq!(err["code"], "bad_request", "{err}");

    let ctrl = refused(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "energy",
            "3",
            "--source",
            "agent:meter",
            "--confidence",
            "0.7",
            "--reason",
            "bad\u{0007}char",
        ],
    );
    assert_eq!(ctrl["code"], "bad_request", "{ctrl}");
}

#[test]
fn tag_remove_and_replace_proposals_accept_unwind_reject_and_drop_when_true() {
    let s = Sandbox::new();
    s.describe_track(1, "Nocturne", "Fixture Artist", "8A", 0);
    write_schema(&s);

    // Seed deck dimension `situation` with Peak, tree dimension `genre` with Progressive + Deep,
    // and single-valued `vocals` with Male.
    ok(
        &s,
        &[
            "mytags",
            "assign",
            rbl_db::fixture::MY_TAG_PEAK,
            TRACK,
            "--source",
            "dj",
        ],
    );
    ok(
        &s,
        &[
            "intake", "tag", TRACK, "genre", "prog", "deep", "--source", "dj",
        ],
    );
    ok(
        &s,
        &["intake", "tag", TRACK, "vocals", "male", "--source", "dj"],
    );

    // Proposing removal of an unset term or a replacement that is already true does not wait.
    ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "situation",
            "--remove",
            "warm-up",
            "--source",
            "agent:noop",
            "--confidence",
            "0.9",
        ],
    );
    ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "genre",
            "--add",
            "deep",
            "--remove",
            "downtempo",
            "--source",
            "agent:noop",
            "--confidence",
            "0.9",
        ],
    );
    assert!(waiting_rows(&s).is_empty(), "{:?}", waiting_rows(&s));

    // Overlapping add & remove is refused; DJ source with `--remove` is refused.
    assert_eq!(
        refused(
            &s,
            &[
                "facts",
                "record",
                TRACK,
                "genre",
                "--add",
                "prog",
                "--remove",
                "prog",
                "--source",
                "agent:tagger",
                "--confidence",
                "0.8",
            ],
        )["code"],
        "wrong_value_type"
    );
    assert_eq!(
        refused(
            &s,
            &["facts", "record", TRACK, "genre", "--remove", "prog", "--source", "dj",],
        )["code"],
        "wrong_value_type"
    );

    // 1. Replace named term in tree dimension: Progressive -> Downtempo (Deep stays untouched).
    let replace_why = "Downtempo rather than Progressive";
    let genre_replace = ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "genre",
            "--add",
            "downtempo",
            "--remove",
            "prog",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.86",
            "--reason",
            replace_why,
        ],
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();

    // 2. Replace Peak -> Warm-up on deck dimension `situation`.
    let situation_replace = ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "situation",
            "--add",
            "warm-up",
            "--remove",
            "peak",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.84",
            "--reason",
            "Fits warm-up better than peak",
        ],
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();

    // 3. Remove the single tag from `vocals`.
    let vocals_remove = ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "vocals",
            "--remove",
            "male",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.81",
            "--reason",
            "Instrumental dub, no male vocal",
        ],
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();

    let rows = waiting_rows(&s);
    assert_eq!(rows.len(), 3, "{rows:?}");

    let genre_row = rows.iter().find(|r| r["fact"] == genre_replace).unwrap();
    assert_eq!(genre_row["field"], "tag");
    assert_eq!(genre_row["after"]["accept"], "replace");
    assert_eq!(genre_row["after"]["terms"], json!(["deep", "downtempo"]));
    assert_eq!(genre_row["after"]["adds"], json!(["downtempo"]));
    assert_eq!(genre_row["after"]["adds_label"], "Downtempo");
    assert_eq!(genre_row["after"]["removes"], json!(["prog"]));
    assert_eq!(genre_row["after"]["removes_label"], "Progressive");
    assert_eq!(genre_row["fact_reason"], replace_why);

    let vocals_row = rows.iter().find(|r| r["fact"] == vocals_remove).unwrap();
    assert_eq!(vocals_row["after"]["accept"], "remove");
    assert_eq!(vocals_row["after"]["terms"], json!([]));
    assert_eq!(vocals_row["after"]["removes"], json!(["male"]));
    assert_eq!(vocals_row["after"]["removes_label"], "Male");

    // Accept the deck replacement and verify it applies cleanly as one Run entry and Unwinds back.
    let decided = accept(&s, &[situation_replace]);
    assert_eq!(decided["count"], 1, "{decided}");
    assert_eq!(my_tags(&s, TRACK), vec!["Situation: Warm-up".to_owned()]);
    let run_id = decided["run"]["id"].as_i64().unwrap();
    let unwound = ok(&s, &["runs", "unwind", &run_id.to_string()]);
    assert!(unwound["reversed"].as_u64().unwrap() >= 1, "{unwound}");
    assert_eq!(my_tags(&s, TRACK), vec!["Situation: Peak".to_owned()]);

    // Accept the tree replacement: Deep stays, Progressive is removed, Downtempo is added.
    accept(&s, &[genre_replace]);
    let standing_genre = ok(&s, &["facts", "standing", TRACK, "genre"])["standing"].clone();
    assert_eq!(standing_genre["source"]["kind"], "dj", "{standing_genre}");
    assert_eq!(
        standing_genre["value"],
        json!(["deep", "downtempo"]),
        "{standing_genre}"
    );

    // Removing the parent `house` removes its child `deep` while leaving `downtempo`.
    let drop_parent = ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "genre",
            "--remove",
            "house",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.83",
        ],
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();
    let parent_row = waiting_rows(&s)
        .into_iter()
        .find(|r| r["fact"] == drop_parent)
        .unwrap();
    assert_eq!(parent_row["after"]["accept"], "remove");
    assert_eq!(parent_row["after"]["terms"], json!(["downtempo"]));
    assert_eq!(parent_row["after"]["removes"], json!(["deep"]));
    accept(&s, &[drop_parent]);
    assert_eq!(
        ok(&s, &["facts", "standing", TRACK, "genre"])["standing"]["value"],
        json!(["downtempo"])
    );

    // Reject removing `male` from `vocals`: stays rejected when re-proposed,
    // does NOT block replacing with `female`, and reopens cleanly.
    ok(
        &s,
        &[
            "review",
            "reject",
            &vocals_remove.to_string(),
            "--source",
            "dj",
        ],
    );
    ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "vocals",
            "--remove",
            "male",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.95",
        ],
    );
    assert!(
        waiting_rows(&s)
            .iter()
            .all(|r| r["after"]["dimension"] != "vocals"),
        "{:?}",
        waiting_rows(&s)
    );
    let vocals_female = ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "vocals",
            "female",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.85",
        ],
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();
    assert!(waiting_rows(&s).iter().any(|r| r["fact"] == vocals_female));

    // Reopen the rejected removal and verify it waits again once re-recorded.
    let rejected = ok(&s, &["review", "rejected", "--field", "tag"]);
    assert_eq!(rejected["count"], 1, "{rejected}");
    ok(
        &s,
        &[
            "review",
            "reopen",
            &vocals_remove.to_string(),
            "--source",
            "dj",
        ],
    );
    let reopened_id = ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "vocals",
            "--remove",
            "male",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.85",
        ],
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();
    assert!(waiting_rows(&s).iter().any(|r| r["fact"] == reopened_id));
    accept(&s, &[reopened_id]);
    assert_eq!(
        ok(&s, &["intake", "tags", TRACK])["track"]["set"]["vocals"],
        json!([])
    );
}

#[test]
fn tag_remove_or_replace_made_stale_by_dj_edit_is_refused_and_never_half_applied() {
    let s = Sandbox::new();
    s.describe_track(1, "Stale Tag", "Fixture Artist", "8A", 0);
    write_schema(&s);
    ok(
        &s,
        &[
            "mytags",
            "assign",
            rbl_db::fixture::MY_TAG_PEAK,
            TRACK,
            "--source",
            "dj",
        ],
    );

    let proposal = ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "situation",
            "--add",
            "warm-up",
            "--remove",
            "peak",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.88",
        ],
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();

    let token = ok(&s, &["review", "waiting"])["token"]
        .as_str()
        .unwrap()
        .to_owned();

    // Library Protection refuses accepting the tag replacement.
    ok(&s, &["protection", "on"]);
    let protected = refused(
        &s,
        &[
            "review",
            "accept",
            &proposal.to_string(),
            "--token",
            &token,
            "--source",
            "dj",
        ],
    );
    assert_eq!(protected["code"], "library_protected", "{protected}");
    assert_eq!(my_tags(&s, TRACK), vec!["Situation: Peak".to_owned()]);
    ok(&s, &["protection", "off"]);

    // The DJ edits the dimension themselves before accepting: the old token is refused.
    ok(
        &s,
        &[
            "intake",
            "tag",
            TRACK,
            "situation",
            "peak",
            "warm-up",
            "--source",
            "dj",
        ],
    );
    let stale = refused(
        &s,
        &[
            "review",
            "accept",
            &proposal.to_string(),
            "--token",
            &token,
            "--source",
            "dj",
        ],
    );
    assert_eq!(stale["code"], "review_changed", "{stale}");
    // Nothing was half-applied: both tags the DJ set remain.
    assert_eq!(
        my_tags(&s, TRACK),
        vec![
            "Situation: Peak".to_owned(),
            "Situation: Warm-up".to_owned()
        ]
    );
}

#[test]
fn genre_field_proposal_waits_never_projects_accepts_unwinds_rejects_and_checks_stale() {
    let s = Sandbox::new();
    s.describe_track(1, "Club Cut", "Fixture Artist", "8A", 0);
    set_native_genre(&s, TRACK, "Rock");
    write_schema(&s);

    // Also tag the Tag schema's `genre` dimension to confirm `genre_field` never conflates with it.
    ok(
        &s,
        &["intake", "tag", TRACK, "genre", "deep", "--source", "dj"],
    );

    let why = "Original release was Rock, but this remix is Indie Dance";
    let proposed_id = ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "genre_field",
            "Indie Dance",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.92",
            "--reason",
            why,
        ],
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();

    // Never projected automatically.
    let plan = ok(&s, &["project", "--dry-run"]);
    assert!(plan["changes"].as_array().unwrap().is_empty(), "{plan}");
    assert!(plan["held"].as_array().unwrap().is_empty(), "{plan}");

    // Listed in `review waiting --field genre_field` with before/after and reason.
    let listed = ok(&s, &["review", "waiting", "--field", "genre_field"]);
    let rows = listed["waiting"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{listed}");
    assert_eq!(rows[0]["fact"], proposed_id);
    assert_eq!(rows[0]["field"], "genre_field");
    assert_eq!(rows[0]["before"], "Rock");
    assert_eq!(rows[0]["after"], "Indie Dance");
    assert_eq!(rows[0]["fact_reason"], why);
    let token = listed["token"].as_str().unwrap().to_owned();

    // Refused by `--field genre_field` filter, and skipped by `--all` (accepted only by Fact ID).
    assert_eq!(
        refused(
            &s,
            &[
                "review",
                "accept",
                "--field",
                "genre_field",
                "--token",
                &token,
                "--source",
                "dj",
            ],
        )["code"],
        "bad_request"
    );
    let bulk = ok(
        &s,
        &[
            "review", "accept", "--all", "--token", &token, "--source", "dj",
        ],
    );
    assert_eq!(bulk["count"], 0, "{bulk}");
    assert_eq!(ok(&s, &["tracks", "show", TRACK])["genre"], "Rock");

    // Library Protection refuses accepting `genre_field`.
    ok(&s, &["protection", "on"]);
    assert_eq!(
        refused(
            &s,
            &[
                "review",
                "accept",
                &proposed_id.to_string(),
                "--token",
                &token,
                "--source",
                "dj",
            ],
        )["code"],
        "library_protected"
    );
    ok(&s, &["protection", "off"]);

    // Accepting by Fact ID writes the Library's Genre column, leaves Tag schema `genre` untouched,
    // records the DJ's `genre_field` Fact, and can be Unwound back to "Rock".
    let decided = ok(
        &s,
        &[
            "review",
            "accept",
            &proposed_id.to_string(),
            "--token",
            &token,
            "--source",
            "dj",
        ],
    );
    assert_eq!(decided["count"], 1, "{decided}");
    assert_eq!(ok(&s, &["tracks", "show", TRACK])["genre"], "Indie Dance");
    assert_eq!(
        ok(&s, &["facts", "standing", TRACK, "genre_field"])["standing"]["source"]["kind"],
        "dj"
    );
    assert_eq!(
        ok(&s, &["facts", "standing", TRACK, "genre"])["standing"]["value"],
        json!(["deep"])
    );
    assert!(
        ok(&s, &["review", "waiting", "--field", "genre_field"])["waiting"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let run_id = decided["run"]["id"].as_i64().unwrap();
    let unwound = ok(&s, &["runs", "unwind", &run_id.to_string()]);
    assert!(unwound["reversed"].as_u64().unwrap() >= 1, "{unwound}");
    assert_eq!(ok(&s, &["tracks", "show", TRACK])["genre"], "Rock");

    // Reject & reopen works on `genre_field`.
    let second = ok(
        &s,
        &[
            "facts",
            "record",
            TRACK,
            "genre_field",
            "Nu-Disco",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.77",
        ],
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();
    ok(
        &s,
        &["review", "reject", &second.to_string(), "--source", "dj"],
    );
    assert_eq!(
        ok(&s, &["review", "rejected", "--field", "genre_field"])["count"],
        1
    );
    ok(
        &s,
        &["review", "reopen", &second.to_string(), "--source", "dj"],
    );
    let stale_token = ok(&s, &["review", "waiting", "--field", "genre_field"])["token"]
        .as_str()
        .unwrap()
        .to_owned();

    // An outside Genre write makes the token stale: refused, nothing overwritten.
    set_native_genre(&s, TRACK, "Electro");
    let stale = refused(
        &s,
        &[
            "review",
            "accept",
            &second.to_string(),
            "--token",
            &stale_token,
            "--source",
            "dj",
        ],
    );
    assert_eq!(stale["code"], "review_changed", "{stale}");
    let db = rbl_db::Library::open(s.location().clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    let genre_now: String = db
        .connection()
        .query_row(
            "SELECT COALESCE(g.Name, '') FROM djmdContent c LEFT JOIN djmdGenre g ON g.ID = c.GenreID WHERE c.ID = ?1",
            [TRACK],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(genre_now, "Electro");
}
