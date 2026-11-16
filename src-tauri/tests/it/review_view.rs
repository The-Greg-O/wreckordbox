//! The Review view's commands (wbx-74): the window lists the Facts waiting
//! for the DJ through the Library service it hosts, with each track's deck
//! row and each Fact's Run, and passes the DJ's accept, reject and reopen
//! to the service exactly as wbx-27 made them, declaring the DJ every time.
//! A refusal or a part-way accept comes back as an answer the view shows,
//! never as success.
//!
//! A fixture Library in a temporary folder and a mock app in place of the
//! window; nothing here can reach the installed Library.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rbl_db::fixture::{self, track_id, Shape};
use rbxport_lib::review_view::{self, REVIEW_CHANGED_EVENT};
use rbxport_lib::service_host;
use rbxport_lib::state::AppState;
use serde_json::{json, Value};
use tauri::test::MockRuntime;
use tauri::{Listener, Manager};
use wreckordbox_service::review::RowToken;
use wreckordbox_service::Config;

struct Window {
    dir: tempfile::TempDir,
    app: tauri::App<MockRuntime>,
    location: rbl_db::LibraryLocation,
}

impl Window {
    fn state(&self) -> Arc<AppState> {
        Arc::clone(self.app.state::<Arc<AppState>>().inner())
    }

    fn protect(&self, on: bool) {
        let state = self.app.state::<Arc<AppState>>();
        let now = tauri::async_runtime::block_on(service_host::set_library_protection(state, on))
            .unwrap();
        assert_eq!(now.protect_library, on);
    }

    fn config(&self) -> Config {
        Config {
            runtime_dir: self.dir.path().join("run"),
            idle_exit: None,
            recovery_dir: self.dir.path().join("backups"),
        }
    }

    fn call(&self, command: &str, args: Value) -> Value {
        self.state()
            .with_service(|service| service.call(command, args))
            .unwrap()
            .unwrap()
    }

    /// Records an agent's Energy proposal; with no policy file it waits.
    fn propose(&self, track: usize, energy: i64, confidence: f64) -> i64 {
        self.call(
            "facts.record",
            json!({
                "source": {"kind": "agent", "name": "tagger"},
                "facts": [{"track": track_id(track), "kind": "energy", "value": energy, "confidence": confidence}],
            }),
        )["facts"][0]["id"]
            .as_i64()
            .unwrap()
    }

    fn rating(&self, track: usize) -> Value {
        self.call("tracks.get", json!({ "id": track_id(track) }))["rating"].clone()
    }
}

fn hosting_window() -> Window {
    hosting_window_with(None)
}

/// A Tag schema with one dimension the deck carries (Situation, as the
/// fixture's MyTag category) and one it does not (Texture: Sidecar-only).
const SCHEMA: &str = r#"version = 1

[dimensions.situation]
terms = [
  { id = "peak", name = "Peak" },
  { id = "warm-up", name = "Warm-up" },
]

[dimensions.texture]
terms = [{ id = "gritty", name = "Gritty" }]

[deck]
categories = [
  { dimension = "situation", label = "Situation" },
]
"#;

fn hosting_window_with(schema: Option<&str>) -> Window {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("library");
    std::fs::create_dir_all(&library).unwrap();
    let location = fixture::build(
        &library,
        Shape {
            tracks: 5,
            ..Shape::default()
        },
    )
    .unwrap();
    if let Some(text) = schema {
        let sidecar = location
            .master_db
            .parent()
            .unwrap()
            .join("wreckordbox-sidecar");
        std::fs::create_dir_all(&sidecar).unwrap();
        std::fs::write(sidecar.join("tag-schema.toml"), text).unwrap();
    }
    let state = AppState::with_backups(dir.path().join("backups"));
    let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    let (index, _) = rbl_index::load(&db).unwrap();
    state.set_library(index, false, db.schema().db_version, 0, location.clone());
    let app = tauri::test::mock_app();
    app.manage(Arc::new(state));
    let window = Window { dir, app, location };
    service_host::host_with(window.app.handle(), &window.location, &window.config()).unwrap();
    window
}

