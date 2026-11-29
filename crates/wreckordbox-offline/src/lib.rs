//! Offline copies: a local copy of a track whose original is on a cloud or
//! network mount (an rclone mount of Google Drive, say), which wreckordbox
//! keeps in one folder and reads in the original's place, while the Library
//! keeps the original's path.
//!
//! - **Where.** One folder: [`Settings::folder`], else `<data>/offline`
//!   ([`FOLDER`]) in wreckordbox's data folder, the one the window, the
//!   Library service and the CLI share (`rbl_db::library_copy::data_dir`).
//!   The settings are [`SETTINGS_FILE`] in the data folder, so every
//!   process sees the same folder.
//! - **What is there.** [`MANIFEST_FILE`] in the folder: for each original
//!   (its absolute path as the Library spells it) the copy's file, the
//!   original's size and modification time when it was copied, and when.
//!   Written whole and renamed into place. Each copy is
//!   `<folder>/<hash of the original's path>/<the original's file name>`,
//!   written beside itself and renamed into place, with the original's
//!   modification time: a Stick load from the copy names the file and
//!   compares it as it would the original.
//! - **Reading.** [`Store::resolve`] answers from the manifest and the local
//!   disk only, never the original's mount: a track with a good copy is read
//!   even while the mount is not answering.
//! - **Stale.** [`Store::check_stale`] compares each original's size and
//!   modification time with the manifest's, asked through a
//!   [`wreckordbox_bounded::Lookout`] (and the mount helper where the app
//!   runs one), so a dead mount holds one thread and no asker. A copy whose
//!   original changed is flagged, never refreshed behind the DJ's back.
//! - **Remote.** [`Store::is_remote`]: on a mount
//!   [`wreckordbox_bounded::Mounts::remote`] calls remote, found without
//!   asking the mount; or, in a debug build or under test, under a folder
//!   [`TREAT_AS_REMOTE_ENV`] names.

use std::collections::{HashMap, HashSet};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

/// The settings' file in the data folder.
pub const SETTINGS_FILE: &str = "offline-copies.json";

/// The default folder's name in the data folder.
pub const FOLDER: &str = "offline";

/// The manifest's file in the offline folder.
pub const MANIFEST_FILE: &str = "manifest.json";

/// Folders (separated by `:`) whose files are taken as remote, in a debug
/// build or under test (`RBXPORT_TEST`): so the tests, and a test session
/// whose audio is on a local disk, can use offline copies.
pub const TREAT_AS_REMOTE_ENV: &str = "WRECKORDBOX_OFFLINE_TREAT_AS_REMOTE";

/// How long a look at the mount table is used before it is read again.
const MOUNTS_KEPT: Duration = Duration::from_secs(30);

/// The least time between two writes of the manifest while copies arrive.
const SAVE_EVERY: Duration = Duration::from_secs(2);

/// A look at one original: its size and modification time.
type Look = Arc<dyn Fn(&str) -> Option<(u64, i64)> + Send + Sync>;

/// The most mounts asked about at once.
const MOST_MOUNTS_OUT: usize = 4;

/// The DJ's choices.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// The offline folder; `None` is the default, `<data>/offline`.
    pub folder: Option<PathBuf>,
    /// Keep every track whose original is remote available offline.
    pub keep_all: bool,
}

/// One copy, as the manifest has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// The copy's file, relative to the folder.
    pub copy: String,
    /// The original's size in bytes when it was copied.
    pub size: u64,
    /// The original's modification time when it was copied, in nanoseconds
    /// since the Unix epoch.
    pub modified: i64,
    /// When the copy was made, in seconds since the Unix epoch.
    pub copied_at: i64,
}

#[derive(Default, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    copies: HashMap<String, Entry>,
}

/// What a track's row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// It has a copy, and its original has not been seen to change.
    Offline,
    /// It has a copy, and its original has changed since.
    Stale,
    /// A copy is being made, or waits to be.
    Copying,
    /// The original is on a remote mount and has no copy: read by streaming.
    Streaming,
    /// The original is on a disk of this machine: nothing to copy.
    Local,
}

