//! Questions to a disk that may never answer (wbx-u4v).
//!
//! A `stat`, a `statvfs` or a directory read on a mount that has stopped
//! answering (a cloud or network mount with the machine offline, a failing
//! Stick) cannot be interrupted, only left behind: the thread that asked is
//! parked in the kernel until the mount answers, which may be never. So the
//! question must not be put from a thread the app needs: an async runtime
//! worker, the main thread, a thread something joins when the window closes.
//!
//! A [`Lookout`] puts each question on a thread of its own and gives the
//! asker the answer if it comes within a budget, and `None` ("not
//! answering") if it does not. It bounds what a dead mount can hold:
//!
//! - **One question a key at a time.** The key is the mount the question is
//!   about ([`mount_of`]). While a question on a key is out, another on the
//!   same key waits for it to come back, for no longer than its own budget.
//! - **Not answering is said at once.** Once the question out on a key has
//!   been out longer than an asker's budget, that asker is told `None`
//!   without waiting and without a thread: a mount that never answers costs
//!   one wait, then nothing.
//! - **A ceiling on threads.** At most `cap` questions are out at once,
//!   over all keys; past it every asker is told `None`.
//!
//! Whoever asks decides what `None` means, and it must be the safe answer:
//! a volume whose kind was not answered for is never treated as ordinary.

pub mod helper;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

type Job = Box<dyn FnOnce() + Send>;

/// Idle threads kept for the next question. A question that is answered
/// takes microseconds, so one thread serves a whole stream of them; a
/// second covers two mounts asked about together.
const KEPT_IDLE: usize = 2;

#[derive(Default)]
struct State {
    /// The keys with a question out, and when it went out.
    out: BTreeMap<String, Instant>,
    /// Threads with nothing to do.
    idle: Vec<mpsc::Sender<Job>>,
}

struct Shared {
    name: &'static str,
    cap: usize,
    state: Mutex<State>,
    /// A key came back.
    freed: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// See the module.
pub struct Lookout {
    shared: Arc<Shared>,
}

impl Lookout {
    /// `name` is the name of its threads (what `ps -L` shows, 15 bytes at
    /// most on Linux); `cap` is the most questions out at once.
    #[must_use]
    pub fn new(name: &'static str, cap: usize) -> Self {
        Self {
            shared: Arc::new(Shared {
                name,
                cap,
                state: Mutex::default(),
                freed: Condvar::new(),
            }),
        }
    }

    /// Puts `look` to the disk under `key` and waits for its answer for at
    /// most `budget`. `None` when the disk did not answer in time, when an
    /// earlier question on `key` is still out, or when `cap` questions are
    /// out already. `look` may be left running for as long as the disk
    /// takes; nothing waits on it then.
    pub fn ask<T, F>(&self, key: &str, budget: Duration, look: F) -> Option<T>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let deadline = Instant::now() + budget;
        let mut state = self.shared.state();
        // One question a key: wait for the one out, as long as it is young.
        while let Some(began) = state.out.get(key) {
            let now = Instant::now();
            if began.elapsed() >= budget || now >= deadline {
                return None;
            }
            state = self
                .shared
                .freed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if state.out.len() >= self.shared.cap {
            return None;
        }
        let (answer, heard) = mpsc::sync_channel::<T>(1);
        let shared = Arc::clone(&self.shared);
        let owned_key = key.to_owned();
        let mut job: Job = Box::new(move || {
            // A panic in `look` must still give the key back.
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(look));
            shared.state().out.remove(&owned_key);
            shared.freed.notify_all();
            if let Ok(found) = found {
                // Nobody may be listening any more.
                let _ = answer.send(found);
            }
        });
        state.out.insert(key.to_owned(), Instant::now());
        // An idle thread whose channel is closed has gone: try the next.
        loop {
            let Some(idle) = state.idle.pop() else { break };
            match idle.send(job) {
                Ok(()) => {
                    drop(state);
                    return heard
                        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        .ok();
                }
                Err(mpsc::SendError(back)) => job = back,
            }
        }
        if !Self::spawn(&self.shared, job) {
            // Without a thread nothing is ever known.
            state.out.remove(key);
            self.shared.freed.notify_all();
            return None;
        }
        drop(state);
        heard
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
    }