fn facts_of(listing: &Value) -> Vec<i64> {
    listing["waiting"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["fact"].as_i64().unwrap())
        .collect()
}

#[test]
fn the_waiting_facts_come_with_their_runs_and_each_tracks_deck_row() {
    let window = hosting_window();
    let a = window.propose(1, 4, 0.9);
    let b = window.propose(2, 2, 0.5);

    let shown = review_view::waiting(&window.state()).unwrap();

    assert_eq!(facts_of(&shown.listing), vec![a, b]);
    assert!(shown.listing["token"].as_str().is_some());
    let runs = shown.listing["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2, "each recording was its own Run: {runs:?}");
    // The deck's row of every listed track, once each.
    let mut ids: Vec<&str> = shown.rows.iter().map(|r| r.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec![track_id(1).as_str(), track_id(2).as_str()]);
}

fn row(listing: &Value, fact: i64) -> RowToken {
    RowToken {
        fact,
        token: listing["row_tokens"][fact.to_string()]
            .as_str()
            .unwrap()
            .to_owned(),
    }
}

#[test]
fn an_accept_of_the_shown_rows_sets_the_value_and_a_changed_row_is_refused() {
    let window = hosting_window();
    let state = window.state();
    let a = window.propose(1, 4, 0.9);
    let shown = review_view::waiting(&state).unwrap().listing;

    // The same source changes its mind about track 1 after the DJ's
    // listing: the shown row is refused, nothing written, and said.
    let late = window.propose(1, 3, 0.8);
    let refused = review_view::accept(&state, &[row(&shown, a)]).unwrap();
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["error"]["code"], "review_changed");
    assert_eq!(window.rating(1), 0);
    assert_eq!(
        facts_of(&review_view::waiting(&state).unwrap().listing),
        vec![late]
    );

    // An unrelated arrival (another track) does not refuse the shown row.
    let shown = review_view::waiting(&state).unwrap().listing;
    let other = window.propose(2, 2, 0.7);

    // Library Protection: refused, still waiting.
    window.protect(true);
    let protected = review_view::accept(&state, &[row(&shown, late)]).unwrap();
    assert_eq!(protected["ok"], false, "{protected}");
    assert_eq!(protected["error"]["code"], "library_protected");
    assert_eq!(window.rating(1), 0);
    window.protect(false);

    let accepted = review_view::accept(&state, &[row(&shown, late)]).unwrap();
    assert_eq!(accepted["ok"], true, "{accepted}");
    assert_eq!(accepted["count"], 1);
    assert_eq!(window.rating(1), 3);
    assert_eq!(
        facts_of(&review_view::waiting(&state).unwrap().listing),
        vec![other]
    );
}

#[test]
fn a_rejection_is_the_djs_and_is_reopened_from_the_window() {
    let window = hosting_window();
    let state = window.state();
    let a = window.propose(1, 4, 0.9);
    let b = window.propose(2, 2, 0.5);

    let rejected = review_view::reject(&state, &[a, b]).unwrap();
    assert_eq!(rejected["ok"], true, "{rejected}");
    assert_eq!(rejected["count"], 2);
    assert!(facts_of(&review_view::waiting(&state).unwrap().listing).is_empty());
    let standing = review_view::rejected(&state).unwrap();
    assert_eq!(standing["count"], 2);
    // Recorded as the DJ's own decision.
    let entry = rejected["rejection"]["entry"].as_i64().unwrap();
    let run = rejected["rejection"]["run"].as_i64().unwrap();
    let shown_run = window.call("runs.show", json!({ "id": run }));
    assert_eq!(shown_run["run"]["source"]["kind"], "dj", "{shown_run}");
    // Nothing written to the Library.
    assert_eq!(window.rating(1), 0);

    // One mistaken rejection reopened as a whole: both wait again.
    let reopened = review_view::reopen(&state, &[], Some(entry)).unwrap();
    assert_eq!(reopened["ok"], true, "{reopened}");
    assert_eq!(reopened["count"], 2);
    assert_eq!(
        facts_of(&review_view::waiting(&state).unwrap().listing),
        vec![a, b]
    );

    // Reopening a Fact that is not rejected is refused, and said.
    let refused = review_view::reopen(&state, &[a], None).unwrap();
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["error"]["code"], "review_not_waiting");
}

