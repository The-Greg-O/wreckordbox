//! Lyrics in the Sidecar (wbx-f6v): Facts of the reserved kind `lyrics`,
//! searchable through an FTS5 index kept with the Fact itself, and a store
//! from before the index brought up to date with its lyrics searchable.
//! The lyrics are synthetic, written for these tests.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use rusqlite::Connection;
use serde_json::json;
use wreckordbox_sidecar::lyrics::LYRICS;
use wreckordbox_sidecar::{NewFact, Sidecar, Source, SourceKind, SCHEMA_VERSION};

fn agent(name: &str) -> Source {
    Source::new(SourceKind::Agent, name)
}

fn record(sidecar: &Sidecar, track: &str, source: &Source, text: &str) -> i64 {
    let run = sidecar.begin_run(source, "Lyrics").unwrap();
    sidecar
        .record(&NewFact {
            track_id: track,
            fingerprint: None,
            kind: LYRICS,
            value: json!({"instrumental": false, "text": text, "origin": "supplied"}),
            source,
            confidence: 1.0,
            run,
        })
        .unwrap()
        .id
}

fn hits(sidecar: &Sidecar, text: &str) -> Vec<(String, i64)> {
    sidecar
        .search_lyrics(text, 10)
        .unwrap()
        .into_iter()
        .map(|hit| (hit.fact.track_id, hit.fact.id))
        .collect()
}

#[test]
fn search_finds_every_word_in_live_lyrics_only_and_never_the_replaced_words() {
    let dir = tempfile::tempdir().unwrap();
    let sidecar = Sidecar::open(&dir.path().join("sidecar")).unwrap();
    let first = record(
        &sidecar,
        "10001",
        &agent("a"),
        "Paper lanterns over the harbour\nwe sail at dawn",
    );
    let other = record(
        &sidecar,
        "10002",
        &agent("a"),
        "Copper wires hum in the city",
    );
    assert_eq!(
        hits(&sidecar, "harbour lanterns"),
        [("10001".to_owned(), first)]
    );
    assert_eq!(hits(&sidecar, "harbour city"), []);
    assert_eq!(hits(&sidecar, "Harbour!"), [("10001".to_owned(), first)]);

    // The same source again replaces its own words: the old ones are not found.
    let second = record(
        &sidecar,
        "10001",
        &agent("a"),
        "Salt and static on the radio",
    );
    assert_eq!(hits(&sidecar, "harbour"), []);
    assert_eq!(hits(&sidecar, "static"), [("10001".to_owned(), second)]);
    let snippet = &sidecar.search_lyrics("static", 1).unwrap()[0].snippet;
    assert!(snippet.contains("[static]"), "{snippet}");

    let live: Vec<i64> = sidecar
        .lyrics_records()
        .unwrap()
        .iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(live, [second, other]);
}

#[test]
fn a_store_from_before_the_index_is_migrated_with_its_lyrics_searchable() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("sidecar");
    let id = {
        let sidecar = Sidecar::open(&folder).unwrap();
        record(&sidecar, "10003", &agent("a"), "Velvet thunder rolls")
    };
    // Back to version 10 (before the lyrics index at 11 and Fact reasons at 12).
    {
        let db = Connection::open(folder.join("sidecar.db")).unwrap();
        db.execute_batch(
            "DROP TRIGGER lyrics_search_add; DROP TRIGGER lyrics_search_drop;
             DROP TABLE lyrics_search;
             DROP VIEW attached_fact;
             ALTER TABLE fact DROP COLUMN reason;
             CREATE VIEW attached_fact AS
                 SELECT fact.*, fact_track.track_id AS effective_track_id
                 FROM fact_track JOIN fact ON fact.id = fact_track.fact_id;
             UPDATE meta SET value = '10' WHERE key = 'schema_version';",
        )
        .unwrap();
    }
    let sidecar = Sidecar::open(&folder).unwrap();
    let version: String = Connection::open(folder.join("sidecar.db"))
        .unwrap()
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION.to_string());
    assert_eq!(hits(&sidecar, "thunder"), [("10003".to_owned(), id)]);
}

/// Set plans took schema version 10, the lyrics index 11, and Fact reasons 12.
/// A store at 10 holding a Set plan comes up to the current schema with the plan intact.
#[test]
fn a_version_10_store_with_a_set_plan_is_migrated_to_current_with_the_plan_intact() {
    use wreckordbox_sidecar::set_plans::NewSetPlan;

    assert_eq!(SCHEMA_VERSION, 13);
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("sidecar");
    let kept = {
        let sidecar = Sidecar::open(&folder).unwrap();
        let pool = ["10001".to_owned(), "10002".to_owned()];
        sidecar
            .record_set_plan(&NewSetPlan {
                source: &agent("planner"),
                description: "Set plan",
                name: "Warm-up",
                recipe: "version = 1\ntracks = 2\n",
                recipe_file: None,
                pool: &pool,
                plan: r#"{"tracks":["10002","10001"]}"#,
                outcome: "Built",
            })
            .unwrap()
    };
    // Back to version 10 exactly: the Set plan table, no lyrics index, no fact.reason.
    {
        let db = Connection::open(folder.join("sidecar.db")).unwrap();
        db.execute_batch(
            "DROP TRIGGER lyrics_search_add; DROP TRIGGER lyrics_search_drop;
             DROP TABLE lyrics_search;
             DROP VIEW attached_fact;
             ALTER TABLE fact DROP COLUMN reason;
             CREATE VIEW attached_fact AS
                 SELECT fact.*, fact_track.track_id AS effective_track_id
                 FROM fact_track JOIN fact ON fact.id = fact_track.fact_id;
             UPDATE meta SET value = '10' WHERE key = 'schema_version';",
        )
        .unwrap();
    }
    let sidecar = Sidecar::open(&folder).unwrap();
    let version: String = Connection::open(folder.join("sidecar.db"))
        .unwrap()
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION.to_string());
    assert_eq!(sidecar.set_plan(kept.id).unwrap(), Some(kept.clone()));
    assert_eq!(sidecar.set_plans().unwrap(), [kept]);
    // And the index the migration added works.
    let id = record(&sidecar, "10003", &agent("a"), "Harbour lights at dawn");
    assert_eq!(hits(&sidecar, "harbour"), [("10003".to_owned(), id)]);
}
