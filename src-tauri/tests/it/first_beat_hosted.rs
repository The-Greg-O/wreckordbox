//! First-beat proposal acceptance and Undo through the hosting window:
//! accepting a `first_beat` proposal applies the Downbeat grid edit through the
//! shared edit path, notifies the window with `grid:changed`, records the step
//! in the window's shared Undo history, refuses when the grid is locked, and
//! Undo via `undo_edit_bound` restores `.DAT` and returns the proposal to Review.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rbl_db::fixture::{self, Shape};
use rbxport_lib::grid::{self, GridEditor};
use rbxport_lib::state::AppState;
use rbxport_lib::{commands, review_view, service_host};
use serde_json::{json, Value};
use tauri::test::MockRuntime;
use tauri::{Listener, Manager};
use wreckordbox_service::review::RowToken;
use wreckordbox_service::Config;

const SAMPLE_RATE: u32 = 44_100;
const BPM: f64 = 125.0;
const FIRST_GRID_BEAT_S: f64 = 0.350;
const DURATION_S: f64 = 12.0;

fn write_shifted_wav(path: &Path) {
    let total = (DURATION_S * f64::from(SAMPLE_RATE)) as usize;
    let mut pcm = vec![0.0_f32; total];
    let period = 60.0 / BPM;
    let mut beat_idx = 3_usize;
    loop {
        let beat_s = FIRST_GRID_BEAT_S + beat_idx as f64 * period;
        if beat_s >= DURATION_S - 0.15 {
            break;
        }
        let start = (beat_s * f64::from(SAMPLE_RATE)) as usize;
        let kick_len = (0.14 * f64::from(SAMPLE_RATE)) as usize;
        for k in 0..kick_len {
            let pos = start + k;
            if pos >= total {
                break;
            }
            let t = k as f64 / f64::from(SAMPLE_RATE);
            let env = (-t / 0.045).exp();
            let phase = 2.0 * std::f64::consts::PI * (55.0 * t + 1.5 * (1.0 - (-t / 0.02).exp()));
            pcm[pos] += (0.85 * env * phase.sin()) as f32;
        }
        beat_idx += 1;
    }

    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let data_bytes = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in &pcm {
        let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}

struct Hosted {
    dir: tempfile::TempDir,
    app: tauri::App<MockRuntime>,
    location: rbl_db::LibraryLocation,
    track_id: String,
    relative_dat: String,
    grid_events: Arc<Mutex<Vec<String>>>,
    cue_events: Arc<Mutex<Vec<String>>>,
}

impl Hosted {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        std::fs::create_dir_all(&library).unwrap();
        let location = fixture::build(
            &library,
            Shape {
                tracks: 2,
                ..Shape::default()
            },
        )
        .unwrap();

        let audio = dir.path().join("audio/shifted.wav");
        write_shifted_wav(&audio);
        let track_id = {
            let mut writer =
                rbl_db::write::Writer::open(location.clone(), dir.path().join("fixture-backups"))
                    .unwrap();
            writer.disable_automatic_backups();
            writer.import_file(&audio).unwrap()
        };
        let relative_dat = format!("/PIONEER/USBANLZ/{track_id}/ANLZ0000.DAT");
        let mut beats = Vec::new();
        let mut idx = 0_u16;
        loop {
            let at = FIRST_GRID_BEAT_S + f64::from(idx) * 60.0 / BPM;
            if at >= DURATION_S {
                break;
            }
            beats.push(rbl_anlz::Beat {
                beat_number: idx % 4 + 1,
                tempo_x100: (BPM * 100.0).round() as u16,
                time_ms: (at * 1000.0).round() as u32,
            });
            idx += 1;
        }
        let dat_path = rbl_anlz::resolve(&location.share_root, &relative_dat);
        std::fs::create_dir_all(dat_path.parent().unwrap()).unwrap();
        std::fs::write(
            &dat_path,
            rbl_anlz::AnlzBuilder::new()
                .path("/audio/shifted.wav")
                .beat_grid(&beats)
                .finish(),
        )
        .unwrap();
        {
            let mut writer =
                rbl_db::write::Writer::open(location.clone(), dir.path().join("fixture-backups"))
                    .unwrap();
            writer.disable_automatic_backups();
            writer
                .library()
                .connection()
                .execute(
                    "UPDATE djmdContent SET AnalysisDataPath = ?1 WHERE ID = ?2",
                    (relative_dat.as_str(), track_id.as_str()),
                )
                .unwrap();
        }

        let state = AppState::with_backups(dir.path().join("backups"));
        let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
        let (index, _) = rbl_index::load(&db).unwrap();
        state.set_library(index, false, db.schema().db_version, 0, location.clone());

        let app = tauri::test::mock_app();
        app.manage(Arc::new(state));
        app.manage(Arc::new(GridEditor::at(&dir.path().join("backups"))));

        let grid_events: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = Arc::clone(&grid_events);
        app.listen("grid:changed", move |event| {
            if let Ok(track) = serde_json::from_str::<String>(event.payload()) {
                seen.lock().unwrap().push(track);
            }
        });
        let cue_events: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen_cues = Arc::clone(&cue_events);
        app.listen("cues:changed", move |event| {
            if let Ok(track) = serde_json::from_str::<String>(event.payload()) {
                seen_cues.lock().unwrap().push(track);
            }
        });

        let config = Config {
            runtime_dir: dir.path().join("run"),
            idle_exit: None,
            recovery_dir: dir.path().join("backups"),
        };
        let protection = tauri::async_runtime::block_on(service_host::set_library_protection(
            app.state::<Arc<AppState>>(),
            false,
        ))
        .unwrap();
        assert!(!protection.protect_library);
        service_host::host_with(app.handle(), &location, &config).unwrap();

        Self {
            dir,
            app,
            location,
            track_id,
            relative_dat,
            grid_events,
            cue_events,
        }
    }

    fn state(&self) -> Arc<AppState> {
        Arc::clone(self.app.state::<Arc<AppState>>().inner())
    }

    fn call(&self, command: &str, args: Value) -> Value {
        self.state()
            .with_service(|service| service.call(command, args))
            .unwrap()
            .unwrap()
    }

    fn beat_at(&self, time_ms: u32) -> rbl_anlz::Beat {
        let file = rbl_anlz::resolve(&self.location.share_root, &self.relative_dat);
        let bytes = std::fs::read(&file).unwrap();
        let anlz = rbl_anlz::parse(&bytes).unwrap();
        *anlz
            .beat_grid()
            .unwrap()
            .iter()
            .min_by_key(|b| b.time_ms.abs_diff(time_ms))
            .unwrap()
    }

    fn wait_grid_events(&self, expected: usize) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.grid_events.lock().unwrap().len() < expected && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(
            self.grid_events.lock().unwrap().len() >= expected,
            "expected at least {expected} grid:changed events, saw {:?}",
            self.grid_events.lock().unwrap()
        );
    }

    fn wait_cue_events(&self, expected: usize) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.cue_events.lock().unwrap().len() < expected && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(
            self.cue_events.lock().unwrap().len() >= expected,
            "expected at least {expected} cues:changed events, saw {:?}",
            self.cue_events.lock().unwrap()
        );
    }

    fn live_cues(&self) -> Vec<(i64, i64)> {
        let db = rbl_db::Library::open(self.location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
        let mut stmt = db
            .connection()
            .prepare(
                "SELECT Kind, InMsec FROM djmdCue WHERE ContentID = ?1 AND COALESCE(rb_local_deleted, 0) = 0 ORDER BY InMsec, Kind",
            )
            .unwrap();
        stmt.query_map([self.track_id.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    fn index_memory_cues(&self) -> Vec<u32> {
        let index = self.state().library().unwrap();
        let row = index.row_of(&self.track_id).unwrap();
        index
            .cues_of(row)
            .into_iter()
            .filter(|c| c.is_memory())
            .map(|c| c.position_ms)
            .collect()
    }
}

fn row_token(listing: &Value, fact: i64) -> RowToken {
    RowToken {
        fact,
        token: listing["row_tokens"][fact.to_string()]
            .as_str()
            .unwrap()
            .to_owned(),
    }
}

#[test]
fn hosted_accept_applies_downbeat_notifies_window_and_undo_restores_grid_and_proposal() {
    let h = Hosted::new();
    let state = h.state();

    // Measure via service command and record `first_beat` Fact.
    let measured = h.call("grid.first_beat", json!({ "ids": [&h.track_id] }));
    let proposal = measured["tracks"][0]["proposal"].clone();
    assert_eq!(proposal["time_ms"], 1790, "{measured}");
    let fact = h.call(
        "facts.record",
        json!({
            "source": { "kind": "agent", "name": "first-beat" },
            "facts": [{
                "track": &h.track_id,
                "kind": "first_beat",
                "value": proposal,
                "confidence": 0.91,
            }],
        }),
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();

    // Lock the beat grid through the window's grid lock command -> accept refuses.
    let locked = tauri::async_runtime::block_on(grid::grid_lock(
        h.app.handle().clone(),
        h.app.state(),
        h.app.state(),
        h.track_id.clone(),
        true,
    ))
    .unwrap();
    assert!(locked.locked);
    let shown = review_view::waiting(&state).unwrap().listing;
    let refused = review_view::accept(&state, &[row_token(&shown, fact)]).unwrap();
    assert_eq!(refused["ok"], false, "{refused}");
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("locked"),
        "{refused}"
    );
    assert_eq!(h.beat_at(1790).beat_number, 4);
    assert!(
        h.live_cues().is_empty(),
        "locked grid refusal must leave neither grid edit nor memory cue"
    );

    // Unlock and accept.
    let unlocked = tauri::async_runtime::block_on(grid::grid_lock(
        h.app.handle().clone(),
        h.app.state(),
        h.app.state(),
        h.track_id.clone(),
        false,
    ))
    .unwrap();
    assert!(!unlocked.locked);

    let shown = review_view::waiting(&state).unwrap().listing;
    let accepted = review_view::accept(&state, &[row_token(&shown, fact)]).unwrap();
    assert_eq!(accepted["ok"], true, "{accepted}");
    let undo_entry = accepted["undo_entry"]
        .as_i64()
        .expect("single-row accept returns undo_entry");

    assert_eq!(h.beat_at(1790).beat_number, 1);
    assert_eq!(h.live_cues(), vec![(0, 1790)]);
    assert_eq!(h.index_memory_cues(), vec![1790]);
    h.wait_grid_events(1);
    h.wait_cue_events(1);
    assert_eq!(h.grid_events.lock().unwrap()[0], h.track_id);
    assert_eq!(h.cue_events.lock().unwrap()[0], h.track_id);
    let after_accept = review_view::waiting(&state).unwrap().listing;
    assert!(
        after_accept["waiting"].as_array().unwrap().is_empty(),
        "{after_accept}"
    );

    // ONE Undo via the window's bound Review Undo -> restores BOTH .DAT and removes the memory cue!
    tauri::async_runtime::block_on(commands::undo_edit_bound(
        h.app.handle().clone(),
        h.app.state(),
        undo_entry,
    ))
    .unwrap();
    assert_eq!(h.beat_at(1790).beat_number, 4);
    assert!(
        h.live_cues().is_empty(),
        "one Undo step must remove the entry-point memory cue too"
    );
    assert!(h.index_memory_cues().is_empty());
    h.wait_grid_events(2);
    h.wait_cue_events(2);

    let after_undo = review_view::waiting(&state).unwrap().listing;
    let waiting = after_undo["waiting"].as_array().unwrap();
    assert_eq!(waiting.len(), 1, "{after_undo}");
    assert_eq!(waiting[0]["fact"], fact);
    assert_eq!(waiting[0]["field"], "first_beat");

    // ONE Redo brings back BOTH the downbeat shift AND the memory cue!
    tauri::async_runtime::block_on(commands::redo_edit(h.app.handle().clone(), h.app.state()))
        .unwrap();
    assert_eq!(h.beat_at(1790).beat_number, 1);
    assert_eq!(h.live_cues(), vec![(0, 1790)]);
    assert_eq!(h.index_memory_cues(), vec![1790]);
    h.wait_grid_events(3);
    h.wait_cue_events(3);
    let _keep = &h.dir;
}

#[test]
fn hosted_accept_aligned_entry_point_adds_only_memory_cue_and_undo_removes_it() {
    let h = Hosted::new();
    let state = h.state();

    // Beat 4 (index 4 = 2270 ms) is already beat 1 of bar 2 (shift_beats = 0).
    let beat4 = h.beat_at(2270);
    assert_eq!(beat4.beat_number, 1);
    let measured = h.call("grid.first_beat", json!({ "ids": [&h.track_id] }));
    let grid_hash = measured["tracks"][0]["grid_hash"]
        .as_str()
        .unwrap()
        .to_owned();
    // The measurement says where the track's memory cues stand: none yet.
    let entry_cue = &measured["tracks"][0]["entry_cue"];
    if !entry_cue.is_null() {
        assert_eq!(entry_cue["present"], false, "{measured}");
    }

    let fact = h.call(
        "facts.record",
        json!({
            "source": { "kind": "agent", "name": "first-beat" },
            "facts": [{
                "track": &h.track_id,
                "kind": "first_beat",
                "value": {
                    "time_ms": beat4.time_ms,
                    "shift_beats": 0,
                    "grid_bar": 2,
                    "grid_beat": 1,
                    "flags": ["phrase_overrides_first_kick"],
                    "grid_hash": grid_hash,
                    "candidate": "phrase_anchored",
                    "agreement": "disagree",
                    "agreeing_landmarks": 3,
                    "phrase_beats": 32,
                },
                "confidence": 0.85,
            }],
        }),
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();

    let shown = review_view::waiting(&state).unwrap().listing;
    assert_eq!(shown["waiting"].as_array().unwrap().len(), 1, "{shown}");
    let accepted = review_view::accept(&state, &[row_token(&shown, fact)]).unwrap();
    assert_eq!(accepted["ok"], true, "{accepted}");
    let undo_entry = accepted["undo_entry"].as_i64().unwrap();

    assert_eq!(h.live_cues(), vec![(0, i64::from(beat4.time_ms))]);
    assert_eq!(h.index_memory_cues(), vec![beat4.time_ms]);
    h.wait_cue_events(1);
    // Measured again, a cue on the measured entry point reads as present.
    let again = h.call("grid.first_beat", json!({ "ids": [&h.track_id] }));
    let track = &again["tracks"][0];
    if track["measurement"]["time_ms"] == json!(beat4.time_ms) {
        assert_eq!(track["entry_cue"]["present"], true, "{again}");
        assert_eq!(track["status"], "aligned", "{again}");
    }
    assert!(review_view::waiting(&state).unwrap().listing["waiting"]
        .as_array()
        .unwrap()
        .is_empty());

    // Undo removes the entry-point memory cue and brings the proposal back to Review.
    tauri::async_runtime::block_on(commands::undo_edit_bound(
        h.app.handle().clone(),
        h.app.state(),
        undo_entry,
    ))
    .unwrap();
    assert!(h.live_cues().is_empty());
    assert!(h.index_memory_cues().is_empty());
    h.wait_cue_events(2);
    assert_eq!(
        review_view::waiting(&state).unwrap().listing["waiting"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let _keep = &h.dir;
}

#[test]
fn hosted_accept_removes_earlier_memory_cues_and_one_undo_puts_them_back() {
    let h = Hosted::new();
    let state = h.state();
    let measured = h.call("grid.first_beat", json!({ "ids": [&h.track_id] }));
    let grid_hash = measured["tracks"][0]["grid_hash"]
        .as_str()
        .unwrap()
        .to_owned();
    let propose = |time_ms: u32| {
        h.call(
            "facts.record",
            json!({
                "source": { "kind": "agent", "name": "first-beat" },
                "facts": [{
                    "track": &h.track_id,
                    "kind": "first_beat",
                    "value": {
                        "time_ms": time_ms,
                        "shift_beats": 0,
                        "flags": [],
                        "grid_hash": grid_hash,
                        "candidate": "phrase_anchored",
                    },
                    "confidence": 0.85,
                }],
            }),
        )["facts"][0]["id"]
            .as_i64()
            .unwrap()
    };

    // An entry cue on the first downbeat of bar 2 ...
    let first = h.beat_at(2270);
    assert_eq!(first.beat_number, 1);
    let fact = propose(first.time_ms);
    let shown = review_view::waiting(&state).unwrap().listing;
    review_view::accept(&state, &[row_token(&shown, fact)]).unwrap();
    assert_eq!(h.index_memory_cues(), vec![first.time_ms]);

    // ... then a later entry point: a downbeat one bar on.
    let later =
        h.beat_at(first.time_ms + 4 * (first.time_ms - h.beat_at(first.time_ms - 400).time_ms));
    assert_eq!(later.beat_number, 1);
    assert!(later.time_ms > first.time_ms);
    let fact = propose(later.time_ms);
    let shown = review_view::waiting(&state).unwrap().listing;
    let row = shown["waiting"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["fact"] == fact)
        .unwrap();
    assert_eq!(
        row["after"]["removes_memory_cues_ms"],
        json!([first.time_ms]),
        "{shown}"
    );
    let accepted = review_view::accept(&state, &[row_token(&shown, fact)]).unwrap();
    assert_eq!(accepted["ok"], true, "{accepted}");

    // The earlier memory cue is gone: the entry point is the first memory cue.
    assert_eq!(h.index_memory_cues(), vec![later.time_ms]);
    assert_eq!(h.live_cues(), vec![(0, i64::from(later.time_ms))]);

    // One Undo takes the new cue away and puts the earlier one back.
    tauri::async_runtime::block_on(commands::undo_edit_bound(
        h.app.handle().clone(),
        h.app.state(),
        accepted["undo_entry"].as_i64().unwrap(),
    ))
    .unwrap();
    assert_eq!(h.index_memory_cues(), vec![first.time_ms]);
    assert_eq!(h.live_cues(), vec![(0, i64::from(first.time_ms))]);
    let _keep = &h.dir;
}

#[test]
fn hosted_accept_of_a_time_off_the_grid_slides_the_grid_onto_it_with_the_cue() {
    let h = Hosted::new();
    let state = h.state();
    let measured = h.call("grid.first_beat", json!({ "ids": [&h.track_id] }));
    let grid_hash = measured["tracks"][0]["grid_hash"]
        .as_str()
        .unwrap()
        .to_owned();
    let beat = h.beat_at(2270);
    let wanted = beat.time_ms + 9;
    let fact = h.call(
        "facts.record",
        json!({
            "source": { "kind": "agent", "name": "first-beat" },
            "facts": [{
                "track": &h.track_id,
                "kind": "first_beat",
                "value": {
                    "time_ms": wanted,
                    "shift_beats": 0,
                    "flags": [],
                    "grid_hash": grid_hash,
                },
                "confidence": 0.85,
            }],
        }),
    )["facts"][0]["id"]
        .as_i64()
        .unwrap();

    // The row says how far the grid would move.
    let shown = review_view::waiting(&state).unwrap().listing;
    let row = shown["waiting"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["fact"] == fact)
        .unwrap();
    assert_eq!(row["after"]["slide_ms"], 9, "{shown}");

    let accepted = review_view::accept(&state, &[row_token(&shown, fact)]).unwrap();
    assert_eq!(accepted["ok"], true, "{accepted}");

    // A beat now sits exactly there, as beat 1, with the entry cue on it.
    let moved = h.beat_at(wanted);
    assert_eq!(moved.time_ms, wanted);
    assert_eq!(moved.beat_number, 1);
    assert_eq!(h.index_memory_cues(), vec![wanted]);
    let _keep = &h.dir;
}
