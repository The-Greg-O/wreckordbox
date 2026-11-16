//! A copy of the Library to work on (wbx-689).
//!
//! On first launch the DJ may make a copy of the rekordbox Library in
//! wreckordbox's own data folder and work on that instead: the database
//! (`master.db` with its `-wal`), the `share/` analysis and artwork, the
//! two playlist files rekordbox keeps beside it, and the Sidecar. rekordbox
//! never sees the copy, and nothing outside it is written while it is open.
//!
//! - **Where.** `<data>/wreckordbox/library-copy/` ([`data_dir`],
//!   [`COPY_FOLDER`]): `~/Library/Application Support/wreckordbox/` on macOS,
//!   `$XDG_DATA_HOME/wreckordbox/` (`~/.local/share/wreckordbox/`) on Linux,
//!   the same folder the backup state is kept under.
//! - **Which Library opens.** The window's choice is [`CHOICE_FILE`] in the
//!   data folder. [`locate`](crate::locate) reads it before rekordbox's own
//!   setting, so the window, the service, the `wreckordbox` command line and
//!   the MCP server all open the Library the window chose. rekordbox's
//!   `rekordbox3.settings` is never pointed at the copy.
//! - **What makes a folder a copy.** [`MARKER_FILE`] in the copy's folder,
//!   written into the copy before it is published. While it has not been
//!   [made the DJ's Library](make_mine), [`copy_rules_apply`]: every writer
//!   that would change a file outside the copy (tags in audio files, moving
//!   or renaming audio files, relocating to files that are renamed, imports
//!   that copy audio into a music folder) asks [`refuse_outside`] first.
//! - **Atomic.** [`make_copy`] copies into a temporary folder beside the
//!   copy's, checks the copy opens with the Library's key, and renames it
//!   into place last: a half copy never has the copy's name, so it is never
//!   opened. Cancelling, or any failure, removes the temporary folder.
//! - **Consistent.** The database is copied through SQLite's online backup
//!   API from a read-only connection: one consistent snapshot of `master.db`
//!   with its `-wal`, even while `rekordboxAgent` (which stays in the macOS
//!   menu bar after rekordbox quits) has it open. The copy is refused only
//!   while the rekordbox application runs, which writes analysis and
//!   playlist files beside it ([`copy_refusal`]). The Sidecar's database
//!   files are compared before and after, the copy taken again if they
//!   moved.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::{DbError, LibraryLocation, Result};

/// Names wreckordbox's data folder instead of the platform's, for tests and
/// for a second, separate install. Under test mode nothing is read from the
/// platform's folder unless this is set.
pub const DATA_DIR_ENV: &str = "WRECKORDBOX_DATA_DIR";

/// The copy's folder inside the data folder.
pub const COPY_FOLDER: &str = "library-copy";

/// The temporary folder a copy is made in before it is renamed into place.
pub const PARTIAL_FOLDER: &str = "library-copy.partial";

/// The window's choice of Library, in the data folder.
pub const CHOICE_FILE: &str = "library-choice.json";

/// The file in a copy's folder that says it is a copy, of what, and
/// whether the DJ made it their Library.
pub const MARKER_FILE: &str = "wreckordbox-copy.json";

/// The Sidecar's folder beside `master.db` (`wreckordbox_sidecar::FOLDER_NAME`).
pub const SIDECAR_FOLDER: &str = "wreckordbox-sidecar";

/// Sidecar folders that hold only what can be made again; not copied (the
/// Sidecar's backup part skips the same, `rbl_backup::sidecar_part::REGENERABLE`).
const SIDECAR_SKIPPED: [&str; 4] = ["work", "auditions", "renders", "cache"];

/// The files rekordbox keeps beside `master.db` that belong to the Library.
const LIBRARY_FILES: [&str; 2] = ["masterPlaylists6.xml", "automixPlaylist6.xml"];

