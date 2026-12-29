//! A copy of the Library (wbx-689): made consistently with its `-wal`,
//! atomically (a cancelled or failed copy leaves nothing and never opens),
//! and found by `locate` whenever the window chose it.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use rbl_db::fixture::{self, Shape, FIXTURE_PASSPHRASE};
use rbl_db::library_copy::{
    self, copy_rules_apply, existing_copy, make_copy, read_choice, record_choice, CopyError, Which,
    COPY_FOLDER, MARKER_FILE, PARTIAL_FOLDER, SIDECAR_FOLDER,
};
use rbl_db::locate::{locate_with, use_default_with, Located, Sources};
use rbl_db::{Library, LibraryLocation, OpenMode};

/// A keyed connection to `location`'s database, in WAL mode with
/// checkpoints off, so what it writes stays in `master.db-wal`.
fn wal_connection(location: &LibraryLocation) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(&location.master_db).unwrap();
    rbl_db::cipher::ready().unwrap();
    conn.pragma_update(None, "cipher", "sqlcipher").unwrap();
    conn.pragma_update(None, "legacy", 4).unwrap();
    conn.pragma_update(None, "key", FIXTURE_PASSPHRASE).unwrap();
    let mode: String = conn
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode.to_lowercase(), "wal");
    conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    conn
}

fn content_count(location: &LibraryLocation) -> i64 {
    let library = Library::open(location.clone(), OpenMode::ReadOnly).unwrap();
    library
        .connection()
        .query_row("SELECT COUNT(*) FROM djmdContent", [], |row| row.get(0))
        .unwrap()
}

/// A fixture Library in `dir` with analysis, a playlist file and a Sidecar.
fn library_in(dir: &Path) -> LibraryLocation {
    std::fs::create_dir_all(dir).unwrap();
    let location = fixture::build(
        dir,
        Shape {
            tracks: 6,
            ..Shape::default()
        },
    )
    .unwrap();
    std::fs::create_dir_all(location.share_root.join("PIONEER/USBANLZ/abc")).unwrap();
    std::fs::write(
        location.share_root.join("PIONEER/USBANLZ/abc/ANLZ0000.DAT"),
        vec![7; 3 << 20],
    )
    .unwrap();
    std::fs::write(dir.join("masterPlaylists6.xml"), b"<playlists/>").unwrap();
    std::fs::create_dir_all(dir.join(SIDECAR_FOLDER).join("work")).unwrap();
    std::fs::write(dir.join(SIDECAR_FOLDER).join("sidecar.db"), b"sidecar").unwrap();
    std::fs::write(dir.join(SIDECAR_FOLDER).join("work/scratch"), b"scratch").unwrap();
    for regenerable in ["renders", "cache"] {
        std::fs::create_dir_all(dir.join(SIDECAR_FOLDER).join(regenerable)).unwrap();
        std::fs::write(
            dir.join(SIDECAR_FOLDER).join(regenerable).join("made"),
            b"again",
        )
        .unwrap();
    }
    std::fs::write(dir.join(SIDECAR_FOLDER).join("sidecar.db-shm"), b"index").unwrap();
    location
}

fn never(_: &Path) -> rbl_db::Result<()> {
    Ok(())
}

