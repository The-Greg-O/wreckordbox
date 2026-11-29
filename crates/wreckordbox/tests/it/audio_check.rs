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
        "version = 1\ntracks = 2\n[intensity]\nversion = 3\nshape = [{ at = 0, intensity = 0.1 }, { at = 1, intensity = 0.9 }]\n",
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

fn standing(sandbox: &Sandbox, track: &str) -> Value {
    promptly(
        sandbox,
        &[
            "--json",
            "facts",
            "standing",
            track,
            "intensity",
            "--wait-ms",
            "200",
        ],
    )
}

/// Replaces the audio file with other audio of the same length in bytes,
/// last modified half a minute ago.
fn replace_audio(sandbox: &Sandbox, name: &str, samples: &[f32]) {
    write_audio(&audio_path(sandbox, name), samples);
    std::fs::OpenOptions::new()
        .write(true)
        .open(audio_path(sandbox, name))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(30))
        .unwrap();
}

#[test]
fn a_standing_measurement_is_never_said_to_be_current_before_its_audio_was_compared() {
    let sandbox = Sandbox::new();
    let track = import(&sandbox, "Stands.wav", &quiet_sparse(6.0));
    start_service(&sandbox);
    let fact = measure(&sandbox, &track);
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();

    // The measuring left its evidence: compared, with no read.
    block(&sandbox, "reads");
    let stands = standing(&sandbox, &track);
    assert_eq!(stands["audio"], "checked", "{stands}");
    assert_eq!(stands["standing"]["id"], fact);
    assert_eq!(stands["audio_note"], Value::Null);
    assert!(!reached(&sandbox, "reads"));

    // The audio is replaced, and the read that would tell is not done: the
    // Measurement is still the one standing, and the answer says that it
    // was not compared. An assistant is not told it is current.
    replace_audio(&sandbox, "Stands.wav", &loud_busy(6.0));
    let stands = standing(&sandbox, &track);
    assert_eq!(stands["audio"], "unchecked", "{stands}");
    assert!(
        stands["audio_note"]
            .as_str()
            .unwrap()
            .contains("background"),
        "{stands}"
    );
    assert_eq!(stands["standing"]["id"], fact);
    assert_eq!(stands["standing"]["stale"], false);
    assert_eq!(stands["stale"], json!([]));
    // In words too.
    let begun = Instant::now();
    let told = sandbox.cli(&["facts", "standing", &track, "intensity", "--wait-ms", "200"]);
    assert!(told.status.success(), "{}", told.stderr);
    assert!(begun.elapsed() < PROMPT);
    assert!(
        told.stdout.contains("Not checked against the audio yet"),
        "{}",
        told.stdout
    );
    // The service's own command takes the wait as well (an assistant's
    // `read_standing_fact` passes it through).
    let asked: Value = watcher
        .call(
            "facts.standing",
            json!({ "id": track, "kind": "intensity", "wait_ms": 0 }),
        )
        .unwrap();
    assert_eq!(asked["audio"], "unchecked", "{asked}");

    // Once read, it no longer stands: stale, and said to be compared.
    unblock(&sandbox, "reads");
    until_checked(&mut watcher, &track);
    let stands = standing(&sandbox, &track);
    assert_eq!(stands["audio"], "checked", "{stands}");
    assert_eq!(stands["standing"], Value::Null);
    assert_eq!(stands["stale"][0]["id"], fact);
    let told = sandbox.cli(&["facts", "standing", &track, "intensity"]);
    assert!(!told.stdout.contains("Not checked"), "{}", told.stdout);
}

