//! When each track's file was created on this machine's file system.
//!
//! An RBXport-only column (issue #308, approved by the maintainer on
//! 2026-10-12 as a narrow exception to rekordbox parity): rekordbox has no
//! browser column for the file system's own creation time. Its "Date
//! Created" is `djmdContent.DateCreated`, a date stored in the library, which
//! is a different thing and stays as it is.
//!
//! The library never stores this time, so it is read from the file system,
//! and only when the browser asks for it: a page of rows reads the files on
//! that page, and only sorting by the column reads every file in the library,
//! once per library snapshot.
//!
//! Where the file system cannot say when a file was created the value is
//! `None`, which the browser shows as a blank cell and which sorts with the
//! other blanks, first. The modified time is deliberately not used in its
//! place: a column titled "created" that silently showed when a file was last
//! written (a tag edit, say) would be wrong rather than merely missing.
//! `std::fs::Metadata::created` reads the birth time on macOS and Windows,
//! and on Linux through `statx`, which leaves it out on file systems and
//! kernels that do not record one (Linux before 4.11; some network and FUSE
//! mounts).
//!
//! **A disk that does not answer** (wbx-u4v). The Library's audio may be on
//! a cloud or network mount, and a `stat` on one that has stopped answering
//! never returns. Every read the browser makes here therefore goes through
//! [`created_within`]: the paths are sorted by the mount they are on, each
//! mount is asked by a thread of its own with a deadline, and a file on a
//! mount that did not say in time is `None`, a blank cell like any other
//! unknown. A sort by this column restored at launch used to read the
//! whole Library with no deadline and held its thread, and the snapshot's
//! one read, for good.

use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, UNIX_EPOCH};

use wreckordbox_bounded::{Lookout, Mounts};

use crate::{Library, Row};

/// How long each mount has to say when a page's files were created.
pub const PAGE_BUDGET: Duration = Duration::from_millis(250);
/// How long each mount has for a whole-Library read (a sort by the
/// column), before the files it holds: a mount that has not begun to
/// answer by then is not going to.
const ALL_BUDGET: Duration = Duration::from_secs(3);
/// And for each file asked about on top of that: a read that is going
/// well is not cut short for being large.
const ALL_BUDGET_A_FILE: Duration = Duration::from_micros(200);
/// The most mounts with a read out at once.
const MOST_MOUNTS_OUT: usize = 8;

static LOOKOUT: LazyLock<Lookout> = LazyLock::new(|| Lookout::new("file-created", MOST_MOUNTS_OUT));

/// Seconds since the Unix epoch at which the file at `path` was created, or
/// `None` when there is no such file or its file system does not record a
/// creation time.
///
/// Asks the disk directly, on the calling thread, and so may never return
/// on a mount that has stopped answering: the app asks through
/// [`created_within`].
#[must_use]
pub fn created_secs(path: impl AsRef<Path>) -> Option<i64> {
    let path = path.as_ref();
    if path.as_os_str().is_empty() {
        return None;
    }
    let created = std::fs::metadata(path).ok()?.created().ok()?;
    Some(match created.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_secs()).map_or(i64::MIN, |secs| -secs),
    })
}

/// When each of `paths`' files was created, each mount they are on given
/// `budget` to say. `None` for a file that is not there, one whose file
/// system keeps no creation time, and one on a mount that did not answer
/// in time. The look is the mount helper's where the program runs with
/// one (`wreckordbox_bounded::helper`), so a silent mount holds no thread
/// of the program inside it.
#[must_use]
pub fn created_within(paths: Vec<String>, budget: Duration) -> Vec<Option<i64>> {
    let mut mounts = Mounts::read();
    let keys: Vec<String> = paths
        .iter()
        .map(|path| mounts.key(Path::new(path)))
        .collect();
    let look: Look = Arc::new(|path: &str| wreckordbox_bounded::helper::created(Path::new(path)));
    created_through(&LOOKOUT, &keys, paths, budget, &look)
}

type Look = Arc<dyn Fn(&str) -> Option<i64> + Send + Sync>;

/// [`created_within`] with the lookout, each path's mount and the look
/// passed in.
fn created_through(
    lookout: &Lookout,
    keys: &[String],
    paths: Vec<String>,
    budget: Duration,
    look: &Look,
) -> Vec<Option<i64>> {
    // A track with no path has no file: nothing is asked about it.
    let mut known = vec![None; paths.len()];
    let (asked, (with_path, their_keys)): (Vec<usize>, (Vec<String>, Vec<String>)) = paths
        .into_iter()
        .enumerate()
        .filter(|(_, path)| !path.is_empty())
        .map(|(at, path)| {
            (
                at,
                (
                    path,
                    keys.get(at).cloned().unwrap_or_else(|| "/".to_owned()),
                ),
            )
        })
        .unzip();
    let answers = wreckordbox_bounded::each(lookout, &their_keys, with_path, budget, look);
    for (at, answer) in asked.into_iter().zip(answers) {
        if let Some(slot) = known.get_mut(at) {
            *slot = answer.flatten();
        }
    }
    known
}

impl Library {
    /// When a track's file was created, in seconds since the Unix epoch.
    ///
    /// From the whole-library read when a sort has already made one, so the
    /// cell agrees with the order; otherwise read now, from the one file,
    /// with [`PAGE_BUDGET`].
    #[must_use]
    pub fn file_created(&self, row: Row) -> Option<i64> {
        self.file_created_of(&[row]).pop().flatten()
    }

