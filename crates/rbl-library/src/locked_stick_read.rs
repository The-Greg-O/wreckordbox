//! Reading a Library kept on a locked Stick without writing to the Stick.
//!
//! SQLite writes when it reads: a database in write-ahead mode gets a
//! `-wal` and a `-shm` file beside it from a read-only connection, and one
//! with a journal left by a write that never finished is rolled back, which
//! rewrites the database and deletes the journal. On a Stick the DJ has
//! not unlocked, neither may happen (Stick Protection: not one byte).
//!
//! So, for a Library whose folder is on a Stick that is protected now:
//!
//! - a journal or a write-ahead log with anything in it beside `master.db`
//!   means the Library was left in the middle of a write. It is not
//!   opened at all; the refusal is Stick Protection's own
//!   ([`crate::stick::refused`]) and says that unlocking the Stick lets
//!   the Library recover;
//! - otherwise the database file alone is the whole Library, and it is
//!   opened read-only and immutable ([`rbl_db::Library::open_frozen`]):
//!   SQLite takes no lock and makes no file. That is sound because
//!   nothing may write a locked Stick.
//!
//! A frozen connection must not outlive the Stick's lock: once the DJ
//! unlocks the Stick the Library may be written, and SQLite does not
//! notice a change under an immutable connection. Nor may an ordinary one
//! outlive the unlock: used after the DJ locks the Stick again it would
//! write as any other. So whoever reads a Library on a Stick opens for the
//! one read and closes again ([`open`] decides afresh each time), and a
//! long read checks that nothing moved while it ran ([`read_whole`]).
//!
//! Everywhere else (no Stick, or an unlocked one) a read is opened as it
//! always was.

use std::path::{Path, PathBuf};

use rbl_db::{DbError, Library, LibraryLocation, OpenMode};

/// How many times a whole read is made again because the Library moved
/// under it (the Stick was unlocked and written meanwhile).
const TRIES: usize = 3;

/// The root of the Stick the Library is on, when that Stick is protected
/// now. `state_dir` is the shared state folder. Reads only.
#[must_use]
pub fn locked_stick(state_dir: &Path, location: &LibraryLocation) -> Option<PathBuf> {
    let folder = location.master_db.parent().unwrap_or(&location.master_db);
    let root = wreckordbox_stick_protection::stick_root(folder)?;
    wreckordbox_stick_protection::status(state_dir, folder)
        .protected
        .then_some(root)
}

/// Whether the Library is kept on a Stick, locked or not. A connection to
/// one is not kept open between reads: the DJ may lock or unlock the Stick
/// at any moment, and what a read may do there changes with it.
#[must_use]
pub fn on_a_stick(location: &LibraryLocation) -> bool {
    let folder = location.master_db.parent().unwrap_or(&location.master_db);
    wreckordbox_stick_protection::stick_root(folder).is_some()
}

