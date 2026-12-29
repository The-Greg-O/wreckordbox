//! The Library's lock, asked about a folder it cannot look into: a holder
//! that cannot be ruled out is a holder, and a copy of the Library is not
//! made without the lock held for it. A fixture Library in a temporary
//! folder.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use rbl_db::fixture::{self, Shape};
use wreckordbox_service::{library_released, Config, Service};

/// Puts a folder's permissions back however the test ends.
struct Restored<'a>(&'a Path);

impl Drop for Restored<'_> {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(self.0, std::fs::Permissions::from_mode(0o755));
    }
}

#[test]
fn a_folder_that_cannot_be_looked_into_is_not_reported_released_nor_held_for_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("library");
    std::fs::create_dir_all(&library).unwrap();
    let location = fixture::build(&library, Shape::default()).unwrap();
    let config = Config {
        runtime_dir: dir.path().join("run"),
        idle_exit: None,
        recovery_dir: dir.path().join("recovery"),
    };
    let service = Service::start(location.clone(), &config).unwrap();
    assert!(!library_released(&location.master_db));

    // Passed through, not read: neither the folder nor the lock file in
    // it can be opened to ask who holds them.
    let restored = Restored(&library);
    std::fs::set_permissions(&library, std::fs::Permissions::from_mode(0o111)).unwrap();
    assert!(std::fs::File::open(&library).is_err(), "not run as root");
    std::fs::set_permissions(
        library.join(".wreckordbox-service.lock"),
        std::fs::Permissions::from_mode(0o000),
    )
    .unwrap();

    assert!(
        !library_released(&location.master_db),
        "a live service holds it, and nothing shows otherwise"
    );
    let held = wreckordbox_service::hold_released(&location.master_db);
    assert!(held.is_err(), "no guard for a copy");
    let why = held.unwrap_err();
    assert!(why.message.contains("library"), "{why:?}");

    drop(restored);
    std::fs::set_permissions(
        library.join(".wreckordbox-service.lock"),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    service.stop();
    drop(service);
    assert!(library_released(&location.master_db));
    assert!(wreckordbox_service::hold_released(&location.master_db).is_ok());
}

/// A Library whose folder is gone is held by nobody: whoever waits for it
/// to be let go (a stop, a restore) is not kept waiting.
#[test]
fn a_library_that_is_not_there_is_released() {
    let dir = tempfile::tempdir().unwrap();
    assert!(library_released(&dir.path().join("gone/master.db")));
    assert!(wreckordbox_service::hold_released(&dir.path().join("gone/master.db")).is_err());
}
