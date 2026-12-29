//! Working on a copy of the Library (wbx-689), as the window offers it: the
//! welcome on the first start, making the copy with its progress, switching
//! between the copy and the rekordbox Library, and "Make this copy my
//! Library". The copy, the choice and the copy's rules are
//! `rbl_db::library_copy`; Library Protection per Library is
//! `rbl_library::protection::dir_for`.
//!
//! - The welcome is asked only on a machine where the window has never
//!   chosen (no choice recorded), when there is a rekordbox Library to copy,
//!   and never under a test harness's `RBXPORT_OPTIONS`.
//! - Every switch records the choice, then starts the application again on
//!   the chosen Library, so the service, the command line and the MCP server
//!   (which find the Library the same way) follow the window.
//! - The rekordbox Library always opens with Library Protection on after a
//!   switch to it; a new copy opens with it off.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rbl_db::library_copy::{self, CopyError, Which};
use serde::Serialize;
use tauri::Manager;

use crate::commands::blocking;
use crate::dto::LibraryProblemDto;
use crate::error::{AppError, AppResult, ErrorKind};
use crate::state::AppState;

/// The event a copy's progress is sent on: a [`CopyProgressDto`].
pub const PROGRESS_EVENT: &str = "library-copy:progress";

/// The event sent when which Library is open, or what it is, changed.
pub const CHANGED_EVENT: &str = "library-copy:changed";

/// The step recorded by "Make this copy my Library", and by whom.
const MADE_MINE_BY: &str = "dj";

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyProgressDto {
    pub copied_bytes: u64,
    pub total_bytes: u64,
}

/// Which Library the window has open, for the marker and Preferences.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts the window shows, sent as JSON"
)]
pub struct LibraryCopyDto {
    /// The open Library is a copy wreckordbox made.
    pub copy_open: bool,
    /// The copy's rules hold: nothing outside the copy is written.
    pub copy_rules: bool,
    /// The DJ made the copy their Library.
    pub made_mine: bool,
    /// A complete copy is on disk, so the window can switch to it.
    pub copy_exists: bool,
    /// Where the copy is (or would be).
    pub copy_dir: Option<String>,
    /// The window can switch at all: not under a test harness, and with a
    /// data folder.
    pub can_switch: bool,
}

/// The copy being made now, to cancel.
fn cancel_flag() -> &'static Mutex<Option<Arc<AtomicBool>>> {
    static FLAG: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
    &FLAG
}

/// wreckordbox's data folder, unless a harness steers the Library.
fn data_dir(sources: &rbl_db::locate::Sources) -> Option<PathBuf> {
    if sources.overridden {
        return None;
    }
    sources.app_data.clone()
}

fn sources() -> AppResult<rbl_db::locate::Sources> {
    rbl_db::locate::Sources::installed().map_err(|e| {
        AppError::new(
            ErrorKind::NotFound,
            "Could not read the library's location.",
        )
        .with_detail(e.to_string())
    })
}

/// The welcome to show instead of loading, on the first start: when the
/// window has never chosen and there is a rekordbox Library to copy.
/// Blocking: measures the Library.
pub(crate) fn first_run() -> Option<LibraryProblemDto> {
    let sources = rbl_db::locate::Sources::installed().ok()?;
    let data = data_dir(&sources)?;
    if library_copy::read_choice(&data).is_some() {
        return None;
    }
    let rbl_db::locate::Located::Found { location } = rbl_db::locate::locate_with(&sources).ok()?
    else {
        return None;
    };
    Some(LibraryProblemDto::Welcome {
        size_bytes: library_copy::size(&location.master_db).ok(),
        master_db: location.master_db.display().to_string(),
        copy_dir: library_copy::copy_dir(&data).display().to_string(),
    })
}

