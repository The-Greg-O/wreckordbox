//! Import (`tracks import`) where a second review found it wrong, each
//! through the real CLI and a service on a fixture Library: a path the file
//! system would not open is refused for that file, a track is stored as
//! the one file that was read, what the Library already holds is decided
//! at the write, folders named inside one another are walked by one rule
//! whatever their order, and a folder of too many audio files is refused
//! as that. Small generated files in temporary folders; never the real
//! Library, real audio or a Stick.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use crate::tracks_import::{audio, Rig};

use std::time::{Duration, Instant};

use serde_json::Value;

const FAULTS: &str = "WRECKORDBOX_LEDGER_FAULTS";

// Finding 1: a path the file system would not open is not imported.

#[cfg(unix)]
#[test]
fn a_path_the_file_system_opens_nothing_for_is_refused_for_that_file_alone() {
    let rig = Rig::new();
    let downloads = rig.downloads.path();
    rig.file("plain.wav", "Plain", "Ada Wren");
    let clip = rig.file("clip.wav", "Clip", "Ada Wren");
    let good = rig.file("good.wav", "Good", "Ada Wren");
    std::os::unix::fs::symlink(
        downloads.join("nowhere.wav"),
        downloads.join("dangling.wav"),
    )
    .unwrap();
    std::os::unix::fs::symlink(downloads.join("round.wav"), downloads.join("round.wav")).unwrap();
    // A file used as a folder, a file named as a folder, a link to nothing
    // and a link to itself: opening each fails.
    let through_a_file = format!("{}/plain.wav/../clip.wav", downloads.display());
    let as_a_folder = format!("{clip}/");
    let dangling = format!("{}/dangling.wav", downloads.display());
    let round = format!("{}/round.wav", downloads.display());
    for path in [&through_a_file, &as_a_folder, &dangling, &round] {
        assert!(std::fs::File::open(path).is_err(), "{path} opens");
    }
    let before = rig.total();

    for dry in [true, false] {
        let mut args = vec![
            "tracks",
            "import",
            through_a_file.as_str(),
            as_a_folder.as_str(),
            dangling.as_str(),
            round.as_str(),
            good.as_str(),
        ];
        if dry {
            args.push("--dry-run");
        }
        let answer = rig.ok(&args);
        let files = answer["files"].as_array().unwrap();
        assert_eq!(files.len(), 5, "{answer}");
        for (at, code) in [
            (0, "unreadable"),
            (1, "unreadable"),
            (2, "missing"),
            (3, "unreadable"),
        ] {
            assert_eq!(files[at]["outcome"], "skipped", "{answer}");
            assert_eq!(files[at]["code"], code, "{answer}");
            assert!(
                !files[at]["reason"].as_str().unwrap().is_empty(),
                "{answer}"
            );
            assert!(files[at].get("id").is_none(), "{answer}");
        }
        // The file beside them is not refused with them.
        let outcome = if dry { "would_import" } else { "imported" };
        assert_eq!(files[4]["outcome"], outcome, "{answer}");
    }
    assert_eq!(rig.total(), before + 1, "only the good file was imported");
    // `clip.wav` itself was never imported under another spelling.
    let dry = rig.ok(&["tracks", "import", &clip, "--dry-run"]);
    assert_eq!(dry["files"][0]["outcome"], "would_import", "{dry}");
}

// Finding 3: the track is the one file that was read.

