//! "Assistants may only propose": the DJ's switch, off by default, that
//! refuses direct Library edits from `agent:*` sources so assistants record
//! Facts for Review instead. Sidecar writes, `dj`, `tool:*`, and the window's
//! own edits are unaffected.
//!
//! Kept in [`FILE`] beside Library Protection in the shared state folder (or
//! the copy's folder for a Library copy), using the same atomic write, lock
//! file, revision ordering, and watcher pattern as [`crate::protection`].

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::LibraryCore;

/// The file's name inside the shared state folder.
pub const FILE: &str = "assistants-propose-only.json";

/// The file every writer holds an exclusive lock on while changing [`FILE`].
pub const LOCK_FILE: &str = "assistants-propose-only.lock";

/// What an agent is told when a direct Library edit is refused while the
/// switch is on.
pub const MESSAGE: &str =
    "Assistants may only propose changes while this switch is on: direct Library edits from an agent are refused. Record a Fact for Review instead (for example `wreckordbox facts record` or `change_record_facts`).";

/// How the state came about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    /// Nothing has ever been recorded: off (default).
    Never,
    /// The file exists but cannot be read or parsed: on (fail-safe).
    Unreadable,
    /// The file says so.
    Set,
    /// Turned on in this process, but the file could not be written: on.
    Unsaved,
}

/// Whether assistants may only propose, and which change made it so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProposeOnlyState {
    pub propose_only: bool,
    pub revision: u64,
    pub recorded: Recorded,
}

/// A change of the switch: what it was, and what it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turned {
    pub previous: bool,
    pub now: ProposeOnlyState,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    propose_only: bool,
    #[serde(default)]
    revision: u64,
}

/// Where the switch is kept, given the shared state folder.
#[must_use]
pub fn file(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE)
}

/// What the file in `state_dir` says, read now. Off when absent; on if the
/// file exists but cannot be read or parsed.
#[must_use]
pub fn read(state_dir: &Path) -> ProposeOnlyState {
    match std::fs::read(file(state_dir)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => ProposeOnlyState {
            propose_only: false,
            revision: 0,
            recorded: Recorded::Never,
        },
        Err(_) => ProposeOnlyState {
            propose_only: true,
            revision: 0,
            recorded: Recorded::Unreadable,
        },
        Ok(text) => match serde_json::from_slice::<Stored>(&text) {
            Ok(stored) => ProposeOnlyState {
                propose_only: stored.propose_only,
                revision: stored.revision,
                recorded: Recorded::Set,
            },
            Err(_) => ProposeOnlyState {
                propose_only: true,
                revision: 0,
                recorded: Recorded::Unreadable,
            },
        },
    }
}

/// Records the switch in `state_dir` with no core to tell: for tests or tools.
pub fn store(state_dir: &Path, propose_only: bool) -> std::io::Result<ProposeOnlyState> {
    let turn = Turn::take(state_dir)?;
    let revision = read(state_dir).revision.max(turn.highest()) + 1;
    let now = write(state_dir, propose_only, revision)?;
    turn.keep_highest(revision);
    Ok(now)
}

pub(crate) struct Switch {
    dir: parking_lot::Mutex<PathBuf>,
    held: parking_lot::Mutex<Held>,
    watchers: parking_lot::Mutex<Vec<Watcher>>,
}

#[derive(Default)]
struct Held {
    highest: u64,
    unsaved_on: bool,
    told: u64,
}

type Watcher = Box<dyn FnMut(ProposeOnlyState) -> bool + Send>;

