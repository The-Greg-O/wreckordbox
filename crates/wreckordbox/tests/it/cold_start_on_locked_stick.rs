//! A Library service on a Library kept on a locked Stick: starting it,
//! reading through it and stopping it leave the Stick byte for byte as it
//! was, and there is still one service per Library. Through the real
//! `wreckordbox` command; the fixture Library's folder stands in for the
//! Stick. Never a real Stick.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use crate::common;
use crate::tracks_import::Rig;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use common::Sandbox;

/// The service's lock file as builds before this one made it, and as this
/// one still makes it where writing is allowed.
const LOCK_FILE: &str = ".wreckordbox-service.lock";

/// Makes the fixture Library's folder stand in for a mounted Stick, locked
/// as every Stick is until the DJ unlocks it.
pub(crate) fn on_a_locked_stick(sandbox: &Sandbox) -> PathBuf {
    let library = sandbox.master_db().parent().unwrap().to_path_buf();
    std::fs::write(
        library.join(wreckordbox_stick_protection::STAND_IN_MARKER),
        b"",
    )
    .unwrap();
    library
}

/// Every file and folder under `root`, each file with its bytes. Nothing is
/// left out: what SQLite keeps beside a database counts too.
pub(crate) fn everything_under(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.insert(path.clone(), None);
                todo.push(path);
            } else {
                out.insert(path.clone(), Some(std::fs::read(&path).unwrap()));
            }
        }
    }
    out
}

/// What differs between two listings, by path.
pub(crate) fn differences(
    before: &BTreeMap<PathBuf, Option<Vec<u8>>>,
    after: &BTreeMap<PathBuf, Option<Vec<u8>>>,
) -> Vec<String> {
    let mut out = Vec::new();
    for (path, bytes) in after {
        match before.get(path) {
            None => out.push(format!("added {}", path.display())),
            Some(was) if was != bytes => out.push(format!("changed {}", path.display())),
            Some(_) => {}
        }
    }
    for path in before.keys().filter(|path| !after.contains_key(*path)) {
        out.push(format!("removed {}", path.display()));
    }
    out
}

pub(crate) fn socket(sandbox: &Sandbox) -> PathBuf {
    sandbox.config().socket_path(sandbox.location())
}

/// Stops the service running in `sandbox` and waits until it has let go.
pub(crate) fn stop_service(sandbox: &Sandbox) {
    let mut client = wreckordbox_service::Client::connect(&socket(sandbox))
        .expect("the command left a service running");
    let _ = client.stop();
    common::released::wait_until_released(sandbox, "the stopped service");
    assert!(
        wreckordbox_service::Client::connect(&socket(sandbox)).is_err(),
        "the service is gone"
    );
}

#[test]
fn starting_reading_and_stopping_a_service_leaves_a_locked_stick_byte_for_byte() {
    let rig = Rig::new();
    let file = rig.file("for-the-stick.wav", "For The Stick", "Ada Wren");
    let stick = on_a_locked_stick(&rig.sandbox);
    let before = everything_under(&stick);

    let cold: [(&str, &[&str], Option<&str>); 5] = [
        ("status", &["status"], None),
        ("a read", &["tracks", "list"], None),
        (
            "a refused write",
            &["tracks", "rate", "10003", "4"],
            Some("stick_protected"),
        ),
        (
            "a removal not confirmed",
            &["tracks", "remove", "10002"],
            None,
        ),
        (
            "a dry run of an import",
            &["tracks", "import", &file, "--dry-run"],
            None,
        ),
    ];
    for (what, args, refusal) in cold {
        assert!(
            wreckordbox_service::Client::connect(&socket(&rig.sandbox)).is_err(),
            "{what} starts its service cold"
        );
        match refusal {
            Some(code) => assert_eq!(rig.refused(args)["code"], code, "{what}"),
            None => {
                rig.ok(args);
            }
        }
        // While the service it started is still up, and once it is gone.
        let running = differences(&before, &everything_under(&stick));
        assert!(
            running.is_empty(),
            "{what}, its service running: {running:?}"
        );
        assert!(
            !wreckordbox_service::library_released(rig.sandbox.master_db()),
            "{what}: a service has the Library"
        );
        stop_service(&rig.sandbox);
        let stopped = differences(&before, &everything_under(&stick));
        assert!(
            stopped.is_empty(),
            "{what}, its service stopped: {stopped:?}"
        );
    }
}

