//! Import (`tracks import`) where a review found it wrong, each through the
//! real CLI and a service on a fixture Library: a path means the file the
//! file system opens for it, an import into an open Run counts toward its
//! backup, the Ledger names what was added, a pending recording is said,
//! tags are read once, a folder walk that is cut short refuses the call,
//! and the answers about copies and missing files are true. Small generated
//! files in temporary folders; never the real Library, real audio or a
//! Stick.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use crate::common;
use crate::tracks_import::{audio, snapshot, Rig};

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::Sandbox;
use serde_json::{json, Value};

const FAULTS: &str = "WRECKORDBOX_LEDGER_FAULTS";

fn row<'a>(answer: &'a Value, name: &str) -> &'a Value {
    answer["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"].as_str().unwrap().ends_with(name))
        .unwrap_or_else(|| panic!("no row for {name}: {answer}"))
}

/// Stops the service running in `sandbox` and waits until it is gone.
fn stop_service(sandbox: &Sandbox) {
    if let Ok(mut client) =
        wreckordbox_service::Client::connect(&sandbox.config().socket_path(sandbox.location()))
    {
        let _ = client.stop();
    }
    common::released::wait_until_released(sandbox, "the stopped service");
}

fn run_started(rig: &Rig) -> String {
    rig.ok(&[
        "runs",
        "start",
        "--source",
        "agent:crate-digger",
        "--description",
        "Add some downloads",
    ])["id"]
        .as_i64()
        .unwrap()
        .to_string()
}

// Finding 2: a path means the file the file system opens for it.