/// A 16-bit stereo 44.1 kHz WAV of `frames` frames, every sample `value`,
/// last modified a minute ago: what the separation engine's stand-in takes.
fn write_stereo(path: &Path, frames: u32, value: i16, age: Duration) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let data_len = frames * 4;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&44_100_u32.to_le_bytes());
    out.extend_from_slice(&(44_100_u32 * 4).to_le_bytes());
    out.extend_from_slice(&4_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for _ in 0..frames * 2 {
        out.extend_from_slice(&value.to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - age)
        .unwrap();
}

fn stems_status(client: &mut Client, track: &str) -> Value {
    let begun = Instant::now();
    let status: Value = client
        .call("stems.status", json!({ "id": track, "wait_ms": 200 }))
        .unwrap();
    assert!(begun.elapsed() < PROMPT, "stems.status waited on the disk");
    status
}

#[test]
fn stems_of_a_track_are_current_with_no_read_unchecked_when_its_audio_is_replaced_and_then_stale() {
    let sandbox = Sandbox::new();
    let path = audio_path(&sandbox, "Split.wav");
    write_stereo(&path, 8_820, 0, Duration::from_secs(60));
    let mut track = String::new();
    sandbox.edit(|writer| track = writer.import_file(&path).unwrap());
    start_service(&sandbox);
    let separated = ok(&sandbox, &["--json", "stems", "separate", &track]);
    let fact = separated["stems"]["fact_id"].clone();
    assert!(fact.is_number(), "{separated}");
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();

    // The separation left its evidence: the Stems are told current with
    // no read of the audio.
    block(&sandbox, "reads");
    let status = stems_status(&mut watcher, &track);
    assert_eq!(status["state"], "current", "{status}");
    assert_eq!(status["audio"], "checked");
    assert_eq!(status["fact_id"], fact);
    assert!(status["made_at"].is_number());
    assert!(!reached(&sandbox, "reads"));

    // The audio is replaced. Until it has been read the Stems are as last
    // recorded, and said not to be compared: not stale, not gone.
    write_stereo(&path, 8_820, 900, Duration::from_secs(30));
    let status = stems_status(&mut watcher, &track);
    assert_eq!(status["audio"], "unchecked", "{status}");
    assert_eq!(status["state"], "current");
    assert_eq!(status["fact_id"], fact);
    assert_eq!(status["unavailable"], Value::Null);

    // Read: they are Stems of audio the track no longer has.
    unblock(&sandbox, "reads");
    until_checked(&mut watcher, &track);
    let status = stems_status(&mut watcher, &track);
    assert_eq!(status["audio"], "checked", "{status}");
    assert_eq!(status["state"], "stale");
    assert_eq!(status["fact_id"], fact);
}

fn evidence_file(sandbox: &Sandbox) -> PathBuf {
    sandbox.state_dir().join("audio-evidence.jsonl")
}

/// A service started on `evidence` as its evidence file must not take the
/// track's audio for compared on its strength: with reads stopped, the
/// Intensity is unchecked. Then the disk answers, and the evidence is
/// gathered again in a file every line of which can be read.
fn vouches_for_nothing(sandbox: &Sandbox, track: &str, evidence: &str, what: &str) {
    stop_service(sandbox);
    std::fs::write(evidence_file(sandbox), evidence).unwrap();
    block(sandbox, "reads");
    start_service(sandbox);
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();
    let shown = show_as_the_window(sandbox, track);
    assert_eq!(shown["audio"], "unchecked", "{what}: {shown}");
    assert_eq!(shown["intensity"]["stale"], false, "{what}: {shown}");
    unblock(sandbox, "reads");
    until_checked(&mut watcher, track);
    let shown = show_as_the_window(sandbox, track);
    assert_eq!(shown["audio"], "checked", "{what}: {shown}");
    let rebuilt = std::fs::read_to_string(evidence_file(sandbox)).unwrap();
    assert!(rebuilt.ends_with('\n'), "{what}: {rebuilt:?}");
    for line in rebuilt.lines() {
        let line: Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("{what}: rebuilt line {line:?}: {e}"));
        assert!(line["library"].is_string(), "{what}: {line}");
    }
    let _ = std::fs::remove_file(block_dir(sandbox).join("reads.reached"));
}