/// wreckordbox's data folder: [`DATA_DIR_ENV`], else the platform's data
/// folder's `wreckordbox`. `None` under test mode without [`DATA_DIR_ENV`],
/// so a test never reads or writes the installed app's choice.
#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    if let Some(chosen) = std::env::var_os(DATA_DIR_ENV).filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(chosen));
    }
    if crate::test_mode() {
        return None;
    }
    dirs::data_dir().map(|dir| dir.join("wreckordbox"))
}

/// The copy's folder under `data_dir`.
#[must_use]
pub fn copy_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(COPY_FOLDER)
}

/// Which Library the window chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    /// rekordbox's Library, found as rekordbox finds it.
    Real,
    /// The copy in the data folder.
    Copy,
}

#[derive(Serialize, Deserialize)]
struct Choice {
    library: Which,
}

/// The choice recorded in `data_dir`, or `None` when the window has never
/// made one (the first run). A file that cannot be read says nothing.
#[must_use]
pub fn read_choice(data_dir: &Path) -> Option<Which> {
    let bytes = std::fs::read(data_dir.join(CHOICE_FILE)).ok()?;
    serde_json::from_slice::<Choice>(&bytes)
        .ok()
        .map(|choice| choice.library)
}

/// Records the window's choice, written whole and renamed into place.
pub fn record_choice(data_dir: &Path, library: Which) -> Result<()> {
    rbl_core::durable::create_dir_all(data_dir)?;
    let text =
        serde_json::to_vec_pretty(&Choice { library }).map_err(|e| DbError::Open(e.to_string()))?;
    rbl_core::durable::write(&data_dir.join(CHOICE_FILE), &text)?;
    Ok(())
}

/// The copy's `master.db` under `data_dir`, when a complete copy is there.
#[must_use]
pub fn existing_copy(data_dir: &Path) -> Option<PathBuf> {
    let dir = copy_dir(data_dir);
    let master_db = dir.join("master.db");
    (master_db.is_file() && dir.join(MARKER_FILE).is_file()).then_some(master_db)
}

/// What a copy's [`MARKER_FILE`] records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    /// The `master.db` it was copied from.
    pub copied_from: PathBuf,
    /// When, in seconds since 1970.
    pub copied_at: u64,
    /// Set once the DJ made the copy their Library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_mine: Option<MadeMine>,
}

/// The record of "Make this copy my Library".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeMine {
    /// When, in seconds since 1970.
    pub at: u64,
    /// Who asked: `dj`.
    pub source: String,
}

fn library_dir(location: &LibraryLocation) -> &Path {
    location
        .master_db
        .parent()
        .unwrap_or_else(|| Path::new("."))
}

/// The marker of the Library at `location`: `None` when it is not a copy,
/// `Some(None)` when it is one whose marker cannot be read.
#[must_use]
pub fn marker(location: &LibraryLocation) -> Option<Option<Marker>> {
    let file = library_dir(location).join(MARKER_FILE);
    match std::fs::read(&file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(None),
        Ok(bytes) => Some(serde_json::from_slice(&bytes).ok()),
    }
}

/// Whether the Library at `location` is a copy wreckordbox made (made the
/// DJ's or not).
#[must_use]
pub fn is_copy(location: &LibraryLocation) -> bool {
    marker(location).is_some()
}

/// Whether the copy's rules hold for the Library at `location`: it is a
/// copy and the DJ has not made it their Library. A marker that cannot be
/// read holds them, on the safe side.
#[must_use]
pub fn copy_rules_apply(location: &LibraryLocation) -> bool {
    matches!(
        marker(location),
        Some(
            None | Some(Marker {
                made_mine: None,
                ..
            })
        )
    )
}

/// What the DJ is told when something would change a file outside the copy.
#[must_use]
pub fn outside_message(what: &str) -> String {
    format!(
        "This is a copy of your Library, and {what} would change files outside the copy, so nothing was changed. \
         Switch to your real Library to do it, or make this copy your Library in Preferences."
    )
}

/// Refuses `what` while the copy's rules hold for the Library at
/// `location`: every writer that would change a file outside the Library's
/// own folder asks this first.
pub fn refuse_outside(location: &LibraryLocation, what: &str) -> Result<()> {
    if copy_rules_apply(location) {
        return Err(DbError::WriteRefused(outside_message(what)));
    }
    Ok(())
}