#[cfg(unix)]
#[test]
fn a_path_through_a_linked_folder_imports_the_file_that_path_opens() {
    let rig = Rig::new();
    let downloads = rig.downloads.path();
    // `link/..` is `real`, not `downloads`: the link points a level down.
    audio(
        &downloads.join("real/clip.wav"),
        "The One Meant",
        "Ada Wren",
    );
    audio(&downloads.join("clip.wav"), "Another Song", "Ada Wren");
    std::fs::create_dir_all(downloads.join("real/inner")).unwrap();
    std::os::unix::fs::symlink(downloads.join("real/inner"), downloads.join("link")).unwrap();
    let given = format!("{}/link/../clip.wav", downloads.display());
    assert_eq!(
        std::fs::read(&given).unwrap(),
        std::fs::read(downloads.join("real/clip.wav")).unwrap(),
        "what the file system opens for the path"
    );

    let dry = rig.ok(&["tracks", "import", &given, "--dry-run"]);
    assert_eq!(dry["files"][0]["title"], "The One Meant", "{dry}");
    let answer = rig.ok(&["tracks", "import", &given]);

    let file = &answer["files"][0];
    assert_eq!(file["outcome"], "imported", "{answer}");
    assert_eq!(file["title"], "The One Meant", "{answer}");
    // The answer and the Library both name the file that was read.
    let shown = rig.ok(&["tracks", "show", file["id"].as_str().unwrap()]);
    assert_eq!(shown["location"], file["path"], "{shown}");
    assert_eq!(
        std::fs::canonicalize(file["path"].as_str().unwrap()).unwrap(),
        std::fs::canonicalize(downloads.join("real/clip.wav")).unwrap(),
        "{answer}"
    );
    assert!(!file["path"].as_str().unwrap().contains(".."), "{answer}");
    // The same path again is the same file: already in the Library.
    let again = rig.ok(&["tracks", "import", &given]);
    assert_eq!(again["files"][0]["outcome"], "already_in_library");
    assert_eq!(again["files"][0]["id"], file["id"], "{again}");
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_not_unicode_is_refused_for_that_file_and_no_other_is_imported_for_it() {
    use std::os::unix::ffi::OsStrExt as _;
    let rig = Rig::new();
    // The file the argument's lossy text would name.
    let decoy = rig.file("b\u{fffd}d.wav", "The Decoy", "Ada Wren");
    let good = rig.file("good.wav", "Good", "Ada Wren");
    let mut bytes = rig.downloads.path().as_os_str().as_bytes().to_vec();
    bytes.extend_from_slice(b"/b\xffd.wav");
    let before = rig.total();

    let mut command = rig.sandbox.command();
    command
        .args(["--json", "tracks", "import"])
        .arg(std::ffi::OsStr::from_bytes(&bytes))
        .arg(&good);
    let run = rig.sandbox.run(&mut command);
    assert!(run.status.success(), "{}{}", run.stdout, run.stderr);
    let answer = run.json();

    let files = answer["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "{answer}");
    assert_eq!(files[0]["outcome"], "skipped", "{answer}");
    assert_eq!(files[0]["code"], "not_representable", "{answer}");
    assert!(files[0].get("id").is_none(), "{answer}");
    assert_eq!(files[1]["outcome"], "imported", "{answer}");
    assert_eq!(files[1]["title"], "Good", "{answer}");
    assert_eq!(rig.total(), before + 1);
    // The decoy is still not in the Library.
    let dry = rig.ok(&["tracks", "import", &decoy, "--dry-run"]);
    assert_eq!(dry["files"][0]["outcome"], "would_import", "{dry}");
}

// Finding 3: additions count toward a large Run's backup.

#[test]
fn an_import_into_an_open_run_counts_toward_the_runs_backup() {
    let rig = Rig::new();
    std::fs::create_dir_all(rig.sandbox.sidecar_dir()).unwrap();
    std::fs::write(
        rig.sandbox.sidecar_dir().join("projection-policy.toml"),
        "[backup]\nabove_tracks = 1\n",
    )
    .unwrap();
    let files = [
        rig.file("one.wav", "One", "Ada Wren"),
        rig.file("two.wav", "Two", "Ada Wren"),
        rig.file("three.wav", "Three", "Ada Wren"),
    ];
    let run = run_started(&rig);
    let backups = || -> usize {
        std::fs::read_dir(rig.sandbox.state_dir())
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("rbexport-"))
            .count()
    };
    assert_eq!(backups(), 0);

    let answer = rig.ok(&[
        "tracks", "import", &files[0], &files[1], &files[2], "--run", &run,
    ]);

    assert_eq!(answer["imported"], 3, "{answer}");
    assert_eq!(answer["large_run"]["tracks"], 3, "{answer}");
    assert_eq!(answer["large_run"]["run_tracks"], 3, "{answer}");
    let path = answer["large_run"]["backup"]["path"]
        .as_str()
        .unwrap_or_else(|| panic!("no backup before the import: {answer}"))
        .to_owned();
    assert_eq!(backups(), 1);
    // The Run's later writes are counted with the tracks it added.
    rig.ok(&["tracks", "rate", "10001", "3", "--run", &run]);
    let shown = rig.ok(&["runs", "show", &run]);
    let decided = &shown["entries"][1]["command"]["args"]["large_run"];
    assert_eq!(decided["run_tracks"], 4, "{shown}");
    assert_eq!(decided["run_backup"], json!(path), "{shown}");
    assert_eq!(backups(), 1);
}

// Finding 4: the Ledger names each added track and its path.

#[test]
fn the_ledger_names_each_added_track_and_its_path_in_the_callers_run() {
    let rig = Rig::new();
    let folder = rig.downloads.path().join("bought");
    audio(&folder.join("a-side.wav"), "Low Tide", "Marlow Finch");
    audio(&folder.join("b-side.wav"), "Tin Roof", "Marlow Finch");
    std::fs::write(folder.join("broken.mp3"), b"this is not an mp3").unwrap();
    let run = run_started(&rig);

    let answer = rig.ok(&["tracks", "import", folder.to_str().unwrap(), "--run", &run]);

    assert_eq!(answer["imported"], 2, "{answer}");
    assert_eq!(answer["skipped"], 1, "{answer}");
    let expected: Vec<Value> = ["a-side.wav", "b-side.wav"]
        .iter()
        .map(|name| {
            let row = row(&answer, name);
            json!({"track": row["id"], "path": row["path"]})
        })
        .collect();
    let shown = rig.ok(&["runs", "show", &run]);
    let entries = shown["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{shown}");
    assert_eq!(entries[0]["payload"]["added"], json!(expected), "{shown}");
    assert_eq!(entries[0]["reversible"], false, "{shown}");
    assert_eq!(entries[0]["source"]["name"], "crate-digger", "{shown}");
    // Still nothing Unwind can reverse.
    rig.ok(&["runs", "finish", &run]);
    let plan = rig.ok(&["runs", "unwind", &run, "--dry-run"]);
    assert_eq!(plan["reversed"], 0, "{plan}");
}

// Finding 5: a recording that is pending is said.

#[test]
fn an_import_whose_ledger_entry_could_not_be_written_says_its_recording_is_pending() {
    let rig = Rig::new();
    let file = rig.file("kept.wav", "Kept", "Ada Wren");
    let mut command = rig.sandbox.command();
    command
        .env(FAULTS, "fail_append=1")
        .args(["--json", "tracks", "import", &file]);
    let run = rig.sandbox.run(&mut command);
    assert!(run.status.success(), "{}{}", run.stdout, run.stderr);
    let answer = run.json();

    assert_eq!(answer["imported"], 1, "{answer}");
    assert_eq!(answer["recording_pending"], true, "{answer}");
    assert!(
        answer["warning"].as_str().unwrap().contains("Ledger"),
        "{answer}"
    );
    // An import that was recorded does not say so.
    let other = rig.file("other.wav", "Other", "Ada Wren");
    let fine = rig.ok(&["tracks", "import", &other, "--dry-run"]);
    assert!(fine.get("warning").is_none(), "{fine}");
}

// Finding 6: tags are read once, and nothing is told when nothing is added.

#[test]
fn a_file_is_read_once_so_one_removed_before_the_write_is_imported_as_it_was_read() {
    let rig = Rig::new();
    let file = rig.file("fleeting.wav", "Fleeting", "Ada Wren");
    let hold = tempfile::tempdir().unwrap();
    // The service every command here uses holds each write once begun.
    let mut first = rig.sandbox.command();
    first
        .env(
            FAULTS,
            format!("hold_after_begin={}", hold.path().display()),
        )
        .args(["--json", "status"]);
    assert!(rig.sandbox.run(&mut first).status.success());
    let mut watcher = rig.sandbox.client();
    watcher.subscribe().unwrap();
    common::barrier::settle(&mut watcher);

    let mut import = rig.sandbox.command();
    import.args(["--json", "tracks", "import", &file]);
    let child = import
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // The write has begun under the edit gate: the file goes now.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !hold.path().join("begun").exists() {
        assert!(
            Instant::now() < deadline,
            "the import never began its write"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::remove_file(&file).unwrap();
    std::fs::write(hold.path().join("go"), b"").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();

    let changes = common::barrier::library_changes(&mut watcher);
    if answer["imported"] == 0 {
        // Nothing added: nothing told, and no new generation answered.
        assert!(changes.is_empty(), "{answer} told {changes:?}");
        assert!(answer.get("generation").is_none(), "{answer}");
    }
    // What was read is what is written: the file is not read again under
    // the gate, so the track is added with the tags it had.
    assert_eq!(answer["imported"], 1, "{answer}");
    assert_eq!(answer["files"][0]["title"], "Fleeting", "{answer}");
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(
        answer["generation"], changes[0].data["generation"],
        "{answer}"
    );
}

// Finding 7: folders are walked once, and a walk cut short refuses the call.

#[test]
fn folders_named_again_or_inside_one_another_are_walked_once_and_hide_no_file() {
    let rig = Rig::new();
    let downloads = rig.downloads.path();
    let first = rig.file("first.wav", "First", "Ada Wren");
    // Many entries, none audio: named a hundred times over.
    let clutter = downloads.join("clutter");
    std::fs::create_dir_all(&clutter).unwrap();
    for at in 0..5_001 {
        std::fs::write(clutter.join(format!("{at}.txt")), b"").unwrap();
    }
    let bought = downloads.join("bought");
    audio(
        &bought.join("deeper/a-side.wav"),
        "Low Tide",
        "Marlow Finch",
    );
    audio(&bought.join("b-side.wav"), "Tin Roof", "Marlow Finch");
    let mut args = vec!["tracks", "import", first.as_str()];
    let clutter = clutter.to_str().unwrap();
    args.extend(std::iter::repeat_n(clutter, 101));
    let deeper = bought.join("deeper");
    args.extend([
        deeper.to_str().unwrap(),
        bought.to_str().unwrap(),
        bought.to_str().unwrap(),
    ]);

    let answer = rig.ok(&args);

    assert_eq!(answer["imported"], 3, "{answer}");
    let files = answer["files"].as_array().unwrap();
    // One row for the folder with nothing in it, however often it is named.
    assert_eq!(files.len(), 4, "{answer}");
    assert_eq!(row(&answer, "clutter")["code"], "no_audio_files");
    assert_eq!(row(&answer, "a-side.wav")["outcome"], "imported");
    assert_eq!(row(&answer, "b-side.wav")["outcome"], "imported");
}

#[test]
fn a_walk_cut_short_by_a_limit_refuses_the_whole_import_and_says_which() {
    let rig = Rig::new();
    let downloads = rig.downloads.path();
    let first = rig.file("first.wav", "First", "Ada Wren");
    let before = rig.total();

    // More entries than one import looks at.
    let vast = downloads.join("vast");
    std::fs::create_dir_all(&vast).unwrap();
    for at in 0..20_001 {
        std::fs::write(vast.join(format!("{at}.txt")), b"").unwrap();
    }
    let refused = rig.refused(&["tracks", "import", &first, vast.to_str().unwrap()]);
    assert_eq!(refused["code"], "walk_limit", "{refused}");
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("20000 entries"),
        "{refused}"
    );
    assert_eq!(rig.total(), before, "nothing was imported");

    // Folders nested deeper than one import goes.
    let mut deep = downloads.join("deep");
    for level in 0..17 {
        deep = deep.join(format!("level-{level}"));
    }
    audio(&deep.join("buried.wav"), "Buried", "Ada Wren");
    let top = downloads.join("deep");
    let refused = rig.refused(&["tracks", "import", &first, top.to_str().unwrap()]);
    assert_eq!(refused["code"], "walk_limit", "{refused}");
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("16 folders deep"),
        "{refused}"
    );
    // A dry run is refused the same way: its answer would hide files too.
    let dry = rig.refused(&["tracks", "import", top.to_str().unwrap(), "--dry-run"]);
    assert_eq!(dry["code"], "walk_limit", "{dry}");
    assert_eq!(rig.total(), before, "nothing was imported");
}

