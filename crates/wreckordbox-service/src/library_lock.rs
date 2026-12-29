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
//!   always was. On a Stick that is not unlocked it is never made; one an
//!   earlier build left there is locked all the same, through a handle
//!   that cannot write, so an earlier build holding it keeps this one out
//!   and this one keeps out an earlier build started later. (An earlier
//!   build started second on a locked Stick with no lock file there
//!   cannot be stopped from this side: it makes the file, sees it free
//!   and runs. Only updating that build ends it.)
//! - **The note kept off the Stick** ([`NOTES`] in the state folder), for a
//!   Library on a Stick that may not be written: the same two lines, in a
//!   file this holder keeps locked, so one read later is known to be the
//!   present holder's and not one left behind. Only a service using the
//!   same state folder finds it; another still gets the refusal, without
//!   the holder's name. When the state folder is itself on that Stick no
//!   note is kept at all, and the refusal names nobody.
//!
//! A note names only who holds it. A holder empties the file before it
//! locks it for itself ([`claim`]), so a file found locked for one holder
//! alone is empty or that holder's own, never the last holder's; and a
//! file this build cannot write (an earlier build's, on a locked Stick) it
//! holds shared, which a reader does not take for a holder's.
//!
//! Nothing is ever created, written or removed in the Library's folder
//! unless Stick Protection gives leave to write there, and nothing in the
//! state folder while that is on a Stick that is not unlocked.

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

/// How often a busy Stick is asked again.
const PROBE: Duration = Duration::from_millis(20);

/// The Library's lock, held: let go when dropped, and by the kernel when
/// the process ends, so a crashed service never blocks the next one.
///
/// The notes are let go before the folder (fields drop in order), so a
/// note still locked is one whose holder still has the Library.
#[derive(Debug)]
pub struct LibraryLock {
    /// The lock file beside `master.db`, or the note off the Stick.
    _note: Option<File>,
    /// An earlier build's lock file on a Stick that may not be written,
    /// held shared.
    _earlier: Option<File>,
    _folder: File,
}

