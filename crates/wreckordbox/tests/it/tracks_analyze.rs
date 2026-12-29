//! Analysis from the command line (`tracks analyze`): what the window's
//! Analyze Track does, through the real CLI and a service on a fixture
//! Library. Generated click tracks in a temporary folder; never the real
//! Library, real audio or a Stick.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use crate::common;
use crate::tracks_import::{audio, snapshot, Rig};

/// A click every beat at `bpm`, 22,050 Hz mono, twenty seconds of it.
fn clicks(path: &Path, bpm: f64) {
    const RATE: u32 = 22_050;
    let period = (60.0 / bpm * f64::from(RATE)) as u32;
    let mut data = Vec::new();
    for at in 0..RATE * 20 {
        let since = at % period;
        let sample = if since < 400 {
            (20_000.0 * (1.0 - since as f32 / 400.0)) as i16
        } else {
            0
        };
        data.extend_from_slice(&sample.to_le_bytes());
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    std::fs::write(path, out).unwrap();
}

/// A new click track, imported; answers its id.
fn imported(rig: &Rig, name: &str, bpm: f64) -> String {
    let path = rig.downloads.path().join(name);
    clicks(&path, bpm);
    let answer = rig.ok(&["tracks", "import", path.to_str().unwrap()]);
    answer["files"][0]["id"].as_str().unwrap().to_owned()
}

fn row<'a>(answer: &'a Value, id: &str) -> &'a Value {
    answer["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|track| track["id"] == id)
        .unwrap_or_else(|| panic!("no row for {id}: {answer}"))
}