#[cfg(unix)]
#[test]
fn a_file_replaced_before_the_write_is_stored_as_the_one_file_that_was_read() {
    use std::os::unix::fs::MetadataExt as _;
    let rig = Rig::new();
    let file = rig.file("swapped.wav", "The First", "Ada Wren");
    let first = std::fs::metadata(&file).unwrap();
    // Kept open, so the file system cannot give its number to the second.
    let _kept = std::fs::File::open(&file).unwrap();
    let hold = tempfile::tempdir().unwrap();
    let mut start = rig.sandbox.command();
    start
        .env(
            FAULTS,
            format!("hold_after_begin={}", hold.path().display()),
        )
        .args(["--json", "status"]);
    assert!(rig.sandbox.run(&mut start).status.success());

    let mut import = rig.sandbox.command();
    import.args(["--json", "tracks", "import", &file]);
    let child = import
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // The write has begun under the edit gate: another file takes the path.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !hold.path().join("begun").exists() {
        assert!(
            Instant::now() < deadline,
            "the import never began its write"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let other = rig.downloads.path().join("other.wav");
    audio(&other, "The Second, With A Longer Tag", "Ada Wren");
    std::fs::rename(&other, &file).unwrap();
    let second = std::fs::metadata(&file).unwrap();
    assert_ne!(second.ino(), first.ino());
    assert_ne!(second.len(), first.len());
    std::fs::write(hold.path().join("go"), b"").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();

    assert_eq!(answer["imported"], 1, "{answer}");
    assert_eq!(answer["files"][0]["title"], "The First", "{answer}");
    let id = answer["files"][0]["id"].as_str().unwrap();
    let db =
        rbl_db::Library::open(rig.sandbox.location().clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    let (title, size, file_id): (String, i64, String) = db
        .connection()
        .query_row(
            "SELECT Title, FileSize, rb_file_id FROM djmdContent WHERE ID = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(title, "The First");
    assert_eq!(size, i64::try_from(first.len()).unwrap());
    assert_eq!(
        file_id,
        first.ino().to_string(),
        "the file id of the file whose tags were read"
    );
}

// Finding 4: what the Library already holds is decided at the write.

/// A race, so not a certain reproduction: a track is removed while an
/// import that names its file is reading other files. Whichever comes
/// first, the answer must be true of the Library at the import's write: a
/// file answered as already held was held then (its removal came after),
/// and one that was not is imported, never skipped.
#[test]
fn a_track_removed_while_an_import_reads_is_never_answered_as_held_after_it_went() {
    let rig = Rig::new();
    let known = rig.file("known.wav", "Known", "Ada Wren");
    for attempt in 0..6_u64 {
        let held = rig.ok(&["tracks", "import", &known]);
        let id = held["files"][0]["id"].as_str().unwrap().to_owned();
        let folder = rig.downloads.path().join(format!("batch-{attempt}"));
        for at in 0..150 {
            audio(
                &folder.join(format!("{at:03}.wav")),
                &format!("Filler {attempt} {at}"),
                "Marlow Finch",
            );
        }

        let mut import = rig.sandbox.command();
        import.args([
            "--json",
            "tracks",
            "import",
            &known,
            folder.to_str().unwrap(),
        ]);
        let import = import
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(attempt * 3));
        let removed = rig.ok(&["tracks", "remove", &id, "--confirm"]);
        let output = import.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let answer: Value = serde_json::from_slice(&output.stdout).unwrap();

        let row = &answer["files"][0];
        assert_eq!(
            answer["imported"].as_u64().unwrap() + answer["already_in_library"].as_u64().unwrap(),
            151,
            "{answer}"
        );
        if row["outcome"] == "already_in_library" {
            assert_eq!(row["id"], id.as_str(), "{answer}");
            // Held at the import's write: the removal is the later edit.
            assert!(
                removed["generation"].as_u64().unwrap() > answer["generation"].as_u64().unwrap(),
                "attempt {attempt}: answered as held by a track already removed: {answer} {removed}"
            );
        } else {
            assert_eq!(row["outcome"], "imported", "attempt {attempt}: {answer}");
            assert_ne!(row["id"], id.as_str(), "{answer}");
            // Take it out again, so the next attempt starts the same.
            rig.ok(&["tracks", "remove", row["id"].as_str().unwrap(), "--confirm"]);
        }
    }
}

#[test]
fn an_import_of_only_files_the_library_holds_writes_no_run_and_no_generation() {
    let rig = Rig::new();
    let file = rig.file("held.wav", "Held", "Ada Wren");
    let first = rig.ok(&["tracks", "import", &file]);
    let runs = rig.ok(&["runs", "list"]);

    let again = rig.ok(&["tracks", "import", &file]);

    assert_eq!(again["already_in_library"], 1, "{again}");
    assert_eq!(again["files"][0]["id"], first["files"][0]["id"], "{again}");
    assert!(again.get("generation").is_none(), "{again}");
    assert_eq!(
        rig.ok(&["runs", "list"]),
        runs,
        "no Run for an import that added nothing"
    );
}

// Finding 5: folders named inside one another, by one rule in any order.

#[test]
fn a_folder_deeper_than_one_import_goes_is_reached_from_a_folder_named_nearer_in_any_order() {
    let rig = Rig::new();
    let top = rig.downloads.path().join("deep");
    let mut deep = top.clone();
    let mut nearer = top.clone();
    for level in 0..17 {
        deep = deep.join(format!("level-{level}"));
        if level == 2 {
            nearer = deep.clone();
        }
    }
    audio(&deep.join("buried.wav"), "Buried", "Ada Wren");
    let (top, nearer) = (top.to_str().unwrap(), nearer.to_str().unwrap());

    // Alone, the top folder is too deep to walk to its end.
    let alone = rig.refused(&["tracks", "import", top, "--dry-run"]);
    assert_eq!(alone["code"], "walk_limit", "{alone}");
    // With a folder nearer the file named too, every folder is within
    // reach of a folder named: the same answer whichever is named first.
    let parent_first = rig.ok(&["tracks", "import", top, nearer, "--dry-run"]);
    let child_first = rig.ok(&["tracks", "import", nearer, top, "--dry-run"]);
    assert_eq!(parent_first, child_first);
    assert_eq!(parent_first["would_import"], 1, "{parent_first}");
    assert_eq!(parent_first["files"].as_array().unwrap().len(), 1);
}

// Finding 7 of the first review, the rest: too many audio files is said.

#[test]
fn a_folder_of_far_too_many_audio_files_is_refused_as_too_many_files() {
    let rig = Rig::new();
    let vast = rig.downloads.path().join("vast");
    std::fs::create_dir_all(&vast).unwrap();
    // Never read: the import is refused while the folder is listed.
    for at in 0..20_001 {
        std::fs::write(vast.join(format!("{at}.wav")), b"").unwrap();
    }
    let before = rig.total();

    let refused = rig.refused(&["tracks", "import", vast.to_str().unwrap()]);

    assert_eq!(refused["code"], "too_many_files", "{refused}");
    assert!(
        refused["message"].as_str().unwrap().contains("(200)"),
        "{refused}"
    );
    assert_eq!(rig.total(), before, "nothing was imported");
}
