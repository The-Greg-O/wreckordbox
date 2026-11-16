//! Showing never waits on the audio disk (wbx-2ce): the real binary against
//! a service on a fixture Library whose audio "disk" a test can stop from
//! answering, with a second client asking other things meanwhile.
//!
//! The disk is stopped through the service's test block
//! (`WRECKORDBOX_TEST_AUDIO_BLOCK`, honoured only with `RBXPORT_TEST=1`): a
//! file `reads` in that folder parks every fingerprint read before it opens
//! the audio, as a mount that is very slow does; a file `looks` parks every
//! look at an audio file's size and time, as a mount that does not answer
//! at all does. Each says it was reached with a `.reached` file.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use crate::common;
use crate::intensity::signals::{loud_busy, quiet_sparse, RATE};

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use common::Sandbox;
use serde_json::{json, Value};
use wreckordbox_service::Client;

/// Longer than any answer that does not wait on the disk takes here, and
/// far shorter than the two minutes a parked read or look is held.
const PROMPT: Duration = Duration::from_secs(10);

/// Writes `samples` as a 16-bit mono WAV, last modified a minute ago: as a
/// file that has been in the DJ's music folder for a while. (Evidence of a
/// file written this second is not kept; see `audio_check`.)
fn write_audio(path: &Path, samples: &[f32]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let data_len = u32::try_from(samples.len() * 2).unwrap();
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32_767.0) as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(60))
        .unwrap();
}

fn audio_path(sandbox: &Sandbox, name: &str) -> PathBuf {
    sandbox.path().join("audio").join(name)
}

fn import(sandbox: &Sandbox, name: &str, samples: &[f32]) -> String {
    let path = audio_path(sandbox, name);
    write_audio(&path, samples);
    let mut id = String::new();
    sandbox.edit(|writer| id = writer.import_file(&path).unwrap());
    id
}

