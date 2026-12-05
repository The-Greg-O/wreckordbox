//! Import from the command line (`tracks import`): audio files added to
//! the Library where they stand, through the real CLI and a service on a
//! fixture Library. One edit through the single edit path (Library
//! Protection, a Run, the event every client hears), an answer per file,
//! and a dry run that writes nothing. Small generated files in a temporary
//! folder; never the real Library, real audio or a Stick.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use crate::common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::Sandbox;
use serde_json::{json, Value};

/// A second of silence, 8 kHz mono 16-bit, tagged when a title is given.
pub(crate) fn audio(path: &Path, title: &str, artist: &str) {
    use lofty::{
        config::WriteOptions,
        prelude::{Accessor, TagExt},
        tag::{Tag, TagType},
    };
    let rate: u32 = 8_000;
    let data_len = rate * 2;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.resize(44 + data_len as usize, 0);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, out).unwrap();
    if !title.is_empty() {
        let mut tag = Tag::new(TagType::RiffInfo);
        tag.set_title(title.to_owned());
        tag.set_artist(artist.to_owned());
        tag.save_to_path(path, WriteOptions::default()).unwrap();
    }
}

pub(crate) struct Rig {
    pub(crate) sandbox: Sandbox,
    pub(crate) downloads: tempfile::TempDir,
}

impl Rig {
    pub(crate) fn new() -> Self {
        Self::on(Sandbox::new())
    }

    pub(crate) fn on(sandbox: Sandbox) -> Self {
        Self {
            sandbox,
            downloads: tempfile::tempdir().unwrap(),
        }
    }

    pub(crate) fn file(&self, name: &str, title: &str, artist: &str) -> String {
        let path = self.downloads.path().join(name);
        audio(&path, title, artist);
        path.to_string_lossy().into_owned()
    }

    pub(crate) fn ok(&self, args: &[&str]) -> Value {
        let mut words = vec!["--json"];
        words.extend_from_slice(args);
        let run = self.sandbox.cli(&words);
        assert!(
            run.status.success(),
            "{args:?}: {}{}",
            run.stdout,
            run.stderr
        );
        run.json()
    }

    pub(crate) fn refused(&self, args: &[&str]) -> Value {
        let mut words = vec!["--json"];
        words.extend_from_slice(args);
        let run = self.sandbox.cli(&words);
        assert!(!run.status.success(), "{args:?}: {}", run.stdout);
        run.error_json()["error"].clone()
    }

    pub(crate) fn total(&self) -> u64 {
        self.ok(&["tracks", "list", "--limit", "1"])["total"]
            .as_u64()
            .unwrap()
    }
}

/// Every file under `root` with its bytes (SQLite's `-shm` index left out:
/// a reader may rebuild it).
pub(crate) fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.to_string_lossy().ends_with("-shm") {
                continue;
            }
            if path.is_dir() {
                out.insert(path.clone(), vec![]);
                todo.push(path);
            } else {
                out.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    out
}