/// Whether a Library that would not open is one the window has not chosen
/// yet: with no rekordbox Library at all, the first start's welcome says so
/// over the question to make one.
pub(crate) fn never_chosen() -> bool {
    rbl_db::locate::Sources::installed()
        .ok()
        .as_ref()
        .is_some_and(never_chosen_in)
}

/// [`never_chosen`] on `sources`.
pub(crate) fn never_chosen_in(sources: &rbl_db::locate::Sources) -> bool {
    data_dir(sources).is_some_and(|data| library_copy::read_choice(&data).is_none())
}

/// Whether the window chose the copy, on `sources`, whether or not the
/// copy is there.
pub(crate) fn copy_chosen_in(sources: &rbl_db::locate::Sources) -> bool {
    data_dir(sources).is_some_and(|data| library_copy::read_choice(&data) == Some(Which::Copy))
}

/// Turns Library Protection on for the rekordbox Library: what every way to
/// it from the window does first (the copy's own switch, the welcome's
/// "Open my real Library instead", Database management's drive switch and
/// "use the default drive", a new Library). Per Library, never carried from
/// the copy: on, until the DJ turns it off.
pub(crate) fn protect_real(state_dir: &Path) -> AppResult<()> {
    record_protection(state_dir, true).map_err(|e| {
        AppError::new(
            ErrorKind::Internal,
            "Library Protection could not be turned on, so the Library was not switched.",
        )
        .with_detail(e.to_string())
    })
}

/// Records that the window uses the rekordbox Library from now on (after
/// making a new one), with its Library Protection turned on first.
pub(crate) fn choose_real(state_dir: &Path) -> AppResult<()> {
    protect_real(state_dir)?;
    if let Some(data) = rbl_db::locate::Sources::installed()
        .ok()
        .as_ref()
        .and_then(data_dir)
    {
        if let Err(error) = library_copy::record_choice(&data, Which::Real) {
            tracing::warn!(%error, "could not record the choice of the rekordbox Library");
        }
    }
    Ok(())
}

/// Which Library is open, and whether the window can switch.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri's State extractor is injected by value"
)]
pub async fn library_copy_state(
    state: tauri::State<'_, Arc<AppState>>,
) -> AppResult<LibraryCopyDto> {
    let location = state.location().ok();
    blocking("library_copy_state", move || {
        Ok(describe(location.as_ref(), &sources()?))
    })
    .await
}

fn describe(
    location: Option<&rbl_db::LibraryLocation>,
    sources: &rbl_db::locate::Sources,
) -> LibraryCopyDto {
    let data = data_dir(sources);
    let open = location.and_then(library_copy::marker);
    let existing = data.as_deref().and_then(library_copy::existing_copy);
    // Whether the DJ made it theirs: the open copy's word, else the kept one's.
    let marker = open.clone().or_else(|| {
        existing.as_ref().and_then(|master_db| {
            library_copy::marker(&rbl_db::LibraryLocation {
                master_db: master_db.clone(),
                share_root: PathBuf::new(),
                passphrase: String::new(),
                is_real_install: false,
            })
        })
    });
    LibraryCopyDto {
        copy_open: open.is_some(),
        copy_rules: location.is_some_and(library_copy::copy_rules_apply),
        made_mine: matches!(
            marker,
            Some(Some(library_copy::Marker {
                made_mine: Some(_),
                ..
            }))
        ),
        copy_exists: existing.is_some(),
        copy_dir: data
            .as_deref()
            .map(|data| library_copy::copy_dir(data).display().to_string()),
        can_switch: data.is_some(),
    }
}

