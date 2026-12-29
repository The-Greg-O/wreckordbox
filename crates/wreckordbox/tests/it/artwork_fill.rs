//! Filling missing sleeves from the audio files' embedded covers
//! (`tracks artwork fill`), through the real CLI and a service on a fixture
//! Library: one recorded edit like every other Library write (Undo, Unwind,
//! a joined Run, the Run on the wire, the backup before a large Run),
//! Library Protection and Stick Protection checked before anything, and
//! the audio files read with no lock held, each with a deadline.
//! Never the real Library, real audio or a real Stick.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use crate::common;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::Sandbox;
use serde_json::{json, Value};

const COVER: &[u8] = include_bytes!("../../../rbl-db/examples/e2e_fixture_artwork.jpg");

/// A silent WAV carrying an ID3 front cover.
fn audio_with_cover(path: &Path) {
    use lofty::{
        config::WriteOptions,
        picture::{MimeType, Picture, PictureType},
        prelude::TagExt,
        tag::{Tag, TagType},
    };
    write_wav(path);
    let mut tag = Tag::new(TagType::Id3v2);
    tag.push_picture(Picture::new_unchecked(
        PictureType::CoverFront,
        Some(MimeType::Jpeg),
        None,
        COVER.to_vec(),
    ));
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

/// A second of silence, 8 kHz mono 16-bit.
fn write_wav(path: &Path) {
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
}

/// Opens the named pipe at `path` for writing without waiting for a
/// reader, so a reader blocked on it goes on (and sees its end).
fn release(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    #[cfg(target_os = "linux")]
    const O_NONBLOCK: i32 = 0o4000;
    #[cfg(not(target_os = "linux"))]
    const O_NONBLOCK: i32 = 0x0004;
    std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(O_NONBLOCK)
        .open(path)
}

struct Rig {
    sandbox: Sandbox,
    _audio: tempfile::TempDir,
    /// Tracks whose files carry a cover and whose sleeve is empty.
    covered: Vec<String>,
    files: Vec<PathBuf>,
}

impl Rig {
    fn new(tracks: usize) -> Self {
        let sandbox = Sandbox::empty();
        let audio = tempfile::tempdir().unwrap();
        let files: Vec<PathBuf> = (0..tracks)
            .map(|at| audio.path().join(format!("covered-{at}.wav")))
            .collect();
        for file in &files {
            audio_with_cover(file);
        }
        let mut covered = Vec::new();
        sandbox.edit(|writer| {
            for file in &files {
                covered.push(writer.import_file(file).unwrap());
            }
        });
        // In the order the fill takes them: by identifier.
        let mut both: Vec<(String, PathBuf)> = covered.into_iter().zip(files).collect();
        both.sort();
        let (covered, files): (Vec<String>, Vec<PathBuf>) = both.into_iter().unzip();
        Self {
            sandbox,
            _audio: audio,
            covered,
            files,
        }
    }

    fn image(&self, id: &str) -> String {
        let db = rbl_db::Library::open(self.sandbox.location().clone(), rbl_db::OpenMode::ReadOnly)
            .unwrap();
        db.connection()
            .query_row(
                "SELECT COALESCE(ImagePath, '') FROM djmdContent WHERE ID = ?1",
                [id],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> Value {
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

    fn refused(&self, args: &[&str]) -> Value {
        let mut words = vec!["--json"];
        words.extend_from_slice(args);
        let run = self.sandbox.cli(&words);
        assert!(!run.status.success(), "{args:?}: {}", run.stdout);
        run.error_json()["error"].clone()
    }

    fn fill(&self, before: &[&str], after: &[&str]) -> Vec<String> {
        let mut words: Vec<String> = vec!["tracks".into()];
        words.extend(before.iter().map(|w| (*w).to_owned()));
        words.extend(["artwork".into(), "fill".into()]);
        words.extend(self.covered.iter().cloned());
        words.extend(after.iter().map(|w| (*w).to_owned()));
        words
    }

    fn runs(&self) -> Vec<Value> {
        self.sandbox
            .client()
            .call::<Value>("runs.list", json!({}))
            .unwrap()["runs"]
            .as_array()
            .unwrap()
            .clone()
    }
}

fn words(owned: &[String]) -> Vec<&str> {
    owned.iter().map(String::as_str).collect()
}

/// Review 2.1: a fill is a recorded edit: its Run comes back on the wire,
/// keeps the caller's description, holds reversible track entries, and
/// `runs unwind` takes the sleeves off again.
#[test]
fn a_fill_is_one_recorded_edit_whose_run_is_answered_and_unwinds() {
    let rig = Rig::new(2);
    let filled = rig.ok(&words(&rig.fill(
        &[
            "--source",
            "agent:covers",
            "--description",
            "Sleeves from tags",
        ],
        &["--apply"],
    )));
    assert_eq!(filled["filled"], 2, "{filled}");
    let run = filled["run"]["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("the Run on the wire: {filled}"));
    for id in &rig.covered {
        assert!(rig.image(id).starts_with("/PIONEER/Artwork/"), "{id}");
    }
    let runs = rig.runs();
    assert_eq!(runs.len(), 1, "one Run: {runs:#?}");
    assert_eq!(runs[0]["id"], run);
    assert_eq!(runs[0]["description"], "Sleeves from tags");
    assert_eq!(
        runs[0]["source"],
        json!({"kind": "agent", "name": "covers"})
    );
    let shown: Value = rig
        .sandbox
        .client()
        .call("runs.show", json!({"id": run, "limit": 50}))
        .unwrap();
    let entries = shown["entries"].as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e["kind"] == "track" && e["reversible"] == true),
        "a reversible track entry: {shown}"
    );

    let unwound = rig.ok(&["runs", "unwind", &run.to_string()]);
    assert!(unwound["reversed"].as_u64().unwrap() >= 1, "{unwound}");
    for id in &rig.covered {
        assert_eq!(rig.image(id), "", "{id}: its sleeve taken off again");
    }
}

/// Review 2.1: given `--run`, the fill's changes are in that Run, and the
/// answer names it; no Run of its own is made.
#[test]
fn a_fill_joins_the_run_it_is_given() {
    let rig = Rig::new(2);
    let run = rig.ok(&[
        "runs",
        "start",
        "--source",
        "agent:covers",
        "--description",
        "Prep",
    ])["id"]
        .as_i64()
        .unwrap();
    let filled = rig.ok(&words(
        &rig.fill(&["--run", &run.to_string()], &["--apply"]),
    ));
    assert_eq!(filled["filled"], 2, "{filled}");
    assert_eq!(filled["run"]["id"], run, "{filled}");
    let runs = rig.runs();
    assert_eq!(runs.len(), 1, "no Run of its own: {runs:#?}");
    let shown: Value = rig
        .sandbox
        .client()
        .call("runs.show", json!({"id": run, "limit": 50}))
        .unwrap();
    let text = shown["entries"].to_string();
    for id in &rig.covered {
        assert!(text.contains(id.as_str()), "{id} in Run {run}: {shown}");
    }
}

/// Review 2.1: a fill over the backup threshold takes the Large-run backup
/// first and names it.
#[test]
fn a_large_fill_takes_the_backup_first() {
    let rig = Rig::new(2);
    std::fs::create_dir_all(rig.sandbox.sidecar_dir()).unwrap();
    std::fs::write(
        rig.sandbox.sidecar_dir().join("projection-policy.toml"),
        "[backup]\nabove_tracks = 1\n",
    )
    .unwrap();
    let filled = rig.ok(&words(&rig.fill(&[], &["--apply"])));
    let backup = filled["large_run"]["backup"]["path"]
        .as_str()
        .unwrap_or_else(|| panic!("a backup before the fill: {filled}"));
    assert!(Path::new(backup).exists(), "{backup}");
}

/// Review 1.1: Library Protection refuses an apply even when there is
/// nothing to fill, and before anything is begun.
#[test]
fn library_protection_refuses_an_apply_even_with_nothing_to_fill() {
    let rig = Rig::new(1);
    rig.ok(&words(&rig.fill(&[], &["--apply"])));
    let runs = rig.runs();
    rig.sandbox.protect(true);
    let error = rig.refused(&words(&rig.fill(&[], &["--apply"])));
    assert_eq!(error["code"], "library_protected", "{error}");
    assert_eq!(rig.runs(), runs, "nothing recorded");
    // The dry run is a read and still answers.
    let dry = rig.ok(&words(&rig.fill(&[], &[])));
    assert_eq!(dry["tracks"][0]["outcome"], "kept", "{dry}");
}

/// Review 1.1: a Library on a protected Stick refuses an apply before
/// anything is read or begun, whatever there is to fill.
#[test]
fn a_library_on_a_protected_stick_refuses_an_apply_before_anything() {
    let rig = Rig::new(1);
    let library = rig.sandbox.master_db().parent().unwrap().to_path_buf();
    std::fs::write(
        library.join(wreckordbox_stick_protection::STAND_IN_MARKER),
        b"",
    )
    .unwrap();
    let before = std::fs::read(rig.sandbox.master_db()).unwrap();
    let error = rig.refused(&words(&rig.fill(&[], &["--apply"])));
    assert_eq!(error["code"], "stick_protected", "{error}");
    assert_eq!(std::fs::read(rig.sandbox.master_db()).unwrap(), before);
    assert_eq!(rig.image(&rig.covered[0]), "");
    // With nothing to fill, refused all the same: never an apply that
    // claims to have run on a Library nothing may write.
    let filled = Rig::new(1);
    filled.ok(&words(&filled.fill(&[], &["--apply"])));
    let library = filled.sandbox.master_db().parent().unwrap().to_path_buf();
    std::fs::write(
        library.join(wreckordbox_stick_protection::STAND_IN_MARKER),
        b"",
    )
    .unwrap();
    let error = filled.refused(&words(&filled.fill(&[], &["--apply"])));
    assert_eq!(error["code"], "stick_protected", "{error}");
    // A dry run is a read, and answers.
    assert_eq!(
        filled.ok(&words(&filled.fill(&[], &[])))["tracks"][0]["outcome"],
        "kept"
    );
}

/// Review 4.1: an audio file that does not answer (a network mount gone
/// quiet; here a named pipe nobody writes to) holds no lock: the service
/// answers everyone else meanwhile, and the file is reported `not_read`
/// once its deadline passes. The files before it are read as usual; those
/// after it on the same disk are not tried, so a dead disk costs one
/// deadline, not one per file.
#[test]
fn a_file_that_does_not_answer_is_not_read_and_holds_up_nobody() {
    let rig = Rig::new(3);
    let quiet = rig.files[1].clone();
    std::fs::remove_file(&quiet).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(&quiet)
        .status()
        .unwrap();
    assert!(made.success());
    // The service, started with a short deadline per file.
    let started = rig.sandbox.run(
        rig.sandbox
            .command()
            .env("WRECKORDBOX_ARTWORK_READ_DEADLINE_MS", "2500")
            .args(["--json", "status"]),
    );
    assert!(started.status.success(), "{}", started.stderr);

    for apply in [false, true] {
        let (done, finished) = mpsc::channel();
        let mut command = rig.sandbox.command();
        command.arg("--json").args(words(
            &rig.fill(&[], if apply { &["--apply"] } else { &[] }),
        ));
        let sandbox_command = std::sync::Mutex::new(command);
        let stop = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let output = sandbox_command.lock().unwrap().output().unwrap();
                let _ = done.send(output);
            });
            std::thread::sleep(Duration::from_millis(400));
            // Meanwhile another client is answered at once.
            let (answered, heard) = mpsc::channel();
            let config = rig.sandbox.config();
            let location = rig.sandbox.location().clone();
            scope.spawn(move || {
                let asked = Instant::now();
                let status = wreckordbox_service::Client::connect(&config.socket_path(&location))
                    .and_then(|mut client| client.status());
                let _ = answered.send((status.is_ok(), asked.elapsed()));
            });
            let reply = heard.recv_timeout(Duration::from_millis(1500));
            // The fill ends by itself once the file's deadline has passed.
            let first = finished.recv_timeout(Duration::from_secs(8));
            // Then let whatever still reads the pipe go (and again: a reader
            // may open it twice), never waiting for one.
            scope.spawn(|| {
                while !stop.load(std::sync::atomic::Ordering::Acquire) {
                    let _ = release(&quiet);
                    std::thread::sleep(Duration::from_millis(20));
                }
            });
            let output = match first {
                Ok(output) => Some(output),
                Err(_) => {
                    let _ = finished.recv_timeout(Duration::from_secs(30));
                    None
                }
            };
            stop.store(true, std::sync::atomic::Ordering::Release);
            let (ok, took) = reply.unwrap_or_else(|_| {
                panic!("apply={apply}: status waited behind the fill's file read")
            });
            assert!(ok && took < Duration::from_millis(1500), "{took:?}");
            let output =
                output.unwrap_or_else(|| panic!("apply={apply}: the fill waited on the file"));
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
            let outcome = |id: &str| {
                answer["tracks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|t| t["id"] == id)
                    .unwrap()["outcome"]
                    .clone()
            };
            let reason = |id: &str| {
                answer["tracks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|t| t["id"] == id)
                    .unwrap()["reason"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            };
            assert_eq!(
                outcome(&rig.covered[0]),
                if apply { "filled" } else { "would_fill" },
                "{answer}"
            );
            assert_eq!(outcome(&rig.covered[1]), "not_read", "{answer}");
            assert!(
                reason(&rig.covered[1]).contains("did not answer"),
                "{answer}"
            );
            assert_eq!(outcome(&rig.covered[2]), "not_read", "{answer}");
            assert!(reason(&rig.covered[2]).contains("not tried"), "{answer}");
        });
        // A fresh pipe for the next pass (the last writer opened it).
        let _ = std::fs::remove_file(&quiet);
        std::process::Command::new("mkfifo")
            .arg(&quiet)
            .status()
            .unwrap();
    }
    assert_eq!(rig.image(&rig.covered[1]), "");
    assert_eq!(rig.image(&rig.covered[2]), "");
}

/// Review 4.1: the apply re-checks, under the edit path, that each track
/// still has no sleeve: one set between the read and the write is kept.
#[test]
fn a_sleeve_set_while_the_covers_were_read_is_kept() {
    let rig = Rig::new(2);
    let gate = tempfile::tempdir().unwrap();
    let started = rig.sandbox.run(
        rig.sandbox
            .command()
            .env("WRECKORDBOX_PROJECTION_GATE", gate.path())
            .args(["--json", "status"]),
    );
    assert!(started.status.success(), "{}", started.stderr);
    let mut command = rig.sandbox.command();
    command
        .arg("--json")
        .args(words(&rig.fill(&[], &["--apply"])));
    let child = command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !gate.path().join("paused").exists() {
        assert!(Instant::now() < deadline, "the fill never paused");
        std::thread::sleep(Duration::from_millis(10));
    }
    // Someone gives the first track a sleeve of their own meanwhile.
    let db =
        rbl_db::Library::open(rig.sandbox.location().clone(), rbl_db::OpenMode::ReadWrite).unwrap();
    db.connection()
        .execute(
            "UPDATE djmdContent SET ImagePath = '/PIONEER/Artwork/own/mine.jpg' WHERE ID = ?1",
            [&rig.covered[0]],
        )
        .unwrap();
    drop(db);
    std::fs::write(gate.path().join("go"), b"").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(answer["filled"], 1, "{answer}");
    assert_eq!(rig.image(&rig.covered[0]), "/PIONEER/Artwork/own/mine.jpg");
    assert!(rig.image(&rig.covered[1]).starts_with("/PIONEER/Artwork/"));
}
