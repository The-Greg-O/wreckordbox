//! The Library service (ADR 0002): one process owns the Library, and every
//! front end is a client of it.
//!
//! - [`Service::start`] takes the Library's lock, opens it and listens on a
//!   Unix socket in the user's runtime directory.
//! - [`Client`] connects to that socket; [`Client::connect_or_start`] starts
//!   a service first when none is running.
//! - [`protocol`] is what goes over the socket.
//!
//! This crate has no dependency on the desktop framework and needs no
//! display.

pub mod artwork;
mod attachments;
pub mod audio_check;
pub mod backup;
mod client;
pub mod compact;
pub mod decider;
pub mod decisions;
mod entries;
mod fact_hold;
pub mod facts;
pub mod file_tags;
pub mod name_style;
pub mod names;
pub mod file_tags_read;
pub mod intake;
pub mod intensity;
pub mod intensity_reads;
pub mod sound;
pub mod large_run;
pub mod ledger;
mod library;
pub mod lookup_match;
pub mod lookups;
pub mod lyrics;
mod lyrics_tags;
mod mcp_guard;
pub mod mutant_edits;
mod mutant_follow;
mod mutant_reads;
pub mod mutants;
pub mod mytag_edits;
pub mod mytag_projection;
pub mod native_stems;
pub mod playlist_edits;
pub mod playlist_making;
mod playlist_ref;
pub mod preview_fingerprints;
pub mod projection;
pub mod projection_barriers;
pub mod propose_only;
pub mod protection;
pub mod protocol;
pub mod reading;
pub mod release_wait;
pub mod render_stems;
pub mod review;
pub mod review_runs;
pub(crate) mod review_tags;
pub(crate) mod review_text;
pub mod run_status;
pub mod schema;
mod separation;
mod server;
pub mod set_plans;
mod sidecar_stick;
pub mod standing;
pub mod stems;
mod stems_show;
pub mod stems_status;
pub mod stick_load;
pub mod stick_rebuild;
pub mod tag_panel;
mod track_extras;
pub mod track_filter;
pub mod track_import;
pub mod tracks;

use std::path::{Path, PathBuf};
use std::time::Duration;

use rbl_db::LibraryLocation;

pub use client::{Client, Launcher, DEFAULT_LOADING_WAIT, LOADING_RETRY};
pub use protocol::{
    codes, events, ChangeKind, Event, LibraryChanged, RateTrack, RatedTrack, ServiceError, Status,
    Track, TrackList, TrackQuery, DEFAULT_TRACK_LIMIT,
};
pub use server::{serve_spawned, Caller, Service, Stopped};

/// Names the directory the socket goes in, instead of the user's runtime
/// directory. What a test points at a private folder.
pub const RUNTIME_DIR_ENV: &str = "WRECKORDBOX_RUNTIME_DIR";
/// Seconds a service stays up with no client connected. `0` means forever.
pub const IDLE_EXIT_ENV: &str = "WRECKORDBOX_IDLE_EXIT_SECS";

/// Seconds a `wreckordbox` command waits for a window that is still reading
/// the Library, instead of [`DEFAULT_LOADING_WAIT`]. `0` does not wait.
pub const LOADING_WAIT_ENV: &str = "WRECKORDBOX_LOADING_WAIT_SECS";

/// How long a command waits while the Library is being read:
/// [`LOADING_WAIT_ENV`] when it is set to a number of seconds, else
/// [`DEFAULT_LOADING_WAIT`].
#[must_use]
pub fn loading_wait_from_env() -> Duration {
    std::env::var(LOADING_WAIT_ENV)
        .ok()
        .and_then(|secs| secs.trim().parse::<u64>().ok())
        .map_or(DEFAULT_LOADING_WAIT, Duration::from_secs)
}