/// Whether `error` is a refusal from [`refuse_outside`].
#[must_use]
pub fn refused_outside(error: &DbError) -> bool {
    matches!(error, DbError::WriteRefused(why) if why.starts_with("This is a copy of your Library"))
}

/// "Make this copy my Library": records, in the copy's marker, that the DJ
/// (`source`) made it their Library. The copy's rules no longer hold from
/// then on. Refused for a Library that is not a copy.
pub fn make_mine(location: &LibraryLocation, source: &str) -> Result<Marker> {
    let mut marker = match marker(location) {
        None => return Err(DbError::Open("This Library is not a copy.".into())),
        Some(None) => Marker {
            copied_from: PathBuf::new(),
            copied_at: 0,
            made_mine: None,
        },
        Some(Some(marker)) => marker,
    };
    if marker.made_mine.is_none() {
        marker.made_mine = Some(MadeMine {
            at: now(),
            source: source.to_owned(),
        });
        write_marker(library_dir(location), &marker)?;
    }
    Ok(marker)
}

fn write_marker(dir: &Path, marker: &Marker) -> Result<()> {
    let text = serde_json::to_vec_pretty(marker).map_err(|e| DbError::Open(e.to_string()))?;
    rbl_core::durable::write(&dir.join(MARKER_FILE), &text)?;
    Ok(())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The database's own files beside `master.db`: copied through SQLite's
/// online backup (`master.db` with what is still in its `-wal`), never as
/// files.
const DATABASE_FILES: [&str; 4] = [
    "master.db",
    "master.db-wal",
    "master.db-shm",
    "master.db-journal",
];

/// The Sidecar's database files that are never copied: SQLite remakes its
/// shared-memory index.
const SIDECAR_UNCOPIED: [&str; 1] = ["sidecar.db-shm"];

/// What [`make_copy`] copies as files, besides the database, of the Library
/// whose `master.db` is given: each regular file, with the path it takes in
/// the copy.
fn plan(master_db: &Path) -> std::io::Result<Vec<(PathBuf, PathBuf)>> {
    let dir = master_db.parent().unwrap_or_else(|| Path::new("."));
    let mut files = Vec::new();
    for name in LIBRARY_FILES {
        let path = dir.join(name);
        if path.is_file() {
            files.push((path, PathBuf::from(name)));
        }
    }
    walk(dir, Path::new("share"), &[], &mut files)?;
    walk(dir, Path::new(SIDECAR_FOLDER), &SIDECAR_SKIPPED, &mut files)?;
    files.retain(|(_, relative)| {
        let name = relative
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        let in_sidecar = relative.starts_with(SIDECAR_FOLDER);
        !(in_sidecar && (name.starts_with('.') || SIDECAR_UNCOPIED.contains(&name)))
    });
    Ok(files)
}

/// Adds every regular file under `root/relative` to `files`, skipping the
/// top-level folders named in `skipped`. Links are not followed.
fn walk(
    root: &Path,
    relative: &Path,
    skipped: &[&str],
    files: &mut Vec<(PathBuf, PathBuf)>,
) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(root.join(relative)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    let mut entries = entries.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let kind = entry.file_type()?;
        let name = relative.join(entry.file_name());
        if kind.is_dir() {
            if relative.components().count() == 1
                && skipped.iter().any(|skip| entry.file_name() == *skip)
            {
                continue;
            }
            walk(root, &name, &[], files)?;
        } else if kind.is_file() {
            files.push((entry.path(), name));
        }
    }
    Ok(())
}

/// The database's size as files: `master.db` and its `-wal`, about what
/// its backup takes.
fn database_size(master_db: &Path) -> u64 {
    let dir = master_db.parent().unwrap_or_else(|| Path::new("."));
    DATABASE_FILES[..2]
        .iter()
        .filter_map(|name| std::fs::metadata(dir.join(name)).ok())
        .map(|meta| meta.len())
        .sum()
}