/// What the folder holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub count: usize,
    pub bytes: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("the original changed while it was being copied")]
    Changed,
    #[error("the copy was cancelled")]
    Cancelled,
}

/// A local file's size and modification time, to notice another process's
/// write without reading the file.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Seen(u64, Option<SystemTime>);

fn seen(path: &Path) -> Option<Seen> {
    // perf-ok: a file in the app's own folders, on a local disk.
    std::fs::metadata(path)
        .ok()
        .map(|meta| Seen(meta.len(), meta.modified().ok()))
}

struct Inner {
    settings: Settings,
    settings_seen: Option<Seen>,
    folder: PathBuf,
    copies: HashMap<String, Entry>,
    manifest_seen: Option<Seen>,
    loaded: bool,
    /// Originals seen to differ from their copy.
    stale: HashSet<String>,
    /// Originals being copied (`Some` progress, 0 to 1) or waiting to be (`None`).
    copying: HashMap<String, Option<f32>>,
    /// Originals wreckordbox itself wrote, whose copy is to be made again:
    /// not flagged stale meanwhile.
    rewritten: HashSet<String>,
    dirty: bool,
    saved_at: Option<Instant>,
}

struct Places {
    mounts: Option<(wreckordbox_bounded::Mounts, Instant)>,
    folders: HashMap<PathBuf, bool>,
}

/// The offline folder and what is known of it. See the crate.
pub struct Store {
    data_dir: PathBuf,
    inner: Mutex<Inner>,
    places: Mutex<Places>,
    lookout: wreckordbox_bounded::Lookout,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

fn nanos_of(time: SystemTime) -> i64 {
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |ns| -ns),
    }
}

/// FNV-1a, 64 bits: the copy's folder name. Only needs to be stable while
/// one copy exists, since the manifest records the name it gave.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The folders [`TREAT_AS_REMOTE_ENV`] names, where it is honoured.
fn treated_as_remote() -> &'static [PathBuf] {
    static FOLDERS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    FOLDERS.get_or_init(|| {
        if !(cfg!(debug_assertions) || rbl_db::test_mode()) {
            return Vec::new();
        }
        std::env::var_os(TREAT_AS_REMOTE_ENV)
            .map(|value| {
                std::env::split_paths(&value)
                    .filter(|dir| dir.is_absolute())
                    .collect()
            })
            .unwrap_or_default()
    })
}

impl Store {
    /// The store whose settings are in `data_dir`. Reads nothing yet.
    #[must_use]
    pub fn open(data_dir: &Path) -> Self {
        let folder = data_dir.join(FOLDER);
        Self {
            data_dir: data_dir.to_owned(),
            inner: Mutex::new(Inner {
                settings: Settings::default(),
                settings_seen: None,
                folder,
                copies: HashMap::new(),
                manifest_seen: None,
                loaded: false,
                stale: HashSet::new(),
                copying: HashMap::new(),
                rewritten: HashSet::new(),
                dirty: false,
                saved_at: None,
            }),
            places: Mutex::new(Places {
                mounts: None,
                folders: HashMap::new(),
            }),
            lookout: wreckordbox_bounded::Lookout::new("offline-probe", MOST_MOUNTS_OUT),
        }
    }

    /// The folder copies go to when the DJ has not chosen one.
    #[must_use]
    pub fn default_folder(&self) -> PathBuf {
        self.data_dir.join(FOLDER)
    }