#[test]
fn an_evidence_file_that_is_damaged_cut_short_or_of_another_library_vouches_for_nothing() {
    let sandbox = Sandbox::new();
    let track = import(&sandbox, "Kept.wav", &quiet_sparse(5.0));
    let other = import(&sandbox, "Also.wav", &loud_busy(5.0));
    start_service(&sandbox);
    measure(&sandbox, &track);
    measure(&sandbox, &other);
    stop_service(&sandbox);
    let good = std::fs::read_to_string(evidence_file(&sandbox)).unwrap();
    let lines: Vec<&str> = good.lines().collect();
    assert_eq!(lines.len(), 2, "one line a measured track: {good}");
    let of_track = lines
        .iter()
        .find(|line| line.contains("Kept.wav"))
        .unwrap()
        .to_string();
    let first: Value = serde_json::from_str(&of_track).unwrap();

    // As it was left, it is used: this is what the cases below take away.
    block(&sandbox, "reads");
    start_service(&sandbox);
    assert_eq!(show_as_the_window(&sandbox, &track)["audio"], "checked");
    assert!(!reached(&sandbox, "reads"));

    // A whole, true line for the track, beside a line that is damaged.
    vouches_for_nothing(
        &sandbox,
        &track,
        &format!("{of_track}\n{{\"library\": 12, not json\n"),
        "a damaged line",
    );
    // Cut short in the middle of its last line (a crash while writing).
    let cut = &lines[1][..lines[1].len() / 2];
    vouches_for_nothing(
        &sandbox,
        &track,
        &format!("{}\n{cut}", lines[0]),
        "cut short",
    );
    // Cut at the end of the whole line: no line end.
    vouches_for_nothing(&sandbox, &track, &of_track, "no line end");
    // The same line, of another Library.
    let mut foreign = first.clone();
    foreign["library"] = json!("0123456789abcdef");
    vouches_for_nothing(
        &sandbox,
        &track,
        &format!("{foreign}\n"),
        "another Library's",
    );
    // A line of the format before lines named their Library.
    let mut old = first.clone();
    old.as_object_mut().unwrap().remove("library");
    vouches_for_nothing(&sandbox, &track, &format!("{old}\n"), "an earlier format");
    // Not text at all.
    stop_service(&sandbox);
    std::fs::write(evidence_file(&sandbox), [0xff_u8, 0xfe, 0x00, 0x0a]).unwrap();
    block(&sandbox, "reads");
    start_service(&sandbox);
    assert_eq!(show_as_the_window(&sandbox, &track)["audio"], "unchecked");
    unblock(&sandbox, "reads");
}

/// Makes `folder` stand in for a Stick (locked, as a Stick is by default).
fn a_stick(folder: &Path) {
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(
        folder.join(wreckordbox_stick_protection::STAND_IN_MARKER),
        b"",
    )
    .unwrap();
}

/// No `audio_checked` for `wait`: nothing was read in the background.
fn nothing_is_told(watcher: &mut Client, wait: Duration) {
    let until = Instant::now() + wait;
    while Instant::now() < until {
        if let Some(event) = watcher.next_event(Duration::from_millis(200)).unwrap() {
            assert_ne!(event.event, "audio_checked", "{:?}", event.data);
        }
    }
}

/// For a Library hosted on a Stick (`stick` is its folder or its
/// Sidecar's): asking keeps no evidence file and starts no read that
/// outlives the command; a command that waits is still answered in full.
fn hosted_on_a_stick_asking_notes_nothing_and_reads_only_within_the_command(
    stick: impl FnOnce(&Sandbox) -> PathBuf,
) {
    let sandbox = Sandbox::new();
    let track = import(&sandbox, "Carried.wav", &quiet_sparse(5.0));
    start_service(&sandbox);
    let fact = measure(&sandbox, &track);
    stop_service(&sandbox);
    // As measured on the DJ's computer and carried over: no evidence here.
    std::fs::remove_file(evidence_file(&sandbox)).unwrap();
    let stick = stick(&sandbox);
    a_stick(&stick);
    start_service(&sandbox);
    // Unlocked by the DJ, by name: the state in which a write could go
    // through if anything here tried one.
    let name = stick.file_name().unwrap().to_str().unwrap().to_owned();
    let unlocked = sandbox.cli(&["stick", "unlock", stick.to_str().unwrap(), "--name", &name]);
    assert!(unlocked.status.success(), "{}", unlocked.stderr);
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();

    // A command that will not wait is told so, and no read is left behind
    // it: none is told, and the next such question has no more to say.
    let asks = |command: &str, args: Value| -> Value {
        let begun = Instant::now();
        let answer: Value = sandbox.client().call(command, args).unwrap();
        assert!(begun.elapsed() < PROMPT, "{command}");
        answer
    };
    for _ in 0..2 {
        let shown = asks("intensity.show", json!({ "id": track, "wait_ms": 0 }));
        assert_eq!(shown["audio"], "unchecked", "{shown}");
        assert!(
            !shown["audio_note"].as_str().unwrap().contains("background"),
            "{shown}"
        );
        assert_eq!(shown["intensity"]["fact_id"], fact);
        let status = asks("stems.status", json!({ "id": track, "wait_ms": 0 }));
        assert_eq!(status["audio"], "unchecked", "{status}");
        let stands = asks(
            "facts.standing",
            json!({ "id": track, "kind": "intensity", "wait_ms": 0 }),
        );
        assert_eq!(stands["audio"], "unchecked", "{stands}");
        nothing_is_told(&mut watcher, Duration::from_millis(1_500));
    }

    // A command that waits reads within itself, and is answered in full.
    let shown = ok(&sandbox, &["--json", "intensity", "show", &track]);
    assert_eq!(shown["audio"], "checked", "{shown}");
    assert_eq!(shown["intensity"]["fact_id"], fact);
    assert_eq!(shown["intensity"]["stale"], false);
    // Remembered for this run of the service: no read the next time.
    block(&sandbox, "reads");
    let shown = asks("intensity.show", json!({ "id": track, "wait_ms": 0 }));
    assert_eq!(shown["audio"], "checked", "{shown}");
    let status = asks("stems.status", json!({ "id": track }));
    assert_eq!(status["audio"], "checked", "{status}");
    ok(
        &sandbox,
        &["--json", "facts", "show", &track, "--check-audio"],
    );
    ok(&sandbox, &["--json", "stems", "show", &track]);
    assert!(!reached(&sandbox, "reads"));
    nothing_is_told(&mut watcher, Duration::from_millis(300));

    // And nothing of it was noted on this computer, by this service or as
    // it stopped.
    stop_service(&sandbox);
    assert!(
        !evidence_file(&sandbox).exists(),
        "no evidence file for a Library hosted on a Stick"
    );
}

