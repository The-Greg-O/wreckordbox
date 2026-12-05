//! `names check` through the real CLI and a service on a fixture Library
//! with invented names: every departure from the Name style found (and not
//! found where there is none), for the whole Library and for some tracks
//! against the whole Library; `--propose` recording each certain fix as a
//! Fact that waits in Review, once, never again after the DJ rejected it,
//! and with Library Protection on; and a difference that is only a space
//! at the end of the Library's value shown in Review and accepted.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use crate::common;

use common::{Details, Sandbox};
use rbl_db::fixture::{track_id, Shape};
use serde_json::{json, Value};

use super::review::{ok, refused};

/// A fixture Library whose tracks are named as `rows` say: title, artist,
/// label. Track `n` (from 1) is `rows[n - 1]`.
fn library(rows: &[(&str, &str, &str)]) -> Sandbox {
    let s = Sandbox::with_shape(Shape {
        tracks: rows.len() + 1,
        playlists: 0,
        tracks_per_playlist: 0,
        history_sessions: 0,
        ..Shape::default()
    });
    // The fixture's first track keeps its own names, plain and unshared.
    for (n, (title, artist, label)) in rows.iter().enumerate() {
        s.describe_track(n + 1, title, artist, "8A", 0);
        s.detail_track(
            n + 1,
            &Details {
                label,
                ..Details::default()
            },
        );
    }
    s
}

fn id(n: usize) -> String {
    track_id(n)
}

fn check(s: &Sandbox, args: &[&str]) -> Value {
    let mut words = vec!["names", "check"];
    words.extend_from_slice(args);
    ok(s, &words)
}

fn of_code<'a>(checked: &'a Value, code: &str) -> Vec<&'a Value> {
    checked["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["code"] == code)
        .collect()
}

fn waiting(s: &Sandbox) -> Vec<Value> {
    ok(s, &["review", "waiting"])["waiting"]
        .as_array()
        .unwrap()
        .clone()
}

/// A Library with one of every departure.
fn every_departure() -> Sandbox {
    library(&[
        // 1 to 3: one artist, two spellings; one label, two spellings.
        ("Glass Hours (Extended Mix)", "ARIA VEX", "Tin Owl"),
        ("Low Tide", "ARIA VEX", "Tin Owl"),
        ("Paper Sun", "Aria Vex", "TIN OWL"),
        // 4 to 6: a joiner between two names each credited alone.
        ("Night Bus", "Ada Wren & Bo Lark", "Tin Owl"),
        ("Cold Start", "Ada Wren", "Tin Owl"),
        ("Far Shore", "Bo Lark", "Tin Owl"),
        // 7: an act's own name, and stray spaces in its title.
        ("Quiet  Room ", "Hill & Dale", "Tin Owl"),
        // 8: a mix name not capitalised.
        ("Open Door (cy moth remix)", "Dee Quill", "Tin Owl"),
        // 9 and 10: a country suffix, with and without the bare name.
        ("Salt Line", "Bo Lark (UK)", "Tin Owl"),
        ("Dry Dock", "Eve Marsh (UK)", "Tin Owl"),
        // 11 and 12: the same artists in another order.
        ("First Light", "Fen Holt, Gus Pike", "Brass Key"),
        ("Last Light", "Gus Pike, Fen Holt", "Brass Key Records"),
    ])
}

