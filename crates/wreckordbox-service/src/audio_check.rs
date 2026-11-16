//! Whether a track's audio is still the audio a Measurement was made from,
//! answered without making a command wait on the audio disk (wbx-2ce).
//!
//! The DJ's music can be on a network mount that is slow, and at times does
//! not answer at all. A fingerprint is a read of the whole file, so a
//! command that fingerprints while a caller holds a lock for it (the window
//! holds its one service slot for every call it makes) stops everything
//! behind that lock for as long as the disk takes. So a command that only
//! shows something asks here instead of reading:
//!
//! - **Evidence, not a read.** Every fingerprint this service reads is kept
//!   with the file's size and modification time at that moment, in memory
//!   and in [`EVIDENCE_FILE`] in the service's state folder. While a file
//!   still has that size and time, its audio is taken to be what was
//!   fingerprinted then, and the answer costs one look at the file's
//!   metadata. `intensity.measure` and `stems.separate` leave this evidence
//!   as they fingerprint, so a track measured by this build needs no read
//!   to be shown, in this run of the service or a later one.
//! - **The look itself is not made by the command.** One thread makes every
//!   look; the command waits for it only as long as its [`Patience`]. When a
//!   look has been out for longer than [`STUCK`], the disk is taken as not
//!   answering and every later question of the window (or of a client that
//!   said it will not wait) is answered at once: unchecked.
//! - **A read, when one is truly needed** (no evidence, or the size or time
//!   has changed), is made by one other thread, one file at a time, given up
//!   after [`read_limit`], and dropped unasked when nobody has asked about
//!   that track for [`WANTED_FOR`] (a view that was closed stops asking).
//!   Its result is evidence for the next question and, when a command was
//!   answered "unchecked" meanwhile, is told to clients as
//!   [`events::AUDIO_CHECKED`]. A read parked in a disk that never answers
//!   holds that one thread and nothing else.
//! - **Unchecked is its own answer.** A disk that did not answer makes
//!   nothing stale and nothing missing: [`Audio::Unchecked`] says only that
//!   the audio could not be compared yet.
//!
//! Evidence is kept only of a file whose modification time was not within
//! [`UNSETTLED`] of the read: a file written in the same tick of the clock
//! as it was read could be written again with nothing to show for it. Such
//! a read answers the commands waiting for it and no later one.
//!
//! The evidence is best-effort, as any cache by size and time is: audio
//! replaced by other audio of the same length in bytes with the modification
//! time set back is taken for the old audio. Inode and change time are left
//! out on purpose: a network mount gives a file new ones each time it is
//! mounted, which would cost a full read of every track per mount. Nothing
//! is ever recorded on this evidence: every command that records a Fact
//! (`intensity.measure`, `stems.separate`, `facts.record`...) still reads
//! the audio itself, and so does a Stick load.
//!
//! The evidence file is beside the Library's backups and settings, never in
//! the Sidecar and never on a Stick: asking writes nothing to either. It
//! holds the paths of the DJ's audio files, so it is kept only in the DJ's
//! own state folder on this computer, readable by its owner alone, and each
//! line names the Library it was learned for. A file with a line that
//! cannot be read, or a line of another Library, vouches for nothing: it is
//! put aside whole and the evidence is gathered again, one read a track.
//!
//! **A Library hosted on a Stick, or a state folder that is itself on a
//! Stick** ([`Place::local`]): no evidence file is read or written, and no
//! read is made in the background, so nothing of the Stick is noted on
//! this computer and nothing holds a file of the Stick open after the
//! command that asked has been answered. The audio is then read within the
//! command, as before wbx-2ce (a Stick is a local disk), and remembered
//! for this run of the service only. The same goes for one audio file on a
//! Stick in a Library that is not: read within the command, never noted in
//! the file.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Sender, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wreckordbox_sidecar::{Fingerprint, SidecarError};

use crate::protocol::Event;

/// The file of kept evidence, in the service's state folder: one JSON
/// object a line, the last line for a path being the one that counts.
pub const EVIDENCE_FILE: &str = "audio-evidence.jsonl";

/// How long a command from another process (the CLI, an assistant) waits
/// for the audio to be judged, when it does not say (`wait_ms`).
pub const CLIENT_WAIT: Duration = Duration::from_secs(30);
/// How long a command of the hosting window waits, when it does not say.
/// The window holds its service slot for the call, so this is short.
pub const HOST_WAIT: Duration = Duration::from_millis(250);
/// The longest `wait_ms` taken.
const LONGEST_WAIT: Duration = Duration::from_secs(600);
/// The least a look at a file's metadata is given, whatever the patience.
const LEAST_LOOK: Duration = Duration::from_millis(50);
/// A look out for longer than this means the disk is not answering.
const STUCK: Duration = Duration::from_secs(1);
/// A read nobody has asked about for this long is not begun.
const WANTED_FOR: Duration = Duration::from_secs(60);
/// A read given up is not tried again sooner than this.
const RETRY_AFTER: Duration = Duration::from_secs(60);
/// A file modified this close to the time it was read is not kept as
/// evidence: coarser than any file system's clock.
const UNSETTLED: Duration = Duration::from_secs(2);
/// Looks waiting for the one thread; more are answered "not answering".
const MOST_LOOKS: usize = 256;
/// Seconds one background read may take: [`read_limit`].
pub const READ_LIMIT_ENV: &str = "WRECKORDBOX_AUDIO_CHECK_SECS";
/// For tests only, and only with `RBXPORT_TEST=1`: the folder of
/// `wreckordbox_sidecar::FINGERPRINT_TEST_BLOCK_ENV`. While a file `looks`
/// is in it, every look at an audio file's metadata made here waits (two
/// minutes at most), as on a mount that does not answer at all.
const TEST_BLOCK_ENV: &str = wreckordbox_sidecar::FINGERPRINT_TEST_BLOCK_ENV;

