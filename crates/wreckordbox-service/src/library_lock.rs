//! The Library's lock: what makes one service per Library (ADR 0002).
//!
//! The lock is on the Library's folder itself: the folder holding
//! `master.db`, opened for reading and locked with `flock`. Taking it
//! writes nothing, so it is the same lock for a Library on this computer
//! and for one on a locked Stick, whatever runtime directory or state
//! folder a service was given, and it does not change when the DJ unlocks
//! or locks the Stick while a service runs.
//!
//! Beside it, two things that are not the rule, only kept with it:
//!
//! - **The lock file** ([`LOCK_FILE`], beside `master.db`), which was the
//!   whole lock in earlier builds. Wherever writing is allowed (anywhere
//!   but a Stick that is not unlocked) it is still made, locked and
//!   written with who holds the Library, so an earlier build and this one
//!   keep each other out, and a person looking finds the note where it
//!   always was.
//! - **The note kept off the Stick** ([`NOTES`] in the state folder), for a
//!   Library on a Stick that may not be written: the same two lines, in a
//!   file this holder keeps locked, so one read later is known to be the
//!   present holder's and not one left behind. Only a service using the
//!   same state folder finds it; another still gets the refusal, without
//!   the holder's name.
//!
//! Nothing is ever created, written or removed in the Library's folder
//! unless Stick Protection gives leave to write there.

use std::fs::{File, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::protocol::{codes, ServiceError};

/// The lock file beside `master.db`.
pub(crate) const LOCK_FILE: &str = ".wreckordbox-service.lock";

/// The folder, in the state folder, of the notes kept off a Stick.
pub const NOTES: &str = "service-holders";

/// How long a taker that already has the folder waits out a look at the
/// lock file or its note (a shared lock held for a moment by
/// [`released`] or [`Note::read`]) before it takes the file for held.
const LOOK: Duration = Duration::from_millis(250);

/// The Library's lock, held: let go when dropped, and by the kernel when
/// the process ends, so a crashed service never blocks the next one.
#[derive(Debug)]
pub struct LibraryLock {
    _folder: File,
    /// The lock file beside `master.db`, or the note off the Stick.
    _note: Option<File>,
}

/// The Library's lock held shared: no service starts until it is dropped.
#[derive(Debug)]
pub struct Shared {
    _folder: File,
    _file: Option<File>,
}

fn folder_of(master_db: &Path) -> &Path {
    match master_db.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    }
}

pub(crate) fn file_path(master_db: &Path) -> PathBuf {
    folder_of(master_db).join(LOCK_FILE)
}

/// Where the note for the Library in `folder` is kept off the Stick.
fn note_path(state_dir: &Path, folder: &Path) -> PathBuf {
    let folder = folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf());
    state_dir.join(NOTES).join(format!(
        "{:016x}.lock",
        crate::fnv1a(folder.as_os_str().as_encoded_bytes())
    ))
}

/// Takes the Library's lock, or says which service has it
/// ([`codes::SERVICE_ALREADY_RUNNING`]). `says` is the second line of the
/// holder's note: where it listens, or what it is doing. `state_dir` is
/// the shared state folder, where Stick Protection is kept.
pub(crate) fn take(
    master_db: &Path,
    state_dir: &Path,
    says: &Path,
) -> Result<LibraryLock, ServiceError> {
    let folder = folder_of(master_db);
    let failed = |at: &Path, e: &dyn std::fmt::Display| {
        ServiceError::new(
            codes::SERVICE_FAILED,
            format!("could not take the Library's lock at {}: {e}", at.display()),
        )
    };
    let busy = || {
        let holder = Note::read(master_db, state_dir).pid_text();
        ServiceError::new(
            codes::SERVICE_ALREADY_RUNNING,
            format!(
                "a Library service is already running for {}{holder}; only one may own a Library",
                master_db.display()
            ),
        )
    };
    let held = File::open(folder).map_err(|e| failed(folder, &e))?;
    match held.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(busy()),
        Err(TryLockError::Error(e)) => return Err(failed(folder, &e)),
    }
    let note = format!("{}\n{}\n", std::process::id(), says.display());
    // Leave to write in the Library's folder: always, off a Stick; on one,
    // only while the DJ has it unlocked, and held while the file is made.
    let note = match wreckordbox_stick_protection::authorize(state_dir, folder) {
        Ok(_leave) => {
            let path = folder.join(LOCK_FILE);
            let mut file = File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .map_err(|e| failed(&path, &e))?;
            // Held by a build that knows only this file, or by a copy of
            // the Library being made by one.
            match lock_past_a_look(&file) {
                Ok(true) => {}
                Ok(false) => return Err(busy()),
                Err(e) => return Err(failed(&path, &e)),
            }
            write(&mut file, &note).map_err(|e| failed(&path, &e))?;
            Some(file)
        }
        // Not one byte to a Stick that is not unlocked: the note is kept
        // on this computer, and the service runs the same without it.
        Err(_) => aside(&note_path(state_dir, folder), &note),
    };
    Ok(LibraryLock {
        _folder: held,
        _note: note,
    })
}