#[test]
fn the_whole_library_is_checked_for_every_departure() {
    let s = every_departure();
    let checked = check(&s, &[]);

    assert_eq!(checked["scope"], "library");
    assert_eq!(checked["library_tracks"], 13);
    assert_eq!(
        checked["counts"],
        json!({
            "stray_spaces": 1,
            "mix_name_case": 1,
            "two_spellings": 2,
            "joiner": 1,
            "country_suffix": 2,
            "same_artists_other_order": 1,
            "maybe_same_label": 1,
        }),
        "{checked}"
    );
    assert_eq!(checked["total"], 9);

    let spellings = of_code(&checked, "two_spellings");
    let artist = spellings.iter().find(|f| f["field"] == "artist").unwrap();
    assert_eq!(artist["proposed"], "ARIA VEX");
    assert_eq!(artist["tracks"], json!([id(3)]));
    assert_eq!(
        artist["written"],
        json!([
            {"value": "ARIA VEX", "count": 2, "tracks": [id(1), id(2)]},
            {"value": "Aria Vex", "count": 1, "tracks": [id(3)]},
        ])
    );
    let label = spellings.iter().find(|f| f["field"] == "label").unwrap();
    assert_eq!(label["proposed"], "Tin Owl");
    assert_eq!(label["tracks"], json!([id(3)]));

    let joiner = of_code(&checked, "joiner");
    assert_eq!(joiner[0]["tracks"], json!([id(4)]));
    assert_eq!(joiner[0]["value"], "Ada Wren & Bo Lark");
    assert_eq!(joiner[0]["proposed"], "Ada Wren, Bo Lark");

    let stray = of_code(&checked, "stray_spaces");
    assert_eq!(stray[0]["field"], "title");
    assert_eq!(stray[0]["value"], "Quiet  Room ");
    assert_eq!(stray[0]["proposed"], "Quiet Room");

    let mix = of_code(&checked, "mix_name_case");
    assert_eq!(mix[0]["tracks"], json!([id(8)]));
    assert_eq!(mix[0]["proposed"], "Open Door (cy moth Remix)");

    let suffix = of_code(&checked, "country_suffix");
    let bo = suffix
        .iter()
        .find(|f| f["tracks"] == json!([id(9)]))
        .unwrap();
    assert_eq!(bo["proposed"], "Bo Lark");
    let eve = suffix
        .iter()
        .find(|f| f["tracks"] == json!([id(10)]))
        .unwrap();
    assert!(eve.get("proposed").is_none(), "{eve}");

    let order = of_code(&checked, "same_artists_other_order");
    assert_eq!(order[0]["tracks"], json!([id(11), id(12)]));
    assert!(order[0].get("proposed").is_none());
    let maybe = of_code(&checked, "maybe_same_label");
    assert_eq!(maybe[0]["tracks"], json!([id(11), id(12)]));
    assert!(maybe[0].get("proposed").is_none());

    // Most certain first: every finding with a fix before any without.
    let has_fix: Vec<bool> = checked["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.get("proposed").is_some())
        .collect();
    let first_without = has_fix.iter().position(|has| !has).unwrap();
    assert!(
        has_fix[first_without..].iter().all(|has| !has),
        "{has_fix:?}"
    );

    // What proposing would record: one value a field, every fix made.
    let proposals = checked["proposals"].as_array().unwrap();
    assert_eq!(checked["proposals_total"], 6, "{proposals:?}");
    let of = |n: usize, field: &str| {
        proposals
            .iter()
            .find(|p| p["track"] == id(n) && p["field"] == field)
            .map(|p| p["proposed"].clone())
    };
    assert_eq!(of(3, "artist"), Some(json!("ARIA VEX")));
    assert_eq!(of(3, "label"), Some(json!("Tin Owl")));
    assert_eq!(of(4, "artist"), Some(json!("Ada Wren, Bo Lark")));
    assert_eq!(of(7, "title"), Some(json!("Quiet Room")));
    assert_eq!(of(7, "artist"), None, "an act's own name is left alone");
    assert_eq!(of(9, "artist"), Some(json!("Bo Lark")));
    assert_eq!(of(10, "artist"), None);

    // In words too.
    let text = s.cli(&["names", "check"]).stdout;
    assert!(text.starts_with("9 findings ("), "{text}");
    assert!(
        text.contains(
            "joiner [artist] track 10004: \"Ada Wren & Bo Lark\" -> \"Ada Wren, Bo Lark\""
        ),
        "{text}"
    );
}

#[test]
fn a_library_in_the_style_has_no_finding() {
    let s = library(&[
        ("Glass Hours (Extended Mix)", "Aria Vex", "Tin Owl"),
        ("Low Tide (Cy Moth Remix)", "Aria Vex, Bo Lark", "Tin Owl"),
        ("Paper Sun", "Hill & Dale", "Brass Key"),
        ("Night Bus (Original Mix)", "Bo Lark", "Brass Key"),
    ]);
    let checked = check(&s, &[]);
    assert_eq!(checked["total"], 0, "{checked}");
    assert_eq!(checked["findings"], json!([]));
    assert_eq!(checked["proposals"], json!([]));
    assert!(checked["counts"]
        .as_object()
        .unwrap()
        .values()
        .all(|count| count == 0));
    let text = s.cli(&["names", "check"]).stdout;
    assert!(
        text.starts_with("No departure from the Name style"),
        "{text}"
    );
}

#[test]
fn some_tracks_are_checked_against_the_whole_library() {
    let s = every_departure();

    // The new track writes the name one way; two others write it another.
    let three = check(&s, &[&id(3)]);
    assert_eq!(three["scope"], "tracks");
    assert_eq!(three["library_tracks"], 13);
    assert_eq!(three["counts"]["two_spellings"], 2, "{three}");
    assert_eq!(three["total"], 2);
    let artist = of_code(&three, "two_spellings")
        .into_iter()
        .find(|f| f["field"] == "artist")
        .unwrap();
    assert_eq!(artist["written"][0]["count"], 2);
    assert_eq!(three["proposals_total"], 2);

    // A track in the style: nothing.
    let five = check(&s, &[&id(5)]);
    assert_eq!(five["total"], 0, "{five}");

    // Several tracks; one asked twice is one track.
    let two = check(&s, &[&id(7), &id(8), &id(7)]);
    assert_eq!(two["total"], 2, "{two}");

    let error = refused(&s, &["names", "check", "99999"]);
    assert_eq!(error["code"], "track_not_found", "{error}");
}

#[test]
fn findings_are_paged() {
    let s = every_departure();
    let first = check(&s, &["--limit", "4"]);
    assert_eq!(first["findings"].as_array().unwrap().len(), 4);
    assert_eq!(first["total"], 9);
    assert_eq!(first["next_offset"], 4);
    let last = check(&s, &["--limit", "4", "--offset", "8"]);
    assert_eq!(last["findings"].as_array().unwrap().len(), 1);
    assert!(last.get("next_offset").is_none(), "{last}");
}

#[test]
fn proposing_records_facts_that_wait_in_review_and_changes_no_track() {
    let s = every_departure();
    let before = ok(&s, &["tracks", "show", &id(3)]);

    let proposed = check(&s, &["--propose"]);
    assert_eq!(proposed["dry_run"], false);
    assert_eq!(proposed["created_run"], true);
    let run = proposed["run"]["id"].as_i64().unwrap();
    assert_eq!(
        proposed["run"]["source"],
        json!({"kind": "tool", "name": "names"})
    );
    // Titles and artists; the label and nothing else is left out.
    let facts = proposed["proposed"].as_array().unwrap();
    assert_eq!(facts.len(), 5, "{proposed}");
    assert!(facts.iter().all(|f| f["fact"].is_i64()));
    assert_eq!(
        proposed["skipped"],
        json!([{"track": id(3), "field": "label", "proposed": "Tin Owl", "because": "no_kind"}])
    );
    assert_eq!(proposed["label_kind"], false);
    let note = proposed["note"].as_str().unwrap();
    assert!(
        note.contains("1 label fix was reported and not proposed"),
        "{note}"
    );

    // They wait in Review, with the rule and the evidence in words.
    let rows = waiting(&s);
    assert_eq!(rows.len(), 5, "{rows:?}");
    let aria = rows
        .iter()
        .find(|row| row["track"] == id(3) && row["field"] == "artist")
        .unwrap();
    assert_eq!(aria["before"], "Aria Vex");
    assert_eq!(aria["after"], "ARIA VEX");
    assert_eq!(aria["source"], json!({"kind": "tool", "name": "names"}));
    assert_eq!(
        aria["fact_reason"],
        "Name style: written ARIA VEX on 2 other tracks, Aria Vex here"
    );
    let joined = rows.iter().find(|row| row["track"] == id(4)).unwrap();
    assert_eq!(joined["after"], "Ada Wren, Bo Lark");
    let title = rows.iter().find(|row| row["track"] == id(7)).unwrap();
    assert_eq!(title["before"], "Quiet  Room ");
    assert_eq!(title["after"], "Quiet Room");

    // Nothing in the Library changed.
    assert_eq!(ok(&s, &["tracks", "show", &id(3)]), before);
    let shown = ok(&s, &["runs", "show", &run.to_string()]);
    assert!(
        shown.to_string().contains("Name style: propose 5 fixes"),
        "{shown}"
    );
}

#[test]
fn proposing_twice_proposes_nothing_new() {
    let s = every_departure();
    check(&s, &["--propose"]);
    let runs = ok(&s, &["runs", "list"]);

    let again = check(&s, &["--propose"]);
    assert_eq!(again["proposed"], json!([]), "{again}");
    assert!(again["run"].is_null(), "{again}");
    let already = again["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|one| one["because"] == "already_proposed")
        .count();
    assert_eq!(already, 5, "{again}");
    assert_eq!(waiting(&s).len(), 5);
    assert_eq!(ok(&s, &["runs", "list"]), runs, "no Run was made");
    let text = s.cli(&["names", "check", "--propose"]).stdout;
    assert!(text.starts_with("Nothing new to propose"), "{text}");
}

#[test]
fn a_dry_run_says_what_would_be_proposed_and_records_nothing() {
    let s = every_departure();
    let dry = check(&s, &["--propose", "--dry-run", &id(4)]);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["proposed"].as_array().unwrap().len(), 1, "{dry}");
    assert!(dry["proposed"][0].get("fact").is_none());
    assert!(dry["run"].is_null());
    assert!(waiting(&s).is_empty());
}

#[test]
fn only_the_named_tracks_are_proposed_and_a_run_is_joined() {
    let s = every_departure();
    let run = ok(
        &s,
        &[
            "runs",
            "start",
            "--source",
            "agent:tidier",
            "--description",
            "Intake of one track",
        ],
    )["id"]
        .as_i64()
        .unwrap();

    let proposed = check(&s, &["--propose", "--run", &run.to_string(), &id(3)]);
    assert_eq!(proposed["created_run"], false);
    assert_eq!(proposed["run"]["id"], run);
    assert_eq!(proposed["proposed"].as_array().unwrap().len(), 1);
    let rows = waiting(&s);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["track"], id(3));
    assert_eq!(
        rows[0]["source"],
        json!({"kind": "agent", "name": "tidier"})
    );

    // The same value from another proposer is not proposed beside it.
    let again = check(&s, &["--propose", &id(3)]);
    assert_eq!(again["proposed"], json!([]), "{again}");
}

