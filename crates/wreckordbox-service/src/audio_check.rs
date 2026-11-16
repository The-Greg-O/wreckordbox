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
//! the Sidecar and never on a Stick: asking writes nothing to either.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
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
                reads_only_when_idle: false,
            },
            None => Self {
                wait: if host { HOST_WAIT } else { CLIENT_WAIT },
                reads_only_when_idle: host,
            },
        }
    }

    #[cfg(test)]
    fn waiting(wait: Duration) -> Self {
        Self {
            wait,
            reads_only_when_idle: false,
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
struct Line {
    path: PathBuf,
    #[serde(flatten)]
    stamp: Stamp,
    fingerprint: String,
    /// The original algorithm's digest of the same read, which evidence
    /// stored before the current scheme is compared with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    legacy: Option<String>,
}

type Evidence = HashMap<PathBuf, (Stamp, Fingerprint)>;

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
}

struct Inner {
    file: PathBuf,
    /// Loaded from [`EVIDENCE_FILE`] on first use.
    evidence: Mutex<Option<Evidence>>,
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
    pub(crate) fn new(state_dir: &Path, events: Sender<Event>) -> Self {
        Self {
            inner: Arc::new(Inner {
                file: state_dir.join(EVIDENCE_FILE),
                evidence: Mutex::new(None),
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
        if let Some(known) = inner.known(path, stamp) {
            return Audio::Known(known);
        }
        let mut reads = lock(&inner.reads);
        let mut asked = false;
        let mut may_wait = true;
        loop {
            if let Some(known) = inner.known(path, stamp) {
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
                if inner.closed.load(Ordering::Acquire) {
                    return Audio::Unchecked(Why::Reading);
                }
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
            if let Some(known) = self.inner.known(path, stamp) {
                return Ok(known);
            }
        }
        self.read_now(path)
    }

    /// Reads the fingerprint of the audio at `path` now, on this thread,
    /// and keeps it as evidence when the file did not change meanwhile.
    pub(crate) fn read_now(&self, path: &Path) -> Result<Fingerprint, SidecarError> {
        let before = look(path);
        let begun = SystemTime::now();
        let fingerprint = wreckordbox_sidecar::fingerprint_file(path)?;
        if let (Look::File(before), Look::File(after)) = (before, look(path)) {
            if before == after && settled(after, begun) {
                self.inner.learn(path, after, &fingerprint);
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
    /// The fingerprint kept for `path` while it has this stamp.
    fn known(&self, path: &Path, stamp: Stamp) -> Option<Fingerprint> {
        if stamp.modified.0 == i64::MIN {
            return None;
        }
        let mut evidence = lock(&self.evidence);
        let evidence = evidence.get_or_insert_with(|| load(&self.file));
        evidence
            .get(path)
            .filter(|(then, _)| *then == stamp)
            .map(|(_, fingerprint)| fingerprint.clone())
    }

    /// Keeps what a read found, in memory and in the evidence file.
    fn learn(&self, path: &Path, stamp: Stamp, fingerprint: &Fingerprint) {
        if stamp.modified.0 == i64::MIN {
            return;
        }
        let mut evidence = lock(&self.evidence);
        let evidence = evidence.get_or_insert_with(|| load(&self.file));
        if evidence
            .get(path)
            .is_some_and(|(then, kept)| *then == stamp && same_read(kept, fingerprint))
        {
            return;
        }
        evidence.insert(path.to_path_buf(), (stamp, fingerprint.clone()));
        // Best effort: evidence not kept costs one more read, later.
        let line = serde_json::to_string(&Line {
            path: path.to_path_buf(),
            stamp,
            fingerprint: fingerprint.as_str().to_owned(),
            legacy: fingerprint.observed_legacy().map(str::to_owned),
        });
        if let Ok(mut line) = line {
            line.push('\n');
            if let Some(dir) = self.file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // One write of one whole line, so two services appending to the
            // same file do not mix theirs.
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.file)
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
        // Read by this process already, as a writer's fingerprint: no read.
        let read = match wreckordbox_sidecar::known_fingerprint(&job.path) {
            Some(known) => Ok(Some(known)),
            None => wreckordbox_sidecar::fingerprint_file_until(&job.path, &stop),
        };
        match read {
            Ok(Some(fingerprint)) => {
                if look(&job.path) != Look::File(before) {
                    return (None, None);
                }
                if settled(before, begun_at) {
                    self.learn(&job.path, before, &fingerprint);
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

/// The evidence file as a map; a line that cannot be read is skipped. A
/// file grown to much more than it holds is written again without the
/// lines that no longer count.
fn load(file: &Path) -> Evidence {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Evidence::new();
    };
    let mut evidence = Evidence::new();
    let mut lines = 0_usize;
    for line in text.lines() {
        lines += 1;
        if let Ok(line) = serde_json::from_str::<Line>(line) {
            evidence.insert(
                line.path,
                (
                    line.stamp,
                    Fingerprint::from_observed(line.fingerprint, line.legacy),
                ),
            );
        }
    }
    if lines > evidence.len() * 2 + 64 {
        let mut whole = String::new();
        for (path, (stamp, fingerprint)) in &evidence {
            if let Ok(line) = serde_json::to_string(&Line {
                path: path.clone(),
                stamp: *stamp,
                fingerprint: fingerprint.as_str().to_owned(),
                legacy: fingerprint.observed_legacy().map(str::to_owned),
            }) {
                whole.push_str(&line);
                whole.push('\n');
            }
        }
        let fresh = file.with_extension("jsonl.new");
        if std::fs::write(&fresh, whole).is_ok() {
            let _ = std::fs::rename(&fresh, file);
        }
    }
    evidence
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
        (AudioCheck::new(&dir.join("state"), events), heard)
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

        // A later service: the evidence file answers.
        let (later, _heard) = checks(dir.path());
        assert_eq!(
            later.judge("1", &path, patience),
            Audio::Known(read.clone())
        );

        // The audio really changes: other size, so the evidence is not used.
        std::fs::write(&path, b"some other audio, longer").unwrap();
        let Audio::Known(changed) = later.judge("1", &path, patience) else {
            panic!("the changed file is read");
        };
        assert_ne!(changed, read);
        // Written a moment ago: not kept, for the file could be written
        // again within the same tick of its clock.
        assert!(
            !std::fs::read_to_string(dir.path().join("state").join(EVIDENCE_FILE))
                .unwrap()
                .contains(changed.as_str())
        );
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
                "{{\"path\":\"/music/a.wav\",\"size\":{n},\"modified\":[1,2],\"fingerprint\":\"a2:{n}\"}}\n"
            )
        };
        let text: String = (0..200).map(line).collect::<String>() + "not json\n";
        std::fs::write(&file, text).unwrap();
        let evidence = load(&file);
        assert_eq!(evidence.len(), 1);
        assert_eq!(
            evidence[Path::new("/music/a.wav")].1.as_str(),
            "a2:199",
            "the last line for a path counts"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 1);
    }
}