#[test]
fn the_copy_holds_what_is_still_in_the_wal_with_the_analysis_and_the_sidecar() {
    let root = tempfile::tempdir().unwrap();
    let source = library_in(&root.path().join("real"));
    let before = content_count(&source);

    // A change still only in the -wal: held open, never checkpointed.
    let conn = wal_connection(&source);
    conn.execute("UPDATE djmdContent SET Title = 'only in the wal' WHERE ID = (SELECT MIN(ID) FROM djmdContent)", [])
        .unwrap();
    conn.execute(
        "DELETE FROM djmdContent WHERE ID = (SELECT MAX(ID) FROM djmdContent)",
        [],
    )
    .unwrap();
    let wal = source.master_db.with_file_name("master.db-wal");
    assert!(
        std::fs::metadata(&wal).unwrap().len() > 0,
        "the change is in the -wal"
    );

    let data = root.path().join("data");
    let mut heard = Vec::new();
    let mut published_with = None;
    let copy = make_copy(
        &source,
        &data,
        &AtomicBool::new(false),
        |progress| heard.push(progress),
        |folder| {
            published_with = Some(folder.to_path_buf());
            assert!(
                folder.join(MARKER_FILE).is_file(),
                "the marker is in before it is published"
            );
            Ok(())
        },
    )
    .unwrap();
    drop(conn);

    assert_eq!(copy.master_db, data.join(COPY_FOLDER).join("master.db"));
    assert_eq!(published_with, Some(data.join(PARTIAL_FOLDER)));
    assert!(!data.join(PARTIAL_FOLDER).exists());
    assert!(!copy.is_real_install, "rekordbox never sees the copy");
    assert_eq!(
        content_count(&copy),
        before - 1,
        "the delete in the -wal is in the copy"
    );
    let library = Library::open(copy.clone(), OpenMode::ReadOnly).unwrap();
    let titles: i64 = library
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM djmdContent WHERE Title = 'only in the wal'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(titles, 1);

    let copied = data.join(COPY_FOLDER);
    assert_eq!(
        std::fs::read(copied.join("share/PIONEER/USBANLZ/abc/ANLZ0000.DAT"))
            .unwrap()
            .len(),
        3 << 20
    );
    assert!(copied.join("masterPlaylists6.xml").is_file());
    assert_eq!(
        std::fs::read(copied.join(SIDECAR_FOLDER).join("sidecar.db")).unwrap(),
        b"sidecar"
    );
    for skipped in ["work", "renders", "cache", "sidecar.db-shm"] {
        assert!(
            !copied.join(SIDECAR_FOLDER).join(skipped).exists(),
            "{skipped} can be made again and is not copied"
        );
    }
    // The database is copied as one file: what was in the -wal is in it.
    assert!(!copied.join("master.db-journal").exists());
    assert!(std::fs::metadata(copied.join("master.db-wal")).map_or(true, |meta| meta.len() == 0));
    let last = heard.last().unwrap();
    assert_eq!(last.copied, last.total);
    assert!(last.total > 3 << 20);

    assert!(copy_rules_apply(&copy));
    assert!(!copy_rules_apply(&source));
}

#[test]
fn a_cancelled_copy_leaves_nothing() {
    let root = tempfile::tempdir().unwrap();
    let source = library_in(&root.path().join("real"));
    let data = root.path().join("data");
    let cancel = AtomicBool::new(false);
    let made = make_copy(
        &source,
        &data,
        &cancel,
        |progress| {
            if progress.copied > 0 {
                cancel.store(true, Ordering::SeqCst);
            }
        },
        never,
    );
    assert!(matches!(made, Err(CopyError::Cancelled)), "{made:?}");
    assert!(!data.join(COPY_FOLDER).exists());
    assert!(!data.join(PARTIAL_FOLDER).exists());
    assert_eq!(existing_copy(&data), None);
}

#[test]
fn a_copy_that_does_not_open_is_never_published_or_located() {
    let root = tempfile::tempdir().unwrap();
    let real = root.path().join("Pioneer/rekordbox");
    std::fs::create_dir_all(real.join("share")).unwrap();
    std::fs::write(
        real.join("master.db"),
        b"this is not a database at all, not even close....",
    )
    .unwrap();
    let source = LibraryLocation {
        master_db: real.join("master.db"),
        share_root: real.join("share"),
        passphrase: FIXTURE_PASSPHRASE.into(),
        is_real_install: false,
    };
    let sources = Sources::under(root.path());
    let data = sources.app_data.clone().unwrap();
    let made = make_copy(&source, &data, &AtomicBool::new(false), |_| {}, never);
    assert!(matches!(made, Err(CopyError::Failed(_))), "{made:?}");
    assert!(!data.join(COPY_FOLDER).exists());
    assert!(!data.join(PARTIAL_FOLDER).exists());

    // With the copy chosen and none there, the rekordbox Library is never
    // opened in its place.
    record_choice(&data, Which::Copy).unwrap();
    match locate_with(&sources).unwrap() {
        Located::CopyMissing { master_db } => {
            assert_eq!(master_db, data.join(COPY_FOLDER).join("master.db"))
        }
        other => panic!("expected the copy to be reported missing, got {other:?}"),
    }
}

#[test]
fn a_failure_in_publishing_leaves_nothing() {
    let root = tempfile::tempdir().unwrap();
    let source = library_in(&root.path().join("real"));
    let data = root.path().join("data");
    let made = make_copy(
        &source,
        &data,
        &AtomicBool::new(false),
        |_| {},
        |_| {
            Err(rbl_db::DbError::Open(
                "the protection record could not be written".into(),
            ))
        },
    );
    assert!(matches!(made, Err(CopyError::Failed(_))), "{made:?}");
    assert!(!data.join(COPY_FOLDER).exists());
    assert!(!data.join(PARTIAL_FOLDER).exists());
}

