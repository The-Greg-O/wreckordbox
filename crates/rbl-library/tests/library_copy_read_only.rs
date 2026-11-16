//! The copy of the Library is never locked read-only because rekordbox or
//! its menu-bar helper `rekordboxAgent` runs (wbx-689): rekordbox never
//! sees the copy. rekordbox's own Library still is. The process check is
//! simulated (`RBXPORT_TEST_PROCESSES`); one test in its own binary, as it
//! sets the process's environment. Throwaway fixture Libraries.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::atomic::AtomicBool;

use rbl_db::library_copy::make_copy;
use rbl_library::{LibraryCore, NoHost, Touched};

#[test]
fn a_reload_of_the_copy_while_rekordbox_and_its_agent_run_is_not_read_only() {
    std::env::set_var("RBXPORT_TEST", "1");
    std::env::set_var(rbl_db::TEST_PROCESSES_ENV, "rekordbox,rekordboxAgent");
    let root = tempfile::tempdir().unwrap();
    let mut real =
        rbl_db::fixture::build(&root.path().join("real"), rbl_db::fixture::Shape::default())
            .unwrap();
    let copy = make_copy(
        &real,
        &root.path().join("data"),
        &AtomicBool::new(false),
        |_| {},
        |_| Ok(()),
    )
    .unwrap();
    assert!(rbl_db::is_rekordbox_running());

    let core = LibraryCore::new(root.path().join("state"));
    let db = rbl_db::Library::open(copy.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    let (library, _) = rbl_index::load(&db).unwrap();
    core.set_library(
        &NoHost,
        library,
        false,
        db.schema().db_version,
        0,
        copy.clone(),
    );
    // A reload of every track, as after an import or a relocate.
    core.refresh_after_edit(&NoHost, &db, Touched::Tracks)
        .unwrap();
    assert!(
        !core.summary().0,
        "the copy is not read-only while rekordbox runs"
    );

    // rekordbox's own Library is, as before.
    real.is_real_install = true;
    let db = rbl_db::Library::open(real.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    core.refresh_after_edit(&NoHost, &db, Touched::Tracks)
        .unwrap();
    assert!(
        core.summary().0,
        "rekordbox's Library is read-only while rekordbox runs"
    );
    std::env::remove_var(rbl_db::TEST_PROCESSES_ENV);
}