/// The welcome's "Make a copy of my Library and start": copies the
/// rekordbox Library into the data folder ([`PROGRESS_EVENT`] as it goes),
/// records the copy as the window's choice, and loads it. The copy's
/// Library Protection is recorded off before it is published. Refused while
/// rekordbox runs or another wreckordbox has the Library open.
#[tauri::command]
pub async fn make_library_copy(app: tauri::AppHandle) -> AppResult<()> {
    blocking("make_library_copy", move || {
        let sources = sources()?;
        let data = data_dir(&sources).ok_or_else(|| {
            AppError::new(
                ErrorKind::Internal,
                "There is no folder to make the copy in.",
            )
        })?;
        let source = match library_copy::existing_copy(&data) {
            // Made earlier and kept: opened as it is, never replaced.
            Some(_) => None,
            // The rekordbox Library, whatever the window chose: a copy that
            // went missing is made again from it.
            None => Some(
                rbl_db::locate::locate_rekordbox_with(&sources)
                    .and_then(rbl_db::locate::Located::into_location)
                    .map_err(|e| {
                        AppError::new(ErrorKind::NotFound, "There is no Library to copy.")
                            .with_detail(e.to_string())
                    })?,
            ),
        };
        if let Some(source) = &source {
            let state = Arc::clone(app.state::<Arc<AppState>>().inner());
            if rbl_backup::journal::pending(state.backup_dir()) {
                return Err(AppError::new(
                    ErrorKind::ReadOnly,
                    "A restore of a Library is unfinished. Open wreckordbox again to finish it, then make the copy.",
                ));
            }
            // A service the command line or the MCP server started, idle,
            // lets go first; while the copy is made none starts on it.
            let _held = release_for_copy(source)?;
            let flag = Arc::new(AtomicBool::new(false));
            *cancel_flag()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&flag));
            let mut last = std::time::Instant::now();
            let made = library_copy::make_copy(
                source,
                &data,
                &flag,
                |progress| {
                    // Often enough to move a bar, not a flood of events.
                    if last.elapsed().as_millis() >= 100 || progress.copied == progress.total {
                        last = std::time::Instant::now();
                        let _ = tauri::Emitter::emit(
                            &app,
                            PROGRESS_EVENT,
                            CopyProgressDto {
                                copied_bytes: progress.copied,
                                total_bytes: progress.total,
                            },
                        );
                    }
                },
                |folder| {
                    record_protection(folder, false)?;
                    set_aside_existing(folder, source)
                },
            );
            *cancel_flag()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            match made {
                Ok(copy) => {
                    tracing::info!(path = %copy.master_db.display(), "made a copy of the Library");
                }
                Err(CopyError::Cancelled) => {
                    return Err(AppError::new(
                        ErrorKind::Cancelled,
                        "The copy was cancelled. Nothing was kept.",
                    ))
                }
                Err(CopyError::Failed(why)) => return Err(AppError::new(ErrorKind::Internal, why)),
            }
        }
        library_copy::record_choice(&data, Which::Copy).map_err(|e| {
            AppError::new(
                ErrorKind::Internal,
                "The copy is made, but the choice to open it could not be saved.",
            )
            .with_detail(e.to_string())
        })?;
        app.state::<Arc<AppState>>().set_library_problem(None);
        crate::spawn_library_load(app.clone());
        let _ = tauri::Emitter::emit(&app, CHANGED_EVENT, ());
        Ok(())
    })
    .await
}

/// Stops the copy being made; it leaves nothing.
#[tauri::command]
pub fn cancel_library_copy() {
    if let Some(flag) = cancel_flag()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
    {
        flag.store(true, Ordering::SeqCst);
    }
}

/// The welcome's "Open my real Library instead (protected)": records the
/// choice, turns the rekordbox Library's protection on, and loads it.
#[tauri::command]
pub async fn open_real_library(app: tauri::AppHandle) -> AppResult<()> {
    blocking("open_real_library", move || {
        let state = Arc::clone(app.state::<Arc<AppState>>().inner());
        choose(Which::Real, state.backup_dir())?;
        state.set_library_problem(None);
        crate::spawn_library_load(app.clone());
        Ok(())
    })
    .await
}