/// What every process finds (the window, the service, the command line and
/// the MCP server all go through `locate`): the Library the window chose.
#[test]
fn locate_follows_the_windows_choice_both_ways() {
    let root = tempfile::tempdir().unwrap();
    let sources = Sources::under(root.path());
    let real = library_in(&sources.default_dir);
    let data = sources.app_data.clone().unwrap();

    // No choice yet: the rekordbox Library, as before.
    assert_eq!(read_choice(&data), None);
    let found = |sources: &Sources| match locate_with(sources).unwrap() {
        Located::Found { location } => location,
        other => panic!("expected a Library, got {other:?}"),
    };
    assert_eq!(found(&sources).master_db, real.master_db);

    let copy = make_copy(&real, &data, &AtomicBool::new(false), |_| {}, never).unwrap();
    record_choice(&data, Which::Copy).unwrap();
    let located = found(&sources);
    assert_eq!(located.master_db, copy.master_db);
    assert!(!located.is_real_install);
    assert!(library_copy::is_copy(&located));

    record_choice(&data, Which::Real).unwrap();
    assert_eq!(found(&sources).master_db, real.master_db);
    assert!(existing_copy(&data).is_some(), "the copy is kept on disk");

    // Back to the copy, then rekordbox's "use the default drive": the
    // rekordbox Library, and the choice says so.
    record_choice(&data, Which::Copy).unwrap();
    use_default_with(&sources).unwrap();
    assert_eq!(read_choice(&data), Some(Which::Real));
    assert_eq!(found(&sources).master_db, real.master_db);
}

#[test]
fn a_second_copy_keeps_the_first() {
    let root = tempfile::tempdir().unwrap();
    let source = library_in(&root.path().join("real"));
    let data = root.path().join("data");
    let first = make_copy(&source, &data, &AtomicBool::new(false), |_| {}, never).unwrap();
    std::fs::write(first.master_db.with_file_name("kept"), b"").unwrap();
    let second = make_copy(&source, &data, &AtomicBool::new(false), |_| {}, never).unwrap();
    assert_eq!(first.master_db, second.master_db);
    assert!(second.master_db.with_file_name("kept").is_file());
}

/// A write still in progress when the copy is taken (another program's
/// open transaction) is not in the copy, and does not stop it: the copy is
/// SQLite's consistent snapshot, not the files as they lay mid-change.
#[test]
fn a_write_in_progress_is_not_in_the_copy_and_does_not_stop_it() {
    let root = tempfile::tempdir().unwrap();
    let source = library_in(&root.path().join("real"));
    let before = content_count(&source);

    // Another program (say rekordboxAgent) has the database open, mid-write.
    let writer = wal_connection(&source);
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    writer
        .execute(
            "DELETE FROM djmdContent WHERE ID = (SELECT MAX(ID) FROM djmdContent)",
            [],
        )
        .unwrap();
    let source_folder = std::fs::read_dir(source.master_db.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<std::collections::BTreeSet<_>>();

    let data = root.path().join("data");
    let copy = make_copy(&source, &data, &AtomicBool::new(false), |_| {}, never).unwrap();
    assert_eq!(
        content_count(&copy),
        before,
        "the uncommitted delete is not in the copy"
    );
    writer.execute_batch("COMMIT").unwrap();
    drop(writer);
    assert_eq!(content_count(&source), before - 1);
    assert_eq!(
        content_count(&copy),
        before,
        "the copy is apart from the Library"
    );

    // The copy wrote nothing of its own beside the rekordbox Library.
    let after = std::fs::read_dir(source.master_db.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != "master.db-shm" && name != "master.db-wal")
        .collect::<std::collections::BTreeSet<_>>();
    let before_names = source_folder
        .into_iter()
        .filter(|name| name != "master.db-shm" && name != "master.db-wal")
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(after, before_names);
}

/// The copy chosen and its database or its marker gone: reported as the
/// copy missing, with a plain reason, never the rekordbox Library in its
/// place; the copy's own location is never taken for rekordbox's install.
#[test]
fn a_chosen_copy_that_is_not_there_whole_is_reported_never_replaced_by_the_real_library() {
    let root = tempfile::tempdir().unwrap();
    let sources = Sources::under(root.path());
    let real = library_in(&sources.default_dir);
    let data = sources.app_data.clone().unwrap();
    let copy = make_copy(&real, &data, &AtomicBool::new(false), |_| {}, never).unwrap();
    record_choice(&data, Which::Copy).unwrap();
    assert!(
        !sources
            .location_of(&copy.master_db)
            .unwrap()
            .is_real_install
    );

    for gone in ["master.db", MARKER_FILE] {
        let file = data.join(COPY_FOLDER).join(gone);
        let aside = file.with_extension("aside");
        std::fs::rename(&file, &aside).unwrap();
        let located = locate_with(&sources).unwrap();
        let Located::CopyMissing { master_db } = &located else {
            panic!("{gone} gone: expected the copy reported missing, got {located:?}");
        };
        assert_eq!(*master_db, copy.master_db);
        let why = located.into_location().unwrap_err().to_string();
        assert!(
            why.contains("copy of your Library") && why.contains("real Library is not opened"),
            "{why}"
        );
        std::fs::rename(&aside, &file).unwrap();
    }
    assert!(matches!(
        locate_with(&sources).unwrap(),
        Located::Found { .. }
    ));
}

/// "Make a copy" again after the copy went missing: the incomplete folder
/// is set aside beside the new copy, never deleted, and the new copy opens.
#[test]
fn an_incomplete_copy_is_set_aside_not_deleted_when_a_new_one_is_made() {
    let root = tempfile::tempdir().unwrap();
    let source = library_in(&root.path().join("real"));
    let data = root.path().join("data");
    let first = make_copy(&source, &data, &AtomicBool::new(false), |_| {}, never).unwrap();
    std::fs::remove_file(first.master_db.with_file_name(MARKER_FILE)).unwrap();
    assert_eq!(existing_copy(&data), None);
    let second = make_copy(&source, &data, &AtomicBool::new(false), |_| {}, never).unwrap();
    assert_eq!(existing_copy(&data), Some(second.master_db.clone()));
    let aside: Vec<_> = std::fs::read_dir(&data)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("library-copy.set-aside")
        })
        .collect();
    assert_eq!(aside.len(), 1, "{aside:?}");
    assert!(
        aside[0].join("master.db").is_file(),
        "the old copy's database is kept"
    );
}