/// Where a service listens and how long it outlives its clients.
#[derive(Debug, Clone)]
pub struct Config {
    /// The directory holding the socket. Made on start, for this user only.
    pub runtime_dir: PathBuf,
    /// Stop after this long with no client connected. `None` never stops,
    /// which is what a front end hosting the service in its own process
    /// wants.
    pub idle_exit: Option<Duration>,
    /// Where the Library's recovery journals are kept: the same folder the
    /// window uses, so an unfinished restore stops an edit from either.
    pub recovery_dir: PathBuf,
}

impl Config {
    /// [`RUNTIME_DIR_ENV`] and [`IDLE_EXIT_ENV`] when set, else
    /// `wreckordbox/` in the user's runtime directory and no idle exit.
    pub fn from_env() -> Result<Self, ServiceError> {
        let runtime_dir = match std::env::var_os(RUNTIME_DIR_ENV) {
            Some(dir) => PathBuf::from(dir),
            // macOS has no runtime directory; its cache directory is the
            // nearest per-user place, and the folder is made private anyway.
            None => dirs::runtime_dir().or_else(dirs::cache_dir).map(|dir| dir.join("wreckordbox")).ok_or_else(
                || {
                    ServiceError::new(
                        codes::RUNTIME_DIR_UNUSABLE,
                        format!("there is no runtime directory for the service's socket; set XDG_RUNTIME_DIR or {RUNTIME_DIR_ENV}"),
                    )
                },
            )?,
        };
        let idle_exit = std::env::var(IDLE_EXIT_ENV)
            .ok()
            .and_then(|secs| secs.parse::<u64>().ok())
            .filter(|secs| *secs > 0)
            .map(Duration::from_secs);
        Ok(Self {
            runtime_dir,
            idle_exit,
            recovery_dir: rbl_backup::state_dir(),
        })
    }

    /// The socket of the service for `library`: one per Library, so two
    /// Libraries can each have a service.
    #[must_use]
    pub fn socket_path(&self, library: &LibraryLocation) -> PathBuf {
        self.socket_for_database(&library.master_db)
    }

    pub(crate) fn socket_for_database(&self, database: &std::path::Path) -> PathBuf {
        let master_db = database
            .canonicalize()
            .unwrap_or_else(|_| database.to_owned());
        self.runtime_dir.join(format!(
            "{:016x}.sock",
            fnv1a(master_db.as_os_str().as_encoded_bytes())
        ))
    }
}

/// The Library this machine is set to use, found the way the window finds
/// it (`rbl_db::locate`, which a test steers with `RBXPORT_OPTIONS`).
pub fn locate_library() -> Result<LibraryLocation, ServiceError> {
    locate_library_with(&rbl_backup::state_dir())
}

