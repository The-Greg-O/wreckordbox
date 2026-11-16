//! The hosting window's own questions never wait on the audio disk
//! (wbx-2ce): a window holds its one service slot for every call it makes,
//! so `intensity.show` and `stems.status` asked by the host, with no
//! `wait_ms`, are answered within a fraction of a second whatever the disk
//! does, and say "unchecked" instead of stale or missing.
//!
//! One test, in a test binary of its own: the Sidecar's folder and the
//! audio block come from the environment, which is the process's.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use rbl_db::fixture::{self, Shape};
use rbl_library::{LibraryCore, NoHost};
use serde_json::{json, Value};
use wreckordbox_service::stems::SIDECAR_DIR_ENV;
use wreckordbox_service::{Config, Service};

/// Four seconds of a 16-bit mono 44.1 kHz WAV, a tone at `gain` with a
/// click every half second, last modified `age` ago.
fn write_audio(path: &Path, gain: f64, age: Duration) {
    let samples: Vec<i16> = (0..44_100 * 4)
        .map(|i| {
            let tone = (f64::from(i) * 2.0 * std::f64::consts::PI * 110.0 / 44_100.0).sin() * gain;
            let click = if i % 22_050 < 200 { 0.5 } else { 0.0 };
            ((tone + click) * 32_000.0) as i16
        })
        .collect();
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&44_100_u32.to_le_bytes());
    out.extend_from_slice(&(44_100_u32 * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - age)
        .unwrap();
}

/// The host's call, which must be answered while the disk is stopped.
fn at_once(service: &Service, command: &str, track: &str) -> Value {
    let begun = Instant::now();
    let answer = service.call(command, json!({ "id": track })).unwrap();
    assert!(
        begun.elapsed() < Duration::from_secs(3),
        "{command} kept the host for {:?}",
        begun.elapsed()
    );
    answer
}

/// The host's `facts.standing` for the track's Intensity, at once too.
fn standing_at_once(service: &Service, track: &str) -> Value {
    let begun = Instant::now();
    let answer = service
        .call(
            "facts.standing",
            json!({ "id": track, "kind": "intensity" }),
        )
        .unwrap();
    assert!(
        begun.elapsed() < Duration::from_secs(3),
        "facts.standing kept the host for {:?}",
        begun.elapsed()
    );
    answer
}

#[test]
fn the_hosts_questions_are_answered_at_once_whatever_the_audio_disk_does() {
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
    let audio = dir.path().join("Hosted.wav");
    write_audio(&audio, 0.3, Duration::from_secs(60));
    let track = {
        let mut writer =
            rbl_db::write::Writer::open(location.clone(), dir.path().join("backups")).unwrap();
        writer.disable_automatic_backups();
        writer.import_file(&audio).unwrap()
    };
    let block = dir.path().join("audio-block");
    std::fs::create_dir_all(&block).unwrap();
    std::env::set_var(SIDECAR_DIR_ENV, dir.path().join("sidecar"));
    std::env::set_var("WRECKORDBOX_TEST_AUDIO_BLOCK", &block);
    std::env::set_var("RBXPORT_TEST", "1");

    let config = Config {
        runtime_dir: dir.path().join("run"),
        idle_exit: None,
        recovery_dir: dir.path().join("recovery"),
    };
    let core = Arc::new(LibraryCore::new(config.recovery_dir.clone()));
    let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    let (index, _) = rbl_index::load(&db).unwrap();
    core.set_library(
        &NoHost,
        index,
        false,
        db.schema().db_version,
        0,
        location.clone(),
    );
    let host: Arc<dyn rbl_library::Host + Send + Sync> = Arc::new(NoHost);
    let service = Service::host(&location, &config, &core, &host).unwrap();
    let measured = service
        .call("intensity.measure", json!({ "ids": [track] }))
        .unwrap();
    let fact = measured["tracks"][0]["fact_id"].clone();
    assert_eq!(measured["tracks"][0]["status"], "measured", "{measured}");

    // A disk that reads nothing: the measuring left its evidence, so the
    // host is answered in full, with no read.
    std::fs::write(block.join("reads"), b"").unwrap();
    let shown = at_once(&service, "intensity.show", &track);
    assert_eq!(shown["audio"], "checked", "{shown}");
    assert_eq!(shown["intensity"]["fact_id"], fact);
    assert!(!block.join("reads.reached").exists());

    // The audio changes. The host is not kept for the read it takes to
    // find out, and nothing is called stale before it is known.
    write_audio(&audio, 0.6, Duration::from_secs(30));
    let shown = at_once(&service, "intensity.show", &track);
    assert_eq!(shown["audio"], "unchecked", "{shown}");
    assert_eq!(shown["intensity"]["fact_id"], fact);
    assert_eq!(shown["intensity"]["stale"], false);
    let status = at_once(&service, "stems.status", &track);
    assert_eq!(status["audio"], "unchecked", "{status}");
    assert_eq!(status["unavailable"], Value::Null);
    // What stands for the Set plan's swap says the same: the Measurement
    // as last recorded, not said to be current.
    let stands = standing_at_once(&service, &track);
    assert_eq!(stands["audio"], "unchecked", "{stands}");
    assert_eq!(stands["standing"]["id"], fact);
    assert_eq!(stands["stale"], json!([]));

    // The read is made in the background, and then the answer is stale.
    std::fs::remove_file(block.join("reads")).unwrap();
    let until = Instant::now() + Duration::from_secs(30);
    let shown = loop {
        let shown = at_once(&service, "intensity.show", &track);
        if shown["audio"] == "checked" {
            break shown;
        }
        assert!(Instant::now() < until, "the audio was never read: {shown}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(shown["intensity"], Value::Null, "{shown}");
    assert_eq!(shown["previous"][0]["fact_id"], fact);
    assert_eq!(shown["previous"][0]["stale"], true);
    let stands = standing_at_once(&service, &track);
    assert_eq!(stands["audio"], "checked", "{stands}");
    assert_eq!(stands["standing"], Value::Null);
    assert_eq!(stands["stale"][0]["id"], fact);

    // A disk that does not answer at all: unchecked, at once, every time.
    std::fs::write(block.join("looks"), b"").unwrap();
    for _ in 0..12 {
        let shown = at_once(&service, "intensity.show", &track);
        assert_eq!(shown["audio"], "unchecked", "{shown}");
        // As last recorded (showing records nothing, so the Fact carries
        // no stale mark): what the disk would say is simply not known.
        assert_eq!(shown["intensity"]["fact_id"], fact);
    }
    let status = at_once(&service, "stems.status", &track);
    assert_eq!(status["audio"], "unchecked", "{status}");
    assert_eq!(status["unavailable"], Value::Null);
    std::fs::remove_file(block.join("looks")).unwrap();
    service.stop();
}