impl Switch {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self {
            dir: parking_lot::Mutex::new(dir),
            held: parking_lot::Mutex::new(Held::default()),
            watchers: parking_lot::Mutex::new(Vec::new()),
        }
    }

    fn dir(&self) -> PathBuf {
        self.dir.lock().clone()
    }

    pub(crate) fn follow(&self, dir: PathBuf) {
        let mut held = self.held.lock();
        let moved = {
            let mut current = self.dir.lock();
            let moved = *current != dir;
            *current = dir;
            moved
        };
        if moved {
            held.unsaved_on = false;
        }
        let now = self.current_with(&mut held);
        if moved || now.revision > held.told {
            held.told = now.revision;
            drop(held);
            self.tell(now);
        }
    }

    fn current_with(&self, held: &mut Held) -> ProposeOnlyState {
        let mut state = read(&self.dir());
        held.highest = held.highest.max(state.revision);
        state.revision = held.highest;
        if held.unsaved_on {
            state.propose_only = true;
            state.recorded = Recorded::Unsaved;
        }
        state
    }

    pub(crate) fn current(&self) -> ProposeOnlyState {
        self.current_with(&mut self.held.lock())
    }

    fn tell(&self, state: ProposeOnlyState) {
        self.watchers.lock().retain_mut(|watcher| watcher(state));
    }

    fn turn(&self, on: bool) -> std::io::Result<Turned> {
        let mut held = self.held.lock();
        let before = self.current_with(&mut held);
        let dir = self.dir();
        let written = Turn::take(&dir).and_then(|turn| {
            let standing = self.current_with(&mut held);
            let revision = standing.revision.max(turn.highest()) + 1;
            let now = write(&dir, on, revision)?;
            turn.keep_highest(revision);
            Ok((standing.propose_only, now))
        });
        match written {
            Ok((previous, now)) => {
                held.highest = held.highest.max(now.revision);
                held.unsaved_on = false;
                held.told = now.revision;
                self.tell(now);
                Ok(Turned { previous, now })
            }
            Err(error) => {
                if on && !before.propose_only {
                    held.highest += 1;
                    held.unsaved_on = true;
                    let now = self.current_with(&mut held);
                    held.told = now.revision;
                    self.tell(now);
                }
                Err(error)
            }
        }
    }
}

struct Turn(std::fs::File);

impl Turn {
    fn take(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join(LOCK_FILE))?;
        lock.lock()?;
        Ok(Self(lock))
    }

    fn highest(&self) -> u64 {
        use std::io::{Read as _, Seek as _};
        let mut text = String::new();
        let mut file = &self.0;
        if file
            .rewind()
            .and_then(|()| file.read_to_string(&mut text))
            .is_err()
        {
            return 0;
        }
        text.trim().parse().unwrap_or(0)
    }

    fn keep_highest(&self, revision: u64) {
        use std::io::Seek as _;
        let mut file = &self.0;
        let kept = file
            .set_len(0)
            .and_then(|()| file.rewind())
            .and_then(|()| file.write_all(revision.to_string().as_bytes()))
            .and_then(|()| file.sync_data());
        if let Err(error) = kept {
            tracing::warn!(%error, "the highest propose-only revision could not be kept beside the record");
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn write(dir: &Path, propose_only: bool, revision: u64) -> std::io::Result<ProposeOnlyState> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let text = serde_json::to_vec(&Stored {
        propose_only,
        revision,
    })?;
    let partial = dir.join(format!(
        "{FILE}.{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)
        .and_then(|mut out| {
            out.write_all(&text)?;
            out.sync_all()
        });
    if let Err(error) = written.and_then(|()| std::fs::rename(&partial, file(dir))) {
        let _ = std::fs::remove_file(&partial);
        return Err(error);
    }
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    Ok(ProposeOnlyState {
        propose_only,
        revision,
        recorded: Recorded::Set,
    })
}

impl LibraryCore {
    /// Whether assistants may only propose, read now.
    pub fn propose_only(&self) -> ProposeOnlyState {
        self.propose_only.current()
    }

    /// Turns "Assistants may only propose" on or off and records it under the
    /// edit gate, telling watchers in order.
    pub fn set_propose_only(&self, on: bool) -> std::io::Result<Turned> {
        let _gate = self.edit_gate().lock();
        self.propose_only.turn(on)
    }

    /// Tells `watcher` of every change of "Assistants may only propose" made
    /// through this core, in order, until it answers `false`.
    pub fn watch_propose_only(
        &self,
        watcher: impl FnMut(ProposeOnlyState) -> bool + Send + 'static,
    ) {
        self.propose_only.watchers.lock().push(Box::new(watcher));
    }
}