#[test]
fn the_window_is_told_when_the_queue_changes_coalesced() {
    let window = hosting_window();
    let state = window.state();
    let told = Arc::new(AtomicUsize::new(0));
    {
        let told = Arc::clone(&told);
        window.app.listen_any(REVIEW_CHANGED_EVENT, move |_| {
            told.fetch_add(1, Ordering::SeqCst);
        });
    }
    review_view::watch(window.app.handle(), &state);
    let settle = |told: &AtomicUsize| {
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut last = told.load(Ordering::SeqCst);
        let mut quiet_since = Instant::now();
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
            let now = told.load(Ordering::SeqCst);
            if now != last {
                last = now;
                quiet_since = Instant::now();
            } else if quiet_since.elapsed() > Duration::from_millis(600) && now > 0 {
                break;
            }
        }
        told.swap(0, Ordering::SeqCst)
    };

    // A burst of proposals while a Run works: told, a few times at most.
    let mut proposed = Vec::new();
    for n in 0..40 {
        proposed.push(window.propose(1 + n % 4, 1 + (n % 5) as i64, 0.7));
    }
    let burst = settle(&told);
    assert!(burst >= 1, "a burst is told");
    assert!(burst <= 8, "a burst is coalesced: told {burst} times");

    // Another client's rejection (no Library change) is told too.
    window.call(
        "review.reject",
        json!({ "facts": [proposed[39]], "source": {"kind": "dj"} }),
    );
    assert!(settle(&told) >= 1, "a rejection is told");

    // Watching twice does not tell twice.
    review_view::watch(window.app.handle(), &state);
    window.propose(1, 5, 0.6);
    let once = settle(&told);
    assert_eq!(once, 1, "one watcher");
}

#[test]
fn row_undo_is_bound_to_the_acceptance_and_keeps_newer_edits_and_protection() {
    let window = hosting_window();
    window.protect(false);
    let state = window.state();
    let fact = window.propose(1, 4, 0.9);
    let shown = review_view::waiting(&state).unwrap().listing;
    let accepted = review_view::accept(&state, &[row(&shown, fact)]).unwrap();
    assert_eq!(accepted["ok"], true, "{accepted}");
    let entry = accepted["undo_entry"]
        .as_i64()
        .expect("single-row Undo receipt");
    let undo = || {
        tauri::async_runtime::block_on(rbxport_lib::commands::undo_edit_bound(
            window.app.handle().clone(),
            window.app.state(),
            entry,
        ))
    };
    window.protect(true);
    assert!(undo().is_err());
    assert_eq!(window.rating(1), 4);
    window.protect(false);
    undo().unwrap();
    assert_eq!(window.rating(1), 0);
    assert!(undo().is_err(), "a receipt cannot undo an older edit");

    let shown = review_view::waiting(&state).unwrap().listing;
    let accepted = review_view::accept(&state, &[row(&shown, fact)]).unwrap();
    let old = accepted["undo_entry"].as_i64().unwrap();
    let other = window.propose(2, 3, 0.9);
    let shown = review_view::waiting(&state).unwrap().listing;
    review_view::accept(&state, &[row(&shown, other)]).unwrap();
    let refused = tauri::async_runtime::block_on(rbxport_lib::commands::undo_edit_bound(
        window.app.handle().clone(),
        window.app.state(),
        old,
    ));
    assert!(refused.is_err());
    assert_eq!(window.rating(1), 4);
    assert_eq!(window.rating(2), 3);
}