/// The note kept off the Stick, locked for as long as the holder lives.
fn aside(path: &Path, note: &str) -> Option<File> {
    std::fs::create_dir_all(path.parent()?).ok()?;
    let mut file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .ok()?;
    if !lock_past_a_look(&file).ok()? {
        return None;
    }
    write(&mut file, note).ok()?;
    Some(file)
}

fn write(file: &mut File, note: &str) -> std::io::Result<()> {
    file.set_len(0)?;
    file.rewind()?;
    file.write_all(note.as_bytes())
}

/// Locks `file` for this process alone, trying again for [`LOOK`] while
/// another has it: `false` when it is still held then.
fn lock_past_a_look(file: &File) -> std::io::Result<bool> {
    let deadline = Instant::now() + LOOK;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(true),
            Err(TryLockError::WouldBlock) if Instant::now() >= deadline => return Ok(false),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
}

/// Whether `file` is locked by someone now. Looks with a shared lock, let
/// go at once.
fn is_held(file: &File) -> bool {
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(_) => true,
    }
}

/// Whether nothing holds the Library's lock now: neither its folder nor,
/// for a holder from an earlier build, the lock file. Writes nothing.
pub(crate) fn released(master_db: &Path) -> bool {
    let folder = File::open(folder_of(master_db)).is_ok_and(|folder| is_held(&folder));
    let file = File::open(file_path(master_db)).is_ok_and(|file| is_held(&file));
    !folder && !file
}

/// Holds the Library's lock shared, so no service of this build or an
/// earlier one starts on it. `None` when a service has it, or the folder
/// cannot be opened. Writes nothing.
pub(crate) fn hold_shared(master_db: &Path) -> Option<Shared> {
    let folder = File::open(folder_of(master_db)).ok()?;
    folder.try_lock_shared().ok()?;
    let file = match File::open(file_path(master_db)) {
        Ok(file) => {
            file.try_lock_shared().ok()?;
            Some(file)
        }
        Err(_) => None,
    };
    Some(Shared {
        _folder: folder,
        _file: file,
    })
}

/// What the present holder of the Library's lock wrote of itself.
#[derive(Debug, Default)]
pub(crate) struct Note {
    pub(crate) pid: Option<String>,
    /// Where it listens, or what it is doing.
    pub(crate) says: Option<PathBuf>,
}

impl Note {
    /// The note of whoever holds the Library now: from the note kept off
    /// the Stick or from the lock file, whichever is locked by a living
    /// holder. Empty when neither is (nobody holds the Library, or its
    /// holder could write no note this process can find).
    pub(crate) fn read(master_db: &Path, state_dir: &Path) -> Self {
        let folder = folder_of(master_db);
        [note_path(state_dir, folder), folder.join(LOCK_FILE)]
            .iter()
            .find_map(|path| {
                let mut file = File::open(path).ok()?;
                if !is_held(&file) {
                    return None;
                }
                let mut note = String::new();
                file.read_to_string(&mut note).ok()?;
                Some(note)
            })
            .map(|note| {
                let mut lines = note.lines().filter(|line| !line.is_empty());
                Self {
                    pid: lines.next().map(str::to_owned),
                    says: lines.next().map(PathBuf::from),
                }
            })
            .unwrap_or_default()
    }

    pub(crate) fn pid_text(&self) -> String {
        self.pid
            .as_ref()
            .map(|pid| format!(" (pid {pid})"))
            .unwrap_or_default()
    }
}