/// How many bytes a copy of the Library at `master_db` takes: what
/// [`make_copy`] would copy.
pub fn size(master_db: &Path) -> std::io::Result<u64> {
    Ok(database_size(master_db)
        + plan(master_db)?
            .iter()
            .filter_map(|(path, _)| std::fs::metadata(path).ok())
            .map(|meta| meta.len())
            .sum::<u64>())
}

/// Why a copy was not made.
#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    /// The DJ cancelled it; nothing is left of it.
    #[error("The copy was cancelled.")]
    Cancelled,
    /// The copy could not be made; nothing is left of it.
    #[error("{0}")]
    Failed(String),
}

impl From<std::io::Error> for CopyError {
    fn from(error: std::io::Error) -> Self {
        Self::Failed(format!("The copy could not be made: {error}"))
    }
}

impl From<rusqlite::Error> for CopyError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Failed(format!(
            "Your Library's database could not be copied: {error}"
        ))
    }
}

/// Copying is going on: `copied` of `total` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub copied: u64,
    pub total: u64,
}

/// What the DJ is told when rekordbox is running as a copy is asked for.
/// rekordbox writes analysis files and the playlist files beside the
/// database while it runs; its agent, `rekordboxAgent`, does not stop a
/// copy (the database is copied as one consistent snapshot even while
/// another program has it open), and is named so the DJ does not quit a
/// helper for nothing.
pub const QUIT_REKORDBOX_TO_COPY: &str =
    "Quit rekordbox first, so the copy is taken while nothing is changing your Library. \
     rekordboxAgent, rekordbox's helper in the menu bar, can stay open.";

/// Why a copy of `source` must wait, given whether the rekordbox
/// application runs: only rekordbox itself, and only for rekordbox's own
/// Library. `rekordboxAgent` alone never refuses a copy.
#[must_use]
pub fn copy_refusal(source: &LibraryLocation, rekordbox_app_running: bool) -> Option<&'static str> {
    (source.is_real_install && rekordbox_app_running).then_some(QUIT_REKORDBOX_TO_COPY)
}

/// The size and modification time of the Sidecar's database files: equal
/// before and after a copy when nothing wrote them meanwhile.
fn stamp(master_db: &Path) -> Vec<Option<(u64, std::time::SystemTime)>> {
    let sidecar = master_db
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(SIDECAR_FOLDER);
    ["sidecar.db", "sidecar.db-wal", "sidecar.db-journal"]
        .iter()
        .map(|name| {
            std::fs::metadata(sidecar.join(name))
                .ok()
                .and_then(|meta| Some((meta.len(), meta.modified().ok()?)))
        })
        .collect()
}

