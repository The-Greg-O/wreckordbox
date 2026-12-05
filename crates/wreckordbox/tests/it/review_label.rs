//! Label Facts on a disposable Library, including ones stored before label was built in.
#![allow(clippy::pedantic, clippy::unwrap_used, clippy::expect_used)]

use super::review::{fact, library_changes, ok, policy, refused};
use crate::common::Sandbox;
use serde_json::{json, Value};
use wreckordbox_sidecar::{Kind, NewFact, Sidecar, Source, SourceKind};

const TRACK: &str = "10001";
const LABEL: &str = "Cloud Loom";
const ADDRESS: &str = "https://catalogue.example/release/cloud-loom";
const REASON: &str = "held by lookup check: the candidate gives no duration";

fn legacy_sidecar(s: &Sandbox, declaration: &str) -> Value {
    let dir = s.sidecar_dir();
    let sidecar = Sidecar::open(&dir).unwrap();
    std::fs::write(
        dir.join("kinds.toml"),
        format!("[kinds.label]\nnature = \"judgement\"\nvalue = \"{declaration}\"\n"),
    )
    .unwrap();
    let source = Source::new(SourceKind::Web, ADDRESS);
    let run = sidecar.begin_run(&source, "Check the release").unwrap();
    let fact = sidecar
        .record_with_reason(
            &NewFact {
                track_id: TRACK,
                fingerprint: None,
                kind: Kind::judgement("label"),
                value: if declaration == "text" {
                    json!(LABEL)
                } else {
                    json!(7)
                },
                source: &source,
                confidence: 0.4,
                run,
            },
            Some(REASON),
        )
        .unwrap();
    sidecar.finish_run(run, "held").unwrap();
    json!(fact)
}

#[test]
fn a_legacy_label_keeps_its_provenance_and_needs_the_djs_decision() {
    let s = Sandbox::new();
    let fact = legacy_sidecar(&s, "text");
    let kinds = ok(&s, &["facts", "kinds"]);
    let labels: Vec<_> = kinds["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|k| k["name"] == "label")
        .collect();
    assert_eq!(labels.len(), 1);
    assert_eq!(kinds["ignored_declarations"], json!(["label"]));
    assert!(s.cli(&["facts", "kinds"]).stdout.contains("ignored"));
    assert_eq!(labels[0]["built_in"], true);
    let standing = &ok(&s, &["facts", "standing", TRACK, "label"])["standing"];
    for key in [
        "id",
        "kind",
        "track_id",
        "value",
        "source",
        "confidence",
        "run",
        "reason",
        "nature",
        "recorded_at",
    ] {
        assert_eq!(standing[key], fact[key], "{key}");
    }

    policy(&s, "[label]\napply = 0.1\n");
    assert_eq!(
        refused(&s, &["project", "--dry-run"])["code"],
        "projection_policy_invalid"
    );
    policy(&s, "[energy]\napply = 0.1\n");
    let plan = ok(&s, &["project", "--dry-run"]);
    assert_eq!(plan["changes"], json!([]));
    assert_eq!(plan["held"], json!([]));

    let waiting = || ok(&s, &["review", "waiting", "--field", "label"]);
    let listing = waiting();
    let row = &listing["waiting"][0];
    assert_eq!(listing["count"], 1);
    assert_eq!(row["before"], "");
    assert_eq!(row["after"], LABEL);
    assert_eq!(row["fact"], fact["id"]);
    assert_eq!(row["source"], fact["source"]);
    assert_eq!(row["confidence"], 0.4);
    assert_eq!(row["fact_reason"], REASON);
    assert_eq!(row["reason"], "waits_for_dj");
    let compact = ok(&s, &["review", "waiting", "--field", "label", "--compact"]);
    assert_eq!(compact["waiting"][0]["fact_reason"], REASON);
    let id = row["fact"].to_string();

    let all = ok(&s, &["review", "waiting"]);
    assert_eq!(
        ok(
            &s,
            &[
                "review",
                "accept",
                "--all",
                "--token",
                all["token"].as_str().unwrap(),
                "--source",
                "dj"
            ]
        )["count"],
        0
    );
    ok(&s, &["review", "reject", &id, "--source", "dj"]);
    assert_eq!(waiting()["count"], 0);
    assert_eq!(
        ok(&s, &["review", "rejected", "--field", "label"])["count"],
        1
    );
    ok(&s, &["review", "reopen", &id, "--source", "dj"]);

    let listing = waiting();
    let args = [
        "review",
        "accept",
        &id,
        "--source",
        "dj",
        "--token",
        listing["token"].as_str().unwrap(),
    ];
    ok(&s, &["protection", "on"]);
    assert_eq!(refused(&s, &args)["code"], "library_protected");
    assert_eq!(ok(&s, &["tracks", "show", TRACK])["label"], "");
    ok(&s, &["protection", "off"]);

    let mut watcher = s.client();
    watcher.subscribe().unwrap();
    let accepted = ok(&s, &args);
    assert_eq!(accepted["count"], 1);
    assert_eq!(library_changes(&s, &mut watcher), 1);
    assert_eq!(ok(&s, &["tracks", "show", TRACK])["label"], LABEL);
    let standing = ok(&s, &["facts", "standing", TRACK, "label"]);
    assert_eq!(standing["standing"]["source"]["kind"], "dj");
    assert_eq!(standing["standing"]["value"], LABEL);
    assert_eq!(waiting()["count"], 0);
    let run = accepted["run"]["id"].to_string();
    let ledger = ok(&s, &["runs", "show", &run]);
    let edits: Vec<_> = ledger["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["store"] == "library")
        .collect();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0]["values"].as_array().unwrap().len(), 1);
    ok(&s, &["runs", "unwind", &run]);
    assert_eq!(ok(&s, &["tracks", "show", TRACK])["label"], "");
}

