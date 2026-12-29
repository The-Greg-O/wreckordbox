//! Making a copy of the Library while rekordbox's programs run (wbx-689),
//! with the process check simulated (`RBXPORT_TEST_PROCESSES`): no Pioneer
//! software is ever started. One test in its own binary, as it sets the
//! process's environment.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::sync::atomic::AtomicBool;

use rbl_db::fixture::{self, Shape};
use rbl_db::library_copy::{existing_copy, make_copy, CopyError, PARTIAL_FOLDER};

#[test]
fn rekordboxagent_alone_never_stops_a_copy_and_rekordbox_itself_does_with_a_plain_reason() {
    std::env::set_var("RBXPORT_TEST", "1");
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("real");
    std::fs::create_dir_all(&dir).unwrap();
    let mut source = fixture::build(
        &dir,
        Shape {
            tracks: 3,
            ..Shape::default()
        },
    )
    .unwrap();
    // Taken as rekordbox's own Library, the one the rule is for.
    source.is_real_install = true;

    // The menu-bar helper that stays after rekordbox quits.
    std::env::set_var(rbl_db::TEST_PROCESSES_ENV, "rekordboxAgent");
    assert!(rbl_db::is_rekordbox_running(), "the simulation is in force");
    assert!(!rbl_db::is_rekordbox_app_running());
    let data = root.path().join("data-agent");
    let copy = make_copy(&source, &data, &AtomicBool::new(false), |_| {}, |_| Ok(())).unwrap();
    assert_eq!(existing_copy(&data), Some(copy.master_db.clone()));
    assert!(!copy.is_real_install);

    // rekordbox itself: refused, naming the helper that may stay open.
    std::env::set_var(rbl_db::TEST_PROCESSES_ENV, "rekordbox,rekordboxAgent");
    let data = root.path().join("data-app");
    let refused = make_copy(&source, &data, &AtomicBool::new(false), |_| {}, |_| Ok(()));
    let Err(CopyError::Failed(why)) = refused else {
        panic!("expected a refusal, got {refused:?}")
    };
    assert!(why.starts_with("Quit rekordbox first"), "{why}");
    assert!(why.contains("rekordboxAgent"), "{why}");
    assert!(!data.join(PARTIAL_FOLDER).exists());
    assert_eq!(existing_copy(&data), None);

    // The read-only lock of a loaded Library: rekordbox's Library only.
    assert!(rbl_db::rekordbox_locks(&source));
    assert!(
        !rbl_db::rekordbox_locks(&copy),
        "rekordbox never sees the copy"
    );
    std::env::remove_var(rbl_db::TEST_PROCESSES_ENV);
    assert!(!rbl_db::rekordbox_locks(&source));
}