/// rekordbox's own setting is never pointed at the copy: Database
/// management's switch refuses it, and the settings file stays as it was.
#[test]
fn rekordboxs_setting_is_never_pointed_at_the_copy() {
    let root = tempfile::tempdir().unwrap();
    let sources = Sources::under(root.path());
    let real = library_in(&sources.default_dir);
    let data = sources.app_data.clone().unwrap();
    let copy = make_copy(&real, &data, &AtomicBool::new(false), |_| {}, never).unwrap();
    let settings = sources.rekordbox_settings.clone().unwrap();
    let refused = rbl_db::locate::switch_with(&sources, &copy.master_db).unwrap_err();
    assert!(
        refused.to_string().contains("never pointed at it"),
        "{refused}"
    );
    assert!(!settings.exists(), "rekordbox's settings were not written");
    let refused = sources
        .set_master_db_directory(copy.master_db.parent().unwrap())
        .unwrap_err();
    assert!(
        refused.to_string().contains("never pointed at it"),
        "{refused}"
    );
    assert!(!settings.exists());

    // A copy moved elsewhere is still known by its marker.
    let moved = root.path().join("moved");
    std::fs::rename(data.join(COPY_FOLDER), &moved).unwrap();
    assert!(rbl_db::locate::switch_with(&sources, &moved.join("master.db")).is_err());
    assert!(!settings.exists());
}

/// The copy's `master.db` is in WAL mode, as rekordbox keeps its own and as
/// wreckordbox expects: SQLite's backup leaves its destination in the
/// rollback-journal mode it was opened in unless it is set on it.
#[test]
fn the_copys_database_is_in_wal_mode_like_rekordboxs() {
    let root = tempfile::tempdir().unwrap();
    let source = library_in(&root.path().join("real"));
    // The source as rekordbox keeps it.
    drop(wal_connection(&source));
    let copy = make_copy(
        &source,
        &root.path().join("data"),
        &AtomicBool::new(false),
        |_| {},
        never,
    )
    .unwrap();
    // Asked of the file itself, before anything opens it as a Library
    // (asking does not change the mode).
    let raw = rusqlite::Connection::open(&copy.master_db).unwrap();
    rbl_db::cipher::ready().unwrap();
    raw.pragma_update(None, "cipher", "sqlcipher").unwrap();
    raw.pragma_update(None, "legacy", 4).unwrap();
    raw.pragma_update(None, "key", FIXTURE_PASSPHRASE).unwrap();
    let mode: String = raw
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode.to_lowercase(), "wal");
    drop(raw);
    assert_eq!(content_count(&copy), content_count(&source));
}