    /// [`Self::file_created`] for a page of rows: one bounded read for all
    /// of them.
    #[must_use]
    pub fn file_created_of(&self, rows: &[Row]) -> Vec<Option<i64>> {
        match self.file_created.get() {
            Some(all) => rows
                .iter()
                .map(|&row| all.get(row as usize).copied().flatten())
                .collect(),
            None => created_within(
                rows.iter()
                    .map(|&row| {
                        if (row as usize) < self.count {
                            self.folder_path.get(row as usize).to_owned()
                        } else {
                            String::new()
                        }
                    })
                    .collect(),
                PAGE_BUDGET,
            ),
        }
    }

    /// Every track's file creation time, read on first use and kept for the
    /// life of this snapshot. Each mount the tracks are on has a deadline
    /// (three seconds, and a little for each of its files); the files of a
    /// mount that did not answer by then stay unknown in this snapshot.
    pub(crate) fn file_created_all(&self) -> &[Option<i64>] {
        self.file_created.get_or_init(|| {
            let paths: Vec<String> = (0..self.count)
                .map(|row| self.folder_path.get(row).to_owned())
                .collect();
            let files = u32::try_from(paths.len()).unwrap_or(u32::MAX);
            created_within(paths, ALL_BUDGET + ALL_BUDGET_A_FILE * files)
        })
    }

    /// The sort order under the file creation column, built on the first
    /// sort by it.
    pub(crate) fn file_created_rank(&self) -> &[u32] {
        self.file_created_rank
            .get_or_init(|| self.column_rank(crate::SortColumn::FileCreated))
    }

    /// Forgets the creation times read so far, for when the paths they were
    /// read from change.
    pub(crate) fn forget_file_created(&mut self) {
        self.file_created = std::sync::OnceLock::new();
        self.file_created_rank = std::sync::OnceLock::new();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Condvar, Mutex};
    use std::time::Instant;

    /// A Library with most of its files on a cloud mount that has stopped
    /// answering, and the column sorted by (wbx-u4v): the read comes back
    /// within the budget, knows every file on the disks that answer, and
    /// leaves the mount's unknown. Later reads do not wait at all, and one
    /// thread is all the mount ever holds.
    #[test]
    fn a_mount_that_never_answers_leaves_only_its_own_files_unknown() {
        let lookout = Lookout::new("test-created", MOST_MOUNTS_OUT);
        let gate: Arc<(Mutex<bool>, Condvar)> = Arc::default();
        let begun = Arc::new(AtomicUsize::new(0));
        let (held, counted) = (Arc::clone(&gate), Arc::clone(&begun));
        let look: Look = Arc::new(move |path: &str| {
            if path.starts_with("/drive/") {
                counted.fetch_add(1, Ordering::SeqCst);
                let mut open = held.0.lock().unwrap();
                while !*open {
                    open = held.1.wait(open).unwrap();
                }
            }
            path.strip_suffix(".mp3")?.rsplit('/').next()?.parse().ok()
        });
        let paths: Vec<String> = (0..3000)
            .map(|n| match n % 3 {
                0 => format!("/drive/{n}.mp3"),
                1 => format!("/music/{n}.mp3"),
                _ => String::new(),
            })
            .collect();
        let keys: Vec<String> = paths
            .iter()
            .map(|path| format!("/{}", path.split('/').nth(1).unwrap_or_default()))
            .collect();
        let budget = Duration::from_millis(200);

        let asked = Instant::now();
        let known = created_through(&lookout, &keys, paths.clone(), budget, &look);
        assert!(
            asked.elapsed() < budget * 10,
            "the read took {:?}",
            asked.elapsed()
        );
        for (n, created) in known.iter().enumerate() {
            let want = (n % 3 == 1).then(|| i64::try_from(n).unwrap());
            assert_eq!(*created, want, "file {n}");
        }

        std::thread::sleep(budget);
        let asked = Instant::now();
        for _ in 0..20 {
            let again = created_through(&lookout, &keys, paths.clone(), budget, &look);
            assert_eq!(again, known);
        }
        assert!(
            asked.elapsed() < budget * 5,
            "20 reads took {:?}",
            asked.elapsed()
        );
        assert_eq!(
            begun.load(Ordering::SeqCst),
            1,
            "one look is inside the mount"
        );
        assert_eq!(lookout.out().len(), 1);

        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        let until = Instant::now() + Duration::from_secs(10);
        while !lookout.out().is_empty() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(2));
        }
        let all = created_through(&lookout, &keys, paths, Duration::from_secs(30), &look);
        assert_eq!(all.iter().filter(|created| created.is_some()).count(), 2000);
    }

    #[test]
    fn real_files_are_read_through_the_bounded_path_as_directly() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp3");
        std::fs::write(&file, b"x").unwrap();
        let paths = vec![
            file.to_string_lossy().into_owned(),
            dir.path().join("gone.mp3").to_string_lossy().into_owned(),
            String::new(),
        ];
        assert_eq!(
            created_within(paths, Duration::from_secs(30)),
            [created_secs(&file), None, None]
        );
    }
}