/// Makes a copy of the Library at `source` in `data_dir`'s [`COPY_FOLDER`]
/// and answers the copy's location (same key, `is_real_install` false:
/// rekordbox never sees it).
///
/// The database is copied with SQLite's online backup API, read through a
/// read-only connection: the copy is one consistent snapshot of `master.db`
/// with what is still in its `-wal`, even while another program (such as
/// `rekordboxAgent`) has the database open, and nothing is written in the
/// rekordbox Library's folder by the copy. The analysis (`share/`), the
/// playlist files and the Sidecar are copied as files.
///
/// Copied into [`PARTIAL_FOLDER`] (a leftover one from an earlier attempt
/// is removed first), checked to open with the Library's key, marked as a
/// copy, `before_publish` run on the finished folder (the caller records
/// the copy's Library Protection there), then renamed into place. A copy
/// already there is answered as it is, never replaced; an incomplete one
/// (no database or no marker) is set aside beside it, never deleted.
///
/// `cancel` is looked at between files and between chunks; `progress`
/// hears every chunk. On any error or a cancel, the temporary folder is
/// removed. Refused while the rekordbox application runs
/// ([`copy_refusal`]).
pub fn make_copy(
    source: &LibraryLocation,
    data_dir: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
    before_publish: impl FnOnce(&Path) -> Result<()>,
) -> std::result::Result<LibraryLocation, CopyError> {
    let copy_location = |master_db: PathBuf| LibraryLocation {
        share_root: master_db
            .parent()
            .map_or_else(|| PathBuf::from("share"), |dir| dir.join("share")),
        master_db,
        passphrase: source.passphrase.clone(),
        is_real_install: false,
    };
    if let Some(master_db) = existing_copy(data_dir) {
        return Ok(copy_location(master_db));
    }
    if !source.master_db.is_file() {
        return Err(CopyError::Failed(format!(
            "There is no Library at {}.",
            source.master_db.display()
        )));
    }
    if let Some(why) = copy_refusal(source, crate::is_rekordbox_app_running()) {
        return Err(CopyError::Failed(why.into()));
    }
    rbl_core::durable::create_dir_all(data_dir)?;
    let partial = data_dir.join(PARTIAL_FOLDER);
    rbl_core::durable::remove_tree(&partial)?;
    let made = copy_into(source, &partial, cancel, &mut progress).and_then(|()| {
        let staged = copy_location(partial.join("master.db"));
        drop(
            crate::Library::open(staged, crate::OpenMode::ReadOnly).map_err(|e| {
                CopyError::Failed(format!(
                    "The copy does not open as a Library, so it was not kept: {e}"
                ))
            })?,
        );
        write_marker(
            &partial,
            &Marker {
                copied_from: source.master_db.clone(),
                copied_at: now(),
                made_mine: None,
            },
        )
        .map_err(|e| CopyError::Failed(e.to_string()))?;
        before_publish(&partial).map_err(|e| CopyError::Failed(e.to_string()))?;
        if cancel.load(Ordering::SeqCst) {
            return Err(CopyError::Cancelled);
        }
        let target = copy_dir(data_dir);
        if target.exists() {
            // An incomplete copy (its database or its marker gone): kept,
            // beside the new one, for the DJ to look at or delete.
            std::fs::rename(&target, set_aside_dir(data_dir))?;
        }
        std::fs::rename(&partial, &target)?;
        rbl_core::durable::sync_dir(data_dir)?;
        Ok(copy_location(target.join("master.db")))
    });
    if made.is_err() {
        let _ = rbl_core::durable::remove_tree(&partial);
    }
    made
}

/// A free name beside the copy for an incomplete copy set aside.
fn set_aside_dir(data_dir: &Path) -> PathBuf {
    let stamp = now();
    (0..u32::MAX)
        .map(|n| {
            let suffix = if n == 0 {
                String::new()
            } else {
                format!("-{n}")
            };
            data_dir.join(format!("{COPY_FOLDER}.set-aside-{stamp}{suffix}"))
        })
        .find(|dir| !dir.exists())
        .unwrap_or_else(|| data_dir.join(format!("{COPY_FOLDER}.set-aside")))
}

/// Copies the Library into `partial`: the database through the backup API,
/// then the files; again while the Sidecar's database moved during the copy
/// (up to three times).
fn copy_into(
    source: &LibraryLocation,
    partial: &Path,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(Progress),
) -> std::result::Result<(), CopyError> {
    for _ in 0..3 {
        let before = stamp(&source.master_db);
        let files = plan(&source.master_db)?;
        let database = database_size(&source.master_db);
        let total = database
            + files
                .iter()
                .filter_map(|(path, _)| std::fs::metadata(path).ok())
                .map(|m| m.len())
                .sum::<u64>();
        progress(Progress { copied: 0, total });
        rbl_core::durable::create_dir_all(partial)?;
        back_up_database(
            source,
            &partial.join("master.db"),
            cancel,
            &mut |fraction| {
                // Whole bytes of the database's estimate: the fraction is at most one.
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss
                )]
                let copied = (database as f64 * fraction) as u64;
                progress(Progress { copied, total });
            },
        )?;
        let mut copied = database;
        progress(Progress { copied, total });
        for (from, relative) in &files {
            if cancel.load(Ordering::SeqCst) {
                return Err(CopyError::Cancelled);
            }
            copied += copy_file(from, &partial.join(relative), cancel, &mut |bytes| {
                progress(Progress {
                    copied: copied + bytes,
                    total,
                });
            })?;
        }
        if stamp(&source.master_db) == before {
            return Ok(());
        }
        rbl_core::durable::remove_tree(partial)?;
    }
    Err(CopyError::Failed(
        "Your Library's Sidecar kept changing while it was copied. Quit any other wreckordbox, then try again.".into(),
    ))
}