/// "Switch to my real Library" and "Switch to the copy": records the
/// choice and starts the application again on that Library, as switching a
/// drive does. The copy is kept on disk either way. The rekordbox Library
/// opens with its Library Protection on.
#[tauri::command]
pub async fn switch_library_copy(app: tauri::AppHandle, to_copy: bool) -> AppResult<()> {
    let state = Arc::clone(app.state::<Arc<AppState>>().inner());
    blocking("switch_library_copy", move || {
        choose(
            if to_copy { Which::Copy } else { Which::Real },
            state.backup_dir(),
        )?;
        tracing::info!(
            to_copy,
            "switched between the copy and the rekordbox Library; restarting"
        );
        crate::shutdown::drain_then(&state, || app.restart())
    })
    .await
}

/// What the DJ is told when a service by itself is working on the Library
/// (a Run, a separation, a Stick load, another client) as the copy would be
/// made: it is never stopped for the copy.
pub(crate) const BUSY: &str =
    "An assistant or the command-line tool is working on your Library right now. Wait for it to finish, then make the copy.";

/// Asks a service running by itself for `source` to stop, waits for it,
/// and answers the Library's lock held shared, so no service starts on it
/// while the copy is made. Refused while another window has it.
fn release_for_copy(
    source: &rbl_db::LibraryLocation,
) -> AppResult<wreckordbox_service::SharedLibraryLock> {
    let refused = || {
        AppError::new(
            ErrorKind::ReadOnly,
            "Another wreckordbox window has your Library open. Close it, then make the copy.",
        )
    };
    if let Ok(config) = wreckordbox_service::Config::from_env() {
        wreckordbox_service::release_library(source, &config).map_err(|error| {
            if error.code == wreckordbox_service::codes::SERVICE_BUSY {
                AppError::new(ErrorKind::ReadOnly, BUSY)
            } else {
                refused().with_detail(error.message)
            }
        })?;
    }
    if !wreckordbox_service::library_released(&source.master_db) {
        return Err(refused());
    }
    // No guard, no copy: a service that started between the two looks, or
    // a lock that cannot be asked for, and the reason goes with the refusal.
    wreckordbox_service::hold_released(&source.master_db).map_err(|error| {
        if error.code == wreckordbox_service::codes::SERVICE_ALREADY_RUNNING {
            refused().with_detail(error.message)
        } else {
            AppError::new(
                ErrorKind::ReadOnly,
                "Your Library could not be held still for the copy, so no copy was made.",
            )
            .with_detail(error.message)
        }
    })
}

fn choose(which: Which, state_dir: &Path) -> AppResult<()> {
    choose_with(&sources()?, which, state_dir)
}

/// [`choose`] over the given files: a switch to the rekordbox Library turns
/// its Library Protection on before the choice is recorded.
fn choose_with(sources: &rbl_db::locate::Sources, which: Which, state_dir: &Path) -> AppResult<()> {
    let data = data_dir(sources).ok_or_else(|| {
        AppError::new(
            ErrorKind::ReadOnly,
            "The Library is chosen by the test harness here, so it is not switched.",
        )
    })?;
    if which == Which::Copy && library_copy::existing_copy(&data).is_none() {
        return Err(AppError::new(
            ErrorKind::NotFound,
            "There is no copy of your Library to switch to.",
        ));
    }
    if which == Which::Real {
        // Per Library, never carried from the copy: on, until the DJ turns it off.
        protect_real(state_dir)?;
    }
    library_copy::record_choice(&data, which).map_err(|e| {
        AppError::new(ErrorKind::Internal, "The choice could not be saved.")
            .with_detail(e.to_string())
    })
}