/// A second `serve`, given a runtime directory and a state folder of its
/// own, so that nothing but the Library itself is shared with the first.
pub(crate) fn serve_from_elsewhere(sandbox: &Sandbox, elsewhere: &Path) -> common::Run {
    let output = sandbox
        .command()
        .env("WRECKORDBOX_RUNTIME_DIR", elsewhere.join("run"))
        .env("RBXPORT_STATE_DIR", elsewhere.join("state"))
        .env("XDG_STATE_HOME", elsewhere.join("xdg-state"))
        .env("XDG_RUNTIME_DIR", elsewhere.join("xdg-run"))
        .env("WRECKORDBOX_RELEASE_WAIT_SECS", "1")
        .arg("serve")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    common::Run {
        status: output.status,
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

#[test]
fn two_services_with_nothing_else_in_common_cannot_both_have_a_library_on_a_locked_stick() {
    let sandbox = Sandbox::new();
    let stick = on_a_locked_stick(&sandbox);
    let before = everything_under(&stick);
    let first = sandbox.status();
    let elsewhere = tempfile::tempdir().unwrap();

    let second = serve_from_elsewhere(&sandbox, elsewhere.path());

    assert_eq!(second.status.code(), Some(1), "{}", second.stdout);
    // It shares no folder with the first, so it cannot learn where the
    // first listens without a note on the Stick: it is refused all the
    // same, once its wait for the holder is over.
    assert!(second.stderr.contains("still holds"), "{}", second.stderr);
    assert_eq!(
        sandbox.status()["pid"],
        first["pid"],
        "the first is the one"
    );
    let changed = differences(&before, &everything_under(&stick));
    assert!(changed.is_empty(), "{changed:?}");
}

/// The same folders as the first service: the refusal can say who holds the
/// Library without anything having been written to the Stick.
#[test]
fn the_refusal_on_a_locked_stick_still_names_the_holder() {
    let sandbox = Sandbox::new();
    let stick = on_a_locked_stick(&sandbox);
    let first = sandbox.status();

    let second = sandbox.cli(&["serve"]);

    assert_eq!(second.status.code(), Some(1), "{}", second.stdout);
    assert!(
        second.stderr.contains("already running"),
        "{}",
        second.stderr
    );
    assert!(
        second.stderr.contains(&format!("pid {}", first["pid"])),
        "{}",
        second.stderr
    );
    assert!(!stick.join(LOCK_FILE).exists());
}

#[test]
fn a_service_started_while_the_stick_was_locked_is_still_the_one_after_it_is_unlocked() {
    let sandbox = Sandbox::new();
    let stick = on_a_locked_stick(&sandbox);
    let first = sandbox.status();
    let name = stick.file_name().unwrap().to_str().unwrap().to_owned();
    let unlocked = sandbox.cli(&["stick", "unlock", stick.to_str().unwrap(), "--name", &name]);
    assert!(unlocked.status.success(), "{}", unlocked.stderr);

    // With this sandbox's folders, and with none of them.
    let second = sandbox.cli(&["serve"]);
    assert_eq!(second.status.code(), Some(1), "{}", second.stdout);
    assert!(
        second.stderr.contains("already running"),
        "{}",
        second.stderr
    );
    let elsewhere = tempfile::tempdir().unwrap();
    let third = serve_from_elsewhere(&sandbox, elsewhere.path());
    assert_eq!(third.status.code(), Some(1), "{}", third.stdout);
    assert!(third.stderr.contains("still holds"), "{}", third.stderr);

    // The first is still the one, and now it may write.
    let rated = sandbox.cli(&["--json", "tracks", "rate", "10003", "4"]);
    assert!(rated.status.success(), "{}", rated.stderr);
    assert_eq!(sandbox.status()["pid"], first["pid"]);
}

/// The other way about: started while the Stick was unlocked, then locked.
#[test]
fn a_service_started_while_the_stick_was_unlocked_is_still_the_one_after_it_is_locked() {
    let sandbox = Sandbox::new();
    let stick = on_a_locked_stick(&sandbox);
    let name = stick.file_name().unwrap().to_str().unwrap().to_owned();
    let unlocked = sandbox.cli(&["stick", "unlock", stick.to_str().unwrap(), "--name", &name]);
    assert!(unlocked.status.success(), "{}", unlocked.stderr);
    let first = sandbox.status();
    assert!(
        stick.join(LOCK_FILE).exists(),
        "unlocked, the Stick is written as any folder is"
    );
    let locked = sandbox.cli(&["stick", "lock", stick.to_str().unwrap()]);
    assert!(locked.status.success(), "{}", locked.stderr);

    let second = sandbox.cli(&["serve"]);
    assert_eq!(second.status.code(), Some(1), "{}", second.stdout);
    assert!(
        second.stderr.contains("already running"),
        "{}",
        second.stderr
    );
    assert!(
        second.stderr.contains(&format!("pid {}", first["pid"])),
        "{}",
        second.stderr
    );
    let elsewhere = tempfile::tempdir().unwrap();
    let third = serve_from_elsewhere(&sandbox, elsewhere.path());
    assert_eq!(third.status.code(), Some(1), "{}", third.stdout);
    assert_eq!(sandbox.status()["pid"], first["pid"]);
}

/// A build from before this one knows only the lock file. Off a Stick the
/// two still keep each other out, whichever came first.
#[test]
fn a_holder_of_only_the_lock_file_keeps_this_build_out_and_is_kept_out_by_it() {
    let sandbox = Sandbox::new();
    let path = sandbox.master_db().with_file_name(LOCK_FILE);
    let open = || {
        std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .unwrap()
    };

    // The older build first.
    let older = open();
    older.try_lock().unwrap();
    assert!(!wreckordbox_service::library_released(sandbox.master_db()));
    let refused = sandbox
        .command()
        .env("WRECKORDBOX_RELEASE_WAIT_SECS", "1")
        .arg("serve")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(1));
    // Nothing answers for this holder, so it is waited for, then named.
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("still holds"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    drop(older);

    // This build first: what the older one would try is refused.
    let status = sandbox.status();
    let older = open();
    assert!(older.try_lock().is_err(), "the lock file is held");
    let note = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        note.lines().next(),
        Some(status["pid"].to_string().as_str()),
        "the note an older build reads: {note}"
    );
}

/// The Ledger's housekeeping as a service starts (settling an intent an
/// earlier service left into an entry) waits while the Library is on a
/// locked Stick: started cold and stopped, with the Sidecar kept on this
/// computer, the intent is as unsettled as it was and neither the Stick
/// nor the Sidecar has changed.
#[test]
fn a_cold_start_on_a_locked_stick_leaves_an_unsettled_intent_unsettled() {
    let sandbox = Sandbox::new();
    {
        let sidecar = wreckordbox_sidecar::Sidecar::open(&sandbox.sidecar_dir()).unwrap();
        let source = wreckordbox_sidecar::Source::new(wreckordbox_sidecar::SourceKind::Dj, "dj");
        sidecar
            .begin_intent(
                &wreckordbox_sidecar::ledger::Intent {
                    source: &source,
                    run: None,
                    description: "An edit an earlier service began",
                    command: None,
                    at: 1,
                },
                &[],
            )
            .unwrap();
    }
    let stick = on_a_locked_stick(&sandbox);
    let (stick_before, sidecar_before) = (everything_under(&stick), sandbox.sidecar_files());

    for args in [&["status"][..], &["tracks", "list"]] {
        let run = sandbox.cli(args);
        assert!(run.status.success(), "{args:?}: {}", run.stderr);
        stop_service(&sandbox);
    }

    let changed = differences(&stick_before, &everything_under(&stick));
    assert!(changed.is_empty(), "{changed:?}");
    assert!(
        sandbox.sidecar_files() == sidecar_before,
        "the Sidecar, and the intent in it, are as they were"
    );
    // Unlocked, the next edit settles it first.
    let name = stick.file_name().unwrap().to_str().unwrap().to_owned();
    let unlocked = sandbox.cli(&["stick", "unlock", stick.to_str().unwrap(), "--name", &name]);
    assert!(unlocked.status.success(), "{}", unlocked.stderr);
    let rated = sandbox.cli(&["--json", "tracks", "rate", "10003", "2"]);
    assert!(rated.status.success(), "{}", rated.stderr);
    let runs = sandbox.cli(&["--json", "runs", "list"]);
    assert!(
        runs.stdout.contains("An edit an earlier service began"),
        "{}{}",
        runs.stdout,
        runs.stderr
    );
}
