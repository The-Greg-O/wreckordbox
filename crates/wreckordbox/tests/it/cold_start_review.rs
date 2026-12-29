//! What a review of the Library's lock on a locked Stick found, each as a
//! DJ or an agent would meet it: SQLite's own files, a Library left in the
//! middle of a write, an older build's lock file, a busy Stick, and a state
//! folder kept on the Stick itself. Through the real `wreckordbox` command;
//! the fixture Library's folder stands in for the Stick. Never a real Stick.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use crate::cold_start_on_locked_stick::{
    differences, everything_under, on_a_locked_stick, serve_from_elsewhere, socket, stop_service,
};
use crate::common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use common::Sandbox;

const LOCK_FILE: &str = ".wreckordbox-service.lock";

fn beside(master_db: &Path, suffix: &str) -> PathBuf {
    let mut name = master_db.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn writable(sandbox: &Sandbox) -> rbl_db::Library {
    rbl_db::Library::open(sandbox.location().clone(), rbl_db::OpenMode::ReadWrite).unwrap()
}

fn unlock(sandbox: &Sandbox, stick: &Path) {
    let name = stick.file_name().unwrap().to_str().unwrap().to_owned();
    let unlocked = sandbox.cli(&["stick", "unlock", stick.to_str().unwrap(), "--name", &name]);
    assert!(unlocked.status.success(), "{}", unlocked.stderr);
}

fn rating(sandbox: &Sandbox, track: &str) -> i64 {
    let db = rbl_db::Library::open(sandbox.location().clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    db.connection()
        .query_row(
            "SELECT Rating FROM djmdContent WHERE ID = ?1",
            [track],
            |row| row.get(0),
        )
        .unwrap()
}

/// A Library in write-ahead mode: a read-only connection to one makes a
/// `-wal` and a `-shm` file beside it. Not on a locked Stick.
#[test]
fn a_library_in_write_ahead_mode_on_a_locked_stick_gets_no_file_beside_it() {
    let rig = crate::tracks_import::Rig::new();
    let sandbox = &rig.sandbox;
    let file = rig.file("for-the-stick.wav", "For The Stick", "Ada Wren");
    {
        let db = writable(sandbox);
        let mode: String = db
            .connection()
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }
    let stick = on_a_locked_stick(sandbox);
    let before = everything_under(&stick);
    assert!(!beside(sandbox.master_db(), "-wal").exists());

    let cold: [(&[&str], bool); 5] = [
        (&["status"], true),
        (&["tracks", "list"], true),
        (&["tracks", "rate", "10003", "4"], false),
        (&["tracks", "remove", "10002"], true),
        (&["tracks", "import", &file, "--dry-run"], true),
    ];
    for (args, succeeds) in cold {
        let run = sandbox.cli(args);
        assert_eq!(run.status.success(), succeeds, "{args:?}: {}", run.stderr);
        let running = differences(&before, &everything_under(&stick));
        assert!(running.is_empty(), "{args:?}, running: {running:?}");
        stop_service(sandbox);
        let stopped = differences(&before, &everything_under(&stick));
        assert!(stopped.is_empty(), "{args:?}, stopped: {stopped:?}");
    }
}

/// Started while the Stick was unlocked, in write-ahead mode, then the DJ
/// locks the Stick: the service keeps no connection that would go on
/// writing SQLite's files there, and its reads leave it as it is.
#[test]
fn a_service_started_on_an_unlocked_stick_writes_nothing_once_the_stick_is_locked() {
    let rig = crate::tracks_import::Rig::new();
    let sandbox = &rig.sandbox;
    let file = rig.file("closing-time.wav", "Closing Time", "Ada Wren");
    {
        let db = writable(sandbox);
        let mode: String = db
            .connection()
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }
    let stick = on_a_locked_stick(sandbox);
    unlock(sandbox, &stick);
    let first = sandbox.status();
    let rated = sandbox.cli(&["--json", "tracks", "rate", "10003", "4"]);
    assert!(rated.status.success(), "{}", rated.stderr);
    rig.ok(&["tracks", "import", &file, "--dry-run"]);

    let relocked = sandbox.cli(&["stick", "lock", stick.to_str().unwrap()]);
    assert!(relocked.status.success(), "{}", relocked.stderr);
    let before = everything_under(&stick);
    rig.ok(&["tracks", "list"]);
    rig.ok(&["tracks", "import", &file, "--dry-run"]);
    assert_eq!(sandbox.status()["pid"], first["pid"], "the same service");
    let changed = differences(&before, &everything_under(&stick));
    assert!(changed.is_empty(), "{changed:?}");
}

/// Leaves the fixture Library as a write that never finished leaves one:
/// the database holding the new rating, and beside it the journal that
/// undoes it. Answers the journal's path.
fn left_mid_write(sandbox: &Sandbox, track: &str) -> PathBuf {
    let journal = beside(sandbox.master_db(), "-journal");
    let kept = sandbox.path().join("kept-journal");
    {
        let db = writable(sandbox);
        let conn = db.connection();
        // So the journal says by its length what it holds, as one whose
        // writer died after its last sync does.
        conn.pragma_update(None, "synchronous", "OFF").unwrap();
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        conn.execute("UPDATE djmdContent SET Rating = 5 WHERE ID = ?1", [track])
            .unwrap();
        std::fs::copy(&journal, &kept).unwrap();
        conn.execute_batch("COMMIT").unwrap();
    }
    assert!(!journal.exists());
    std::fs::copy(&kept, &journal).unwrap();
    std::fs::remove_file(&kept).unwrap();
    journal
}

#[test]
fn a_library_left_mid_write_on_a_locked_stick_is_refused_untouched_and_recovers_once_unlocked() {
    let sandbox = Sandbox::new();
    let was = rating(&sandbox, "10003");
    assert_ne!(was, 5);
    let journal = left_mid_write(&sandbox, "10003");
    let stick = on_a_locked_stick(&sandbox);
    let before = everything_under(&stick);

    for args in [&["--json", "status"][..], &["--json", "tracks", "list"]] {
        let run = sandbox.cli(args);
        assert!(!run.status.success(), "{args:?}: {}", run.stdout);
        let error = run.error_json()["error"].clone();
        assert_eq!(error["code"], "stick_protected", "{error}");
        let message = error["message"].as_str().unwrap();
        assert!(message.contains("middle of a write"), "{message}");
        assert!(message.contains("stick unlock"), "{message}");
        let changed = differences(&before, &everything_under(&stick));
        assert!(changed.is_empty(), "{args:?}: {changed:?}");
        common::released::wait_until_released(&sandbox, "the service that could not start");
    }

    // Unlocked, the next start finishes what was left: the write is undone.
    unlock(&sandbox, &stick);
    sandbox.status();
    stop_service(&sandbox);
    assert!(!journal.exists(), "the journal was played back");
    assert_eq!(
        rating(&sandbox, "10003"),
        was,
        "the unfinished write is undone"
    );
}

/// The service opened the Library frozen; the DJ unlocks the Stick and an
/// edit is made. What it reads afterwards is the Library as written, and
/// once locked again nothing more is written.
#[test]
fn a_service_started_on_a_locked_stick_reads_what_is_written_after_the_stick_is_unlocked() {
    let rig = crate::tracks_import::Rig::new();
    let sandbox = &rig.sandbox;
    let file = rig.file("after-hours.wav", "After Hours", "Ada Wren");
    let stick = on_a_locked_stick(sandbox);
    let first = sandbox.status();
    // A read the index does not answer: it opens the database.
    let dry_run = || rig.ok(&["tracks", "import", &file, "--dry-run"]);
    let locked = dry_run();

    unlock(sandbox, &stick);
    let rated = sandbox.cli(&["--json", "tracks", "rate", "10003", "4"]);
    assert!(rated.status.success(), "{}", rated.stderr);
    assert_eq!(rating(sandbox, "10003"), 4);
    assert_eq!(dry_run(), locked, "read from the database, after a write");
    assert_eq!(sandbox.status()["pid"], first["pid"], "the same service");

    let relocked = sandbox.cli(&["stick", "lock", stick.to_str().unwrap()]);
    assert!(relocked.status.success(), "{}", relocked.stderr);
    let before = everything_under(&stick);
    assert_eq!(dry_run(), locked);
    let changed = differences(&before, &everything_under(&stick));
    assert!(changed.is_empty(), "{changed:?}");
}

/// An older build made its lock file on the Stick while it was unlocked
/// and holds it. This build, started on the Stick now locked, takes that
/// file's lock too, through a handle that cannot write.
#[test]
fn an_older_builds_lock_file_on_a_locked_stick_still_keeps_this_build_out() {
    let sandbox = Sandbox::new();
    let path = sandbox.master_db().with_file_name(LOCK_FILE);
    std::fs::write(&path, "999999\n/nowhere/older.sock\n").unwrap();
    let stick = on_a_locked_stick(&sandbox);
    let before = everything_under(&stick);
    let older = std::fs::File::options()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    older.try_lock().unwrap();

    let refused = sandbox
        .command()
        .env("WRECKORDBOX_RELEASE_WAIT_SECS", "1")
        .arg("serve")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(1));
    let said = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert!(said.contains("still holds"), "{said}");
    assert!(said.contains("pid 999999"), "the holder is named: {said}");
    assert!(wreckordbox_service::Client::connect(&socket(&sandbox)).is_err());
    drop(older);

    // Let go of, the file is still there and names nobody now: this build
    // starts, holds it so an older one is kept out, and a second service
    // is told of this one and not of the one the file still names.
    let first = sandbox.status();
    let again = std::fs::File::open(&path).unwrap();
    assert!(
        again.try_lock().is_err(),
        "an older build finds its lock file held"
    );
    let second = sandbox.cli(&["serve"]);
    assert_eq!(second.status.code(), Some(1));
    assert!(
        second.stderr.contains(&format!("pid {}", first["pid"])),
        "{}",
        second.stderr
    );
    let elsewhere = tempfile::tempdir().unwrap();
    let third = serve_from_elsewhere(&sandbox, elsewhere.path());
    assert_eq!(third.status.code(), Some(1));
    assert!(!third.stderr.contains("999999"), "{}", third.stderr);
    let changed = differences(&before, &everything_under(&stick));
    assert!(changed.is_empty(), "{changed:?}");
}

/// `serve` while something holds the Stick's execution lock (a Stick
/// load): how long it took to give up, and what it said.
fn serve_while_the_stick_is_busy(sandbox: &Sandbox, stick: &Path) -> (Duration, common::Run) {
    let root = wreckordbox_stick_protection::stick_root(stick).unwrap();
    let _busy = wreckordbox_stick_protection::exec_lock(&sandbox.state_dir(), &root).unwrap();
    let started = Instant::now();
    let mut child = sandbox
        .command()
        .env("WRECKORDBOX_RELEASE_WAIT_SECS", "1")
        .arg("serve")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(8) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("serve was still waiting for the Stick well past its one-second wait");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let output = child.wait_with_output().unwrap();
    (
        started.elapsed(),
        common::Run {
            status: output.status,
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        },
    )
}

#[test]
fn a_start_does_not_wait_past_its_deadline_for_a_busy_locked_stick() {
    let sandbox = Sandbox::new();
    let stick = on_a_locked_stick(&sandbox);
    let before = everything_under(&stick);

    let (_, run) = serve_while_the_stick_is_busy(&sandbox, &stick);

    assert_eq!(run.status.code(), Some(1), "{}", run.stdout);
    assert!(run.stderr.contains("is being written"), "{}", run.stderr);
    assert!(
        run.stderr
            .contains(stick.file_name().unwrap().to_str().unwrap()),
        "the Stick is named: {}",
        run.stderr
    );
    assert!(wreckordbox_service::library_released(sandbox.master_db()));
    let changed = differences(&before, &everything_under(&stick));
    assert!(changed.is_empty(), "{changed:?}");
    // Free again, it starts.
    sandbox.status();
}

#[test]
fn a_start_does_not_wait_past_its_deadline_for_a_busy_unlocked_stick() {
    let sandbox = Sandbox::new();
    let stick = on_a_locked_stick(&sandbox);
    unlock(&sandbox, &stick);

    let (_, run) = serve_while_the_stick_is_busy(&sandbox, &stick);

    assert_eq!(run.status.code(), Some(1), "{}", run.stdout);
    assert!(run.stderr.contains("is being written"), "{}", run.stderr);
    assert!(wreckordbox_service::library_released(sandbox.master_db()));
    assert!(
        !stick.join(LOCK_FILE).exists(),
        "nothing was made meanwhile"
    );
    sandbox.status();
    assert!(stick.join(LOCK_FILE).exists());
}

/// The shared state folder itself kept on the Stick: neither the Stick's
/// execution lock nor the holder's note is made there while it is locked.
#[test]
fn a_state_folder_on_the_locked_stick_is_not_written_either() {
    let sandbox = Sandbox::new();
    let stick = on_a_locked_stick(&sandbox);
    let state = stick.join("state-kept-here");
    std::fs::create_dir(&state).unwrap();
    let before = everything_under(&stick);
    let on_the_stick = |args: &[&str]| {
        sandbox.run(
            sandbox
                .command()
                .env("RBXPORT_STATE_DIR", &state)
                .env("WRECKORDBOX_RELEASE_WAIT_SECS", "1")
                .args(args),
        )
    };

    let status = on_the_stick(&["--json", "status"]);
    assert!(status.status.success(), "{}", status.stderr);
    let running = differences(&before, &everything_under(&stick));
    assert!(running.is_empty(), "running: {running:?}");

    // Still one service; with no note anywhere, the refusal names no pid.
    let second = on_the_stick(&["serve"]);
    assert_eq!(second.status.code(), Some(1), "{}", second.stdout);
    assert!(
        second.stderr.contains("already running"),
        "{}",
        second.stderr
    );
    assert!(!second.stderr.contains("pid"), "{}", second.stderr);

    stop_service(&sandbox);
    let stopped = differences(&before, &everything_under(&stick));
    assert!(stopped.is_empty(), "stopped: {stopped:?}");
}
