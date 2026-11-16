//! Before a copy of the Library is made (wbx-689), a service running by
//! itself for it (one the command line or the MCP server started, idle) is
//! asked to stop and waited for, so it cannot hold or change the Library
//! while it is copied; while the copy is made, no service can start on it.
//! A throwaway fixture Library.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use rbl_db::fixture::{self, Shape};
use wreckordbox_service::{library_released, Client, Config, Service};

#[test]
fn an_idle_service_is_stopped_before_a_copy_and_none_starts_while_it_is_held() {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("library");
    std::fs::create_dir_all(&library).unwrap();
    let location = fixture::build(
        &library,
        Shape {
            tracks: 1,
            ..Shape::default()
        },
    )
    .unwrap();
    let config = Config {
        runtime_dir: dir.path().join("run"),
        idle_exit: None,
        recovery_dir: dir.path().join("recovery"),
    };

    let service = Service::start(location.clone(), &config).unwrap();
    assert!(
        !library_released(&location.master_db),
        "the idle service holds the Library"
    );
    assert!(Client::connect(&config.socket_path(&location)).is_ok());

    wreckordbox_service::release_library(&location, &config).unwrap();
    assert!(library_released(&location.master_db), "the service let go");
    drop(service);

    let held = wreckordbox_service::hold_released(&location.master_db).expect("the lock is held");
    let refused = Service::start(
        location.clone(),
        &Config {
            idle_exit: None,
            ..config.clone()
        },
    );
    assert!(
        refused.is_err(),
        "no service starts while the copy holds the Library"
    );
    drop(held);
    // Nothing to do when nothing holds it.
    wreckordbox_service::release_library(&location, &config).unwrap();
}