/// A collection wreckordbox never worked on is not a pile of work: the
/// tracks it holds as it is first copied do not wait in Intake, only those
/// added after (the DJ can bring them in from the Intake view). A Library
/// that already has a Sidecar was prepared in wreckordbox, and its Intake
/// is copied as it is.
fn set_aside_existing(folder: &Path, source: &rbl_db::LibraryLocation) -> rbl_db::Result<()> {
    let sidecar = |library: &Path| library.join(library_copy::SIDECAR_FOLDER);
    if source
        .master_db
        .parent()
        .map(sidecar)
        .is_some_and(|dir| dir.exists())
    {
        return Ok(());
    }
    let copy = rbl_db::Library::open(
        rbl_db::LibraryLocation {
            master_db: folder.join("master.db"),
            share_root: folder.join("share"),
            passphrase: source.passphrase.clone(),
            is_real_install: false,
        },
        rbl_db::OpenMode::ReadOnly,
    )?;
    let ids = copy
        .connection()
        .prepare("SELECT ID FROM djmdContent WHERE COALESCE(rb_local_deleted, 0) = 0")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    wreckordbox_service::intake::set_aside_existing(&sidecar(folder), ids)?;
    Ok(())
}

fn record_protection(dir: &Path, on: bool) -> rbl_db::Result<()> {
    rbl_library::protection::store(dir, on)
        .map(drop)
        .map_err(rbl_db::DbError::from)
}

/// "Make this copy my Library", once the DJ confirmed it: records the step
/// in the copy (by the DJ, with its time), turns its Library Protection on,
/// and from then on the copy's rules no longer hold (a key may be written
/// into audio files again). It stays in wreckordbox's folder, and rekordbox
/// does not see it.
#[tauri::command]
pub async fn make_library_copy_mine(app: tauri::AppHandle) -> AppResult<LibraryCopyDto> {
    let state = Arc::clone(app.state::<Arc<AppState>>().inner());
    blocking("make_library_copy_mine", move || {
        let location = state.location()?;
        make_mine_protected(&location, || crate::service_host::set_protection_as_dj(&state, true), || {
            state.core().edit_gate().lock()
        })?;
        tracing::info!(path = %location.master_db.display(), source = MADE_MINE_BY, "the copy was made the DJ's Library");
        let _ = tauri::Emitter::emit(&app, CHANGED_EVENT, ());
        Ok(describe(Some(&location), &sources()?))
    })
    .await
}