    fn spawn(shared: &Arc<Shared>, first: Job) -> bool {
        let (jobs, queue) = mpsc::channel::<Job>();
        // The thread holds the lookout weakly, so dropping the lookout ends
        // its idle threads.
        let weak = Arc::downgrade(shared);
        std::thread::Builder::new()
            .name(shared.name.to_owned())
            .spawn(move || {
                first();
                loop {
                    {
                        let Some(shared) = weak.upgrade() else { return };
                        let mut state = shared.state();
                        if state.idle.len() >= KEPT_IDLE {
                            return;
                        }
                        state.idle.push(jobs.clone());
                    }
                    // Waits for the next question, looking now and then
                    // whether the lookout is still there.
                    let job = loop {
                        match queue.recv_timeout(Duration::from_secs(5)) {
                            Ok(job) => break job,
                            Err(_) if weak.strong_count() == 0 => return,
                            Err(_) => {}
                        }
                    };
                    job();
                }
            })
            .is_ok()
    }

    /// The keys with a question out, and for how long: what is not
    /// answering, for a log or a status line.
    #[must_use]
    pub fn out(&self) -> Vec<(String, Duration)> {
        self.shared
            .state()
            .out
            .iter()
            .map(|(key, began)| (key.clone(), began.elapsed()))
            .collect()
    }
}

/// The mount `path` sits under, by its spelling alone (no question is put
/// to any disk): the key to ask a [`Lookout`] under.
///
/// On Linux, the longest mount point in the mount table that is a prefix of
/// `path`. Elsewhere, a volume under `/Volumes`, or `/`. A symbolic link on
/// the way may lead to another mount; the key only decides which questions
/// wait for each other, never what the answer is.
#[must_use]
pub fn mount_of(path: &Path) -> String {
    #[cfg(target_os = "linux")]
    if let Ok(table) = std::fs::read_to_string("/proc/self/mountinfo") {
        return mount_in(&table, path);
    }
    let mut parts = path.components();
    match (parts.next(), parts.next(), parts.next()) {
        (Some(_), Some(volumes), Some(name)) if volumes.as_os_str() == "Volumes" => {
            format!("/Volumes/{}", name.as_os_str().to_string_lossy())
        }
        _ => "/".to_owned(),
    }
}

/// [`mount_of`] in a mount table of `/proc/self/mountinfo`'s shape.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mount_in(table: &str, path: &Path) -> String {
    let mut best = String::from("/");
    for line in table.lines() {
        let Some(point) = line.split(' ').nth(4) else {
            continue;
        };
        let point = unescape(point);
        if point.len() > best.len() && path.starts_with(&point) {
            best = point;
        }
    }
    best
}