#[test]
fn a_value_the_dj_rejected_is_not_proposed_again() {
    let s = every_departure();
    let proposed = check(&s, &["--propose", &id(4)]);
    let fact = proposed["proposed"][0]["fact"].as_i64().unwrap();
    ok(
        &s,
        &["review", "reject", &fact.to_string(), "--source", "dj"],
    );
    assert!(waiting(&s).is_empty());

    let again = check(&s, &["--propose", &id(4)]);
    assert_eq!(again["proposed"], json!([]), "{again}");
    assert_eq!(again["skipped"][0]["because"], "rejected");
    // Nor under another name.
    let other = check(&s, &["--propose", "--source", "agent:tidier", &id(4)]);
    assert_eq!(other["proposed"], json!([]), "{other}");
    assert!(waiting(&s).is_empty());
    // The finding is still reported.
    assert_eq!(check(&s, &[&id(4)])["counts"]["joiner"], 1);
}

#[test]
fn the_check_and_the_proposing_work_with_library_protection_on() {
    let s = every_departure();
    s.protect(true);

    let checked = check(&s, &[]);
    assert_eq!(checked["total"], 9);
    let proposed = check(&s, &["--propose"]);
    assert_eq!(proposed["proposed"].as_array().unwrap().len(), 5);
    assert_eq!(waiting(&s).len(), 5);

    // Accepting is the Library change, and that is what is refused.
    let listing = ok(&s, &["review", "waiting"]);
    let fact = listing["waiting"][0]["fact"].as_i64().unwrap();
    let error = refused(
        &s,
        &[
            "review",
            "accept",
            &fact.to_string(),
            "--token",
            listing["token"].as_str().unwrap(),
            "--source",
            "dj",
        ],
    );
    assert_eq!(error["code"], "library_protected", "{error}");
}