// Finding 8: answers that mislead.

#[test]
fn titles_with_nothing_to_compare_are_not_called_copies() {
    let rig = Rig::new();
    let held = rig.file("bangs.wav", "!!!", "Ada Wren");
    rig.ok(&["tracks", "import", &held]);
    let other = rig.file("queries.wav", "???", "Ada Wren");

    let dry = rig.ok(&["tracks", "import", &other, "--dry-run"]);

    assert_eq!(dry["files"][0]["outcome"], "would_import", "{dry}");
    assert!(dry["files"][0].get("likely_copies").is_none(), "{dry}");
}

#[test]
fn a_track_in_the_library_whose_file_has_gone_is_answered_with_its_id() {
    let rig = Rig::new();
    let file = rig.file("moved-away.wav", "Moved Away", "Ada Wren");
    let id = rig.ok(&["tracks", "import", &file])["files"][0]["id"].clone();
    std::fs::remove_file(&file).unwrap();

    for dry in [true, false] {
        let mut args = vec!["tracks", "import", file.as_str()];
        if dry {
            args.push("--dry-run");
        }
        let answer = rig.ok(&args);
        let row = &answer["files"][0];
        assert_eq!(row["outcome"], "already_in_library", "{answer}");
        assert_eq!(row["id"], id, "{answer}");
        assert_eq!(row["title"], "Moved Away", "{answer}");
        assert!(
            row["note"].as_str().unwrap().contains("missing"),
            "{answer}"
        );
    }
}