/// The Library's lock held shared: no service starts until it is dropped.
#[derive(Debug)]
pub struct Shared {
    _file: Option<File>,
    _folder: File,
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

/// `path` with every link in the part of it that exists followed, so two
/// spellings of one place compare equal.
fn resolved(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut existing = path;
    loop {
        if let Ok(real) = existing.canonicalize() {
            return rest.iter().rev().fold(real, |path, part| path.join(part));
        }
        match (existing.file_name(), existing.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Whether `path` is `root` or under it.
fn within(path: &Path, root: &Path) -> bool {
    resolved(path).starts_with(resolved(root))
}

/// What Stick Protection says of writing in the Library's folder.
enum Leave {
    /// Leave to write there: always, off a Stick; on one, only while the
    /// DJ has it unlocked, and held while the lock file is made.
    Given(#[allow(dead_code)] wreckordbox_stick_protection::Authorization),
    /// Not one byte to the Library's folder. `aside` is whether the state
    /// folder may be written: not when it is on that same Stick.
    Refused { aside: bool },
}

/// Asks Stick Protection for leave to write in `folder`, waiting no later
/// than `until` for whatever holds the Stick's execution lock (a Stick
/// load, a lock or an eject under way).
fn leave(state_dir: &Path, folder: &Path, until: Instant) -> Result<Leave, ServiceError> {
    use wreckordbox_stick_protection as stick;
    let mut _turn = None;
    if let Some(root) = stick::stick_root(folder) {
        // The execution lock is a file in the state folder: when that is
        // on this very Stick, and the Stick is not unlocked, even asking
        // for it would write there. Its record is only read.
        if within(state_dir, &root) && stick::status(state_dir, folder).protected {
            return Ok(Leave::Refused { aside: false });
        }
        // The lock is this thread's own once taken, so asking for leave
        // below takes it again without waiting.
        _turn = loop {
            match stick::try_exec_lock(state_dir, &root) {
                Ok(Some(turn)) => break Some(turn),
                Ok(None) if Instant::now() >= until => {
                    return Err(ServiceError::new(
                        codes::SERVICE_BUSY,
                        format!(
                            "the Stick {} is being written, loaded, locked or ejected, and was not done in time: the Library service for a Library kept on it starts once that is over. Wait for it, then try again",
                            stick::name_of(&root)
                        ),
                    ));
                }
                Ok(None) => std::thread::sleep(PROBE),
                // Said below, by the refusal the same failure gives.
                Err(_) => break None,
            }
        };
    }
    Ok(match stick::authorize(state_dir, folder) {
        Ok(given) => Leave::Given(given),
        Err(refused) => Leave::Refused {
            aside: !within(state_dir, refused.root()),
        },
    })
}

/// Takes the Library's lock, or says which service has it
/// ([`codes::SERVICE_ALREADY_RUNNING`]). `says` is the second line of the
/// holder's note: where it listens, or what it is doing. `state_dir` is
/// the shared state folder, where Stick Protection is kept. A Stick that
/// is busy is waited for no later than `until` ([`codes::SERVICE_BUSY`]).
pub(crate) fn take(
    master_db: &Path,
    state_dir: &Path,
    says: &Path,
    until: Instant,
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
    let path = folder.join(LOCK_FILE);
    let (note, earlier) = match leave(state_dir, folder, until)? {
        Leave::Given(_held_while_made) => {
            let mut file = File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .map_err(|e| failed(&path, &e))?;
            // Held by a build that knows only this file, or by a copy of
            // the Library being made by one.
            match claim(&mut file, &note) {
                Ok(true) => {}
                Ok(false) => return Err(busy()),
                Err(e) => return Err(failed(&path, &e)),
            }
            (Some(file), None)
        }
        // Not one byte to a Stick that is not unlocked: the note is kept
        // on this computer, and the service runs the same without it.
        Leave::Refused { aside: off_stick } => {
            // A lock file an earlier build left there, held by one still
            // running: locked through a handle that cannot write. Kept
            // shared, which keeps an earlier build out as well and is not
            // read as its author still holding it.
            let earlier = match File::open(&path) {
                Ok(file) => match lock_past_a_look(&file, Kind::Shared) {
                    Ok(true) => Some(file),
                    Ok(false) => return Err(busy()),
                    Err(e) => return Err(failed(&path, &e)),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(failed(&path, &e)),
            };
            let note = off_stick
                .then(|| aside(&note_path(state_dir, folder), &note))
                .flatten();
            (note, earlier)
        }
    };
    Ok(LibraryLock {
        _note: note,
        _earlier: earlier,
        _folder: held,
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
    claim(&mut file, note).ok()?.then_some(file)
}

/// Makes `file` this holder's note, by a holder that already has the
/// Library's folder: `false` when another holds the file still (an earlier
/// build, which knows only the file).
///
/// The file is emptied before it is locked for this holder alone, under a
/// shared lock. That is safe: the folder is ours, so no holder of this
/// build is alive, and a shared lock given means no earlier build holds
/// the file for itself. So what a reader finds in a file locked for one
/// holder is nothing yet, or that holder's own note; the last holder's is
/// gone before the lock that would vouch for it is taken.
fn claim(file: &mut File, note: &str) -> std::io::Result<bool> {
    if !lock_past_a_look(file, Kind::Shared)? {
        return Ok(false);
    }
    file.set_len(0)?;
    if !lock_past_a_look(file, Kind::Alone)? {
        return Ok(false);
    }
    file.set_len(0)?;
    file.rewind()?;
    file.write_all(note.as_bytes())?;
    Ok(true)
}

#[derive(Clone, Copy)]
enum Kind {
    Shared,
    Alone,
}

/// Locks `file`, trying again for [`LOOK`] while another has it: `false`
/// when it is still held then.
fn lock_past_a_look(file: &File, kind: Kind) -> std::io::Result<bool> {
    let deadline = Instant::now() + LOOK;
    loop {
        let tried = match kind {
            Kind::Shared => file.try_lock_shared(),
            Kind::Alone => file.try_lock(),
        };
        match tried {
            Ok(()) => return Ok(true),
            Err(TryLockError::WouldBlock) if Instant::now() >= deadline => return Ok(false),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
}

/// Whether `file` is locked by someone for itself alone now. Looks with a
/// shared lock, let go at once. A lock that cannot be asked about counts
/// as held.
fn is_held(file: &File) -> bool {
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(_) => true,
    }
}

/// Whether what is at `path` is locked by someone for itself alone now.
/// Nothing there is nothing held; anything that cannot be opened to ask
/// (a folder passed through but not read) is taken for held, since a
/// holder cannot be ruled out.
fn held_at(path: &Path) -> bool {
    match File::open(path) {
        Ok(file) => is_held(&file),
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

/// Whether nothing holds the Library's lock now: neither its folder nor,
/// for a holder from an earlier build, the lock file. A folder or file
/// that cannot be asked is not released. Writes nothing.
pub(crate) fn released(master_db: &Path) -> bool {
    !held_at(folder_of(master_db)) && !held_at(&file_path(master_db))
}

/// Holds the Library's lock shared, so no service of this build or an
/// earlier one starts on it. Refused, with the reason, when a service has
/// it ([`codes::SERVICE_ALREADY_RUNNING`]) or when the folder or the lock
/// file cannot be opened and locked ([`codes::SERVICE_FAILED`]): whoever
/// asked has no guard then, and must not go on as if it had. Writes
/// nothing.
pub(crate) fn hold_shared(master_db: &Path) -> Result<Shared, ServiceError> {
    let share = |path: &Path| -> Result<File, ServiceError> {
        let file = File::open(path).map_err(|e| {
            ServiceError::new(
                codes::SERVICE_FAILED,
                format!(
                    "could not hold the Library's lock at {}: {e}",
                    path.display()
                ),
            )
        })?;
        match file.try_lock_shared() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(ServiceError::new(
                codes::SERVICE_ALREADY_RUNNING,
                format!(
                    "a Library service has {}; it is not held for anything else while it runs",
                    master_db.display()
                ),
            )),
            Err(TryLockError::Error(e)) => Err(ServiceError::new(
                codes::SERVICE_FAILED,
                format!(
                    "could not hold the Library's lock at {}: {e}",
                    path.display()
                ),
            )),
        }
    };
    let folder = share(folder_of(master_db))?;
    let path = file_path(master_db);
    let file = match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        _ => Some(share(&path)?),
    };
    Ok(Shared {
        _file: file,
        _folder: folder,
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
    /// holder for itself alone. Empty when neither is (nobody holds the
    /// Library, its holder could write no note this process can find, or
    /// it has not written it yet).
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// The moment a contender could read the last holder's note: the new
    /// holder has the file for itself and has not written its own yet.
    /// There is nothing to read then.
    #[test]
    fn a_note_locked_by_a_new_holder_never_shows_the_last_holders() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        std::fs::create_dir_all(&library).unwrap();
        let master_db = library.join("master.db");
        let path = library.join(LOCK_FILE);
        std::fs::write(&path, "4242\n/gone/before.sock\n").unwrap();
        let state = dir.path().join("state");

        // Left behind and unlocked, it names nobody.
        assert!(Note::read(&master_db, &state).pid.is_none());

        // The new holder, stopped between its two steps.
        let file = File::options().read(true).write(true).open(&path).unwrap();
        assert!(lock_past_a_look(&file, Kind::Shared).unwrap());
        file.set_len(0).unwrap();
        assert!(lock_past_a_look(&file, Kind::Alone).unwrap());
        let seen = Note::read(&master_db, &state);
        assert!(seen.pid.is_none(), "{seen:?}");
        assert!(seen.says.is_none(), "{seen:?}");
        drop(file);

        // And whole: its own.
        std::fs::write(&path, "4242\n/gone/before.sock\n").unwrap();
        let mut file = File::options().read(true).write(true).open(&path).unwrap();
        assert!(claim(&mut file, "77\n/here/now.sock\n").unwrap());
        let seen = Note::read(&master_db, &state);
        assert_eq!(seen.pid.as_deref(), Some("77"));
        assert_eq!(seen.says.as_deref(), Some(Path::new("/here/now.sock")));
    }

    /// An earlier build's lock file on a Stick that may not be written is
    /// held shared: an earlier build is kept out, and its stale note is
    /// not read as a holder's.
    #[test]
    fn a_file_held_shared_keeps_an_earlier_build_out_and_names_nobody() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        std::fs::create_dir_all(&library).unwrap();
        let path = library.join(LOCK_FILE);
        std::fs::write(&path, "4242\n/gone/before.sock\n").unwrap();

        let ours = File::open(&path).unwrap();
        assert!(lock_past_a_look(&ours, Kind::Shared).unwrap());

        let earlier = File::options().read(true).write(true).open(&path).unwrap();
        assert!(earlier.try_lock().is_err());
        let seen = Note::read(&library.join("master.db"), &dir.path().join("state"));
        assert!(seen.pid.is_none(), "{seen:?}");
    }
}
