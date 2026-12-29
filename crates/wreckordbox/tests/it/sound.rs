//! `wreckordbox sound`: measuring how tracks sound and reading similarity,
//! from audio generated here. The real binary against a service on a
//! fixture Library, measuring with the tiny stand-in model (no weights;
//! `scripts/sound/make_test_model.py`), so no model is fetched.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use crate::common;
#[path = "../../../wreckordbox-sound/tests/common/mod.rs"]
mod signals;

use std::path::{Path, PathBuf};

use common::{Run, Sandbox};
use rbl_db::write::TrackField;
use serde_json::{json, Value};

const RATE: u32 = 44_100;
const TINY_MODEL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../wreckordbox-sound-model/tests/fixtures/tiny-sound-model.onnx"
);
const TINY_NAME: &str = "wreckordbox-sound/tiny-test";

fn audio_path(sandbox: &Sandbox, name: &str) -> PathBuf {
    sandbox.path().join("audio").join(name)
}

/// What a test track is.
struct Track<'a> {
    file: &'a str,
    title: &'a str,
    artist: &'a str,
    key: &'a str,
    bpm: f64,
    samples: Vec<f32>,
}

/// Adds a track with this audio to the Library, as rekordbox imports one,
/// and answers its identifier. Before any service starts.
fn import(sandbox: &Sandbox, track: &Track) -> String {
    let path = audio_path(sandbox, track.file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    signals::write_wav(&path, RATE, 2, &track.samples);
    let mut id = String::new();
    sandbox.edit(|writer| {
        id = writer.import_file(&path).unwrap();
        writer
            .set_field(&id, TrackField::Title, track.title)
            .unwrap();
        writer
            .set_field(&id, TrackField::Artist, track.artist)
            .unwrap();
        if !track.key.is_empty() {
            writer.ensure_detected_key(track.key).unwrap();
            writer.set_field(&id, TrackField::Key, track.key).unwrap();
        }
        let changed = writer
            .library()
            .connection()
            .execute(
                "UPDATE djmdContent SET BPM = ?1 WHERE ID = ?2",
                ((track.bpm * 100.0).round() as i64, id.as_str()),
            )
            .unwrap();
        assert_eq!(changed, 1);
    });
    id
}

fn bass(hertz: f64, seconds: f64) -> Vec<f32> {
    signals::tone(hertz, RATE, seconds)
}

fn hiss(seconds: f64) -> Vec<f32> {
    signals::hiss(RATE, seconds)
}

/// Four tracks: two that sound alike (low tones), one that does not (a
/// hiss), and one that is a low tone and then a hiss.
fn four_tracks(sandbox: &Sandbox) -> [String; 4] {
    [
        import(
            sandbox,
            &Track {
                file: "low.wav",
                title: "Low Tide",
                artist: "Ada Vale",
                key: "8A",
                bpm: 124.0,
                samples: bass(80.0, 25.0),
            },
        ),
        import(
            sandbox,
            &Track {
                file: "lower.wav",
                title: "Under Tow",
                artist: "Ada Vale & Mo Reed",
                key: "9A",
                bpm: 126.0,
                samples: bass(90.0, 31.0),
            },
        ),
        import(
            sandbox,
            &Track {
                file: "hiss.wav",
                title: "Salt Spray",
                artist: "Mo Reed",
                key: "3B",
                bpm: 140.0,
                samples: hiss(22.0),
            },
        ),
        import(
            sandbox,
            &Track {
                file: "both.wav",
                title: "Sea Change",
                artist: "Ines Okoro",
                key: "8B",
                bpm: 123.0,
                samples: [bass(85.0, 10.0), hiss(10.0)].concat(),
            },
        ),
    ]
}

/// The CLI with the tiny model named as the model file to use.
fn sound(sandbox: &Sandbox, args: &[&str]) -> Run {
    sandbox.run(
        sandbox
            .command()
            .env("WRECKORDBOX_SOUND_MODEL", TINY_MODEL)
            .args(args),
    )
}

fn ok(sandbox: &Sandbox, args: &[&str]) -> Value {
    let run = sound(sandbox, args);
    assert!(run.status.success(), "{args:?}: {}", run.stderr);
    run.json()
}

fn measure_all(sandbox: &Sandbox) -> Value {
    ok(sandbox, &["--json", "sound", "measure"])
}

fn ids_of(results: &Value) -> Vec<String> {
    results
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn measure_with_no_track_named_measures_every_track_once_in_one_run() {
    let sandbox = Sandbox::empty();
    let [low, lower, salt, both] = four_tracks(&sandbox);
    let library_before = std::fs::read(sandbox.master_db()).unwrap();

    let run = sound(&sandbox, &["sound", "measure"]);
    assert!(run.status.success(), "{}", run.stderr);
    // Progress goes to standard error, a line a track.
    for (at, id) in [&low, &lower, &salt, &both].iter().enumerate() {
        assert!(
            run.stderr
                .contains(&format!("[{}/4] measured: {id} ", at + 1)),
            "{}",
            run.stderr
        );
    }
    assert!(
        run.stdout
            .contains("Measured the Sound profile of 4 tracks, of 4."),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains(TINY_NAME), "{}", run.stdout);

    // Every track has one, in one Run, by the tool, tied to its audio.
    let listed = ok(&sandbox, &["--json", "sound", "list"]);
    assert_eq!(listed["total"], 4);
    assert_eq!(listed["measured"], 4);
    assert_eq!(listed["unmeasured"], 0);
    let shown = ok(&sandbox, &["--json", "sound", "show", &low]);
    let profile = &shown["sound_profile"];
    assert_eq!(profile["model"], TINY_NAME);
    assert_eq!(profile["method_version"], 1);
    assert_eq!(profile["window_seconds"], 10.0);
    // 25 seconds: two windows and a tail of five that is a window too.
    assert_eq!(profile["windows"], 3);
    assert_eq!(profile["dimensions"], 64);
    assert_eq!(
        profile["source"],
        json!({"kind": "tool", "name": "wreckordbox-sound"})
    );
    assert!(profile["fingerprint"].as_str().unwrap().starts_with("a2:"));
    assert_eq!(shown["audio"], "checked");
    assert_eq!(shown["needs_remeasure"], false);
    assert!(
        profile.get("profile").is_none(),
        "the vectors are only answered when asked for"
    );
    let runs: Vec<i64> = [&low, &lower, &salt, &both]
        .iter()
        .map(|id| {
            ok(&sandbox, &["--json", "sound", "show", id])["sound_profile"]["run"]
                .as_i64()
                .unwrap()
        })
        .collect();
    assert!(runs.windows(2).all(|pair| pair[0] == pair[1]), "{runs:?}");

    // The vectors, when asked for, are text: 32-bit floats in base64.
    let full = ok(&sandbox, &["--json", "sound", "show", &low, "--vectors"]);
    let stored = &full["sound_profile"]["profile"];
    assert_eq!(stored["encoding"], "f32le-base64");
    assert_eq!(stored["windows"]["start_seconds"], json!([0.0, 10.0, 20.0]));
    // 3 windows of 64 floats: 768 bytes, 1024 characters.
    assert_eq!(stored["windows"]["vectors"].as_str().unwrap().len(), 1024);

    // Again: every track is looked at, nothing is decoded or recorded, no Run.
    let again = sound(&sandbox, &["sound", "measure"]);
    assert!(again.status.success(), "{}", again.stderr);
    assert_eq!(
        again.stderr, "",
        "a track left as it is gets no progress line"
    );
    assert_eq!(
        common::without_run(&again.stdout).trim(),
        "All 4 tracks already have a current Sound profile; nothing was measured."
    );
    let again = measure_all(&sandbox);
    assert_eq!(again["total"], 4);
    assert_eq!(again["current"], 4);
    assert_eq!(again["run"], Value::Null);
    let named = ok(&sandbox, &["--json", "sound", "measure", &low, &salt]);
    assert_eq!(named["current"], 2);
    assert_eq!(named["measured"], 0);
    assert_eq!(named["run"], Value::Null);
    assert_eq!(named["tracks"][0]["fact_id"], profile["fact_id"]);

    // The Library was only read.
    assert_eq!(std::fs::read(sandbox.master_db()).unwrap(), library_before);
}

#[test]
fn similar_ranks_every_other_track_and_shows_how_far_each_is() {
    let sandbox = Sandbox::empty();
    let [low, lower, salt, both] = four_tracks(&sandbox);
    measure_all(&sandbox);

    let found = ok(&sandbox, &["--json", "sound", "similar", &low]);
    assert_eq!(found["track"]["id"], low.as_str());
    assert_eq!(found["model"], TINY_NAME);
    assert_eq!(found["compared"], 3);
    assert_eq!(found["filtered_out"], 0);
    let results = &found["results"];
    // Nothing is left out by default: all three, the low tone first, the
    // hiss last.
    assert_eq!(ids_of(results), [lower.clone(), both.clone(), salt.clone()]);
    let first = &results[0];
    assert!(first["similarity"].as_f64().unwrap() > 0.9, "{first}");
    assert!(results[2]["similarity"].as_f64().unwrap() < first["similarity"].as_f64().unwrap());
    assert_eq!(first["bpm"], 126.0);
    assert_eq!(first["bpm_difference_percent"], 1.6);
    assert_eq!(first["key"], "9A");
    assert_eq!(first["key_compatible"], true);
    assert_eq!(results[2]["key_compatible"], false);
    assert_eq!(first["energy"], Value::Null);
    assert_eq!(first["intensity"], Value::Null);

    // The filters leave tracks out, and say how many.
    let near = ok(
        &sandbox,
        &["--json", "sound", "similar", &low, "--bpm-within", "2"],
    );
    assert_eq!(ids_of(&near["results"]), [lower.clone(), both.clone()]);
    assert_eq!(near["filtered_out"], 1);
    let keyed = ok(
        &sandbox,
        &[
            "--json",
            "sound",
            "similar",
            &low,
            "--key-compatible",
            "--exclude-artist",
        ],
    );
    // Under Tow shares an artist; Salt Spray is in another key.
    assert_eq!(ids_of(&keyed["results"]), std::slice::from_ref(&both));
    let one = ok(
        &sandbox,
        &["--json", "sound", "similar", &low, "--limit", "1"],
    );
    assert_eq!(ids_of(&one["results"]), std::slice::from_ref(&lower));

    // As text: a table with the distances beside each result.
    let text = sound(&sandbox, &["sound", "similar", &low]);
    assert!(text.status.success(), "{}", text.stderr);
    assert!(
        text.stdout.contains("Tracks that sound most like"),
        "{}",
        text.stdout
    );
    assert!(
        text.stdout.contains("\"Under Tow\" by Ada Vale & Mo Reed"),
        "{}",
        text.stdout
    );
    assert!(text.stdout.contains("+1.6"), "{}", text.stdout);
    assert!(
        text.stdout.contains("Compared with 3 tracks."),
        "{}",
        text.stdout
    );
}

#[test]
fn similar_can_ask_about_one_window_of_a_track() {
    let sandbox = Sandbox::empty();
    let [low, _lower, salt, both] = four_tracks(&sandbox);
    measure_all(&sandbox);

    // Sea Change is a low tone and then, from 0:10, a hiss.
    let window = format!("{both}@0:14");
    let found = ok(
        &sandbox,
        &["--json", "sound", "similar", "--window", &window],
    );
    assert_eq!(found["window_start_seconds"], 10.0);
    assert_eq!(found["results"][0]["id"], salt.as_str());
    assert!(found["results"][0]["window_start_seconds"].is_number());
    let window = format!("{both}@3");
    let found = ok(
        &sandbox,
        &["--json", "sound", "similar", "--window", &window],
    );
    assert_eq!(found["window_start_seconds"], 0.0);
    assert_ne!(found["results"][0]["id"], salt.as_str());
    assert_eq!(found["results"][2]["id"], salt.as_str());

    // A time past the end of the track is refused, and so is a time that is not one.
    let past = sound(
        &sandbox,
        &[
            "--json",
            "sound",
            "similar",
            "--window",
            &format!("{low}@9:00"),
        ],
    );
    assert!(!past.status.success());
    assert_eq!(past.error_json()["error"]["code"], "bad_request");
    assert!(!sound(&sandbox, &["sound", "similar", "--window", "soon"])
        .status
        .success());
}

#[test]
fn a_track_whose_audio_changed_is_stale_until_it_is_measured_again() {
    let sandbox = Sandbox::empty();
    let [low, lower, _salt, _both] = four_tracks(&sandbox);
    let first = ok(&sandbox, &["--json", "sound", "measure", &low, &lower]);
    assert_eq!(first["measured"], 2);
    let was = first["tracks"][0]["fact_id"].as_i64().unwrap();

    // The file is replaced by other audio.
    signals::write_wav(&audio_path(&sandbox, "low.wav"), RATE, 2, &hiss(12.0));
    let shown = ok(&sandbox, &["--json", "sound", "show", &low]);
    assert_eq!(shown["sound_profile"], Value::Null);
    assert_eq!(shown["previous"][0]["fact_id"], was);
    assert_eq!(shown["previous"][0]["stale"], true);

    // Measuring with no track named picks it up, with the tracks never measured.
    let again = measure_all(&sandbox);
    assert_eq!(again["measured"], 3, "{again}");
    assert_eq!(again["current"], 1, "{again}");
    let outcome = again["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|track| track["track"]["id"] == low.as_str())
        .unwrap();
    assert_eq!(outcome["status"], "measured");
    assert_eq!(outcome["why"], "audio_changed");
    assert!(outcome["marked_stale"]
        .as_array()
        .unwrap()
        .contains(&json!(was)));
    assert_eq!(outcome["windows"], 1);
    let now = ok(&sandbox, &["--json", "sound", "show", &low]);
    assert_ne!(now["sound_profile"]["fact_id"], was);
    assert_eq!(now["previous"][0]["fact_id"], was);

    // --force measures a current track again; the old one is kept, replaced.
    let forced = ok(
        &sandbox,
        &[
            "--json",
            "sound",
            "measure",
            &lower,
            "--force",
            "--source",
            "agent:tester",
        ],
    );
    assert_eq!(forced["measured"], 1);
    assert_eq!(forced["tracks"][0]["why"], "forced");
    let lower_now = ok(&sandbox, &["--json", "sound", "show", &lower]);
    assert_eq!(lower_now["previous"][0]["superseded"], true);
    // The Run is whoever asked; the Measurement is the tool's.
    assert_eq!(
        lower_now["sound_profile"]["source"]["name"],
        "wreckordbox-sound"
    );
    let runs = ok(&sandbox, &["--json", "runs", "list"]);
    let run = runs["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|run| run["id"] == forced["run"])
        .unwrap()
        .clone();
    assert_eq!(
        run["source"],
        json!({"kind": "agent", "name": "tester"}),
        "{run}"
    );
    assert!(
        run["outcome"].as_str().unwrap().starts_with("measured 1"),
        "{run}"
    );
}

#[test]
fn a_track_that_cannot_be_measured_is_reported_and_the_rest_carry_on() {
    let sandbox = Sandbox::empty();
    let [low, lower, _salt, _both] = four_tracks(&sandbox);
    std::fs::remove_file(audio_path(&sandbox, "low.wav")).unwrap();
    std::fs::write(audio_path(&sandbox, "lower.wav"), b"not audio at all").unwrap();
    let measured = measure_all(&sandbox);
    assert_eq!(measured["measured"], 2);
    assert_eq!(measured["failed"], 2);
    let by_id = |id: &str| {
        measured["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|track| track["track"]["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(by_id(&low)["error"]["code"], "track_file_missing");
    assert_eq!(by_id(&lower)["status"], "failed");
    let listed = ok(&sandbox, &["--json", "sound", "list", "--missing"]);
    assert_eq!(listed["unmeasured"], 2);
    assert_eq!(listed["tracks"].as_array().unwrap().len(), 2);

    // Nothing to compare an unmeasured track with: the refusal says what to do.
    let refused = sound(&sandbox, &["--json", "sound", "similar", &low]);
    assert!(!refused.status.success());
    let error = refused.error_json()["error"].clone();
    assert_eq!(error["code"], "sound_not_measured");
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains(&format!("wreckordbox sound measure {low}")));
    let absent = sound(&sandbox, &["--json", "sound", "show", "999999"]);
    assert_eq!(absent.error_json()["error"]["code"], "track_not_found");
}

/// The error a command ended with: the last line of its standard error,
/// after whatever it said about fetching.
fn last_error(run: &Run) -> Value {
    let line = run.stderr.lines().last().unwrap_or_default();
    serde_json::from_str::<Value>(line).unwrap_or_else(|e| panic!("not JSON ({e}): {}", run.stderr))
        ["error"]
        .clone()
}

fn sha256_of(path: &Path) -> String {
    let output = std::process::Command::new("shasum")
        .args(["-a", "256"])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned()
}

#[test]
fn the_model_is_fetched_once_into_the_data_folder_and_checked() {
    let sandbox = Sandbox::empty();
    let [low, ..] = four_tracks(&sandbox);
    let data = sandbox.path().join("data");
    let kept = data.join("models").join("clap-music-speech-audio.onnx");
    let with = |url: Option<&str>, sha256: Option<&str>| {
        let mut command = sandbox.command();
        command.env("WRECKORDBOX_DATA_DIR", &data);
        if let Some(url) = url {
            command.env("WRECKORDBOX_SOUND_MODEL_URL", url);
        }
        if let Some(sha256) = sha256 {
            command.env("WRECKORDBOX_SOUND_MODEL_SHA256", sha256);
        }
        command.args(["--json", "sound", "measure", &low]);
        sandbox.run(&mut command)
    };

    // No model here and nowhere to fetch one from: said plainly.
    let nowhere = with(None, None);
    assert!(!nowhere.status.success());
    let error = nowhere.error_json()["error"].clone();
    assert_eq!(error["code"], "sound_model_unavailable");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("WRECKORDBOX_SOUND_MODEL_URL"),
        "{error}"
    );

    // A file that is not the one expected is not kept.
    let wrong = with(Some(TINY_MODEL), None);
    assert!(!wrong.status.success());
    assert_eq!(last_error(&wrong)["code"], "sound_model_unavailable");
    assert!(
        last_error(&wrong)["message"]
            .as_str()
            .unwrap()
            .contains("SHA-256"),
        "{}",
        wrong.stderr
    );
    assert!(
        wrong.stderr.contains("Fetching the sound model") && wrong.stderr.contains("740 bytes"),
        "{}",
        wrong.stderr
    );
    assert!(!kept.exists());
    assert!(
        std::fs::read_dir(data.join("models"))
            .unwrap()
            .next()
            .is_none(),
        "nothing is left behind"
    );
    // Only an https address or a local file is fetched from.
    let plain = with(Some("http://models.invalid/sound.onnx"), None);
    assert!(last_error(&plain)["message"]
        .as_str()
        .unwrap()
        .contains("https://"));

    // The first use fetches it, saying what, how big and where from.
    let sha256 = sha256_of(Path::new(TINY_MODEL));
    let first = with(Some(TINY_MODEL), Some(&sha256));
    assert!(first.status.success(), "{}", first.stderr);
    assert!(
        first.stderr.contains("Fetching the sound model"),
        "{}",
        first.stderr
    );
    assert!(
        first.stderr.contains(TINY_MODEL) && first.stderr.contains("models"),
        "{}",
        first.stderr
    );
    assert!(
        first.stderr.contains(&format!("SHA-256 {sha256}")),
        "{}",
        first.stderr
    );
    assert_eq!(
        std::fs::read(&kept).unwrap(),
        std::fs::read(TINY_MODEL).unwrap()
    );
    assert_eq!(first.json()["measured"], 1);

    // The second finds it there: nothing is fetched, even with nowhere to fetch from.
    let second = with(None, Some(&sha256));
    assert!(second.status.success(), "{}", second.stderr);
    assert!(!second.stderr.contains("Fetching"), "{}", second.stderr);
    assert_eq!(second.json()["current"], 1);
}

#[test]
fn the_service_records_only_a_whole_profile_of_the_audio_it_was_made_from() {
    let sandbox = Sandbox::empty();
    let [low, lower, ..] = four_tracks(&sandbox);
    let measured = ok(&sandbox, &["--json", "sound", "measure", &low]);
    assert_eq!(measured["measured"], 1);
    let stored = ok(&sandbox, &["--json", "sound", "show", &low, "--vectors"])["sound_profile"]
        ["profile"]
        .clone();
    let mut client = sandbox.client();
    let prepared: Value = client
        .call("sound.prepare", json!({ "id": lower, "model": TINY_NAME }))
        .unwrap();
    assert_eq!(prepared["current"], Value::Null);
    assert_eq!(prepared["why"], "unmeasured");
    let run: Value = client
        .call("runs.start", json!({ "source": { "kind": "agent", "name": "tester" }, "description": "Record by hand" }))
        .unwrap();
    let record = |client: &mut wreckordbox_service::Client, fingerprint: &Value, profile: Value| {
        client.call::<Value>(
            "sound.record",
            json!({ "id": lower, "fingerprint": fingerprint, "profile": profile, "run": run["id"] }),
        )
    };

    // Not a profile; a profile cut short; one of another method version.
    assert_eq!(
        record(
            &mut client,
            &prepared["fingerprint"],
            json!({"mean": [0.1, 0.2]})
        )
        .unwrap_err()
        .code,
        "sound_invalid"
    );
    let mut short = stored.clone();
    short["windows"]["start_seconds"] = json!([0.0]);
    assert_eq!(
        record(&mut client, &prepared["fingerprint"], short)
            .unwrap_err()
            .code,
        "sound_invalid"
    );
    let mut other = stored.clone();
    other["method"]["version"] = json!(99);
    assert_eq!(
        record(&mut client, &prepared["fingerprint"], other)
            .unwrap_err()
            .code,
        "sound_invalid"
    );
    // A whole profile, but the file does not hold the audio it says it was made from.
    assert_eq!(
        record(
            &mut client,
            &json!("a2:0000000000000000000000000000000000000000000000000000000000000000"),
            stored.clone()
        )
        .unwrap_err()
        .code,
        "sound_audio_changed"
    );
    let listed = ok(&sandbox, &["--json", "sound", "list", "--track", &lower]);
    assert_eq!(listed["tracks"][0]["state"], "unmeasured");

    // The kind is the measuring's own: not recorded as a general Fact.
    let general = client
        .call::<Value>(
            "facts.record",
            json!({
                "facts": [{ "track": lower, "kind": "sound_profile", "value": stored }],
                "source": { "kind": "agent", "name": "tester" },
                "description": "Not this way",
            }),
        )
        .unwrap_err();
    assert_eq!(general.code, "kind_reserved");

    // With the fingerprint it was prepared with, it is recorded.
    let recorded = record(&mut client, &prepared["fingerprint"], stored).unwrap();
    assert!(recorded["fact_id"].is_number());
    let listed = ok(&sandbox, &["--json", "sound", "list", "--track", &lower]);
    assert_eq!(listed["tracks"][0]["state"], "measured");
}

#[test]
fn the_library_service_is_built_without_the_model_runtime_or_its_fetch() {
    // ADR 0010: the model is fetched and run by the CLI (and the MCP
    // server), never by the Library service.
    let built_from = crate::lookups::dependencies_of("wreckordbox-service");
    assert!(
        built_from.contains_key("wreckordbox-sound"),
        "{built_from:?}"
    );
    for name in ["wreckordbox-sound-model", "ort", "ort-sys"] {
        assert!(
            !built_from.contains_key(name),
            "ADR 0010: wreckordbox-service must never be built from {name}"
        );
    }
    // The crate the service does use decodes, windows and compares; it
    // has no model runtime and no client of the web either.
    let sound = crate::lookups::dependencies_of("wreckordbox-sound");
    for name in ["ort", "ort-sys", "reqwest", "wreckordbox-sound-model"] {
        assert!(
            !sound.contains_key(name),
            "wreckordbox-sound is built from {name}"
        );
    }
}
