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
//! - **Consistent.** The database is copied with its `-wal` while nothing
//!   changes them: the copy is refused while rekordbox runs, and the files'
//!   size and modification time are compared before and after, the copy
//!   taken again if they moved.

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

/// Sidecar folders that hold only what can be made again; not copied.
const SIDECAR_SKIPPED: [&str; 2] = ["work", "auditions"];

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

/// What [`make_copy`] copies of the Library whose `master.db` is given:
/// each regular file, with the path it takes in the copy. In order:
/// the database first.
fn plan(master_db: &Path) -> std::io::Result<Vec<(PathBuf, PathBuf)>> {
    let dir = master_db.parent().unwrap_or_else(|| Path::new("."));
    let mut files = Vec::new();
    for name in ["master.db", "master.db-wal", "master.db-journal"] {
        let path = dir.join(name);
        if path.is_file() {
            files.push((path, PathBuf::from(name)));
        }
    }
    for name in LIBRARY_FILES {
        let path = dir.join(name);
        if path.is_file() {
            files.push((path, PathBuf::from(name)));
        }
    }
    walk(dir, Path::new("share"), &[], &mut files)?;
    walk(dir, Path::new(SIDECAR_FOLDER), &SIDECAR_SKIPPED, &mut files)?;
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

/// How many bytes a copy of the Library at `master_db` takes: what
/// [`make_copy`] would copy.
pub fn size(master_db: &Path) -> std::io::Result<u64> {
    Ok(plan(master_db)?
        .iter()
        .filter_map(|(path, _)| std::fs::metadata(path).ok())
        .map(|meta| meta.len())
        .sum())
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

/// Copying is going on: `copied` of `total` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub copied: u64,
    pub total: u64,
}

/// The size and modification time of each of the database's files: equal
/// before and after a copy when nothing wrote them meanwhile.
fn stamp(master_db: &Path) -> Vec<Option<(u64, std::time::SystemTime)>> {
    ["", "-wal", "-journal"]
        .iter()
        .map(|suffix| {
            let mut path = master_db.as_os_str().to_os_string();
            path.push(suffix);
            std::fs::metadata(PathBuf::from(path))
                .ok()
                .and_then(|meta| Some((meta.len(), meta.modified().ok()?)))
        })
        .collect()
}

/// Makes a copy of the Library at `source` in `data_dir`'s [`COPY_FOLDER`]
/// and answers the copy's location (same key, `is_real_install` false:
/// rekordbox never sees it).
///
/// Copied into [`PARTIAL_FOLDER`] (a leftover one from an earlier attempt
/// is removed first), checked to open with the Library's key, marked as a
/// copy, `before_publish` run on the finished folder (the caller records
/// the copy's Library Protection there), then renamed into place. A copy
/// already there is answered as it is, never replaced.
///
/// `cancel` is looked at between files and between chunks of a large one;
/// `progress` hears every chunk. On any error or a cancel, the temporary
/// folder is removed. Refused while rekordbox runs, whose writes would make
/// the copy inconsistent.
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
    if source.is_real_install && crate::is_rekordbox_running() {
        return Err(CopyError::Failed(
            "Quit rekordbox first, so the copy is taken while nothing is changing your Library."
                .into(),
        ));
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
        std::fs::rename(&partial, &target)?;
        rbl_core::durable::sync_dir(data_dir)?;
        Ok(copy_location(target.join("master.db")))
    });
    if made.is_err() {
        let _ = rbl_core::durable::remove_tree(&partial);
    }
    made
}

/// Copies the Library's files into `partial`, again while the database's
/// files moved during the copy (up to three times).
fn copy_into(
    source: &LibraryLocation,
    partial: &Path,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(Progress),
) -> std::result::Result<(), CopyError> {
    for _ in 0..3 {
        let before = stamp(&source.master_db);
        let files = plan(&source.master_db)?;
        let total = files
            .iter()
            .filter_map(|(path, _)| std::fs::metadata(path).ok())
            .map(|m| m.len())
            .sum();
        let mut copied = 0;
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
        "Your Library kept changing while it was copied. Quit rekordbox and any other program using it, then try again.".into(),
    ))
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