// The two the review found untested.

#[test]
fn an_import_into_a_library_on_a_locked_stick_is_refused_and_nothing_is_written() {
    let rig = Rig::new();
    let file = rig.file("for-the-stick.wav", "For The Stick", "Ada Wren");
    // The fixture Library's folder stands in for a mounted, locked Stick.
    let library = rig.sandbox.master_db().parent().unwrap().to_path_buf();
    std::fs::write(
        library.join(wreckordbox_stick_protection::STAND_IN_MARKER),
        b"",
    )
    .unwrap();
    let before = std::fs::read(rig.sandbox.master_db()).unwrap();
    let total = rig.total();

    let refused = rig.refused(&["tracks", "import", &file]);

    assert_eq!(refused["code"], "stick_protected", "{refused}");
    assert_eq!(rig.total(), total);
    assert_eq!(
        std::fs::read(rig.sandbox.master_db()).unwrap(),
        before,
        "not a byte of the Library changed"
    );
    // A dry run is a read: it answers.
    let dry = rig.ok(&["tracks", "import", &file, "--dry-run"]);
    assert_eq!(dry["files"][0]["outcome"], "would_import", "{dry}");
    assert_eq!(std::fs::read(rig.sandbox.master_db()).unwrap(), before);
}

/// Every file under the sandbox by its path, the audio left out of nothing.
fn everything(rig: &Rig) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut all = snapshot(rig.sandbox.path());
    all.extend(snapshot(rig.downloads.path()));
    // A service's own socket and its lock on the Library come and go with
    // it, whatever command started it.
    all.retain(|path, _| !is_the_services(path, &rig.sandbox));
    all
}