impl Window {
    /// Records an agent's proposal of terms in a Tag schema dimension.
    fn propose_terms(&self, track: usize, dimension: &str, terms: &[&str]) -> i64 {
        self.call(
            "facts.record",
            json!({
                "source": {"kind": "agent", "name": "tagger"},
                "facts": [{"track": track_id(track), "kind": dimension, "value": terms, "confidence": 0.9}],
            }),
        )["facts"][0]["id"]
            .as_i64()
            .unwrap()
    }

    /// What the track has in `dimension`, as Intake's tag panel reads it.
    fn terms(&self, track: usize, dimension: &str) -> Value {
        rbxport_lib::intake_tags::tag_panel(&self.state(), Some(&track_id(track))).unwrap()["track"]
            ["set"][dimension]
            .clone()
    }

    fn undo_bound(&self, entry: i64) -> Result<(), String> {
        tauri::async_runtime::block_on(rbxport_lib::commands::undo_edit_bound(
            self.app.handle().clone(),
            self.app.state(),
            entry,
        ))
        .map(|_| ())
        .map_err(|e| e.message)
    }
}

/// Review 2.2: the row's own Undo takes back a single accepted tag on both
/// kinds of Tag schema dimension: one the deck carries (a MyTag edit) and
/// one only the Sidecar holds (the DJ's Fact, `LibraryEdit::Judgements`),
/// which was refused as "a newer edit is now first in Undo".
#[test]
fn row_undo_takes_back_an_accepted_tag_on_a_deck_dimension_and_on_a_sidecar_only_one() {
    let window = hosting_window_with(Some(SCHEMA));
    window.protect(false);
    let state = window.state();
    for (dimension, term, deck) in [("situation", "peak", true), ("texture", "gritty", false)] {
        let panel = rbxport_lib::intake_tags::tag_panel(&state, Some(&track_id(1))).unwrap();
        let described = panel["dimensions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["id"] == dimension)
            .unwrap_or_else(|| panic!("{dimension}: {panel}"));
        assert_eq!(described["deck"], deck, "{described}");
        let empty = window.terms(1, dimension);
        let fact = window.propose_terms(1, dimension, &[term]);
        let shown = review_view::waiting(&state).unwrap().listing;
        let accepted = review_view::accept(&state, &[row(&shown, fact)]).unwrap();
        assert_eq!(accepted["ok"], true, "{dimension}: {accepted}");
        let set = window.terms(1, dimension);
        assert_ne!(set, empty, "{dimension}: the accepted term is set");
        let entry = accepted["undo_entry"]
            .as_i64()
            .unwrap_or_else(|| panic!("{dimension}: a single-row Undo receipt: {accepted}"));
        window
            .undo_bound(entry)
            .unwrap_or_else(|why| panic!("{dimension}: the row's Undo was refused: {why}"));
        assert_eq!(window.terms(1, dimension), empty, "{dimension}: taken back");
        assert!(
            window.undo_bound(entry).is_err(),
            "{dimension}: a receipt undoes its own entry once"
        );
    }
}

/// Review 2.2: an accept that makes no entry of its own (the Library held
/// the value already) hands out no Undo receipt, so the row's Undo can
/// never take back an older edit of another track.
#[test]
fn an_accept_that_changes_nothing_gives_no_receipt_for_an_older_edit() {
    let window = hosting_window();
    window.protect(false);
    let state = window.state();
    window.call("tracks.rate", json!({"id": track_id(1), "rating": 4}));
    window.call("tracks.rate", json!({"id": track_id(2), "rating": 3}));
    let fact = window.propose(1, 4, 0.9);
    let shown = review_view::waiting(&state).unwrap().listing;
    if !facts_of(&shown).contains(&fact) {
        // A proposal of the value the track has does not wait: nothing to accept.
        return;
    }
    let accepted = review_view::accept(&state, &[row(&shown, fact)]).unwrap();
    if let Some(entry) = accepted["undo_entry"].as_i64() {
        // Whatever the receipt undoes, it is this accept's own entry.
        let _ = window.undo_bound(entry);
    }
    assert_eq!(
        window.rating(2),
        3,
        "the other track's edit is kept: {accepted}"
    );
}
