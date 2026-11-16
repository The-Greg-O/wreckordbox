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
    assert!(
        !copied.join(SIDECAR_FOLDER).join("work").exists(),
        "a tool's scratch is not copied"
    );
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

    // Even with the copy chosen, the rekordbox Library is what opens.
    record_choice(&data, Which::Copy).unwrap();
    match locate_with(&sources).unwrap() {
        Located::Found { location } => assert_eq!(location.master_db, real.join("master.db")),
        other => panic!("expected the rekordbox Library, got {other:?}"),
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