/// The mount table's octal escapes (`\040` for a space).
fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'\\' && at + 3 < bytes.len() {
            if let Some(code) = std::str::from_utf8(&bytes[at + 1..at + 4])
                .ok()
                .and_then(|digits| u8::from_str_radix(digits, 8).ok())
            {
                out.push(code);
                at += 4;
                continue;
            }
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A mount that answers only when the test lets it: `look()` parks until
    /// the gate is opened, and counts the looks that began.
    struct DeadMount {
        began: Arc<AtomicUsize>,
        gate: Arc<(Mutex<bool>, Condvar)>,
    }

    impl DeadMount {
        fn new() -> Self {
            Self {
                began: Arc::default(),
                gate: Arc::default(),
            }
        }

        fn look(&self) -> impl FnOnce() -> u32 + Send + 'static {
            let began = Arc::clone(&self.began);
            let gate = Arc::clone(&self.gate);
            move || {
                began.fetch_add(1, Ordering::SeqCst);
                let mut open = gate.0.lock().unwrap();
                while !*open {
                    open = gate.1.wait(open).unwrap();
                }
                7
            }
        }

        fn answer(&self) {
            *self.gate.0.lock().unwrap() = true;
            self.gate.1.notify_all();
        }

        fn began(&self) -> usize {
            self.began.load(Ordering::SeqCst)
        }
    }

    fn idle(lookout: &Lookout) {
        let until = Instant::now() + Duration::from_secs(10);
        while !lookout.out().is_empty() {
            assert!(Instant::now() < until, "the question never came back");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_disk_that_answers_is_answered_for() {
        let lookout = Lookout::new("test-lookout", 4);
        for n in 0..50_u32 {
            assert_eq!(
                lookout.ask("/", Duration::from_secs(30), move || n * 2),
                Some(n * 2)
            );
        }
        idle(&lookout);
    }

    #[test]
    fn a_mount_that_never_answers_costs_one_wait_and_one_thread_however_much_is_asked() {
        let lookout = Lookout::new("test-lookout", 4);
        let mount = DeadMount::new();
        let budget = Duration::from_millis(200);

        let asked = Instant::now();
        assert_eq!(lookout.ask("/mnt/dead", budget, mount.look()), None);
        assert!(
            asked.elapsed() >= budget,
            "the first asker waits its budget"
        );
        assert!(asked.elapsed() < budget * 10);

        // Everyone after is told at once, and nothing more is put to the mount.
        let asked = Instant::now();
        for _ in 0..300 {
            assert_eq!(lookout.ask("/mnt/dead", budget, mount.look()), None);
        }
        assert!(
            asked.elapsed() < budget / 2,
            "300 askers took {:?}",
            asked.elapsed()
        );
        assert_eq!(mount.began(), 1);
        assert_eq!(lookout.out().len(), 1);

        // Another mount is still answered for, at once.
        let asked = Instant::now();
        assert_eq!(lookout.ask("/", budget, || 1), Some(1));
        assert!(asked.elapsed() < budget / 2);

        // When the mount answers, it can be asked again.
        mount.answer();
        idle(&lookout);
        assert_eq!(
            lookout.ask("/mnt/dead", Duration::from_secs(30), || 3),
            Some(3)
        );
        assert_eq!(mount.began(), 1);
    }

    #[test]
    fn a_question_behind_a_young_one_on_the_same_mount_waits_for_it_not_beside_it() {
        let lookout = Arc::new(Lookout::new("test-lookout", 4));
        let mount = DeadMount::new();
        let first = {
            let lookout = Arc::clone(&lookout);
            let look = mount.look();
            std::thread::spawn(move || lookout.ask("/mnt/slow", Duration::from_secs(30), look))
        };
        while mount.began() == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        let second = {
            let lookout = Arc::clone(&lookout);
            std::thread::spawn(move || lookout.ask("/mnt/slow", Duration::from_secs(30), || 9))
        };
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(lookout.out().len(), 1, "one question a mount");
        mount.answer();
        assert_eq!(first.join().unwrap(), Some(7));
        assert_eq!(second.join().unwrap(), Some(9));
    }

    #[test]
    fn no_more_questions_are_out_at_once_than_the_ceiling() {
        let lookout = Lookout::new("test-lookout", 2);
        let mounts = [DeadMount::new(), DeadMount::new(), DeadMount::new()];
        let budget = Duration::from_millis(50);
        assert_eq!(lookout.ask("/a", budget, mounts[0].look()), None);
        assert_eq!(lookout.ask("/b", budget, mounts[1].look()), None);
        let asked = Instant::now();
        assert_eq!(
            lookout.ask("/c", Duration::from_secs(30), mounts[2].look()),
            None
        );
        assert!(
            asked.elapsed() < Duration::from_secs(5),
            "refused at once at the ceiling"
        );
        assert_eq!(mounts[2].began(), 0);
        for mount in &mounts {
            mount.answer();
        }
        idle(&lookout);
    }

    #[test]
    fn a_look_that_panics_gives_its_mount_back() {
        let lookout = Lookout::new("test-lookout", 2);
        let answer: Option<u32> =
            lookout.ask("/", Duration::from_secs(30), || panic!("as a look might"));
        assert_eq!(answer, None);
        idle(&lookout);
        assert_eq!(lookout.ask("/", Duration::from_secs(30), || 5), Some(5));
    }

    #[test]
    fn the_key_is_the_longest_mount_point_the_path_is_under() {
        let table = "\
22 1 0:21 / / rw - ext4 /dev/root rw\n\
30 22 0:40 / /home/dj/GoogleDrive rw - fuse.rclone gdrive: rw\n\
31 22 8:17 / /run/media/dj/GIG\\040STICK rw - exfat /dev/sdb1 rw\n";
        assert_eq!(
            mount_in(table, Path::new("/home/dj/GoogleDrive/DJ/a.mp3")),
            "/home/dj/GoogleDrive"
        );
        assert_eq!(
            mount_in(table, Path::new("/home/dj/GoogleDriveX/a.mp3")),
            "/"
        );
        assert_eq!(
            mount_in(table, Path::new("/run/media/dj/GIG STICK/PIONEER")),
            "/run/media/dj/GIG STICK"
        );
        assert_eq!(mount_in(table, Path::new("/home/dj/Music/a.mp3")), "/");
    }
}
