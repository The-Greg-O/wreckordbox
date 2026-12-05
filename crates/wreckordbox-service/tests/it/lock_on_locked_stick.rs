//! The Library's lock for a Library kept on a locked Stick: held without a
//! byte written to the Stick, and seen by everything that asks who has the
//! Library (a copy being made, a restore, a front end taking over). The
//! fixture Library's folder stands in for the Stick. Never a real Stick.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rbl_db::fixture::{self, Shape};
use rbl_library::{LibraryCore, NoHost};
use wreckordbox_service::{codes, library_released, Client, Config, Service};

struct OnAStick {
    _dir: tempfile::TempDir,
    stick: PathBuf,
    location: rbl_db::LibraryLocation,
    config: Config,
    before: BTreeMap<PathBuf, Option<Vec<u8>>>,
}

/// A fixture Library whose folder stands in for a mounted Stick, locked as
/// every Stick is until the DJ unlocks it.
fn on_a_locked_stick() -> OnAStick {
    assert_eq!(std::env::var("RBXPORT_TEST").as_deref(), Ok("1"));
    let dir = tempfile::tempdir().unwrap();
    let stick = dir.path().join("library");
    std::fs::create_dir_all(&stick).unwrap();
    let location = fixture::build(
        &stick,
        Shape {
            tracks: 3,
            ..Shape::default()
        },
    )
    .unwrap();
    std::fs::write(
        stick.join(wreckordbox_stick_protection::STAND_IN_MARKER),
        b"",
    )
    .unwrap();
    let config = Config {
        runtime_dir: dir.path().join("run"),
        idle_exit: None,
        recovery_dir: dir.path().join("recovery"),
    };
    wreckordbox_service::protection::store(&config.recovery_dir, false).unwrap();
    let before = everything_under(&stick);
    OnAStick {
        _dir: dir,
        stick,
        location,
        config,
        before,
    }
}

impl OnAStick {
    #[track_caller]
    fn assert_untouched(&self) {
        assert_eq!(
            everything_under(&self.stick).keys().collect::<Vec<_>>(),
            self.before.keys().collect::<Vec<_>>(),
            "nothing was added to the Stick or removed from it"
        );
        assert!(
            everything_under(&self.stick) == self.before,
            "not a byte on the Stick changed"
        );
    }

    fn core(&self) -> Arc<LibraryCore> {
        let core = Arc::new(LibraryCore::new(self.config.recovery_dir.clone()));
        let db = rbl_db::Library::open(self.location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
        let (index, _) = rbl_index::load(&db).unwrap();
        core.set_library(
            &NoHost,
            index,
            false,
            db.schema().db_version,
            0,
            self.location.clone(),
        );
        core
    }

    fn host(&self, core: &Arc<LibraryCore>) -> Result<Service, wreckordbox_service::ServiceError> {
        let host: Arc<dyn rbl_library::Host + Send + Sync> = Arc::new(NoHost);
        Service::host(&self.location, &self.config, core, &host)
    }

    fn client(&self) -> Client {
        Client::connect(&self.config.socket_path(&self.location)).unwrap()
    }
}

/// Every file and folder under `root`, each file with its bytes; nothing
/// left out.
fn everything_under(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.insert(path.clone(), None);
                todo.push(path);
            } else {
                out.insert(path.clone(), Some(std::fs::read(&path).unwrap()));
            }
        }
    }
    out
}

#[test]
fn a_holder_on_a_locked_stick_is_seen_and_is_let_go_of_for_a_copy() {
    let lib = on_a_locked_stick();
    let master_db = &lib.location.master_db;
    assert!(library_released(master_db), "nobody has it yet");

    let service = Service::start(lib.location.clone(), &lib.config).unwrap();
    assert!(
        !library_released(master_db),
        "the service holds the Library"
    );
    assert!(
        wreckordbox_service::hold_released(master_db).is_none(),
        "nothing holds it for a copy while a service has it"
    );
    lib.assert_untouched();

    // An idle service by itself is asked to stop, and waited for.
    wreckordbox_service::release_library(&lib.location, &lib.config).unwrap();
    assert!(library_released(master_db), "the service let go");
    drop(service);

    // Held for the copy: no service starts, whatever folders it was given.
    let held = wreckordbox_service::hold_released(master_db).expect("held for the copy");
    let refused = Service::host(
        &lib.location,
        &Config {
            runtime_dir: lib.stick.parent().unwrap().join("run-2"),
            idle_exit: None,
            recovery_dir: lib.stick.parent().unwrap().join("recovery-2"),
        },
        &Arc::new(LibraryCore::new(lib.config.recovery_dir.clone())),
        &(Arc::new(NoHost) as Arc<dyn rbl_library::Host + Send + Sync>),
    )
    .map(|_| ())
    .unwrap_err();
    assert_eq!(refused.code, codes::SERVICE_ALREADY_RUNNING, "{refused:?}");
    drop(held);
    assert!(library_released(master_db));
    lib.assert_untouched();
}