/// Pages copied per step of the backup: about a megabyte at rekordbox's
/// page size, so a cancel and the progress are looked at that often.
const PAGES_PER_STEP: std::ffi::c_int = 256;

/// Copies the database of `source` into a new database at `to` with the
/// same key, through SQLite's online backup API. The source is opened
/// read-only: nothing is written in its folder by the copy itself.
///
/// The result is always one consistent snapshot: SQLite restarts a backup
/// whose source another connection changed between steps. A source that
/// keeps changing (more than four times its size copied) is finished in a
/// single step, which holds one read transaction to the end. A source held
/// busy is waited for, up to about ten seconds in all.
fn back_up_database(
    source: &LibraryLocation,
    to: &Path,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(f64),
) -> std::result::Result<(), CopyError> {
    use rusqlite::backup::{Backup, StepResult};
    use rusqlite::{Connection, OpenFlags};
    let keyed = |conn: &Connection| -> std::result::Result<(), CopyError> {
        crate::cipher::ready().map_err(|e| CopyError::Failed(e.to_string()))?;
        conn.pragma_update(None, "cipher", "sqlcipher")?;
        conn.pragma_update(None, "legacy", 4)?;
        conn.pragma_update(None, "key", &source.passphrase)?;
        Ok(())
    };
    let from = Connection::open_with_flags(
        &source.master_db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    keyed(&from)?;
    let mut busy = BusyBudget::new(BUSY_WAIT);
    from.busy_timeout(BUSY_WAIT)?;
    // Proves the key, and that the database can be read as it is.
    let proved = from.query_row("PRAGMA schema_version", [], |row| row.get::<_, i64>(0));
    busy.spent(busy.started.elapsed());
    // From here on the loop below waits, so every wait counts against the
    // one budget: SQLite's own wait inside each step would multiply it.
    from.busy_timeout(std::time::Duration::ZERO)?;
    if let Err(error) = proved {
        return Err(match error {
            // A rollback journal left by a program that stopped mid-change:
            // reading it would mean writing the rekordbox Library.
            rusqlite::Error::SqliteFailure(failure, _)
                if matches!(failure.extended_code, 264 | 776) =>
            {
                CopyError::Failed(
                    "Your Library was left part-way through a change by a program that stopped. \
                     Open rekordbox once and quit it, then make the copy."
                        .into(),
                )
            }
            other => CopyError::Failed(format!(
                "Your Library's database could not be read: {other}"
            )),
        });
    }
    let mut into = Connection::open(to)?;
    keyed(&into)?;
    {
        let backup = Backup::new(&from, &mut into)?;
        let mut pages_copied: i64 = 0;
        let mut whole = false;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(CopyError::Cancelled);
            }
            let step = if whole { -1 } else { PAGES_PER_STEP };
            match backup.step(step)? {
                StepResult::Done => break,
                StepResult::More => {}
                _ => {
                    if !busy.wait(BUSY_PAUSE) {
                        return Err(CopyError::Failed(
                            "Your Library's database stayed busy, so it could not be copied. Quit rekordbox and rekordboxAgent (rekordbox's helper in the menu bar), then try again.".into(),
                        ));
                    }
                    continue;
                }
            }
            pages_copied += i64::from(step.max(0));
            let now = backup.progress();
            if now.pagecount > 0 {
                progress(f64::from(now.pagecount - now.remaining) / f64::from(now.pagecount));
                if pages_copied > 4 * i64::from(now.pagecount) {
                    whole = true;
                }
            }
        }
    }
    // The backup leaves the copy in the journal mode it was opened in
    // (rollback); rekordbox keeps its Library in WAL mode, and so does the
    // copy before anything opens it.
    let mode: String = into.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(CopyError::Failed(format!(
            "The copy's database could not be put in WAL mode (it is in {mode} mode)."
        )));
    }
    progress(1.0);
    drop(into);
    Ok(())
}