/// The names of the events sent from here.
pub mod events {
    /// A background read finished that some command was answered
    /// "unchecked" for: `{"track_id", "fingerprint"}`. Asking about the
    /// track again now answers from the audio as it is. A read whose asker
    /// waited for it is not told: asking stays silent.
    pub const AUDIO_CHECKED: &str = "audio_checked";
}

/// How a command's answer stands to the track's audio file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioState {
    /// Compared with the audio the file holds now: stale means stale.
    #[default]
    Checked,
    /// Not compared yet: the disk has not answered, or the file is being
    /// read in the background. Stale is as last recorded, nothing more.
    Unchecked,
    /// There is no such file.
    Missing,
}

/// Why the audio is not checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// The file is to be read, or is being read, in the background.
    Reading,
    /// The disk did not answer in time.
    NotAnswering,
    /// Read within the command (a Stick), and not done in the time given.
    NotRead,
}

impl Why {
    /// For the answer's `audio_note`.
    pub(crate) fn note(self) -> &'static str {
        match self {
            Self::Reading => {
                "the audio file is being compared in the background; ask again for the result"
            }
            Self::NotAnswering => {
                "the disk holding the audio file is not answering; nothing was compared"
            }
            Self::NotRead => {
                "the audio file was not compared in the time given; ask again and wait longer"
            }
        }
    }
}

/// What is known of a track's audio now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Audio {
    /// The file's audio: read now, or read earlier from a file of the same
    /// size and modification time.
    Known(Fingerprint),
    /// There is no such file.
    Missing,
    /// The file is there and could not be read as audio.
    Unreadable(String),
    /// Not known yet; never a reason to call anything stale.
    Unchecked(Why),
}

impl Audio {
    pub(crate) fn state(&self) -> AudioState {
        match self {
            Self::Known(_) | Self::Unreadable(_) => AudioState::Checked,
            Self::Missing => AudioState::Missing,
            Self::Unchecked(_) => AudioState::Unchecked,
        }
    }

    pub(crate) fn note(&self) -> Option<String> {
        match self {
            Self::Unchecked(why) => Some(why.note().to_owned()),
            _ => None,
        }
    }
}

/// How long a command waits for an answer about the audio.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Patience {
    wait: Duration,
    /// Whether the command said how long (`wait_ms`).
    said: bool,
    /// Wait for a read only when no other read is waiting or under way:
    /// on a disk that is slow, the first question waits and the rest are
    /// answered at once.
    reads_only_when_idle: bool,
}

thread_local! {
    /// Whether the command this thread is answering came from the hosting
    /// process rather than a connection.
    static HOST: Cell<bool> = const { Cell::new(false) };
}

/// Marks this thread's command as the host's until dropped.
pub(crate) struct HostScope(bool);

/// For the one place a request is answered: says whose command it is.
pub(crate) fn host_scope(host: bool) -> HostScope {
    HostScope(HOST.replace(host))
}

impl Drop for HostScope {
    fn drop(&mut self) {
        HOST.set(self.0);
    }
}

impl Patience {
    /// The patience of the command being answered: its `wait_ms` when it
    /// gives one, otherwise by who asks ([`HOST_WAIT`], [`CLIENT_WAIT`]).
    pub(crate) fn of(args: &Value) -> Self {
        let host = HOST.get();
        match args.get("wait_ms").and_then(Value::as_u64) {
            Some(ms) => Self {
                wait: Duration::from_millis(ms).min(LONGEST_WAIT),
                said: true,
                reads_only_when_idle: false,
            },
            None => Self {
                wait: if host { HOST_WAIT } else { CLIENT_WAIT },
                said: false,
                reads_only_when_idle: host,
            },
        }
    }

    #[cfg(test)]
    fn waiting(wait: Duration) -> Self {
        Self {
            wait,
            said: true,
            reads_only_when_idle: false,
        }
    }

    /// How long a read made within the command may take: what the command
    /// said, else as long as any one read ([`read_limit`]).
    fn for_a_read_within_the_command(self) -> Duration {
        if self.said {
            self.wait
        } else {
            read_limit()
        }
    }
}

/// What identifies a file's contents cheaply, and survives a remount.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    size: u64,
    /// Seconds and nanoseconds since the Unix epoch.
    modified: (i64, u32),
}

/// What one look at a path found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    File(Stamp),
    NotThere,
    NoAnswer,
}