/// The folder whose files stop the audio disk from answering.
fn block_dir(sandbox: &Sandbox) -> PathBuf {
    let dir = sandbox.path().join("audio-block");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Starts the service with the audio block armed (nothing blocked yet).
fn start_service(sandbox: &Sandbox) {
    let started = sandbox.run(
        sandbox
            .command()
            .env("WRECKORDBOX_TEST_AUDIO_BLOCK", block_dir(sandbox))
            .args(["--json", "status"]),
    );
    assert!(started.status.success(), "{}", started.stderr);
}

fn stop_service(sandbox: &Sandbox) {
    if let Ok(mut client) = Client::connect(&sandbox.config().socket_path(sandbox.location())) {
        let pid = client.status().unwrap().pid;
        let _ = client.stop();
        let gone = Instant::now() + Duration::from_secs(10);
        while common::alive(u64::from(pid)) && Instant::now() < gone {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn block(sandbox: &Sandbox, what: &str) {
    std::fs::write(block_dir(sandbox).join(what), b"").unwrap();
}

fn unblock(sandbox: &Sandbox, what: &str) {
    std::fs::remove_file(block_dir(sandbox).join(what)).unwrap();
}

/// Whether anything got as far as the blocked `what`.
fn reached(sandbox: &Sandbox, what: &str) -> bool {
    block_dir(sandbox).join(format!("{what}.reached")).exists()
}

fn ok(sandbox: &Sandbox, args: &[&str]) -> Value {
    let run = sandbox.cli(args);
    assert!(run.status.success(), "{args:?}: {}", run.stderr);
    run.json()
}

/// A command's answer, which must come while the disk is still stopped.
fn promptly(sandbox: &Sandbox, args: &[&str]) -> Value {
    let begun = Instant::now();
    let answer = ok(sandbox, args);
    assert!(
        begun.elapsed() < PROMPT,
        "{args:?} took {:?} with the audio disk not answering",
        begun.elapsed()
    );
    answer
}

fn measure(sandbox: &Sandbox, track: &str) -> Value {
    let measured = ok(sandbox, &["--json", "intensity", "measure", track]);
    assert_eq!(measured["tracks"][0]["status"], "measured", "{measured}");
    measured["tracks"][0]["fact_id"].clone()
}

/// What the window asks for each track of a Set plan it opens: answered
/// within a fraction of a second whatever the disk does.
fn show_as_the_window(sandbox: &Sandbox, track: &str) -> Value {
    promptly(
        sandbox,
        &["--json", "intensity", "show", track, "--wait-ms", "200"],
    )
}

fn until_checked(watcher: &mut Client, track: &str) {
    let until = Instant::now() + Duration::from_secs(30);
    while Instant::now() < until {
        if let Some(event) = watcher.next_event(Duration::from_secs(1)).unwrap() {
            if event.event == "audio_checked" && event.data["track_id"] == track {
                return;
            }
        }
    }
    panic!("the background read of track {track} was never told");
}

#[test]
fn a_measured_track_is_shown_with_no_read_of_its_audio_by_this_service_and_the_next() {
    let sandbox = Sandbox::new();
    let track = import(&sandbox, "Kept.wav", &quiet_sparse(5.0));
    start_service(&sandbox);
    let fact = measure(&sandbox, &track);

    // From here a read of any audio file would park for two minutes.
    block(&sandbox, "reads");
    let shown = promptly(&sandbox, &["--json", "intensity", "show", &track]);
    assert_eq!(shown["intensity"]["fact_id"], fact, "{shown}");
    assert_eq!(shown["intensity"]["stale"], false);
    assert_eq!(shown["audio"], "checked");
    assert_eq!(shown["previous"], json!([]));

    // A later service knows it too: the evidence is kept beside the state.
    stop_service(&sandbox);
    start_service(&sandbox);
    let shown = promptly(&sandbox, &["--json", "intensity", "show", &track]);
    assert_eq!(shown["intensity"]["fact_id"], fact, "{shown}");
    assert_eq!(shown["audio"], "checked");

    // So does a Set plan built from it, and `facts show --check-audio`.
    let other = import_while_stopped(&sandbox, "Other.wav", &loud_busy(5.0));
    let recipe = sandbox.path().join("rise.toml");
    std::fs::write(
        &recipe,
        "version = 1\ntracks = 2\n[intensity]\nshape = [{ at = 0, intensity = 0.1 }, { at = 1, intensity = 0.9 }]\n",
    )
    .unwrap();
    let built = promptly(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "build",
            recipe.to_str().unwrap(),
            &track,
            &other,
        ],
    );
    assert_eq!(built["built"], true, "{built}");
    let facts = promptly(
        &sandbox,
        &["--json", "facts", "show", &track, "--check-audio"],
    );
    assert_eq!(facts["facts"][0]["id"], fact, "{facts}");

    assert!(
        !reached(&sandbox, "reads"),
        "no command here may have read an audio file"
    );
}

/// Imports and measures a second track with the block lifted and a fresh
/// service, then puts the block back.
fn import_while_stopped(sandbox: &Sandbox, name: &str, samples: &[f32]) -> String {
    stop_service(sandbox);
    unblock(sandbox, "reads");
    let track = import(sandbox, name, samples);
    start_service(sandbox);
    measure(sandbox, &track);
    block(sandbox, "reads");
    track
}

#[test]
fn a_track_never_read_by_this_build_is_shown_unchecked_at_once_and_checked_when_its_read_is_done() {
    let sandbox = Sandbox::new();
    let track = import(&sandbox, "Old.wav", &quiet_sparse(5.0));
    start_service(&sandbox);
    let fact = measure(&sandbox, &track);
    // As a Measurement made before evidence was kept: none of this file.
    stop_service(&sandbox);
    std::fs::remove_file(sandbox.state_dir().join("audio-evidence.jsonl")).unwrap();
    start_service(&sandbox);
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();

    block(&sandbox, "reads");
    let shown = show_as_the_window(&sandbox, &track);
    assert_eq!(shown["audio"], "unchecked", "{shown}");
    assert!(
        shown["audio_note"].as_str().unwrap().contains("background"),
        "{shown}"
    );
    // Shown as last recorded: not confirmed, and not called stale.
    assert_eq!(shown["intensity"]["fact_id"], fact);
    assert_eq!(shown["intensity"]["stale"], false);
    assert_eq!(shown["previous"], json!([]));

    // The read is parked in the background, and holds nobody: the same
    // question again, and other clients' commands, are answered meanwhile.
    let parked = Instant::now() + Duration::from_secs(10);
    while !reached(&sandbox, "reads") && Instant::now() < parked {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(reached(&sandbox, "reads"), "the background read began");
    assert_eq!(show_as_the_window(&sandbox, &track)["audio"], "unchecked");
    let listed = promptly(&sandbox, &["--json", "tracks", "list"]);
    assert!(listed["total"].as_u64().unwrap() > 0, "{listed}");
    promptly(&sandbox, &["--json", "intake", "count"]);
    let status: Value = watcher
        .call("stems.status", json!({ "id": track, "wait_ms": 200 }))
        .unwrap();
    assert_eq!(status["audio"], "unchecked", "{status}");
    assert_eq!(status["unavailable"], Value::Null);

    // The disk answers: the result is told, and the next question has it.
    unblock(&sandbox, "reads");
    until_checked(&mut watcher, &track);
    let shown = show_as_the_window(&sandbox, &track);
    assert_eq!(shown["audio"], "checked", "{shown}");
    assert_eq!(shown["intensity"]["fact_id"], fact);
    assert_eq!(shown["intensity"]["stale"], false);
}

#[test]
fn audio_that_really_changed_is_unchecked_until_it_is_read_and_stale_from_then_on() {
    let sandbox = Sandbox::new();
    let track = import(&sandbox, "Swap.wav", &quiet_sparse(6.0));
    start_service(&sandbox);
    let fact = measure(&sandbox, &track);
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();

    // The DJ replaces the file with other audio of the same length.
    block(&sandbox, "reads");
    write_audio(&audio_path(&sandbox, "Swap.wav"), &loud_busy(6.0));
    std::fs::OpenOptions::new()
        .write(true)
        .open(audio_path(&sandbox, "Swap.wav"))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(30))
        .unwrap();

    // The size and time no longer vouch for it, and the read has not been
    // made: unchecked, which is not stale.
    let shown = show_as_the_window(&sandbox, &track);
    assert_eq!(shown["audio"], "unchecked", "{shown}");
    assert_eq!(shown["intensity"]["fact_id"], fact);
    assert_eq!(shown["intensity"]["stale"], false);

    // Once it has been read, the plan shows the Measurement as stale.
    unblock(&sandbox, "reads");
    until_checked(&mut watcher, &track);
    let shown = show_as_the_window(&sandbox, &track);
    assert_eq!(shown["audio"], "checked", "{shown}");
    assert_eq!(shown["intensity"], Value::Null);
    assert_eq!(shown["previous"][0]["fact_id"], fact);
    assert_eq!(shown["previous"][0]["stale"], true);

    // And with no read at all from then on, by this service or the next.
    block(&sandbox, "reads");
    std::fs::remove_file(block_dir(&sandbox).join("reads.reached")).unwrap();
    stop_service(&sandbox);
    start_service(&sandbox);
    let shown = promptly(&sandbox, &["--json", "intensity", "show", &track]);
    assert_eq!(shown["intensity"], Value::Null, "{shown}");
    assert_eq!(shown["previous"][0]["stale"], true);
    assert!(!reached(&sandbox, "reads"));
}

#[test]
fn a_disk_that_does_not_answer_at_all_makes_nothing_stale_or_missing_and_holds_nobody() {
    let sandbox = Sandbox::new();
    let track = import(&sandbox, "Far.wav", &quiet_sparse(5.0));
    let unmeasured = import(&sandbox, "Farther.wav", &loud_busy(5.0));
    start_service(&sandbox);
    let fact = measure(&sandbox, &track);

    // Not even the file's size and time can be had.
    block(&sandbox, "looks");
    let begun = Instant::now();
    for _ in 0..8 {
        let shown = show_as_the_window(&sandbox, &track);
        assert_eq!(shown["audio"], "unchecked", "{shown}");
        assert!(
            shown["audio_note"]
                .as_str()
                .unwrap()
                .contains("not answering"),
            "{shown}"
        );
        assert_eq!(shown["intensity"]["fact_id"], fact);
        assert_eq!(shown["intensity"]["stale"], false);
        assert_eq!(shown["previous"], json!([]));
    }
    assert!(
        begun.elapsed() < PROMPT,
        "eight tracks of a plan took {:?} on a disk that does not answer",
        begun.elapsed()
    );
    // A track with nothing measured says so, as ever.
    let none = show_as_the_window(&sandbox, &unmeasured);
    assert_eq!(none["intensity"], Value::Null);
    assert_eq!(none["audio"], "unchecked");

    // Everything else is answered meanwhile.
    let listed = promptly(&sandbox, &["--json", "tracks", "list"]);
    assert!(listed["total"].as_u64().unwrap() > 0, "{listed}");
    promptly(&sandbox, &["--json", "intake", "count"]);
    let mut client = sandbox.client();
    let status: Value = client
        .call("stems.status", json!({ "id": track, "wait_ms": 200 }))
        .unwrap();
    assert_eq!(status["state"], "none", "{status}");
    assert_eq!(status["audio"], "unchecked");
    assert_eq!(status["unavailable"], Value::Null);

    // The disk comes back: the same question is answered from the file.
    unblock(&sandbox, "looks");
    let shown = ok(&sandbox, &["--json", "intensity", "show", &track]);
    assert_eq!(shown["audio"], "checked", "{shown}");
    assert_eq!(shown["intensity"]["fact_id"], fact);
}

#[test]
fn a_file_that_is_not_there_is_missing_not_unchecked() {
    let sandbox = Sandbox::new();
    let track = import(&sandbox, "Gone.wav", &quiet_sparse(5.0));
    start_service(&sandbox);
    let fact = measure(&sandbox, &track);
    std::fs::remove_file(audio_path(&sandbox, "Gone.wav")).unwrap();

    let shown = show_as_the_window(&sandbox, &track);
    assert_eq!(shown["audio"], "missing", "{shown}");
    assert_eq!(shown["intensity"], Value::Null);
    assert_eq!(shown["previous"][0]["fact_id"], fact);
    // Not stale either: nothing says the audio changed.
    assert_eq!(shown["previous"][0]["stale"], false);
}