fn beside(master_db: &Path, suffix: &str) -> PathBuf {
    let mut name = master_db.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// The file beside `master_db` that says a write was left unfinished: a
/// write-ahead log with anything in it, or a rollback journal whose header
/// was not zeroed (SQLite zeroes or empties one it is done with).
#[must_use]
pub fn left_mid_write(master_db: &Path) -> Option<PathBuf> {
    use std::io::Read as _;
    let log = beside(master_db, "-wal");
    if std::fs::metadata(&log).is_ok_and(|meta| meta.len() > 0) {
        return Some(log);
    }
    let journal = beside(master_db, "-journal");
    match std::fs::File::open(&journal) {
        Ok(mut file) => {
            let mut header = [0_u8; 8];
            match file.read(&mut header) {
                Ok(0) => None,
                Ok(read) if header[..read].iter().all(|byte| *byte == 0) => None,
                // Unreadable is not known to be finished.
                Ok(_) | Err(_) => Some(journal),
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(journal),
    }
}

fn refusal(root: &Path, left: &Path) -> DbError {
    let name = wreckordbox_stick_protection::name_of(root);
    let file = left
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    DbError::WriteRefused(format!(
        "{name} {} and its Library was left in the middle of a write ({file} is beside master.db), \
         so it cannot be read until that write is finished or undone on the Stick. Nothing was written. \
         Unlock the Stick (in its panel, from the command palette, or with `wreckordbox stick unlock {}`) \
         and open the Library again: it recovers then.",
        crate::stick::MARK,
        root.display()
    ))
}

/// Opens the Library for one read: frozen when it is on a Stick that is
/// protected now (the second answer says so), as ever otherwise.
///
/// # Errors
///
/// As [`rbl_db::Library::open`]; and Stick Protection's refusal
/// ([`crate::stick::refused`]) when the Library is on a protected Stick
/// and was left in the middle of a write.
pub fn open_told(state_dir: &Path, location: &LibraryLocation) -> Result<(Library, bool), DbError> {
    match locked_stick(state_dir, location) {
        Some(root) => {
            if let Some(left) = left_mid_write(&location.master_db) {
                return Err(refusal(&root, &left));
            }
            Ok((Library::open_frozen(location.clone())?, true))
        }
        None => Ok((Library::open(location.clone(), OpenMode::ReadOnly)?, false)),
    }
}

/// [`open_told`], for a reader that closes when its read is done.
///
/// # Errors
///
/// As [`open_told`].
pub fn open(state_dir: &Path, location: &LibraryLocation) -> Result<Library, DbError> {
    open_told(state_dir, location).map(|(db, _)| db)
}

/// What says the database file is the one a read began on.
fn stamp(master_db: &Path) -> Option<(u64, std::time::SystemTime)> {
    let meta = std::fs::metadata(master_db).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// Opens the Library and makes a long `read` of it (the index of every
/// row). A frozen read is made again if the Library moved while it ran:
/// the DJ unlocked the Stick and something wrote. Answers what was read,
/// the connection it was read through and whether that connection is
/// frozen (to be closed, not kept).
///
/// # Errors
///
/// As [`open_told`], and what `read` answers.
pub fn read_whole<T>(
    state_dir: &Path,
    location: &LibraryLocation,
    read: impl Fn(&Library) -> Result<T, DbError>,
) -> Result<(T, Library, bool), DbError> {
    let mut tries = 0;
    loop {
        tries += 1;
        let before = stamp(&location.master_db);
        let (db, frozen) = open_told(state_dir, location)?;
        let out = read(&db);
        let moved = frozen
            && (stamp(&location.master_db) != before
                || left_mid_write(&location.master_db).is_some()
                || locked_stick(state_dir, location).is_none());
        if moved && tries < TRIES {
            continue;
        }
        return out.map(|out| (out, db, frozen));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_log_or_a_journal_with_something_in_it_says_mid_write() {
        let dir = tempfile::tempdir().unwrap();
        let master_db = dir.path().join("master.db");
        std::fs::write(&master_db, b"x").unwrap();
        assert_eq!(left_mid_write(&master_db), None);

        // What SQLite leaves when it is done: emptied, or its header zeroed.
        std::fs::write(beside(&master_db, "-wal"), b"").unwrap();
        std::fs::write(beside(&master_db, "-journal"), b"").unwrap();
        std::fs::write(beside(&master_db, "-shm"), [1_u8; 64]).unwrap();
        assert_eq!(left_mid_write(&master_db), None);
        std::fs::write(beside(&master_db, "-journal"), [0_u8; 512]).unwrap();
        assert_eq!(left_mid_write(&master_db), None);

        std::fs::write(beside(&master_db, "-journal"), [0xd9_u8, 0xd5, 0x05, 0xf9]).unwrap();
        assert_eq!(
            left_mid_write(&master_db),
            Some(beside(&master_db, "-journal"))
        );
        std::fs::write(beside(&master_db, "-wal"), [7_u8; 32]).unwrap();
        assert_eq!(left_mid_write(&master_db), Some(beside(&master_db, "-wal")));
    }

    /// A stand-in Stick whose folder's name holds what an SQLite URI would
    /// read as its own punctuation: opened frozen all the same, with
    /// nothing made beside the database; unlocked, opened as ever.
    #[test]
    fn a_library_on_a_locked_stick_is_opened_frozen_whatever_its_folder_is_called() {
        assert_eq!(std::env::var("RBXPORT_TEST").as_deref(), Ok("1"));
        let dir = tempfile::tempdir().unwrap();
        let stick = dir.path().join("odd ?#%41& name");
        std::fs::create_dir_all(&stick).unwrap();
        let location = rbl_db::fixture::build(&stick, rbl_db::fixture::Shape::default()).unwrap();
        let state = dir.path().join("state");

        let (_, frozen) = open_told(&state, &location).unwrap();
        assert!(!frozen, "not on a Stick");

        std::fs::write(
            stick.join(wreckordbox_stick_protection::STAND_IN_MARKER),
            b"",
        )
        .unwrap();
        let names = || {
            let mut names: Vec<_> = std::fs::read_dir(&stick)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        let before = names();
        let (db, frozen) = open_told(&state, &location).unwrap();
        assert!(frozen);
        assert!(db.live_track_count().unwrap() > 0);
        assert_eq!(names(), before);
        drop(db);
        assert_eq!(names(), before);
    }
}