#[test]
fn one_file_is_imported_where_it_stands_and_answered_with_its_new_track() {
    let rig = Rig::new();
    let file = rig.file("paper-lanterns.wav", "Paper Lanterns", "Quiet Harbour");
    let bytes = std::fs::read(&file).unwrap();
    let before = rig.total();

    let answer = rig.ok(&["tracks", "import", &file]);

    assert_eq!(answer["dry_run"], false, "{answer}");
    assert_eq!(answer["imported"], 1, "{answer}");
    let row = &answer["files"][0];
    assert_eq!(row["path"], file.as_str(), "{answer}");
    assert_eq!(row["outcome"], "imported", "{answer}");
    assert_eq!(row["title"], "Paper Lanterns", "{answer}");
    assert_eq!(row["artist"], "Quiet Harbour", "{answer}");
    let id = row["id"].as_str().unwrap();
    // The id is the Library's: the track reads back by it, at that path.
    let shown = rig.ok(&["tracks", "show", id]);
    assert_eq!(shown["title"], "Paper Lanterns", "{shown}");
    assert_eq!(shown["location"], file.as_str(), "{shown}");
    assert_eq!(rig.total(), before + 1);
    // Nothing is copied, moved or renamed.
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    assert_eq!(std::fs::read_dir(rig.downloads.path()).unwrap().count(), 1);
    // In a Run of its own, by the tool unless a source is named.
    assert_eq!(answer["run"]["source"]["kind"], "tool", "{answer}");
    // What it lacks and how to take it back are said in the answer.
    assert_eq!(answer["analysed"], false, "{answer}");
    assert!(
        answer["take_back"]
            .as_str()
            .unwrap()
            .contains("tracks remove"),
        "{answer}"
    );
    // The new track is waiting for Intake.
    let intake = rig.ok(&["intake", "list"]);
    assert!(
        intake["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|track| track["id"] == id),
        "{intake}"
    );
}

#[test]
fn a_folder_is_walked_and_each_file_answered_while_a_bad_one_does_not_fail_the_others() {
    let rig = Rig::new();
    let folder = rig.downloads.path().join("bought");
    audio(&folder.join("b-side.wav"), "Tin Roof", "Marlow Finch");
    audio(
        &folder.join("deeper/a-side.wav"),
        "Low Tide",
        "Marlow Finch",
    );
    // Beside the tracks, not audio: a walked folder leaves it out unsaid.
    std::fs::write(folder.join("cover.jpg"), b"not a picture").unwrap();
    // Hidden: not walked.
    audio(&folder.join(".hidden.wav"), "Hidden", "Nobody");
    // Named by hand: each is answered, whatever it is.
    let notes = rig.downloads.path().join("notes.txt");
    std::fs::write(&notes, b"words").unwrap();
    let broken = rig.downloads.path().join("broken.mp3");
    std::fs::write(&broken, b"this is not an mp3").unwrap();
    let missing = rig.downloads.path().join("gone.wav");
    let empty = rig.downloads.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();

    let answer = rig.ok(&[
        "tracks",
        "import",
        folder.to_str().unwrap(),
        notes.to_str().unwrap(),
        broken.to_str().unwrap(),
        missing.to_str().unwrap(),
        empty.to_str().unwrap(),
    ]);

    let rows = answer["files"].as_array().unwrap();
    let by_name = |name: &str| -> &Value {
        rows.iter()
            .find(|row| row["path"].as_str().unwrap().ends_with(name))
            .unwrap_or_else(|| panic!("no row for {name}: {answer}"))
    };
    assert_eq!(answer["imported"], 2, "{answer}");
    assert_eq!(answer["skipped"], 4, "{answer}");
    assert_eq!(rows.len(), 6, "{answer}");
    assert_eq!(by_name("b-side.wav")["outcome"], "imported");
    assert_eq!(by_name("a-side.wav")["title"], "Low Tide");
    for (name, code) in [
        ("notes.txt", "not_audio"),
        ("broken.mp3", "unreadable"),
        ("gone.wav", "missing"),
        ("empty", "no_audio_files"),
    ] {
        let row = by_name(name);
        assert_eq!(row["outcome"], "skipped", "{name}: {answer}");
        assert_eq!(row["code"], code, "{name}: {answer}");
        assert!(!row["reason"].as_str().unwrap().is_empty(), "{answer}");
        assert!(row.get("id").is_none(), "{answer}");
    }
    assert!(
        !rows
            .iter()
            .any(|row| row["path"].as_str().unwrap().contains("hidden")
                || row["path"].as_str().unwrap().ends_with("cover.jpg")),
        "{answer}"
    );
}

#[test]
fn a_file_already_in_the_library_is_answered_with_its_track_and_changes_nothing() {
    let rig = Rig::new();
    let file = rig.file("kept.wav", "Kept", "Ada Wren");
    let first = rig.ok(&["tracks", "import", &file]);
    let id = first["files"][0]["id"].clone();
    let total = rig.total();
    let mut watcher = rig.sandbox.client();
    watcher.subscribe().unwrap();
    common::barrier::settle(&mut watcher);

    // By another spelling of the same path, too.
    let spelled = format!(
        "{}/./{}",
        rig.downloads.path().display(),
        Path::new(&file).file_name().unwrap().to_str().unwrap()
    );
    for path in [file.as_str(), spelled.as_str()] {
        let again = rig.ok(&["tracks", "import", path]);
        assert_eq!(again["imported"], 0, "{again}");
        assert_eq!(again["already_in_library"], 1, "{again}");
        assert_eq!(
            again["files"][0]["outcome"], "already_in_library",
            "{again}"
        );
        assert_eq!(again["files"][0]["id"], id, "{again}");
        // Nothing was changed, so there is no Run.
        assert!(again.get("run").is_none(), "{again}");
    }
    assert_eq!(rig.total(), total);
    common::barrier::told_nothing(&mut watcher);
}

#[test]
fn library_protection_refuses_the_import_and_nothing_is_added() {
    let rig = Rig::new();
    let file = rig.file("held.wav", "Held", "Ada Wren");
    let total = rig.total();
    rig.sandbox.protect(true);

    let refused = rig.refused(&["tracks", "import", &file]);
    assert_eq!(refused["code"], "library_protected", "{refused}");
    // A dry run is a read: never refused.
    let dry = rig.ok(&["tracks", "import", &file, "--dry-run"]);
    assert_eq!(dry["files"][0]["outcome"], "would_import", "{dry}");

    rig.sandbox.protect(false);
    assert_eq!(rig.total(), total);
}

#[test]
fn a_dry_run_gives_the_same_answer_and_writes_nothing_anywhere() {
    let rig = Rig::new();
    let known = rig.file("known.wav", "Known", "Ada Wren");
    rig.ok(&["tracks", "import", &known]);
    let fresh = rig.file("fresh.wav", "Fresh", "Ada Wren");
    let notes = rig.downloads.path().join("notes.txt");
    std::fs::write(&notes, b"words").unwrap();
    let total = rig.total();
    let mut watcher = rig.sandbox.client();
    watcher.subscribe().unwrap();
    common::barrier::settle(&mut watcher);
    let library = snapshot(rig.sandbox.master_db().parent().unwrap());
    let sidecar = snapshot(&rig.sandbox.sidecar_dir());
    let downloads = snapshot(rig.downloads.path());

    let dry = rig.ok(&[
        "tracks",
        "import",
        &known,
        &fresh,
        notes.to_str().unwrap(),
        "--dry-run",
    ]);

    assert_eq!(dry["dry_run"], true, "{dry}");
    assert_eq!(dry["imported"], 0, "{dry}");
    assert_eq!(dry["would_import"], 1, "{dry}");
    assert_eq!(dry["files"][0]["outcome"], "already_in_library", "{dry}");
    assert_eq!(dry["files"][1]["outcome"], "would_import", "{dry}");
    assert_eq!(dry["files"][1]["title"], "Fresh", "{dry}");
    assert_eq!(dry["files"][1]["artist"], "Ada Wren", "{dry}");
    assert!(dry["files"][1].get("id").is_none(), "{dry}");
    assert_eq!(dry["files"][2]["code"], "not_audio", "{dry}");
    assert!(dry.get("run").is_none(), "{dry}");
    let event = watcher.next_event(Duration::from_millis(150)).unwrap();
    assert!(event.is_none(), "a dry run told {event:?}");
    assert_eq!(
        library,
        snapshot(rig.sandbox.master_db().parent().unwrap()),
        "the Library's files"
    );
    assert_eq!(sidecar, snapshot(&rig.sandbox.sidecar_dir()), "the Sidecar");
    assert_eq!(downloads, snapshot(rig.downloads.path()), "the audio");
    assert_eq!(rig.total(), total);
    common::barrier::told_nothing(&mut watcher);
}

#[test]
fn every_client_hears_of_the_import_once() {
    let rig = Rig::new();
    let one = rig.file("one.wav", "One", "Ada Wren");
    let two = rig.file("two.wav", "Two", "Ada Wren");
    rig.sandbox.status();
    let mut watcher = rig.sandbox.client();
    watcher.subscribe().unwrap();
    common::barrier::settle(&mut watcher);

    let answer = rig.ok(&["tracks", "import", &one, &two]);

    assert_eq!(answer["imported"], 2, "{answer}");
    let generation = common::barrier::one_library_change(&mut watcher);
    assert_eq!(answer["generation"], generation, "{answer}");
}

#[test]
fn a_file_that_looks_like_a_track_under_another_path_is_said_and_still_imported() {
    let rig = Rig::new();
    let original = rig.file("first/night-signal.wav", "Night Signal", "Vela & Orrin");
    let first = rig.ok(&["tracks", "import", &original]);
    let held = first["files"][0]["id"].clone();
    assert!(first["files"][0].get("likely_copies").is_none(), "{first}");

    // The same title and artists, another mix, another path.
    let extended = rig.file(
        "second/night-signal-extended.wav",
        "Night Signal (Extended Mix)",
        "Orrin, Vela",
    );
    let other = rig.file("second/other.wav", "Day Signal", "Vela & Orrin");

    let dry = rig.ok(&["tracks", "import", &extended, &other, "--dry-run"]);
    let copies = dry["files"][0]["likely_copies"].as_array().unwrap();
    assert_eq!(copies.len(), 1, "{dry}");
    assert_eq!(copies[0]["id"], held, "{dry}");
    assert_eq!(copies[0]["title"], "Night Signal", "{dry}");
    assert_eq!(copies[0]["same_mix"], false, "{dry}");
    assert!(copies[0].get("mix_name").is_some(), "{dry}");
    assert_eq!(copies[0]["duration_seconds"], 1, "{dry}");
    assert!(dry["files"][1].get("likely_copies").is_none(), "{dry}");

    // Information only: it is imported all the same, and nothing replaced.
    let done = rig.ok(&["tracks", "import", &extended]);
    assert_eq!(done["files"][0]["outcome"], "imported", "{done}");
    assert_eq!(done["files"][0]["likely_copies"][0]["id"], held, "{done}");
    let kept = rig.ok(&["tracks", "show", held.as_str().unwrap()]);
    assert_eq!(kept["location"], original.as_str(), "{kept}");
}

#[test]
fn an_import_joins_a_named_run_as_the_agents_and_unwind_does_not_reverse_it() {
    let rig = Rig::new();
    let file = rig.file("joined.wav", "Joined", "Ada Wren");
    let started = rig.ok(&[
        "runs",
        "start",
        "--source",
        "agent:crate-digger",
        "--description",
        "Add and prepare a download",
    ]);
    let run = started["id"].as_i64().unwrap().to_string();

    let answer = rig.ok(&["tracks", "import", &file, "--run", &run]);

    assert_eq!(answer["run"]["id"].to_string(), run, "{answer}");
    let id = answer["files"][0]["id"].as_str().unwrap().to_owned();
    rig.ok(&["runs", "finish", &run]);
    let shown = rig.ok(&["runs", "show", &run]);
    let entries = shown["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{shown}");
    assert_eq!(entries[0]["source"]["name"], "crate-digger", "{shown}");
    assert_eq!(entries[0]["reversible"], false, "{shown}");

    // Unwind names the entry and reverses nothing: the track stays.
    let plan = rig.ok(&["runs", "unwind", &run, "--dry-run"]);
    assert_eq!(plan["reversed"], 0, "{plan}");
    rig.ok(&["tracks", "show", &id]);

    // The way back is `tracks remove`; the audio file stays.
    let removed = rig.ok(&["tracks", "remove", &id, "--confirm"]);
    assert_eq!(removed["removed"], true, "{removed}");
    assert!(Path::new(&file).is_file());
    let again = rig.ok(&["tracks", "import", &file, "--dry-run"]);
    assert_eq!(again["files"][0]["outcome"], "would_import", "{again}");
}

#[test]
fn a_source_and_description_name_the_imports_own_run() {
    let rig = Rig::new();
    let file = rig.file("own.wav", "Own", "Ada Wren");

    let answer = rig.ok(&[
        "tracks",
        "import",
        &file,
        "--source",
        "agent:crate-digger",
        "--description",
        "Add one download",
    ]);

    assert_eq!(answer["run"]["source"]["kind"], "agent", "{answer}");
    assert_eq!(answer["run"]["source"]["name"], "crate-digger", "{answer}");
    assert_eq!(answer["run"]["description"], "Add one download", "{answer}");
}

#[test]
fn a_path_relative_to_where_the_command_is_run_is_imported_by_its_full_path() {
    let rig = Rig::new();
    let file = rig.file("near.wav", "Near", "Ada Wren");
    let mut command = rig.sandbox.command();
    command
        .current_dir(rig.downloads.path())
        .args(["--json", "tracks", "import", "near.wav"]);
    let run = rig.sandbox.run(&mut command);
    assert!(run.status.success(), "{}{}", run.stdout, run.stderr);
    let answer = run.json();
    assert_eq!(answer["files"][0]["outcome"], "imported", "{answer}");
    let shown = rig.ok(&["tracks", "show", answer["files"][0]["id"].as_str().unwrap()]);
    // As the command line named the folder, with the file's name.
    assert!(
        Path::new(shown["location"].as_str().unwrap()).is_absolute()
            && shown["location"].as_str().unwrap().ends_with("/near.wav"),
        "{shown}"
    );
    let _ = file;
}

#[test]
fn the_text_answer_says_each_file_and_what_the_new_tracks_still_need() {
    let rig = Rig::new();
    let file = rig.file("said.wav", "Said", "Ada Wren");
    let notes = rig.downloads.path().join("notes.txt");
    std::fs::write(&notes, b"words").unwrap();

    let run = rig
        .sandbox
        .cli(&["tracks", "import", &file, notes.to_str().unwrap()]);

    assert!(run.status.success(), "{}", run.stderr);
    let text = &run.stdout;
    assert!(text.contains("Imported 1 of 2 files"), "{text}");
    assert!(text.contains("\"Said\" by Ada Wren"), "{text}");
    assert!(
        text.contains("notes.txt") && text.contains("not_audio"),
        "{text}"
    );
    assert!(text.contains("Not analysed"), "{text}");
    assert!(text.contains("tracks remove"), "{text}");
    assert!(text.contains("Run "), "{text}");
    let _ = json!({});
}
