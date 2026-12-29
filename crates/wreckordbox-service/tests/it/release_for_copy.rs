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
use wreckordbox_service::{codes, library_released, Client, Config, Service};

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

    // That probe's connection is let go of on the service's own thread.
    release_once_the_client_left(&location, &config);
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

fn fixture_and_config(dir: &std::path::Path) -> (rbl_db::LibraryLocation, Config) {
    let library = dir.join("library");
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
        runtime_dir: dir.join("run"),
        idle_exit: None,
        recovery_dir: dir.join("recovery"),
    };
    (location, config)
}

/// wbx-689 re-review: an agent's Run on the Library is never cut short to
/// make the copy. The service is left running, and lets go once the Run is
/// finished.
#[test]
fn a_service_with_an_active_run_is_not_stopped_for_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (location, config) = fixture_and_config(dir.path());
    let service = Service::start(location.clone(), &config).unwrap();
    let mut agent = Client::connect(&config.socket_path(&location)).unwrap();
    let run: serde_json::Value = agent
        .call(
            "runs.start",
            serde_json::json!({ "source": { "kind": "agent", "name": "tagger" }, "description": "Tag the backlog" }),
        )
        .unwrap();
    // The agent is between commands: only the Run says it is working.
    drop(agent);

    let refused = wreckordbox_service::release_library(&location, &config).unwrap_err();
    assert_eq!(refused.code, codes::SERVICE_BUSY, "{refused:?}");
    assert!(
        refused.message.starts_with(
            "An assistant or the command-line tool is working on your Library right now."
        ),
        "{}",
        refused.message
    );
    assert!(
        !library_released(&location.master_db),
        "the service still has it"
    );
    assert!(
        Client::connect(&config.socket_path(&location)).is_ok(),
        "and still answers"
    );

    let mut agent = Client::connect(&config.socket_path(&location)).unwrap();
    let _: serde_json::Value = agent
        .call("runs.finish", serde_json::json!({ "id": run["id"] }))
        .unwrap();
    drop(agent);
    release_once_the_client_left(&location, &config);
    assert!(library_released(&location.master_db));
    drop(service);
}

/// Releases the Library once the service noticed, on its own thread, that
/// the last client went away; any other refusal fails the test.
fn release_once_the_client_left(location: &rbl_db::LibraryLocation, config: &Config) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match wreckordbox_service::release_library(location, config) {
            Ok(()) => return,
            Err(e) if e.code == codes::SERVICE_BUSY && std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(e) => panic!("{e:?}"),
        }
    }
}

/// Another client connected (an assistant's session, a command running) is
/// never disconnected to make the copy.
#[test]
fn a_service_with_another_client_attached_is_not_stopped_for_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (location, config) = fixture_and_config(dir.path());
    let service = Service::start(location.clone(), &config).unwrap();
    let mut attached = Client::connect(&config.socket_path(&location)).unwrap();
    attached.subscribe().unwrap();

    let refused = wreckordbox_service::release_library(&location, &config).unwrap_err();
    assert_eq!(refused.code, codes::SERVICE_BUSY, "{refused:?}");
    assert!(!library_released(&location.master_db));
    let _: serde_json::Value = attached.call("status", serde_json::json!({})).unwrap();

    drop(attached);
    release_once_the_client_left(&location, &config);
    assert!(library_released(&location.master_db));
    drop(service);
}