/// [`locate_library`], with the folder a restore's journal is kept in.
///
/// A restore that stopped between setting `master.db` aside and putting
/// the backup's in its place leaves no `master.db`. Detection alone would
/// find no Library there, and so nothing would ever start that could
/// recover it: when a pending journal in `recovery_dir` names the
/// configured `master.db`, that Library is answered all the same, for its
/// owner to recover before it checks the database is there.
pub fn locate_library_with(recovery_dir: &Path) -> Result<LibraryLocation, ServiceError> {
    use rbl_db::locate::{locate, Located, Sources};
    let located = locate().map_err(|e| server::open_error(&e))?;
    let master_db = match &located {
        // A copy of the Library (wbx-689) whose `master.db` a restore set
        // aside is recovered the same way; otherwise it is refused with the
        // plain reason, and the rekordbox Library is never opened instead.
        Located::Unavailable { master_db, .. }
        | Located::Absent { master_db }
        | Located::CopyMissing { master_db } => master_db.clone(),
        _ => return located.into_location().map_err(|e| server::open_error(&e)),
    };
    let named = std::fs::read(rbl_backup::journal::path(recovery_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<rbl_backup::journal::Journal>(&bytes).ok())
        .is_some_and(|journal| journal.library == master_db);
    if !named {
        return located.into_location().map_err(|e| server::open_error(&e));
    }
    let sources = Sources::installed().map_err(|e| server::open_error(&e))?;
    let mut location = match (sources.overridden, sources.agent_options.as_deref()) {
        (true, Some(options)) => rbl_db::detect_from(options),
        _ => sources.location_of(&master_db),
    }
    .map_err(|e| server::open_error(&e))?;
    // rbl-db's own rule for a test's temporary fixture (a debug build, test
    // mode, the fixture's key, `master.db` at the root of the folder
    // `RBXPORT_TEST_FIXTURE` names, under the temporary folder), read from
    // the folder since the database is the one thing not there.
    if cfg!(debug_assertions)
        && sources.overridden
        && rbl_db::test_mode()
        && location.passphrase == rbl_db::fixture::FIXTURE_PASSPHRASE
    {
        let root = std::env::var_os("RBXPORT_TEST_FIXTURE").map(PathBuf::from);
        let canonical = |path: &Path| path.canonicalize().ok();
        if let (Some(root), Some(temporary), Some(folder)) = (
            root.as_deref().and_then(canonical),
            canonical(&std::env::temp_dir()),
            location.master_db.parent().and_then(canonical),
        ) {
            if root != temporary && root.starts_with(&temporary) && folder == root {
                location.is_real_install = false;
            }
        }
    }
    Ok(location)
}

/// A hash that is the same in every build, unlike the standard library's:
/// a client and a service from different builds must agree on the socket.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The file whose lock says a service has the Library: beside `master.db`,
/// so the rule holds whatever runtime directory a service was given.
fn lock_path(master_db: &Path) -> PathBuf {
    master_db
        .parent()
        .map_or_else(|| PathBuf::from(LOCK_FILE), |dir| dir.join(LOCK_FILE))
}

const LOCK_FILE: &str = ".wreckordbox-service.lock";

/// Whether no service holds the Library's lock now. A service answers
/// `stop` before it lets go of the Library, so whoever stops one and then
/// needs the Library to itself (a restore) waits for this. Probes with a
/// shared lock, let go at once.
#[must_use]
pub fn library_released(master_db: &Path) -> bool {
    let Ok(file) = std::fs::File::open(lock_path(master_db)) else {
        return true;
    };
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            true
        }
        Err(_) => false,
    }
}

/// Lets go of the Library at `library` before something needs it to stay
/// still (a copy of it being made, wbx-689): a service running by itself
/// for it (one the command line or the MCP server started, waiting out its
/// idle time) is asked to stop, and waited for, up to ten seconds. Refused,
/// with the reason, when a window hosts it (`STOP_REFUSED`), when it is
/// working (`SERVICE_BUSY`: a Run, a separation or a Stick load under way,
/// or another client connected; nothing is stopped), or when it does not
/// let go in time. Nothing to do when no service has it.
pub fn release_library(library: &LibraryLocation, config: &Config) -> Result<(), ServiceError> {
    if library_released(&library.master_db) {
        return Ok(());
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Ok(mut running) = Client::connect(&config.socket_path(library)) {
            match running.stop_if_idle() {
                Err(refused)
                    if refused.code == codes::STOP_REFUSED || refused.code == codes::SERVICE_BUSY =>
                {
                    return Err(refused)
                }
                _ => {}
            }
        }
        if library_released(&library.master_db) {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(ServiceError::new(
                codes::SERVICE_ALREADY_RUNNING,
                "Another wreckordbox has your Library open and did not let go of it.",
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Holds the Library's lock shared while something must keep every service
/// from starting on it (a copy being made): a service takes it exclusive,
/// so none starts until this is dropped. `None` when no service ever ran
/// for it (there is no lock file, and none is made in the Library's folder).
#[must_use]
pub fn hold_released(master_db: &Path) -> Option<std::fs::File> {
    let file = std::fs::File::open(lock_path(master_db)).ok()?;
    file.try_lock_shared().ok()?;
    Some(file)
}

mod dj_facts;

mod query_reads;

pub mod unwind;
mod unwind_library;
mod unwind_values;
pub mod first_beat;
pub mod review_first_beat;
pub mod cues;
pub mod retry;
pub mod fact_warnings;
pub mod whereabouts;