#[test]
fn a_library_with_its_sidecar_on_a_stick_keeps_no_evidence_and_leaves_no_read_behind() {
    hosted_on_a_stick_asking_notes_nothing_and_reads_only_within_the_command(|sandbox| {
        sandbox.sidecar_dir()
    });
}

#[test]
fn a_library_on_a_stick_keeps_no_evidence_and_leaves_no_read_behind() {
    hosted_on_a_stick_asking_notes_nothing_and_reads_only_within_the_command(|sandbox| {
        sandbox.master_db().parent().unwrap().to_path_buf()
    });
}

#[test]
fn an_audio_file_on_a_stick_is_read_within_the_command_and_never_noted() {
    let sandbox = Sandbox::new();
    // The Library is on this computer; this one track's audio is on a Stick.
    let stick = sandbox.path().join("audio").join("STICK");
    a_stick(&stick);
    let track = import(&sandbox, "STICK/OnIt.wav", &quiet_sparse(5.0));
    let local = import(&sandbox, "Here.wav", &loud_busy(5.0));
    start_service(&sandbox);
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();

    // Nothing is read behind a command that will not wait.
    for _ in 0..2 {
        let shown: Value = watcher
            .call("intensity.show", json!({ "id": track, "wait_ms": 0 }))
            .unwrap();
        assert_eq!(shown["audio"], "unchecked", "{shown}");
        nothing_is_told(&mut watcher, Duration::from_millis(1_500));
    }
    // One that waits is answered.
    let shown = ok(&sandbox, &["--json", "intensity", "show", &track]);
    assert_eq!(shown["audio"], "checked", "{shown}");
    // A track on this computer is noted as ever; the one on the Stick not.
    let shown = ok(&sandbox, &["--json", "intensity", "show", &local]);
    assert_eq!(shown["audio"], "checked", "{shown}");
    stop_service(&sandbox);
    let noted = std::fs::read_to_string(evidence_file(&sandbox)).unwrap();
    assert!(noted.contains("Here.wav"), "{noted}");
    assert!(!noted.contains("OnIt.wav"), "{noted}");
}

#[cfg(unix)]
#[test]
fn the_evidence_file_is_for_its_owner_alone() {
    use std::os::unix::fs::PermissionsExt as _;
    let sandbox = Sandbox::new();
    let track = import(&sandbox, "Mine.wav", &quiet_sparse(5.0));
    start_service(&sandbox);
    measure(&sandbox, &track);
    let mode = std::fs::metadata(evidence_file(&sandbox))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o077, 0, "{mode:o}");
}
