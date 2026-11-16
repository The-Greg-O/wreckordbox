//! The command line follows the window's choice between the rekordbox
//! Library and the copy of it (wbx-689): with no harness pointing it at a
//! fixture, `wreckordbox status` opens whichever Library the window chose,
//! so an assistant always works on the Library the window shows. The MCP
//! server finds its Library through the same `locate_library`.
//!
//! The machine is laid out under the sandbox's temporary folder: a home
//! with a rekordbox Library in its standard place, and wreckordbox's data
//! folder named by `WRECKORDBOX_DATA_DIR`. Nothing outside it is read.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::common::Sandbox;
use rbl_db::fixture::{self, Shape, FIXTURE_PASSPHRASE};
use rbl_db::library_copy::{make_copy, record_choice, Which};

/// `wreckordbox --json status` on this machine: no harness, and the
/// Sidecar beside whichever Library is found.
fn status(sandbox: &Sandbox, home: &Path, data: &Path) -> crate::common::Run {
    sandbox.run(
        sandbox
            .command()
            .env_remove("RBXPORT_OPTIONS")
            .env_remove("RBXPORT_TEST_FIXTURE")
            .env_remove("WRECKORDBOX_SIDECAR_DIR")
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("WRECKORDBOX_DATA_DIR", data)
            .args(["--json", "status"]),
    )
}

/// The Library `wreckordbox status` reports on this machine, and stops the
/// service it started so the next one starts on the new choice.
fn library_seen(sandbox: &Sandbox, home: &Path, data: &Path) -> PathBuf {
    let run = status(sandbox, home, data);
    assert!(run.status.success(), "{}", run.stderr);
    let status = run.json();
    let pid = status["pid"].as_u64().unwrap();
    let _ = std::process::Command::new("kill")
        .arg(pid.to_string())
        .status();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while crate::common::alive(pid) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    PathBuf::from(status["library"]["path"].as_str().unwrap())
}

#[test]
fn the_command_line_opens_the_library_the_window_chose_both_ways() {
    let sandbox = Sandbox::new();
    let home = sandbox.path().join("machine");
    let real_dir = home.join("Library/Pioneer/rekordbox");
    std::fs::create_dir_all(&real_dir).unwrap();
    let real = fixture::build(
        &real_dir,
        Shape {
            tracks: 7,
            ..Shape::default()
        },
    )
    .unwrap();
    let options =
        home.join("Library/Application Support/Pioneer/rekordboxAgent/storage/options.json");
    std::fs::create_dir_all(options.parent().unwrap()).unwrap();
    fixture::write_options_json(
        &options,
        real.master_db.to_str().unwrap(),
        FIXTURE_PASSPHRASE,
    )
    .unwrap();
    let data = sandbox.path().join("app-data");
    let same =
        |a: &Path, b: &Path| assert_eq!(a.canonicalize().unwrap(), b.canonicalize().unwrap());

    // Nothing chosen yet: the rekordbox Library, as before.
    same(&library_seen(&sandbox, &home, &data), &real.master_db);

    let copy = make_copy(&real, &data, &AtomicBool::new(false), |_| {}, |_| Ok(())).unwrap();
    record_choice(&data, Which::Copy).unwrap();
    same(&library_seen(&sandbox, &home, &data), &copy.master_db);

    record_choice(&data, Which::Real).unwrap();
    same(&library_seen(&sandbox, &home, &data), &real.master_db);
}

/// The copy chosen and gone: the command line (and the MCP server, which
/// finds its Library the same way) refuses with the plain reason, and never
/// opens the rekordbox Library in its place.
#[test]
fn the_command_line_refuses_when_the_chosen_copy_is_gone_and_never_opens_the_real_library() {
    let sandbox = Sandbox::new();
    let home = sandbox.path().join("machine");
    let real_dir = home.join("Library/Pioneer/rekordbox");
    std::fs::create_dir_all(&real_dir).unwrap();
    let real = fixture::build(
        &real_dir,
        Shape {
            tracks: 3,
            ..Shape::default()
        },
    )
    .unwrap();
    let options =
        home.join("Library/Application Support/Pioneer/rekordboxAgent/storage/options.json");
    std::fs::create_dir_all(options.parent().unwrap()).unwrap();
    fixture::write_options_json(
        &options,
        real.master_db.to_str().unwrap(),
        FIXTURE_PASSPHRASE,
    )
    .unwrap();
    let data = sandbox.path().join("app-data");
    let copy = make_copy(&real, &data, &AtomicBool::new(false), |_| {}, |_| Ok(())).unwrap();
    record_choice(&data, Which::Copy).unwrap();
    std::fs::remove_file(&copy.master_db).unwrap();

    let run = status(&sandbox, &home, &data);
    assert!(!run.status.success(), "{}", run.stdout);
    let said = format!("{}{}", run.stdout, run.stderr);
    assert!(
        said.contains("copy of your Library") && said.contains("real Library is not opened"),
        "{said}"
    );
    assert!(
        !real_dir.join(".wreckordbox-service.lock").exists(),
        "no service was started on the rekordbox Library"
    );
}