#[test]
fn an_accepted_fix_is_written_and_its_finding_is_gone() {
    let s = every_departure();
    check(&s, &["--propose", &id(3)]);
    let listing = ok(&s, &["review", "waiting"]);
    let fact = listing["waiting"][0]["fact"].as_i64().unwrap();
    ok(
        &s,
        &[
            "review",
            "accept",
            &fact.to_string(),
            "--token",
            listing["token"].as_str().unwrap(),
            "--source",
            "dj",
        ],
    );
    assert_eq!(ok(&s, &["tracks", "show", &id(3)])["artist"], "ARIA VEX");
    let checked = check(&s, &[]);
    assert!(
        of_code(&checked, "two_spellings")
            .iter()
            .all(|f| f["field"] != "artist"),
        "{checked}"
    );
}

/// The defect: a waiting title or artist whose only difference from the
/// Library's value is a space at its end was not shown.
#[test]
fn a_space_at_the_end_of_the_librarys_value_is_shown_in_review_and_accepted() {
    let s = library(&[
        ("Glass Hours ", "Aria Vex", "Tin Owl"),
        ("Low Tide", "Bo Lark", "Tin Owl"),
    ]);
    // As an import from a file's tags left it: the writer the fixture is
    // described with would trim the name.
    s.edit(|writer| {
        let changed = writer
            .library()
            .connection()
            .execute(
                "UPDATE djmdArtist SET Name = ?1 WHERE Name = ?2",
                ["Aria Vex\u{a0}", "Aria Vex"],
            )
            .unwrap();
        assert_eq!(changed, 1);
    });
    let proposed = check(&s, &["--propose"]);
    assert_eq!(
        proposed["proposed"].as_array().unwrap().len(),
        2,
        "{proposed}"
    );

    let listing = ok(&s, &["review", "waiting"]);
    let rows = listing["waiting"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{listing}");
    let title = rows.iter().find(|row| row["field"] == "title").unwrap();
    assert_eq!(title["before"], "Glass Hours ");
    assert_eq!(title["after"], "Glass Hours");
    let artist = rows.iter().find(|row| row["field"] == "artist").unwrap();
    assert_eq!(artist["before"], "Aria Vex\u{a0}");
    assert_eq!(artist["after"], "Aria Vex");

    // Intake shows the same rows.
    let intake = ok(&s, &["intake", "list"]);
    let suggestions = intake["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|track| track["id"] == id(1))
        .unwrap()["suggestions"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(suggestions, 2, "{intake}");

    for field in ["title", "artist"] {
        let listing = ok(&s, &["review", "waiting", "--field", field]);
        let fact = listing["waiting"][0]["fact"].as_i64().unwrap();
        let decided = ok(
            &s,
            &[
                "review",
                "accept",
                &fact.to_string(),
                "--token",
                listing["token"].as_str().unwrap(),
                "--source",
                "dj",
            ],
        );
        assert_eq!(decided["count"], 1, "{decided}");
    }
    let shown = ok(&s, &["tracks", "show", &id(1)]);
    assert_eq!(shown["title"], "Glass Hours");
    assert_eq!(shown["artist"], "Aria Vex");
    assert!(waiting(&s).is_empty());
    assert_eq!(check(&s, &[])["total"], 0);
}

/// A proposal that differs from the Library's value only by a space at its
/// own end is still no proposal: it would write what is there.
#[test]
fn a_proposal_that_only_adds_a_space_at_its_end_does_not_wait() {
    let s = library(&[("Glass Hours", "Aria Vex", "Tin Owl")]);
    ok(
        &s,
        &[
            "facts",
            "record",
            &id(1),
            "title",
            "Glass Hours ",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.7",
        ],
    );
    assert!(waiting(&s).is_empty());
}

fn declare_label(s: &Sandbox) {
    std::fs::create_dir_all(s.sidecar_dir()).unwrap();
    std::fs::write(
        s.sidecar_dir().join("kinds.toml"),
        "[kinds.label]\nnature = \"judgement\"\nvalue = \"text\"\n",
    )
    .unwrap();
}

#[test]
fn where_a_label_kind_is_declared_a_label_is_read_from_and_proposed_as_a_fact() {
    let s = library(&[
        ("Glass Hours", "Aria Vex", "Tin Owl"),
        ("Low Tide", "Aria Vex", "Tin Owl"),
        ("Paper Sun", "Aria Vex", "TIN OWL"),
        // No Label field: its standing `label` Fact is the label.
        ("Night Bus", "Aria Vex", ""),
    ]);
    declare_label(&s);
    ok(
        &s,
        &[
            "facts",
            "record",
            &id(4),
            "label",
            "tin owl",
            "--source",
            "agent:tagger",
            "--confidence",
            "0.7",
        ],
    );

    let checked = check(&s, &[]);
    assert_eq!(checked["label_kind"], true);
    let label = of_code(&checked, "two_spellings")[0];
    assert_eq!(label["field"], "label");
    assert_eq!(label["proposed"], "Tin Owl");
    assert_eq!(label["tracks"], json!([id(3), id(4)]));

    let proposed = check(&s, &["--propose"]);
    let facts = proposed["proposed"].as_array().unwrap();
    assert_eq!(facts.len(), 2, "{proposed}");
    assert!(facts.iter().all(|f| f["field"] == "label"));
    assert!(proposed.get("note").is_none(), "{proposed}");
    let standing = ok(&s, &["facts", "show", &id(3), "--kind", "label"]);
    assert_eq!(standing["facts"][0]["value"], "Tin Owl", "{standing}");
    assert_eq!(
        standing["facts"][0]["source"],
        json!({"kind": "tool", "name": "names"})
    );

    // Once only.
    let again = check(&s, &["--propose"]);
    assert_eq!(again["proposed"], json!([]), "{again}");
}