/// The track's analysis files: DAT, EXT, 2EX.
fn files(rig: &Rig, id: &str) -> [PathBuf; 3] {
    let db =
        rbl_db::Library::open(rig.sandbox.location().clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    let relative: String = db
        .connection()
        .query_row(
            "SELECT AnalysisDataPath FROM djmdContent WHERE ID = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    let dat = rbl_anlz::resolve(&rig.sandbox.location().share_root, &relative);
    [
        dat.clone(),
        rbl_anlz::sibling(&dat, "EXT"),
        rbl_anlz::sibling(&dat, "2EX"),
    ]
}

#[test]
fn an_imported_track_gets_its_tempo_grid_and_files_and_every_client_is_told() {
    let rig = Rig::new();
    let id = imported(&rig, "steady.wav", 125.0);
    let mut watcher = rig.sandbox.client();
    watcher.subscribe().unwrap();
    common::barrier::settle(&mut watcher);

    let answer = rig.ok(&["tracks", "analyze", &id]);

    assert_eq!(answer["dry_run"], false, "{answer}");
    assert_eq!(answer["analysed"], 1, "{answer}");
    let track = row(&answer, &id);
    assert_eq!(track["outcome"], "analysed", "{answer}");
    assert!(
        (track["bpm"].as_f64().unwrap() - 125.0).abs() < 0.1,
        "{answer}"
    );
    assert_eq!(track["duration_seconds"], 20, "{answer}");
    // In a Run of its own, by the tool, and said not to be reversible.
    assert_eq!(answer["run"]["source"]["kind"], "tool", "{answer}");
    assert!(answer["take_back"].as_str().unwrap().contains("backup"));
    // The Library has it: the row, and a grid with those beats.
    let shown = rig.ok(&["tracks", "show", &id]);
    assert!(
        (shown["bpm"].as_f64().unwrap() - 125.0).abs() < 0.1,
        "{shown}"
    );
    let paths = files(&rig, &id);
    for path in &paths {
        assert!(path.is_file(), "{} is not there", path.display());
    }
    let grid = rbl_anlz::Anlz::read(&paths[0]).unwrap();
    assert_eq!(
        grid.beat_grid().unwrap().len() as u64,
        track["beats"].as_u64().unwrap()
    );
    // Told, for the lists and for an open deck.
    let mut told = Vec::new();
    while let Some(event) = watcher.next_event(Duration::from_millis(500)).unwrap() {
        if event.event == "grid_changed" {
            assert_eq!(event.data["track_id"], id.as_str());
        }
        told.push(event.event);
    }
    assert!(
        told.iter().any(|event| event == "library_changed"),
        "{told:?}"
    );
    assert!(told.iter().any(|event| event == "grid_changed"), "{told:?}");
}

#[test]
fn an_analysed_track_is_left_alone_unless_forced() {
    let rig = Rig::new();
    let id = imported(&rig, "kept.wav", 190.0);
    let first = rig.ok(&["tracks", "analyze", &id]);
    // Too fast for the default range: counted at half time.
    let bpm = row(&first, &id)["bpm"].as_f64().unwrap();
    assert!((bpm - 95.0).abs() < 0.5, "{first}");
    let before = files(&rig, &id).map(|path| std::fs::read(path).unwrap());

    let again = rig.ok(&["tracks", "analyze", &id, "--bpm-range", "150-220"]);
    assert_eq!(row(&again, &id)["outcome"], "already_analysed", "{again}");
    assert_eq!(again["analysed"], 0, "{again}");
    assert!(again.get("run").is_none(), "nothing changed: {again}");
    assert_eq!(
        files(&rig, &id).map(|path| std::fs::read(path).unwrap()),
        before
    );

    // The range is the caller's.
    let forced = rig.ok(&[
        "tracks",
        "analyze",
        &id,
        "--force",
        "--bpm-range",
        "150-220",
    ]);
    let bpm = row(&forced, &id)["bpm"].as_f64().unwrap();
    assert!((bpm - 190.0).abs() < 0.5, "{forced}");

    // No tempo in the range is said, not passed off as one.
    let slow = imported(&rig, "slow.wav", 100.0);
    let none = rig.ok(&["tracks", "analyze", &slow, "--bpm-range", "150-220"]);
    let track = row(&none, &slow);
    assert!(track.get("bpm").is_none(), "{none}");
    assert!(
        track["warnings"][0].as_str().unwrap().contains("range"),
        "{none}"
    );
}

#[test]
fn a_dry_run_says_what_it_would_do_and_writes_nothing_anywhere() {
    let rig = Rig::new();
    let id = imported(&rig, "fresh.wav", 120.0);
    let gone = imported(&rig, "gone.wav", 120.0);
    std::fs::remove_file(rig.downloads.path().join("gone.wav")).unwrap();
    let library = snapshot(rig.sandbox.master_db().parent().unwrap());
    let sidecar = snapshot(&rig.sandbox.sidecar_dir());

    // Protection never refuses a read.
    rig.sandbox.protect(true);
    let dry = rig.ok(&["tracks", "analyze", &id, &gone, "--dry-run"]);
    rig.sandbox.protect(false);

    assert_eq!(dry["dry_run"], true, "{dry}");
    assert_eq!(row(&dry, &id)["outcome"], "would_analyse", "{dry}");
    assert_eq!(row(&dry, &gone)["outcome"], "failed", "{dry}");
    assert_eq!(row(&dry, &gone)["code"], "audio_missing", "{dry}");
    assert!(dry.get("run").is_none(), "{dry}");
    assert!(library == snapshot(rig.sandbox.master_db().parent().unwrap()));
    assert!(sidecar == snapshot(&rig.sandbox.sidecar_dir()));
}

#[test]
fn unanalyzed_takes_every_track_without_one_in_one_run_and_a_bad_file_stops_nothing() {
    let rig = Rig::new();
    // More than one call to the service takes, so several are made.
    let good: Vec<String> = (0..9)
        .map(|n| imported(&rig, &format!("good-{n}.wav"), 110.0 + f64::from(n)))
        .collect();
    let bad = imported(&rig, "bad.wav", 120.0);
    std::fs::write(rig.downloads.path().join("bad.wav"), b"not audio now").unwrap();

    let answer = rig.ok(&[
        "tracks",
        "analyze",
        "--unanalyzed",
        "--source",
        "agent:prep",
    ]);

    for (n, id) in good.iter().enumerate() {
        let track = row(&answer, id);
        assert_eq!(track["outcome"], "analysed", "{answer}");
        let bpm = track["bpm"].as_f64().unwrap();
        assert!((bpm - 110.0 - n as f64).abs() < 0.2, "{answer}");
    }
    assert_eq!(row(&answer, &bad)["outcome"], "failed", "{answer}");
    assert_eq!(
        row(&answer, &bad)["code"],
        "audio_decode_failed",
        "{answer}"
    );

    // One Run, ended, by the source named; an entry per track says what the
    // analysis replaced.
    let run = answer["run"]["id"].to_string();
    assert_eq!(answer["run"]["source"]["name"], "prep", "{answer}");
    let shown = rig.ok(&["runs", "show", &run]);
    assert!(!shown["run"]["finished_at"].is_null(), "{shown}");
    let text = shown.to_string();
    for id in &good {
        assert!(text.contains(id.as_str()), "{id} is not in {shown}");
    }

    // Nothing is left but the bad one.
    let left = rig.ok(&["tracks", "analyze", "--unanalyzed", "--dry-run"]);
    assert!(
        left["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|track| !good.iter().any(|id| track["id"] == id.as_str())),
        "{left}"
    );
}

#[test]
fn the_windows_stored_settings_are_used_and_the_answer_says_so() {
    let rig = Rig::new();
    let first = imported(&rig, "first.wav", 120.0);
    let defaults = rig.ok(&["tracks", "analyze", &first]);
    assert_eq!(defaults["settings_from"], "defaults", "{defaults}");
    assert!(row(&defaults, &first).get("first_beat_cue_ms").is_none());

    // The file the window keeps its Preferences > Analysis in for clients.
    std::fs::write(
        rig.sandbox.state_dir().join("analysis-settings.json"),
        json!({
            "mode": "rbxport", "min_bpm": 160.0, "max_bpm": 250.0,
            "detect_key": false, "key_notation": "classic", "first_beat_cue": true,
        })
        .to_string(),
    )
    .unwrap();
    let second = imported(&rig, "second.wav", 190.0);
    let answer = rig.ok(&["tracks", "analyze", &second]);

    assert_eq!(answer["settings_from"], "window", "{answer}");
    let track = row(&answer, &second);
    assert!(
        (track["bpm"].as_f64().unwrap() - 190.0).abs() < 0.5,
        "{answer}"
    );
    assert!(track["first_beat_cue_ms"].is_u64(), "{answer}");
    assert!(track.get("key").is_none(), "{answer}");
    let cues = rig.ok(&["cues", "list", &second]);
    assert!(cues.to_string().contains("memory"), "{cues}");
}

#[test]
fn a_locked_track_is_never_analysed() {
    let rig = Rig::new();
    let id = imported(&rig, "locked.wav", 120.0);
    rig.sandbox.edit(|writer| {
        writer
            .library()
            .connection()
            .execute("UPDATE djmdContent SET Analysed = 233 WHERE ID = ?1", [&id])
            .unwrap();
    });
    let answer = rig.ok(&["tracks", "analyze", &id, "--force"]);
    assert_eq!(row(&answer, &id)["outcome"], "locked", "{answer}");
    assert_eq!(answer["analysed"], 0, "{answer}");
}

#[test]
fn library_protection_refuses_it_and_nothing_is_written() {
    let rig = Rig::new();
    let id = imported(&rig, "held.wav", 120.0);
    rig.sandbox.protect(true);
    let refused = rig.refused(&["tracks", "analyze", &id]);
    assert_eq!(refused["code"], "library_protected", "{refused}");
    rig.sandbox.protect(false);
    let after = rig.ok(&["tracks", "analyze", &id, "--dry-run"]);
    assert_eq!(row(&after, &id)["outcome"], "would_analyse", "{after}");
}

#[test]
fn it_joins_a_named_run_and_leaves_it_open() {
    let rig = Rig::new();
    let id = imported(&rig, "joined.wav", 120.0);
    let run = rig.ok(&[
        "runs",
        "start",
        "--source",
        "agent:prep",
        "--description",
        "Prep",
    ]);
    let run = run["id"].to_string();
    let answer = rig.ok(&["tracks", "analyze", &id, "--run", &run]);
    assert_eq!(answer["run"]["id"].to_string(), run, "{answer}");
    let shown = rig.ok(&["runs", "show", &run]);
    assert!(shown["run"]["finished_at"].is_null(), "{shown}");
}

#[test]
fn a_track_that_is_not_there_and_a_bad_range_are_refused() {
    let rig = Rig::new();
    let refused = rig.refused(&["tracks", "analyze", "999999999"]);
    assert_eq!(refused["code"], "track_not_found", "{refused}");
    let path = rig.downloads.path().join("a.wav");
    audio(&path, "A", "B");
    let id = rig.ok(&["tracks", "import", path.to_str().unwrap()])["files"][0]["id"].clone();
    let refused = rig.refused(&[
        "tracks",
        "analyze",
        id.as_str().unwrap(),
        "--bpm-range",
        "180-90",
    ]);
    assert_eq!(refused["code"], "invalid_settings", "{refused}");
    // The service writes for named tracks only.
    let error = rig
        .sandbox
        .client()
        .call::<Value>("tracks.analyze", json!({"unanalysed": true}))
        .unwrap_err();
    assert_eq!(error.code, "bad_request");
}