/// "Make this copy my Library" at `location`: Library Protection turned on
/// first (`turn_on`), and only once it is, the step recorded in the copy's
/// marker, which lifts the copy's rules. A failure to turn it on changes
/// nothing; a stop between the two leaves the copy protected with its
/// rules still holding.
fn make_mine_protected<Gate>(
    location: &rbl_db::LibraryLocation,
    turn_on: impl FnOnce() -> Result<(), String>,
    // Held while the step is recorded, so no edit runs part-way; not while
    // Library Protection turns, which takes the hosting slot itself.
    gate: impl FnOnce() -> Gate,
) -> AppResult<()> {
    if !library_copy::is_copy(location) {
        return Err(AppError::new(
            ErrorKind::Internal,
            "This Library is not a copy.",
        ));
    }
    turn_on().map_err(|why| {
        AppError::new(
            ErrorKind::ReadOnly,
            "Library Protection could not be turned on, so the copy was not made your Library.",
        )
        .with_detail(why)
    })?;
    let held = gate();
    library_copy::make_mine(location, MADE_MINE_BY).map_err(|e| {
        AppError::new(
            ErrorKind::Internal,
            "The copy could not be made your Library.",
        )
        .with_detail(e.to_string())
    })?;
    drop(held);
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_harness_location_is_never_switched_or_welcomed() {
        let root = tempfile::tempdir().unwrap();
        let mut sources = rbl_db::locate::Sources::under(root.path());
        assert!(data_dir(&sources).is_some());
        sources.overridden = true;
        assert!(data_dir(&sources).is_none());
        let shown = describe(None, &sources);
        assert!(!shown.can_switch && !shown.copy_open && !shown.copy_rules);
    }

    /// A machine under `root` with a rekordbox Library and a copy of it.
    fn machine(
        root: &Path,
    ) -> (
        rbl_db::locate::Sources,
        rbl_db::LibraryLocation,
        rbl_db::LibraryLocation,
    ) {
        let sources = rbl_db::locate::Sources::under(root);
        std::fs::create_dir_all(&sources.default_dir).unwrap();
        let real = rbl_db::fixture::build(&sources.default_dir, rbl_db::fixture::Shape::default())
            .unwrap();
        let copy = library_copy::make_copy(
            &real,
            sources.app_data.as_deref().unwrap(),
            &AtomicBool::new(false),
            |_| {},
            |folder| record_protection(folder, false),
        )
        .unwrap();
        (sources, real, copy)
    }

    fn set_aside(copy: &rbl_db::LibraryLocation) -> Option<String> {
        let folder = copy.master_db.parent().unwrap();
        std::fs::read_to_string(
            folder
                .join(library_copy::SIDECAR_FOLDER)
                .join("intake-existing.txt"),
        )
        .ok()
    }

    /// The first copy sets every track it holds aside from Intake; the
    /// rekordbox Library itself is not written.
    #[test]
    fn a_first_copy_sets_the_tracks_already_there_aside_from_intake() {
        let root = tempfile::tempdir().unwrap();
        let (_, real, copy) = machine(root.path());
        set_aside_existing(copy.master_db.parent().unwrap(), &real).unwrap();
        let ids = set_aside(&copy).unwrap();
        assert_eq!(
            ids.lines().count(),
            rbl_db::fixture::Shape::default().tracks
        );
        assert!(ids.lines().any(|id| id == rbl_db::fixture::track_id(0)));
        assert_eq!(set_aside(&real), None);
    }

    /// Added dates come across as they were, not as the day of the copy.
    #[test]
    fn a_first_copy_keeps_the_added_dates() {
        fn dates(location: &rbl_db::LibraryLocation) -> Vec<(String, String, String)> {
            let library =
                rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
            let mut read = library
                .connection()
                .prepare("SELECT ID, StockDate, created_at FROM djmdContent ORDER BY ID")
                .unwrap();
            let rows = read
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .unwrap();
            rows.map(Result::unwrap).collect()
        }
        let root = tempfile::tempdir().unwrap();
        let sources = rbl_db::locate::Sources::under(root.path());
        std::fs::create_dir_all(&sources.default_dir).unwrap();
        let real = rbl_db::fixture::build(&sources.default_dir, rbl_db::fixture::Shape::default())
            .unwrap();
        rbl_db::Library::open(real.clone(), rbl_db::OpenMode::ReadWrite)
            .unwrap()
            .connection()
            .execute(
                "UPDATE djmdContent SET StockDate = date('2019-03-01', '+' || (ID % 100) || ' days'), \
                 created_at = '2019-03-01 10:00:00.000 +00:00'",
                [],
            )
            .unwrap();
        let before = dates(&real);
        assert!(before.iter().any(|(_, added, _)| added == "2019-03-02"));
        let copy = library_copy::make_copy(
            &real,
            sources.app_data.as_deref().unwrap(),
            &AtomicBool::new(false),
            |_| {},
            |folder| record_protection(folder, false),
        )
        .unwrap();
        set_aside_existing(copy.master_db.parent().unwrap(), &real).unwrap();
        assert_eq!(dates(&copy), before);
    }

    /// A Library already prepared in wreckordbox keeps its Intake.
    #[test]
    fn a_library_with_a_sidecar_keeps_its_intake_when_copied() {
        let root = tempfile::tempdir().unwrap();
        let (_, real, copy) = machine(root.path());
        std::fs::create_dir_all(
            real.master_db
                .parent()
                .unwrap()
                .join(library_copy::SIDECAR_FOLDER),
        )
        .unwrap();
        set_aside_existing(copy.master_db.parent().unwrap(), &real).unwrap();
        assert_eq!(set_aside(&copy), None);
    }

    /// Switching to the rekordbox Library turns its Library Protection on,
    /// whatever it was (here: turned off by the DJ earlier), and leaves the
    /// copy's alone; switching to the copy leaves the rekordbox Library's.
    #[test]
    fn switching_to_the_real_library_turns_its_protection_on_even_when_it_was_off() {
        let root = tempfile::tempdir().unwrap();
        let (sources, _real, copy) = machine(root.path());
        let state = root.path().join("state");
        let data = sources.app_data.clone().unwrap();
        rbl_library::protection::store(&state, false).unwrap();

        choose_with(&sources, Which::Copy, &state).unwrap();
        assert_eq!(library_copy::read_choice(&data), Some(Which::Copy));
        assert!(
            !rbl_library::protection::read(&state).protect_library,
            "the switch to the copy leaves it"
        );

        choose_with(&sources, Which::Real, &state).unwrap();
        assert_eq!(library_copy::read_choice(&data), Some(Which::Real));
        assert!(
            rbl_library::protection::read(&state).protect_library,
            "on after the switch to it"
        );
        assert!(
            !rbl_library::protection::read(copy.master_db.parent().unwrap()).protect_library,
            "the copy keeps its own"
        );
    }

    /// The protection is turned on before the choice is recorded: when it
    /// cannot be, the choice stays as it was.
    #[test]
    fn a_switch_to_the_real_library_that_cannot_protect_it_is_not_made() {
        let root = tempfile::tempdir().unwrap();
        let (sources, _real, _copy) = machine(root.path());
        let data = sources.app_data.clone().unwrap();
        choose_with(&sources, Which::Copy, &root.path().join("state")).unwrap();
        // A file where the state folder should be: nothing can be written in it.
        let blocked = root.path().join("blocked");
        std::fs::write(&blocked, b"").unwrap();
        assert!(choose_with(&sources, Which::Real, &blocked).is_err());
        assert_eq!(library_copy::read_choice(&data), Some(Which::Copy));
    }

    /// "Make this copy my Library": Library Protection on first; when it
    /// cannot be turned on, the copy's rules still hold and nothing is
    /// recorded.
    #[test]
    fn making_the_copy_mine_turns_protection_on_before_the_rules_are_lifted() {
        let root = tempfile::tempdir().unwrap();
        let (_sources, _real, copy) = machine(root.path());
        let refused = make_mine_protected(&copy, || Err("not the writer".into()), || ());
        assert!(refused.is_err());
        assert!(
            library_copy::copy_rules_apply(&copy),
            "the rules still hold"
        );

        let folder = copy.master_db.parent().unwrap().to_path_buf();
        let mut turned_with_rules = None;
        make_mine_protected(
            &copy,
            || {
                turned_with_rules = Some(library_copy::copy_rules_apply(&copy));
                record_protection(&folder, true).map_err(|e| e.to_string())
            },
            || (),
        )
        .unwrap();
        assert_eq!(
            turned_with_rules,
            Some(true),
            "protection turned while the rules held"
        );
        assert!(!library_copy::copy_rules_apply(&copy));
        assert!(rbl_library::protection::read(&folder).protect_library);
    }

    /// Database management never lists the copy, nor marks a drive as the
    /// one open while the copy is.
    #[test]
    fn database_management_never_lists_the_copy() {
        let root = tempfile::tempdir().unwrap();
        let (sources, real, copy) = machine(root.path());
        let listed =
            crate::new_library::drive_list(&sources, Some(copy.master_db.clone()), Vec::new());
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert_eq!(listed[0].master_db, real.master_db.display().to_string());
        assert!(!listed[0].current);
        // Nor when a drive search turned it up.
        let listed = crate::new_library::drive_list(
            &sources,
            Some(real.master_db.clone()),
            vec![("Copy".into(), copy.master_db.clone())],
        );
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert!(listed[0].current);
    }
}