    /// Takes up what another process wrote since the last look: the
    /// settings, and the manifest of the folder they name. Two local stats.
    fn refresh(&self, inner: &mut Inner) {
        let settings_path = self.data_dir.join(SETTINGS_FILE);
        let now = seen(&settings_path);
        if now != inner.settings_seen || !inner.loaded {
            inner.settings_seen = now;
            inner.settings = std::fs::read(&settings_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            let folder = inner
                .settings
                .folder
                .clone()
                .filter(|folder| folder.is_absolute())
                .unwrap_or_else(|| self.default_folder());
            if folder != inner.folder || !inner.loaded {
                inner.folder = folder;
                inner.manifest_seen = None;
                inner.copies.clear();
                inner.stale.clear();
                inner.dirty = false;
            }
        }
        // Our own unsaved copies are newer than anything on disk.
        if inner.dirty {
            inner.loaded = true;
            return;
        }
        let manifest_path = inner.folder.join(MANIFEST_FILE);
        let now = seen(&manifest_path);
        if now != inner.manifest_seen || !inner.loaded {
            inner.manifest_seen = now;
            let manifest: Manifest = std::fs::read(&manifest_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            inner.copies = manifest.copies;
            inner
                .stale
                .retain(|original| inner.copies.contains_key(original));
        }
        inner.loaded = true;
    }

    fn current(&self) -> MutexGuard<'_, Inner> {
        let mut inner = lock(&self.inner);
        self.refresh(&mut inner);
        inner
    }

    /// The DJ's choices as recorded.
    #[must_use]
    pub fn settings(&self) -> Settings {
        self.current().settings.clone()
    }

    /// Records the DJ's choices. A folder that is not absolute is refused.
    pub fn set_settings(&self, settings: &Settings) -> std::io::Result<()> {
        if settings
            .folder
            .as_ref()
            .is_some_and(|folder| !folder.is_absolute())
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the offline folder must be an absolute path",
            ));
        }
        let mut inner = self.current();
        // Whatever the old folder's manifest still owes goes there first.
        Self::save(&mut inner)?;
        let text = serde_json::to_vec_pretty(settings).map_err(std::io::Error::other)?;
        rbl_core::durable::create_dir_all(&self.data_dir)?;
        rbl_core::durable::write(&self.data_dir.join(SETTINGS_FILE), &text)?;
        // Taken up as another process would.
        inner.settings_seen = None;
        inner.loaded = false;
        self.refresh(&mut inner);
        Ok(())
    }

    /// The folder copies are kept in now.
    #[must_use]
    pub fn folder(&self) -> PathBuf {
        self.current().folder.clone()
    }

    /// The copy to read in place of `original`, when there is a good one:
    /// from the manifest and the local disk only. A copy whose file is gone
    /// or is not the size recorded is no copy.
    #[must_use]
    pub fn resolve(&self, original: &str) -> Option<PathBuf> {
        let inner = self.current();
        let entry = inner.copies.get(original)?;
        let copy = inner.folder.join(&entry.copy);
        let size = entry.size;
        drop(inner);
        // perf-ok: one stat of the copy, in the offline folder.
        std::fs::metadata(&copy)
            .ok()
            .filter(|meta| meta.is_file() && meta.len() == size)
            .map(|_| copy)
    }

    /// [`Self::resolve`] for a path.
    #[must_use]
    pub fn resolve_path(&self, original: &Path) -> Option<PathBuf> {
        original.to_str().and_then(|text| self.resolve(text))
    }

    /// Whether `original` has a copy in the manifest.
    #[must_use]
    pub fn has_copy(&self, original: &str) -> bool {
        self.current().copies.contains_key(original)
    }

    /// Every copy the manifest records.
    #[must_use]
    pub fn entries(&self) -> Vec<(String, Entry)> {
        self.current()
            .copies
            .iter()
            .map(|(original, entry)| (original.clone(), entry.clone()))
            .collect()
    }

    /// How many copies there are, and their bytes.
    #[must_use]
    pub fn usage(&self) -> Usage {
        let inner = self.current();
        Usage {
            count: inner.copies.len(),
            bytes: inner.copies.values().map(|entry| entry.size).sum(),
        }
    }

    /// Whether `original` is on a remote mount (see the crate). The mount
    /// table is read at most every half minute, and each folder walked once
    /// a reading: a hash lookup for a file in a folder already seen.
    #[must_use]
    pub fn is_remote(&self, original: &str) -> bool {
        let path = Path::new(original);
        if !path.is_absolute() {
            return false;
        }
        if treated_as_remote().iter().any(|dir| path.starts_with(dir)) {
            return true;
        }
        let folder = path.parent().unwrap_or(path).to_path_buf();
        let mut places = lock(&self.places);
        if places
            .mounts
            .as_ref()
            .is_none_or(|(_, read)| read.elapsed() >= MOUNTS_KEPT)
        {
            places.mounts = Some((wreckordbox_bounded::Mounts::read(), Instant::now()));
            places.folders.clear();
        }
        if let Some(&remote) = places.folders.get(&folder) {
            return remote;
        }
        // A file's name is never a mount point of its own here; its folder decides.
        let remote = places
            .mounts
            .as_mut()
            .is_some_and(|(mounts, _)| mounts.remote(&folder.join("_")));
        places.folders.insert(folder, remote);
        remote
    }

    /// What each of `originals` shows, in order: one look at the manifest.
    #[must_use]
    pub fn states(&self, originals: &[&str]) -> Vec<State> {
        let known: Vec<Option<State>> = {
            let inner = self.current();
            originals
                .iter()
                .map(|original| {
                    if original.is_empty() {
                        Some(State::Local)
                    } else if inner.copying.contains_key(*original) {
                        Some(State::Copying)
                    } else if inner.copies.contains_key(*original) {
                        Some(if inner.stale.contains(*original) {
                            State::Stale
                        } else {
                            State::Offline
                        })
                    } else {
                        None
                    }
                })
                .collect()
        };
        known
            .into_iter()
            .zip(originals)
            .map(|(state, original)| {
                state.unwrap_or_else(|| {
                    if self.is_remote(original) {
                        State::Streaming
                    } else {
                        State::Local
                    }
                })
            })
            .collect()
    }

    /// What `original` shows.
    #[must_use]
    pub fn state(&self, original: &str) -> State {
        self.states(&[original])
            .first()
            .copied()
            .unwrap_or(State::Local)
    }

    /// How far the copy of `original` has got, 0 to 1; `None` when it is
    /// not being copied or still waits.
    #[must_use]
    pub fn progress(&self, original: &str) -> Option<f32> {
        lock(&self.inner).copying.get(original).copied().flatten()
    }

    /// Marks `original` as waiting to be copied. False when it already is.
    pub fn queue(&self, original: &str) -> bool {
        let mut inner = lock(&self.inner);
        if inner.copying.contains_key(original) {
            return false;
        }
        inner.copying.insert(original.to_owned(), None);
        true
    }

    /// Takes `original` off the waiting list without copying it.
    pub fn unqueue(&self, original: &str) {
        lock(&self.inner).copying.remove(original);
    }

    /// How many copies are being made or wait to be.
    #[must_use]
    pub fn copying_count(&self) -> usize {
        lock(&self.inner).copying.len()
    }

    /// wreckordbox itself wrote `original` (a key written into its tags):
    /// true when it has a copy, which is then not flagged stale until it
    /// has been made again. The caller queues that copy.
    pub fn rewritten(&self, original: &str) -> bool {
        let mut inner = self.current();
        if !inner.copies.contains_key(original) {
            return false;
        }
        inner.rewritten.insert(original.to_owned());
        inner.stale.remove(original);
        true
    }

    /// Copies `original` into the folder and records it, replacing any copy
    /// it had: written beside itself and renamed into place, so a reader
    /// sees the old copy or the new one, never half of one. `progress` is
    /// told the bytes done and the total, and stops the copy by returning
    /// false.
    ///
    /// This reads the original, so it waits on its mount: call it from a
    /// thread of its own.
    pub fn copy(
        &self,
        original: &str,
        progress: &mut dyn FnMut(u64, u64) -> bool,
    ) -> Result<Entry, CopyError> {
        let outcome = self.copy_inner(original, progress);
        let mut inner = lock(&self.inner);
        inner.copying.remove(original);
        if outcome.is_ok() {
            inner.rewritten.remove(original);
            inner.stale.remove(original);
        }
        outcome
    }

    fn copy_inner(
        &self,
        original: &str,
        progress: &mut dyn FnMut(u64, u64) -> bool,
    ) -> Result<Entry, CopyError> {
        let source = Path::new(original);
        let name = source
            .file_name()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no file name"))?
            .to_owned();
        let (folder, place) = {
            let inner = self.current();
            let taken: HashSet<&str> = inner
                .copies
                .iter()
                .filter(|(other, _)| other.as_str() != original)
                .filter_map(|(_, entry)| entry.copy.split('/').next())
                .collect();
            let base = format!("{:016x}", hash(original));
            let mut place = base.clone();
            let mut serial = 1_u32;
            while taken.contains(place.as_str()) {
                place = format!("{base}-{serial}");
                serial += 1;
            }
            (inner.folder.clone(), place)
        };
        let dir = folder.join(&place);
        rbl_core::durable::create_dir_all(&dir)?;
        let before = std::fs::metadata(source)?;
        if !before.is_file() {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a file").into());
        }
        let total = before.len();
        let modified = before.modified()?;
        let mut partial_name = std::ffi::OsString::from(".");
        partial_name.push(&name);
        partial_name.push(".partial");
        let partial = dir.join(partial_name);
        let target = dir.join(&name);
        let written = (|| -> Result<(), CopyError> {
            let mut from = std::fs::File::open(source)?;
            let mut to = std::fs::File::create(&partial)?;
            let mut buffer = vec![0_u8; 1 << 20];
            let mut done = 0_u64;
            if !progress(0, total) {
                return Err(CopyError::Cancelled);
            }
            loop {
                let read = from.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                to.write_all(buffer.get(..read).unwrap_or_default())?;
                done += read as u64;
                if !progress(done, total) {
                    return Err(CopyError::Cancelled);
                }
            }
            to.set_modified(modified)?;
            rbl_core::durable::flush(&to)?;
            drop(to);
            // The original must be what it was when the copy began.
            let after = std::fs::metadata(source)?;
            if after.len() != total || after.modified().ok() != Some(modified) || done != total {
                return Err(CopyError::Changed);
            }
            rbl_core::durable::rename(&partial, &target)?;
            Ok(())
        })();
        if let Err(error) = written {
            let _ = std::fs::remove_file(&partial);
            return Err(error);
        }
        let entry = Entry {
            copy: format!("{place}/{}", name.to_string_lossy()),
            size: total,
            modified: nanos_of(modified),
            copied_at: now_secs(),
        };
        let mut inner = self.current();
        if inner.folder != folder {
            // The folder was changed while this copied: it is not in this one.
            drop(inner);
            let _ = std::fs::remove_file(&target);
            let _ = std::fs::remove_dir(&dir);
            return Err(CopyError::Cancelled);
        }
        let old = inner.copies.insert(original.to_owned(), entry.clone());
        inner.dirty = true;
        Self::save_if_due(&mut inner)?;
        drop(inner);
        // A copy made again under a new name leaves the old one behind.
        if let Some(old) = old.filter(|old| old.copy != entry.copy) {
            remove_copy_file(&folder, &old.copy);
        }
        Ok(entry)
    }

    fn save_if_due(inner: &mut Inner) -> std::io::Result<()> {
        if inner.saved_at.is_none_or(|at| at.elapsed() >= SAVE_EVERY) {
            Self::save(inner)?;
        }
        Ok(())
    }

    fn save(inner: &mut Inner) -> std::io::Result<()> {
        if !inner.dirty {
            return Ok(());
        }
        let manifest = Manifest {
            version: 1,
            copies: std::mem::take(&mut inner.copies),
        };
        let text = serde_json::to_vec(&manifest);
        inner.copies = manifest.copies;
        let text = text.map_err(std::io::Error::other)?;
        rbl_core::durable::create_dir_all(&inner.folder)?;
        let path = inner.folder.join(MANIFEST_FILE);
        rbl_core::durable::write(&path, &text)?;
        inner.manifest_seen = seen(&path);
        inner.dirty = false;
        inner.saved_at = Some(Instant::now());
        Ok(())
    }

    /// Writes the manifest if a copy has not been recorded on disk yet.
    pub fn flush(&self) -> std::io::Result<()> {
        Self::save(&mut lock(&self.inner))
    }

    /// Removes the copy of `original`: from the manifest first, then its
    /// file. False when it had none.
    pub fn remove(&self, original: &str) -> std::io::Result<bool> {
        let mut inner = self.current();
        let Some(entry) = inner.copies.remove(original) else {
            return Ok(false);
        };
        inner.stale.remove(original);
        inner.rewritten.remove(original);
        inner.dirty = true;
        if let Err(error) = Self::save(&mut inner) {
            inner.copies.insert(original.to_owned(), entry);
            return Err(error);
        }
        let folder = inner.folder.clone();
        drop(inner);
        remove_copy_file(&folder, &entry.copy);
        Ok(true)
    }

    /// Looks at the originals of `originals` that have a copy (every copy
    /// when `None`) and flags the ones whose size or modification time is
    /// not what was copied. Each mount is given `budget`; an original whose
    /// mount does not answer keeps the flag it had. Returns the originals
    /// whose flag changed.
    pub fn check_stale(&self, originals: Option<&[String]>, budget: Duration) -> Vec<String> {
        self.check_stale_with(originals, budget, |path: &str| {
            wreckordbox_bounded::helper::stamp(Path::new(path))
        })
    }

    fn check_stale_with(
        &self,
        originals: Option<&[String]>,
        budget: Duration,
        look: impl Fn(&str) -> Option<(u64, i64)> + Send + Sync + 'static,
    ) -> Vec<String> {
        let asked: Vec<(String, u64, i64)> = {
            let inner = self.current();
            let pick = |original: &String| {
                inner
                    .copies
                    .get(original)
                    .filter(|_| !inner.rewritten.contains(original))
                    .map(|entry| (original.clone(), entry.size, entry.modified))
            };
            match originals {
                Some(list) => list.iter().filter_map(pick).collect(),
                None => inner.copies.keys().filter_map(pick).collect(),
            }
        };
        if asked.is_empty() {
            return Vec::new();
        }
        let paths: Vec<String> = asked.iter().map(|(path, _, _)| path.clone()).collect();
        let keys: Vec<String> = {
            let mut mounts = wreckordbox_bounded::Mounts::read();
            paths
                .iter()
                .map(|path| mounts.key(Path::new(path)))
                .collect()
        };
        let look: Look = Arc::new(look);
        let answers = wreckordbox_bounded::each(&self.lookout, &keys, paths, budget, &look);
        let mut changed = Vec::new();
        let mut inner = lock(&self.inner);
        for ((original, size, modified), answer) in asked.into_iter().zip(answers) {
            // Not answered: nothing is known. Gone: the copy is all there is.
            let Some(Some(now)) = answer else { continue };
            if inner.rewritten.contains(&original) || !inner.copies.contains_key(&original) {
                continue;
            }
            let stale = now != (size, modified);
            let was = inner.stale.contains(&original);
            if stale != was {
                if stale {
                    inner.stale.insert(original.clone());
                } else {
                    inner.stale.remove(&original);
                }
                changed.push(original);
            }
        }
        changed
    }

    /// Whether `original`'s copy is flagged stale.
    #[must_use]
    pub fn is_stale(&self, original: &str) -> bool {
        lock(&self.inner).stale.contains(original)
    }
}

/// Removes a copy's file and, when nothing else is in it, its folder.
fn remove_copy_file(folder: &Path, copy: &str) {
    let path = folder.join(copy);
    let _ = std::fs::remove_file(&path);
    if let Some(dir) = path.parent().filter(|dir| *dir != folder) {
        let _ = std::fs::remove_dir(dir);
    }
}

/// The process's store, on wreckordbox's data folder: the one the window,
/// the Library service and the CLI share. `None` when there is no data
/// folder (under test without `WRECKORDBOX_DATA_DIR`).
#[must_use]
pub fn shared() -> Option<&'static Store> {
    static SHARED: OnceLock<Option<Store>> = OnceLock::new();
    SHARED
        .get_or_init(|| rbl_db::library_copy::data_dir().map(|dir| Store::open(&dir)))
        .as_ref()
}

/// The file to read for the audio at `original`: its offline copy when it
/// has a good one, else `original` itself. Never asks the original's mount.
#[must_use]
pub fn readable(original: &Path) -> PathBuf {
    shared()
        .and_then(|store| store.resolve_path(original))
        .unwrap_or_else(|| original.to_owned())
}

#[cfg(test)]
mod tests;