/// The longest a copy waits, in all, for a source held busy.
const BUSY_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The pause between tries of a step that found the source busy.
const BUSY_PAUSE: std::time::Duration = std::time::Duration::from_millis(100);

/// The time a copy has left to wait for a busy source, in all: every wait
/// (the first read's, each pause between steps) is taken from one budget.
struct BusyBudget {
    started: std::time::Instant,
    left: std::time::Duration,
}

impl BusyBudget {
    fn new(total: std::time::Duration) -> Self {
        Self {
            started: std::time::Instant::now(),
            left: total,
        }
    }

    /// Takes `waited` from what is left.
    fn spent(&mut self, waited: std::time::Duration) {
        self.left = self.left.saturating_sub(waited);
    }

    /// Pauses for `pause` if the budget allows it; `false` once it is spent.
    fn wait(&mut self, pause: std::time::Duration) -> bool {
        if self.left.is_zero() {
            return false;
        }
        let pause = pause.min(self.left);
        std::thread::sleep(pause);
        self.spent(pause);
        true
    }
}

/// Copies one file in chunks, looking at `cancel` between them. A file that
/// went away since the plan was made is skipped.
fn copy_file(
    from: &Path,
    to: &Path,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(u64),
) -> std::result::Result<u64, CopyError> {
    use std::io::{Read, Write};
    let mut input = match std::fs::File::open(from) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        other => other?,
    };
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut output = std::fs::File::create(to)?;
    let mut buffer = vec![0; 1 << 20];
    let mut done = 0;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(CopyError::Cancelled);
        }
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        output.write_all(&buffer[..read])?;
        done += read as u64;
        progress(done);
    }
    output.sync_all()?;
    Ok(done)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// Every wait for a busy source comes out of one budget (about ten
    /// seconds in the copy), however many steps find it busy.
    #[test]
    fn the_waits_for_a_busy_source_are_bounded_in_all() {
        let started = std::time::Instant::now();
        let mut budget = BusyBudget::new(std::time::Duration::from_millis(250));
        budget.spent(std::time::Duration::from_millis(50));
        let mut pauses = 0;
        while budget.wait(std::time::Duration::from_millis(100)) {
            pauses += 1;
            assert!(pauses < 10, "never ends");
        }
        assert_eq!(pauses, 2, "100 + 100 ms of the 200 left");
        let took = started.elapsed();
        assert!(took >= std::time::Duration::from_millis(200), "{took:?}");
        assert!(took < std::time::Duration::from_secs(2), "{took:?}");
        assert!(!budget.wait(std::time::Duration::from_millis(100)), "spent");
        assert_eq!(BUSY_WAIT, std::time::Duration::from_secs(10));
    }

    #[test]
    fn a_choice_is_recorded_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_choice(dir.path()), None);
        record_choice(dir.path(), Which::Copy).unwrap();
        assert_eq!(read_choice(dir.path()), Some(Which::Copy));
        record_choice(dir.path(), Which::Real).unwrap();
        assert_eq!(read_choice(dir.path()), Some(Which::Real));
    }

    #[test]
    fn a_damaged_marker_keeps_the_copy_rules() {
        let dir = tempfile::tempdir().unwrap();
        let location = LibraryLocation {
            master_db: dir.path().join("master.db"),
            share_root: dir.path().join("share"),
            passphrase: String::new(),
            is_real_install: false,
        };
        assert!(!copy_rules_apply(&location));
        assert!(refuse_outside(&location, "writing tags").is_ok());
        std::fs::write(dir.path().join(MARKER_FILE), b"not json").unwrap();
        assert!(copy_rules_apply(&location));
        let refused = refuse_outside(&location, "writing tags").unwrap_err();
        assert!(refused_outside(&refused), "{refused}");
        make_mine(&location, "dj").unwrap();
        assert!(!copy_rules_apply(&location));
        assert!(is_copy(&location));
    }
}