#[test]
fn a_conflicting_legacy_label_declaration_explains_the_type_required() {
    let s = Sandbox::new();
    legacy_sidecar(&s, "integer");
    let error = refused(&s, &["facts", "kinds"]);
    let message = error["message"].as_str().unwrap();
    for word in ["label", "judgement", "text", "integer"] {
        assert!(message.to_lowercase().contains(word), "{message}");
    }
    std::fs::write(
        s.sidecar_dir().join("kinds.toml"),
        "[kinds.label]\nnature='judgement'\nvalue='text'\nchoices=['Cloud Loom']\n",
    )
    .unwrap();
    let error = refused(&s, &["facts", "kinds"]);
    assert!(
        error["message"].as_str().unwrap().contains("choices ="),
        "{error}"
    );
}

#[test]
fn accepting_a_spelling_reuses_its_label_row_and_keeps_the_old_row_for_unwind() {
    let s = Sandbox::new();
    let old = "Cloudloom";
    let other = "10002";
    s.edit(|writer| {
        writer
            .set_field(TRACK, rbl_db::write::TrackField::Label, old)
            .unwrap();
        writer
            .set_field(other, rbl_db::write::TrackField::Label, LABEL)
            .unwrap();
    });
    let id = fact(&s, TRACK, "label", LABEL, "agent:catalogue", "1").to_string();
    fact(&s, other, "label", LABEL, "agent:catalogue", "1");
    let listing = ok(&s, &["review", "waiting", "--field", "label"]);
    assert_eq!(listing["count"], 1);
    assert_eq!(listing["waiting"][0]["before"], old);
    let accepted = ok(
        &s,
        &[
            "review",
            "accept",
            &id,
            "--source",
            "dj",
            "--token",
            listing["token"].as_str().unwrap(),
        ],
    );
    let db = rbl_db::Library::open(s.location().clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    let label_id = |track: &str| {
        db.connection()
            .query_row(
                "SELECT LabelID FROM djmdContent WHERE ID=?1",
                [track],
                |row| row.get::<_, String>(0),
            )
            .unwrap()
    };
    assert_eq!(label_id(TRACK), label_id(other));
    let old_id: String = db
        .connection()
        .query_row(
            "SELECT ID FROM djmdLabel WHERE Name=?1 AND rb_local_deleted=0",
            [old],
            |row| row.get(0),
        )
        .unwrap();
    ok(&s, &["runs", "unwind", &accepted["run"]["id"].to_string()]);
    assert_eq!(label_id(TRACK), old_id);
}

#[test]
fn text_competitors_are_surest_then_newest_and_held_is_explicit() {
    let s = Sandbox::new();
    for field in ["title", "artist", "genre_field", "label"] {
        let first = fact(&s, TRACK, field, "First", "agent:first", "0.9");
        let second = fact(&s, TRACK, field, "Second", "agent:second", "0.9");
        let held = ok(
            &s,
            &[
                "facts",
                "record",
                TRACK,
                field,
                "Third",
                "--source",
                "agent:third",
                "--confidence",
                "0.4",
                "--reason",
                REASON,
            ],
        )["facts"][0]["id"]
            .as_i64()
            .unwrap();
        for compact in [false, true] {
            let mut args = vec!["review", "waiting", "--field", field];
            if compact {
                args.push("--compact");
            }
            let listed = ok(&s, &args);
            let rows = listed["waiting"].as_array().unwrap();
            assert_eq!(
                rows.iter()
                    .map(|r| r["fact"].as_i64().unwrap())
                    .collect::<Vec<_>>(),
                [second, first, held]
            );
            assert_eq!(rows[2]["held"], true);
            assert_ne!(rows[0]["held"], true);
        }
        let text = s.cli(&["review", "waiting", "--field", field]).stdout;
        let rows: Vec<_> = text
            .lines()
            .filter(|line| line.trim_start().starts_with("Fact "))
            .collect();
        for (row, id) in rows.iter().zip([second, first, held]) {
            assert!(row.contains(&format!("Fact {id}:")));
        }
        assert!(rows[2].split_whitespace().any(|w| w == "held"));
    }
}

#[test]
fn review_decisions_only_join_an_open_dj_run() {
    let s = Sandbox::new();
    let start = |source| {
        ok(
            &s,
            &[
                "runs",
                "start",
                "--source",
                source,
                "--description",
                "Review spellings",
            ],
        )["id"]
            .to_string()
    };
    let agent = start("agent:catalogue");
    let dj = start("dj");
    for field in ["title", "label"] {
        let id = fact(&s, TRACK, field, LABEL, "agent:catalogue", "0.9").to_string();
        for verb in ["reject", "reopen", "accept"] {
            let token = super::review::token(&s);
            let mut args = vec!["review", verb, &id, "--source", "dj", "--run", &agent];
            if verb == "accept" {
                args.extend(["--token", &token]);
            }
            assert_eq!(refused(&s, &args)["code"], "review_not_the_djs");
            args[6] = &dj;
            let success = ok(&s, &args);
            let run = match verb {
                "reject" => &success["rejection"]["run"],
                "reopen" => &success["reopening"]["run"],
                _ => &success["run"]["id"],
            };
            assert_eq!(run.to_string(), dj);
        }
    }
    assert_eq!(ok(&s, &["runs", "show", &agent])["entries"], json!([]));
}

#[test]
fn a_bad_kinds_file_warns_on_independent_reads_and_refuses_decisions() {
    let s = Sandbox::new();
    let id = fact(&s, TRACK, "label", LABEL, "agent:catalogue", "0.9").to_string();
    let rejected = fact(&s, TRACK, "title", "Lattice", "agent:catalogue", "0.9").to_string();
    ok(&s, &["review", "reject", &rejected, "--source", "dj"]);
    std::fs::write(s.sidecar_dir().join("kinds.toml"), "bad = [").unwrap();
    for args in [
        &["review", "waiting"][..],
        &["review", "waiting", "--compact"],
        &["review", "rejected"],
        &["facts", "stale"],
        &["facts", "standing", TRACK, "label"],
        &["facts", "show", TRACK],
        &["facts", "show", TRACK, "--kind", "label"],
    ] {
        let answer = ok(&s, args);
        assert!(answer["kinds_warning"]
            .as_str()
            .unwrap()
            .contains("kinds.toml"));
        if args[1] == "waiting" {
            assert_eq!(answer["waiting"][0]["after"], LABEL);
        }
        if !args.contains(&"--compact") {
            assert!(s.cli(args).stdout.contains("kinds.toml"));
        }
    }
    let token = super::review::token(&s);
    for args in [
        &["review", "accept", &id, "--source", "dj", "--token", &token][..],
        &["review", "reject", &id, "--source", "dj"],
        &["review", "reopen", &rejected, "--source", "dj"],
        &[
            "facts",
            "record",
            TRACK,
            "label",
            "New",
            "--source",
            "agent:catalogue",
        ],
        &["facts", "standing", TRACK, "custom"],
        &["facts", "kinds"],
    ] {
        assert_eq!(refused(&s, args)["code"], "kinds_file_invalid");
    }
}

#[test]
fn a_trailing_space_in_a_label_proposal_survives_in_the_sidecar() {
    let s = Sandbox::new();
    s.edit(|db| {
        db.set_field(TRACK, rbl_db::write::TrackField::Label, LABEL)
            .unwrap();
    });
    let proposed = format!("{LABEL} ");
    fact(&s, TRACK, "label", &proposed, "agent:catalogue", "1");
    assert_eq!(
        ok(&s, &["facts", "standing", TRACK, "label"])["standing"]["value"],
        proposed
    );
}

#[test]
fn a_label_dimension_keeps_its_tag_facts_out_of_native_label_review() {
    let s = Sandbox::new();
    std::fs::create_dir_all(s.sidecar_dir()).unwrap();
    std::fs::write(
        s.sidecar_dir().join("tag-schema.toml"),
        "version=1\n[dimensions.label]\nterms=[{id='independent',name='Independent'}]\n",
    )
    .unwrap();
    assert_eq!(ok(&s, &["schema", "check"])["valid"], true);
    fact(&s, TRACK, "label", "independent", "agent:tagger", "1");
    let listing = ok(&s, &["review", "waiting"]);
    assert_eq!(listing["count"], 1, "{listing}");
    assert_eq!(listing["waiting"][0]["field"], "tag");
    assert_eq!(listing["waiting"][0]["after"]["dimension"], "label");
    let kinds = ok(&s, &["facts", "kinds"]);
    let label = kinds["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["name"] == "label")
        .unwrap();
    assert_eq!(label["value"], "texts");
    assert_eq!(label["choices"], json!(["independent"]));
    let id = listing["waiting"][0]["fact"].to_string();
    ok(&s, &["review", "reject", &id, "--source", "dj"]);
    assert_eq!(
        ok(&s, &["review", "rejected", "--field", "tag"])["count"],
        1
    );
    assert_eq!(
        ok(&s, &["review", "rejected", "--field", "label"])["count"],
        0
    );
    ok(
        &s,
        &["review", "reopen", "--field", "tag", "--source", "dj"],
    );
    assert_eq!(ok(&s, &["review", "waiting", "--field", "tag"])["count"], 1);

    // The schema also keeps the single term cardinality of an explicit
    // older text declaration. In this case the declaration still matters.
    std::fs::write(
        s.sidecar_dir().join("kinds.toml"),
        "[kinds.label]\nnature='judgement'\nvalue='text'\n",
    )
    .unwrap();
    let kinds = ok(&s, &["facts", "kinds"]);
    let label = kinds["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["name"] == "label")
        .unwrap();
    assert_eq!(label["value"], "text");
    assert_eq!(label["built_in"], false);
    assert!(kinds.get("ignored_declarations").is_none());
}