fn is_the_services(path: &Path, sandbox: &Sandbox) -> bool {
    path.starts_with(sandbox.runtime_dir())
        || path
            .file_name()
            .is_some_and(|name| name == ".wreckordbox-service.lock")
}

/// Starting a service writes what any cold-started command writes (the
/// Library's service lock, start-up recovery): that is the service's, and
/// not this test's. What it checks is that a dry run of an import, started
/// cold, writes nothing more than a cold-started read does.
#[test]
fn a_cold_started_dry_run_writes_nothing_a_cold_started_read_does_not() {
    let rig = Rig::new();
    let known = rig.file("known.wav", "Known", "Ada Wren");
    rig.ok(&["tracks", "import", &known]);
    let fresh = rig.file("fresh.wav", "Fresh", "Ada Wren");
    stop_service(&rig.sandbox);
    // A read, started cold, and what it leaves.
    rig.total();
    stop_service(&rig.sandbox);
    let after_a_read = everything(&rig);

    let dry = rig.ok(&["tracks", "import", &known, &fresh, "--dry-run"]);
    stop_service(&rig.sandbox);

    assert_eq!(dry["would_import"], 1, "{dry}");
    assert_eq!(dry["already_in_library"], 1, "{dry}");
    let after = everything(&rig);
    let changed: Vec<&PathBuf> = after
        .iter()
        .filter(|(path, bytes)| after_a_read.get(*path) != Some(bytes))
        .map(|(path, _)| path)
        .chain(
            after_a_read
                .keys()
                .filter(|path| !after.contains_key(*path)),
        )
        .collect();
    assert!(changed.is_empty(), "a cold dry run changed {changed:?}");
}