#[test]
fn two_services_given_different_folders_cannot_both_have_a_library_on_a_locked_stick() {
    let lib = on_a_locked_stick();
    let first = lib.core();
    let _hosted = lib.host(&first).unwrap();

    let elsewhere = Config {
        runtime_dir: lib.stick.parent().unwrap().join("run-2"),
        idle_exit: None,
        recovery_dir: lib.stick.parent().unwrap().join("recovery-2"),
    };
    let host: Arc<dyn rbl_library::Host + Send + Sync> = Arc::new(NoHost);
    let refused = Service::host(&lib.location, &elsewhere, &lib.core(), &host)
        .map(|_| ())
        .unwrap_err();

    assert_eq!(refused.code, codes::SERVICE_ALREADY_RUNNING, "{refused:?}");
    assert!(
        lib.client().status().unwrap().running,
        "the first is the one"
    );
    lib.assert_untouched();
}

#[test]
fn a_front_end_takes_over_a_library_on_a_locked_stick_and_a_second_front_end_is_refused() {
    let lib = on_a_locked_stick();
    let alone = Service::start(lib.location.clone(), &lib.config).unwrap();
    let mut other = lib.client();
    other.status().unwrap();

    // Hosting finds the running service, asks it to stop, and takes its place.
    let front = lib.core();
    let hosted = lib.host(&front).unwrap();
    alone.wait();
    assert_eq!(other.status().unwrap_err().code, codes::SERVICE_FAILED);
    let mut client = lib.client();
    assert_eq!(client.status().unwrap().pid, hosted.status().unwrap().pid);
    assert_eq!(client.tracks(&Default::default()).unwrap().total, 3);

    // A second front end cannot take the Library from the first.
    let second = lib.host(&lib.core()).map(|_| ()).unwrap_err();
    assert_eq!(second.code, codes::STOP_REFUSED, "{second:?}");
    assert!(client.status().unwrap().running);
    assert!(!library_released(&lib.location.master_db));
    lib.assert_untouched();
}

#[test]
fn a_restore_owning_a_library_on_a_locked_stick_is_seen_and_keeps_every_service_out() {
    let lib = on_a_locked_stick();
    let owned =
        wreckordbox_service::backup::Owned::take_with(&lib.location, &lib.config.recovery_dir)
            .unwrap();

    assert!(!library_released(&lib.location.master_db));
    let refused = lib.host(&lib.core()).map(|_| ()).unwrap_err();
    assert_eq!(refused.code, codes::SERVICE_ALREADY_RUNNING, "{refused:?}");
    lib.assert_untouched();

    drop(owned);
    assert!(library_released(&lib.location.master_db));
    lib.assert_untouched();
}

/// Off a Stick the lock file is still made and locked, as builds from
/// before the folder was the lock expect; a holder of only that file (such
/// a build) is still a holder.
#[test]
fn off_a_stick_the_lock_file_is_still_made_and_a_holder_of_only_it_is_seen() {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("library");
    std::fs::create_dir_all(&library).unwrap();
    let location = fixture::build(&library, Shape::default()).unwrap();
    let config = Config {
        runtime_dir: dir.path().join("run"),
        idle_exit: None,
        recovery_dir: dir.path().join("recovery"),
    };
    let path = library.join(".wreckordbox-service.lock");

    let service = Service::start(location.clone(), &config).unwrap();
    let note = std::fs::read_to_string(&path).unwrap();
    let mut lines = note.lines();
    assert_eq!(lines.next(), Some(std::process::id().to_string().as_str()));
    assert_eq!(
        lines.next().map(Path::new),
        Some(config.socket_path(&location).as_path())
    );
    let older = std::fs::File::options()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    assert!(older.try_lock().is_err(), "an older build is kept out");
    service.stop();
    drop(service);
    assert!(library_released(&location.master_db));

    older.try_lock().unwrap();
    assert!(
        !library_released(&location.master_db),
        "an older build has it"
    );
    assert!(wreckordbox_service::hold_released(&location.master_db).is_none());
    let host: Arc<dyn rbl_library::Host + Send + Sync> = Arc::new(NoHost);
    let refused = Service::host(
        &location,
        &config,
        &Arc::new(LibraryCore::new(config.recovery_dir.clone())),
        &host,
    )
    .map(|_| ())
    .unwrap_err();
    assert_eq!(refused.code, codes::SERVICE_ALREADY_RUNNING, "{refused:?}");
}