fn look(path: &Path) -> Look {
    test_block("looks");
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => {
            let Ok(modified) = meta.modified() else {
                // No time to hold the evidence to: read each time.
                return Look::File(Stamp {
                    size: meta.len(),
                    modified: (i64::MIN, 0),
                });
            };
            let modified = match modified.duration_since(UNIX_EPOCH) {
                Ok(since) => (
                    i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
                    since.subsec_nanos(),
                ),
                Err(before) => (
                    -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
                    before.duration().subsec_nanos(),
                ),
            };
            Look::File(Stamp {
                size: meta.len(),
                modified,
            })
        }
        Ok(_) => Look::NotThere,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Look::NotThere
        }
        // Anything else is the disk's trouble, not the file's absence.
        Err(_) => Look::NoAnswer,
    }
}

fn test_block(what: &str) {
    if std::env::var("RBXPORT_TEST").as_deref() != Ok("1") {
        return;
    }
    let Some(dir) = std::env::var_os(TEST_BLOCK_ENV).filter(|dir| !dir.is_empty()) else {
        return;
    };
    let block = Path::new(&dir).join(what);
    if !block.exists() {
        return;
    }
    let _ = std::fs::write(block.with_extension("reached"), b"");
    let deadline = Instant::now() + Duration::from_secs(120);
    while block.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// How long one background read may take: [`READ_LIMIT_ENV`] in seconds,
/// else five minutes.
fn read_limit() -> Duration {
    std::env::var(READ_LIMIT_ENV)
        .ok()
        .and_then(|secs| secs.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .map_or(Duration::from_secs(300), Duration::from_secs)
}

/// One line of [`EVIDENCE_FILE`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    /// The Library the evidence was learned for ([`Place::library`]).
    library: String,
    path: PathBuf,
    size: u64,
    modified: (i64, u32),
    fingerprint: String,
    /// The original algorithm's digest of the same read, which evidence
    /// stored before the current scheme is compared with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    legacy: Option<String>,
}

impl Line {
    fn of(library: &str, path: &Path, stamp: Stamp, fingerprint: &Fingerprint) -> Self {
        Self {
            library: library.to_owned(),
            path: path.to_path_buf(),
            size: stamp.size,
            modified: stamp.modified,
            fingerprint: fingerprint.as_str().to_owned(),
            legacy: fingerprint.observed_legacy().map(str::to_owned),
        }
    }
}

type Evidence = HashMap<PathBuf, (Stamp, Fingerprint)>;

/// What is kept in memory, and whether the file has been taken in.
#[derive(Default)]
struct Kept {
    evidence: Evidence,
    file_read: bool,
}

/// Where this service's Library, Sidecar and state folder are: what
/// decides whether evidence may be kept in a file and reads made in the
/// background.
struct Place {
    library_dir: PathBuf,
    sidecar_dir: PathBuf,
    /// [`EVIDENCE_FILE`] in the state folder.
    file: PathBuf,
    /// Names the Library in each line of the file: a hash of where it is,
    /// nothing of what it holds.
    library: String,
}

impl Place {
    /// Whether the Library and the state folder are both on this computer
    /// and not on a Stick. Asked each time, as every Stick check is: it
    /// costs a look at the mount table, not at the audio disk.
    fn local(&self) -> bool {
        crate::sidecar_stick::stick_of(&self.library_dir, &self.sidecar_dir).is_none()
            && wreckordbox_stick_protection::stick_root(&self.file).is_none()
    }
}

struct LookJob {
    path: PathBuf,
    deadline: Instant,
    reply: SyncSender<Look>,
}

#[derive(Default)]
struct Looks {
    queue: VecDeque<LookJob>,
    /// When the look now out was begun.
    out_since: Option<Instant>,
    running: bool,
}

struct ReadJob {
    track_id: String,
    path: PathBuf,
    wanted_until: Instant,
}

enum Outcome {
    /// Read from a file too newly written to keep as evidence: the answer
    /// for the commands that were waiting when the read ended.
    Fresh {
        stamp: Stamp,
        fingerprint: Fingerprint,
        ended: Instant,
    },
    Unreadable {
        stamp: Stamp,
        message: String,
    },
    GaveUp {
        at: Instant,
    },
}

#[derive(Default)]
struct Reads {
    queue: VecDeque<ReadJob>,
    current: Option<PathBuf>,
    running: bool,
    /// How the last read of a path ended, when not in evidence.
    outcomes: HashMap<PathBuf, Outcome>,
    /// Paths some command was told "unchecked: being read" about: the end
    /// of their read is told as an event. A read whose asker waited for
    /// it and has its answer is told to nobody: asking stays silent.
    owed: std::collections::HashSet<PathBuf>,
    /// Audio files found to be on a Stick: never read in the background.
    on_a_stick: std::collections::HashSet<PathBuf>,
}

struct Inner {
    place: Place,
    /// In memory, with [`EVIDENCE_FILE`] taken in on first use.
    kept: Mutex<Kept>,
    looks: Mutex<Looks>,
    looks_wake: Condvar,
    reads: Mutex<Reads>,
    reads_wake: Condvar,
    /// Told when a read ends, for the commands waiting on one.
    reads_done: Condvar,
    closed: AtomicBool,
    events: Mutex<Option<Sender<Event>>>,
}

/// The audio checks of one service. Lives on its `Stems`.
pub(crate) struct AudioCheck {
    inner: Arc<Inner>,
}

impl Drop for AudioCheck {
    fn drop(&mut self) {
        self.close();
    }
}

impl AudioCheck {
    /// For the Library in `library_dir` with its Sidecar in `sidecar_dir`,
    /// keeping evidence in `state_dir`.
    pub(crate) fn new(
        state_dir: &Path,
        library_dir: &Path,
        sidecar_dir: &Path,
        events: Sender<Event>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                place: Place {
                    library_dir: library_dir.to_path_buf(),
                    sidecar_dir: sidecar_dir.to_path_buf(),
                    file: state_dir.join(EVIDENCE_FILE),
                    library: format!(
                        "{:016x}",
                        crate::fnv1a(library_dir.as_os_str().as_encoded_bytes())
                    ),
                },
                kept: Mutex::default(),
                looks: Mutex::default(),
                looks_wake: Condvar::new(),
                reads: Mutex::default(),
                reads_wake: Condvar::new(),
                reads_done: Condvar::new(),
                closed: AtomicBool::new(false),
                events: Mutex::new(Some(events)),
            }),
        }
    }

    /// For a service that stops: nothing more is looked at or read, the
    /// read under way is given up at its next packet, and no event is sent.
    pub(crate) fn close(&self) {
        let inner = &self.inner;
        inner.closed.store(true, Ordering::Release);
        drop(lock(&inner.events).take());
        lock(&inner.looks).queue.clear();
        inner.looks_wake.notify_all();
        lock(&inner.reads).queue.clear();
        inner.reads_wake.notify_all();
        inner.reads_done.notify_all();
    }

    /// What is known of the audio at `path` now, waiting no longer than
    /// `patience`. Never reads the file on the caller's thread, and never
    /// touches the disk on it at all.
    pub(crate) fn judge(&self, track_id: &str, path: &Path, patience: Patience) -> Audio {
        let inner = &self.inner;
        if !inner.place.local() {
            return self.within_the_command(path, patience, false);
        }
        let begun = Instant::now();
        let deadline = begun + patience.wait;
        // A command with more patience than it takes to call the disk stuck
        // waits its turn even then: the disk may be coming back.
        let hurried = patience.wait <= STUCK;
        let stamp = match self.look_within(path, deadline.max(begun + LEAST_LOOK), hurried) {
            Look::File(stamp) => stamp,
            Look::NotThere => return Audio::Missing,
            Look::NoAnswer => return Audio::Unchecked(Why::NotAnswering),
        };
        if let Some(known) = inner.known(path, stamp, true) {
            return Audio::Known(known);
        }
        let mut reads = lock(&inner.reads);
        let mut asked = false;
        let mut may_wait = true;
        loop {
            // Also for a command already waiting when the service stops.
            if inner.closed.load(Ordering::Acquire) {
                return Audio::Unchecked(Why::Reading);
            }
            if reads.on_a_stick.contains(path) {
                drop(reads);
                return self.within_the_command(path, patience, true);
            }
            if let Some(known) = inner.known(path, stamp, true) {
                return Audio::Known(known);
            }
            match reads.outcomes.get(path) {
                Some(Outcome::Fresh {
                    stamp: then,
                    fingerprint,
                    ended,
                }) if *then == stamp && *ended >= begun => {
                    return Audio::Known(fingerprint.clone());
                }
                Some(Outcome::Unreadable {
                    stamp: then,
                    message,
                }) if *then == stamp => {
                    return Audio::Unreadable(message.clone());
                }
                Some(Outcome::GaveUp { at }) if at.elapsed() < RETRY_AFTER => {
                    return Audio::Unchecked(Why::NotAnswering);
                }
                _ => {}
            }
            let under_way = reads.current.as_deref() == Some(path);
            let wanted_until = Instant::now() + WANTED_FOR;
            let mut queued = false;
            if let Some(job) = reads.queue.iter_mut().find(|job| job.path == path) {
                job.wanted_until = wanted_until;
                queued = true;
            }
            if !asked {
                asked = true;
                if !queued && !under_way {
                    may_wait = !patience.reads_only_when_idle
                        || (reads.current.is_none() && reads.queue.is_empty());
                    reads.queue.push_back(ReadJob {
                        track_id: track_id.to_owned(),
                        path: path.to_path_buf(),
                        wanted_until,
                    });
                    if !reads.running {
                        reads.running = true;
                        let worker = Arc::clone(inner);
                        if std::thread::Builder::new()
                            .name("audio-check-read".to_owned())
                            .spawn(move || worker.read_loop())
                            .is_err()
                        {
                            reads.running = false;
                            reads.queue.clear();
                            return Audio::Unchecked(Why::Reading);
                        }
                    }
                    inner.reads_wake.notify_all();
                } else if patience.reads_only_when_idle {
                    may_wait = false;
                }
            } else if !queued && !under_way {
                // Read, and the file was not what was looked at: the next
                // question starts again from what it is then.
                return Audio::Unchecked(Why::Reading);
            }
            let now = Instant::now();
            if !may_wait || now >= deadline {
                reads.owed.insert(path.to_path_buf());
                return Audio::Unchecked(Why::Reading);
            }
            reads = inner
                .reads_done
                .wait_timeout(reads, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// The fingerprint of the audio at `path`, for a command that needs it
    /// and holds nothing: from evidence when the file is as it was,
    /// otherwise read now on this thread, however long that takes.
    pub(crate) fn current(&self, path: &Path) -> Result<Fingerprint, SidecarError> {
        if let Look::File(stamp) = look(path) {
            if let Some(known) = self.inner.known(path, stamp, self.inner.place.local()) {
                return Ok(known);
            }
        }
        self.read_now(path)
    }

    /// As [`Self::judge`] where no read may outlive the command (a Library
    /// hosted on a Stick, a state folder on one, an audio file on one): the
    /// file is looked at and, when this run of the service has not read it
    /// as it is, read on this thread, for as long as the command said it
    /// would wait, else to the end. Nothing is noted in the evidence file.
    fn within_the_command(&self, path: &Path, patience: Patience, library_local: bool) -> Audio {
        let inner = &self.inner;
        let stamp = match look(path) {
            Look::File(stamp) => stamp,
            Look::NotThere => return Audio::Missing,
            Look::NoAnswer => return Audio::Unchecked(Why::NotAnswering),
        };
        if let Some(known) = inner.known(path, stamp, library_local) {
            return Audio::Known(known);
        }
        let begun = Instant::now();
        let begun_at = SystemTime::now();
        let limit = patience.for_a_read_within_the_command();
        if limit.is_zero() {
            return Audio::Unchecked(Why::NotRead);
        }
        let stop = || inner.closed.load(Ordering::Acquire) || begun.elapsed() >= limit;
        match wreckordbox_sidecar::fingerprint_file_until(path, &stop) {
            Ok(Some(fingerprint)) => {
                if look(path) != Look::File(stamp) {
                    // Changed while it was read: the next question finds out.
                    return Audio::Unchecked(Why::NotRead);
                }
                if settled(stamp, begun_at) {
                    inner.learn(path, stamp, &fingerprint, false);
                }
                Audio::Known(fingerprint)
            }
            Ok(None) => Audio::Unchecked(Why::NotRead),
            Err(error) => Audio::Unreadable(error.to_string()),
        }
    }

    /// Reads the fingerprint of the audio at `path` now, on this thread,
    /// and keeps it as evidence when the file did not change meanwhile.
    pub(crate) fn read_now(&self, path: &Path) -> Result<Fingerprint, SidecarError> {
        let before = look(path);
        let begun = SystemTime::now();
        let fingerprint = wreckordbox_sidecar::fingerprint_file(path)?;
        if let (Look::File(before), Look::File(after)) = (before, look(path)) {
            if before == after && settled(after, begun) {
                let in_the_file = self.inner.place.local()
                    && wreckordbox_stick_protection::stick_root(path).is_none();
                self.inner.learn(path, after, &fingerprint, in_the_file);
            }
        }
        Ok(fingerprint)
    }

    /// One look at `path` by the looking thread, waited for until
    /// `deadline`; not at all, for a `hurried` command, when the look now
    /// out has been out for longer than [`STUCK`].
    fn look_within(&self, path: &Path, deadline: Instant, hurried: bool) -> Look {
        let inner = &self.inner;
        let (reply, answer) = sync_channel(1);
        {
            let mut looks = lock(&inner.looks);
            if inner.closed.load(Ordering::Acquire)
                || (hurried && looks.out_since.is_some_and(|since| since.elapsed() > STUCK))
                || looks.queue.len() >= MOST_LOOKS
            {
                return Look::NoAnswer;
            }
            looks.queue.push_back(LookJob {
                path: path.to_path_buf(),
                deadline,
                reply,
            });
            if !looks.running {
                looks.running = true;
                let worker = Arc::clone(inner);
                if std::thread::Builder::new()
                    .name("audio-check-look".to_owned())
                    .spawn(move || worker.look_loop())
                    .is_err()
                {
                    looks.running = false;
                    looks.queue.clear();
                    return Look::NoAnswer;
                }
            }
            inner.looks_wake.notify_all();
        }
        answer
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or(Look::NoAnswer)
    }
}

impl Inner {
    /// The fingerprint kept for `path` while it has this stamp: from this
    /// run of the service, and from the evidence file when it may be used
    /// (`from_the_file`: [`Place::local`]).
    fn known(&self, path: &Path, stamp: Stamp, from_the_file: bool) -> Option<Fingerprint> {
        if stamp.modified.0 == i64::MIN {
            return None;
        }
        let mut kept = lock(&self.kept);
        if from_the_file {
            self.take_in_the_file(&mut kept);
        }
        kept.evidence
            .get(path)
            .filter(|(then, _)| *then == stamp)
            .map(|(_, fingerprint)| fingerprint.clone())
    }

    /// Takes the evidence file in, once. What this run has already learned
    /// counts over it. A file that cannot be trusted is removed: what is
    /// learned from here on starts it again.
    fn take_in_the_file(&self, kept: &mut Kept) {
        if kept.file_read {
            return;
        }
        kept.file_read = true;
        match load(&self.place.file, &self.place.library) {
            Some(from_file) => {
                for (path, evidence) in from_file {
                    kept.evidence.entry(path).or_insert(evidence);
                }
            }
            None => {
                let _ = std::fs::remove_file(&self.place.file);
            }
        }
    }

    /// Keeps what a read found: in memory, and `in_the_file` when the
    /// evidence file may hold it (never for a Library or a file on a Stick).
    fn learn(&self, path: &Path, stamp: Stamp, fingerprint: &Fingerprint, in_the_file: bool) {
        if stamp.modified.0 == i64::MIN {
            return;
        }
        let mut kept = lock(&self.kept);
        if in_the_file {
            self.take_in_the_file(&mut kept);
        }
        if kept
            .evidence
            .get(path)
            .is_some_and(|(then, kept)| *then == stamp && same_read(kept, fingerprint))
        {
            return;
        }
        kept.evidence
            .insert(path.to_path_buf(), (stamp, fingerprint.clone()));
        if !in_the_file {
            return;
        }
        // Best effort: evidence not kept costs one more read, later.
        let line = serde_json::to_string(&Line::of(&self.place.library, path, stamp, fingerprint));
        if let Ok(mut line) = line {
            line.push('\n');
            if let Some(dir) = self.place.file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // One write of one whole line, so two services appending to the
            // same file do not mix theirs. For the owner alone: it holds
            // the paths of the DJ's audio.
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(&self.place.file)
                .and_then(|mut file| file.write_all(line.as_bytes()));
        }
    }

    fn look_loop(&self) {
        loop {
            let job = {
                let mut looks = lock(&self.looks);
                loop {
                    if self.closed.load(Ordering::Acquire) {
                        looks.running = false;
                        return;
                    }
                    if let Some(job) = looks.queue.pop_front() {
                        // Nobody waits for it any more: not looked at.
                        if job.deadline > Instant::now() {
                            looks.out_since = Some(Instant::now());
                            break job;
                        }
                    } else {
                        looks = self
                            .looks_wake
                            .wait(looks)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                }
            };
            let found = look(&job.path);
            lock(&self.looks).out_since = None;
            let _ = job.reply.try_send(found);
        }
    }

    fn read_loop(&self) {
        loop {
            let job = {
                let mut reads = lock(&self.reads);
                loop {
                    if self.closed.load(Ordering::Acquire) {
                        reads.running = false;
                        return;
                    }
                    if let Some(job) = reads.queue.pop_front() {
                        if job.wanted_until > Instant::now() {
                            reads.current = Some(job.path.clone());
                            break job;
                        }
                    } else {
                        reads = self
                            .reads_wake
                            .wait(reads)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                }
            };
            // A file on a Stick is not read here: nothing may hold it open
            // once the command that asked has been answered. The command
            // reads it itself (`within_the_command`).
            if wreckordbox_stick_protection::stick_root(&job.path).is_some() {
                let mut reads = lock(&self.reads);
                reads.current = None;
                reads.owed.remove(&job.path);
                reads.on_a_stick.insert(job.path);
                drop(reads);
                self.reads_done.notify_all();
                continue;
            }
            let (outcome, read) = self.read(&job);
            let mut reads = lock(&self.reads);
            reads.current = None;
            let owed = reads.owed.remove(&job.path);
            match outcome {
                Some(outcome) => {
                    reads.outcomes.insert(job.path.clone(), outcome);
                }
                None => {
                    reads.outcomes.remove(&job.path);
                }
            }
            drop(reads);
            if let (true, Some(fingerprint)) = (owed, read) {
                if let Some(events) = lock(&self.events).as_ref() {
                    let _ = events.send(Event {
                        event: events::AUDIO_CHECKED.to_owned(),
                        data: json!({
                            "track_id": job.track_id,
                            "fingerprint": fingerprint,
                        }),
                    });
                }
            }
            self.reads_done.notify_all();
        }
    }

    /// Reads one file. The outcome is `None` when it ended in evidence, or
    /// in nothing worth remembering (the file went, or changed while it was
    /// read); the fingerprint is what was read, when the file held still.
    fn read(&self, job: &ReadJob) -> (Option<Outcome>, Option<Fingerprint>) {
        let Look::File(before) = look(&job.path) else {
            return (None, None);
        };
        let begun = Instant::now();
        let begun_at = SystemTime::now();
        let limit = read_limit();
        let stop = || self.closed.load(Ordering::Acquire) || begun.elapsed() > limit;
        // Always a read: the process's own cache of fingerprints is not
        // asked, for it holds reads of files written within the same tick
        // of the clock, which must not become evidence later.
        match wreckordbox_sidecar::fingerprint_file_until(&job.path, &stop) {
            Ok(Some(fingerprint)) => {
                if look(&job.path) != Look::File(before) {
                    return (None, None);
                }
                if settled(before, begun_at) {
                    self.learn(&job.path, before, &fingerprint, self.place.local());
                    (None, Some(fingerprint))
                } else {
                    (
                        Some(Outcome::Fresh {
                            stamp: before,
                            fingerprint: fingerprint.clone(),
                            ended: Instant::now(),
                        }),
                        Some(fingerprint),
                    )
                }
            }
            Ok(None) => (Some(Outcome::GaveUp { at: Instant::now() }), None),
            Err(error) => (
                Some(Outcome::Unreadable {
                    stamp: before,
                    message: error.to_string(),
                }),
                None,
            ),
        }
    }
}

/// Whether a file with this stamp, read from `begun` until now, was not
/// modified near the time of the read ([`UNSETTLED`]).
fn settled(stamp: Stamp, begun: SystemTime) -> bool {
    let since_epoch = |time: SystemTime| {
        time.duration_since(UNIX_EPOCH).map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
    };
    let unsettled = i64::try_from(UNSETTLED.as_secs()).unwrap_or(i64::MAX);
    let modified = stamp.modified.0;
    modified < since_epoch(begun) - unsettled
        || modified > since_epoch(SystemTime::now()) + unsettled
}

/// Whether two fingerprints are the same read: identity and the carried
/// original digest.
fn same_read(a: &Fingerprint, b: &Fingerprint) -> bool {
    a == b && a.observed_legacy() == b.observed_legacy()
}

/// The evidence file as a map, for the Library named `library`; empty when
/// there is no file. `None` when the file vouches for nothing: it cannot
/// be read, or holds a line that is not a whole line of this Library's
/// evidence (cut short, damaged, an earlier format, another Library's). A
/// file grown to much more than it holds is written again without the
/// lines that no longer count.
fn load(file: &Path, library: &str) -> Option<Evidence> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Some(Evidence::new());
        }
        Err(_) => return None,
    };
    // Each line is written whole with its line end: a file that does not
    // end in one was cut short.
    if !text.is_empty() && !text.ends_with('\n') {
        return None;
    }
    let mut evidence = Evidence::new();
    let mut lines = 0_usize;
    for line in text.lines() {
        lines += 1;
        let line = serde_json::from_str::<Line>(line).ok()?;
        if line.library != library || line.fingerprint.is_empty() || !line.path.is_absolute() {
            return None;
        }
        evidence.insert(
            line.path,
            (
                Stamp {
                    size: line.size,
                    modified: line.modified,
                },
                Fingerprint::from_observed(line.fingerprint, line.legacy),
            ),
        );
    }
    if lines > evidence.len() * 2 + 64 {
        let mut whole = String::new();
        for (path, (stamp, fingerprint)) in &evidence {
            if let Ok(line) = serde_json::to_string(&Line::of(library, path, *stamp, fingerprint)) {
                whole.push_str(&line);
                whole.push('\n');
            }
        }
        let fresh = file.with_extension("jsonl.new");
        let written = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&fresh)
            .and_then(|mut file| file.write_all(whole.as_bytes()));
        if written.is_ok() {
            let _ = std::fs::rename(&fresh, file);
        }
    }
    Some(evidence)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;

    fn checks(dir: &Path) -> (AudioCheck, std::sync::mpsc::Receiver<Event>) {
        let (events, heard) = std::sync::mpsc::channel();
        (
            AudioCheck::new(
                &dir.join("state"),
                &dir.join("library"),
                &dir.join("sidecar"),
                events,
            ),
            heard,
        )
    }

    fn library_of(dir: &Path) -> String {
        format!(
            "{:016x}",
            crate::fnv1a(dir.join("library").as_os_str().as_encoded_bytes())
        )
    }

    fn evidence_line(library: &str, path: &Path, fingerprint: &str) -> String {
        let Look::File(stamp) = look(path) else {
            panic!("the file is there");
        };
        let fingerprint = Fingerprint::from_observed(fingerprint.to_owned(), None);
        serde_json::to_string(&Line::of(library, path, stamp, &fingerprint)).unwrap() + "\n"
    }

    /// Patience that reads nothing: only kept evidence can answer "known".
    fn at_once() -> Patience {
        Patience::waiting(Duration::ZERO)
    }

    #[test]
    fn a_file_read_once_is_known_by_its_size_and_time_to_a_later_service() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        write_a_while_ago(&path, b"some audio");
        let (first, heard) = checks(dir.path());
        let patience = Patience::waiting(Duration::from_secs(20));
        let Audio::Known(read) = first.judge("1", &path, patience) else {
            panic!("a file that is there is read within the patience");
        };
        // The asker waited and has its answer: nobody else is told.
        assert!(heard.recv_timeout(Duration::from_millis(100)).is_err());
        drop(first);
        let file = dir.path().join("state").join(EVIDENCE_FILE);
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains(read.as_str()));

        // A later service is answered by the evidence file and by nothing
        // else: what the file says of this path, size and time is what it
        // answers, here a fingerprint no read of the file could give.
        std::fs::write(
            &file,
            evidence_line(&library_of(dir.path()), &path, "a2:only-the-file-says-so"),
        )
        .unwrap();
        let (later, _heard) = checks(dir.path());
        let Audio::Known(kept) = later.judge("1", &path, at_once()) else {
            panic!("the evidence file answers with no read");
        };
        assert_eq!(kept.as_str(), "a2:only-the-file-says-so");

        // The audio really changes: other size, so the evidence is not used.
        std::fs::write(&path, b"some other audio, longer").unwrap();
        let Audio::Known(changed) = later.judge("1", &path, patience) else {
            panic!("the changed file is read");
        };
        assert_eq!(changed, {
            // What a read of the file gives now, not what was kept.
            wreckordbox_sidecar::fingerprint_file(&path).unwrap()
        });
        assert_ne!(changed.as_str(), "a2:only-the-file-says-so");
        // Written a moment ago: not kept, for the file could be written
        // again within the same tick of its clock.
        assert!(!std::fs::read_to_string(&file)
            .unwrap()
            .contains(changed.as_str()));
    }

    #[test]
    fn evidence_of_another_library_or_a_damaged_file_vouches_for_nothing_and_is_put_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        write_a_while_ago(&path, b"some audio");
        let file = dir.path().join("state").join(EVIDENCE_FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let ours = evidence_line(&library_of(dir.path()), &path, "a2:kept");
        let cases = [
            (
                "another Library's",
                evidence_line("0000000000000000", &path, "a2:kept"),
            ),
            (
                "a damaged line beside a whole one",
                format!("{ours}not json\n"),
            ),
            ("cut short", ours[..ours.len() - 1].to_owned()),
            (
                "cut short in a line",
                format!("{ours}{}", &ours[..ours.len() / 2]),
            ),
            ("an unknown field", ours.replacen('{', "{\"more\":1,", 1)),
        ];
        for (what, text) in cases {
            std::fs::write(&file, text).unwrap();
            let (checks, _heard) = checks(dir.path());
            assert!(
                matches!(checks.judge("1", &path, at_once()), Audio::Unchecked(_)),
                "{what}: nothing is known on its strength"
            );
            assert!(!file.exists(), "{what}: the file is put aside");
        }
        // The same line, whole and of this Library, is used.
        std::fs::write(&file, &ours).unwrap();
        let (checks, _heard) = checks(dir.path());
        assert!(matches!(
            checks.judge("1", &path, at_once()),
            Audio::Known(_)
        ));
    }

    /// With `RBXPORT_TEST=1` a folder carrying the stand-in marker is a
    /// Stick; `None` when this run has no test mode to make one with.
    fn a_stick(folder: &Path) -> Option<()> {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(
            folder.join(wreckordbox_stick_protection::STAND_IN_MARKER),
            b"",
        )
        .unwrap();
        wreckordbox_stick_protection::stick_root(folder).map(|_| ())
    }

    #[test]
    fn a_state_folder_or_a_library_on_a_stick_gets_no_evidence_file_and_no_background_read() {
        for on_the_stick in ["state", "library", "sidecar"] {
            let dir = tempfile::tempdir().unwrap();
            if a_stick(&dir.path().join(on_the_stick)).is_none() {
                assert_ne!(std::env::var("RBXPORT_TEST").as_deref(), Ok("1"));
                return;
            }
            let path = dir.path().join("a.bin");
            write_a_while_ago(&path, b"some audio");
            let file = dir.path().join("state").join(EVIDENCE_FILE);
            // Evidence left there by anything else is not used either.
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let planted = evidence_line(&library_of(dir.path()), &path, "a2:planted");
            std::fs::write(&file, &planted).unwrap();
            let (checks, heard) = checks(dir.path());

            // Not waited for: not read, by this command or behind it.
            for _ in 0..2 {
                assert_eq!(
                    checks.judge("1", &path, at_once()),
                    Audio::Unchecked(Why::NotRead),
                    "{on_the_stick}"
                );
                assert!(heard.recv_timeout(Duration::from_millis(300)).is_err());
                assert!(!lock(&checks.inner.reads).running, "{on_the_stick}");
            }
            // Waited for: read within the command, remembered in memory.
            let read = wreckordbox_sidecar::fingerprint_file(&path).unwrap();
            let patience = Patience::waiting(Duration::from_secs(20));
            assert_eq!(
                checks.judge("1", &path, patience),
                Audio::Known(read.clone())
            );
            assert_eq!(
                checks.judge("1", &path, at_once()),
                Audio::Known(read.clone())
            );
            // A recording command's read leaves nothing in the file either.
            assert_eq!(checks.read_now(&path).unwrap(), read);
            assert_eq!(checks.current(&path).unwrap(), read);
            assert!(!lock(&checks.inner.reads).running, "{on_the_stick}");
            drop(checks);
            assert_eq!(
                std::fs::read_to_string(&file).unwrap(),
                planted,
                "{on_the_stick}: the file is neither written nor removed"
            );
        }
    }

    #[test]
    fn the_evidence_file_is_for_the_owner_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        write_a_while_ago(&path, b"some audio");
        let (checks, _heard) = checks(dir.path());
        checks.read_now(&path).unwrap();
        let file = dir.path().join("state").join(EVIDENCE_FILE);
        let mode = std::fs::metadata(file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    fn write_a_while_ago(path: &Path, bytes: &[u8]) {
        std::fs::write(path, bytes).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
    }

    #[test]
    fn no_file_is_missing_and_never_unchecked() {
        let dir = tempfile::tempdir().unwrap();
        let (checks, _heard) = checks(dir.path());
        let patience = Patience::waiting(Duration::from_secs(5));
        assert_eq!(
            checks.judge("1", &dir.path().join("none.wav"), patience),
            Audio::Missing
        );
    }

    #[test]
    fn a_grown_evidence_file_is_written_again_with_what_counts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(EVIDENCE_FILE);
        let line = |n: u64| {
            format!(
                "{{\"library\":\"lib\",\"path\":\"/music/a.wav\",\"size\":{n},\"modified\":[1,2],\"fingerprint\":\"a2:{n}\"}}\n"
            )
        };
        let text: String = (0..200).map(line).collect::<String>();
        std::fs::write(&file, &text).unwrap();
        let evidence = load(&file, "lib").unwrap();
        assert_eq!(evidence.len(), 1);
        assert_eq!(
            evidence[Path::new("/music/a.wav")].1.as_str(),
            "a2:199",
            "the last line for a path counts"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 1);
        // Written again, it is still this Library's and nobody else's.
        assert_eq!(load(&file, "lib").unwrap().len(), 1);
        assert!(load(&file, "another").is_none());
        // One line that cannot be read: the whole file vouches for nothing.
        std::fs::write(&file, text + "not json\n").unwrap();
        assert!(load(&file, "lib").is_none());
    }
}
