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
mod mounts;

pub use mounts::{Mount, Mounts};

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

type Job = Box<dyn FnOnce() + Send>;

/// Idle threads kept for the next question. A question that is answered
/// takes microseconds, so one thread serves a whole stream of them; a
/// second covers two mounts asked about together.
const KEPT_IDLE: usize = 2;

/// One question that is out.
struct Out {
    began: Instant,
    /// An asker was told "not answering" while this was out.
    given_up: bool,
}

#[derive(Default)]
struct State {
    /// The keys with a question out, and when it went out.
    out: BTreeMap<String, Out>,
    /// Threads with nothing to do.
    idle: Vec<mpsc::Sender<Job>>,
}

struct Shared {
    name: &'static str,
    cap: usize,
    state: Mutex<State>,
    /// A key came back.
    freed: Condvar,
    /// See [`Lookout::late_answers`].
    late: AtomicU64,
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
                late: AtomicU64::new(0),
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
        while let Some(out) = state.out.get_mut(key) {
            let now = Instant::now();
            if out.began.elapsed() >= budget || now >= deadline {
                // Whoever asked is told "not answering" about a question
                // that may yet be answered: that answer will be a late one.
                out.given_up = true;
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
            let was = shared.state().out.remove(&owned_key);
            if was.is_some_and(|out| out.given_up) {
                shared.late.fetch_add(1, Ordering::SeqCst);
            }
            shared.freed.notify_all();
            if let Ok(found) = found {
                // Nobody may be listening any more.
                let _ = answer.send(found);
            }
        });
        state.out.insert(
            key.to_owned(),
            Out {
                began: Instant::now(),
                given_up: false,
            },
        );
        // An idle thread whose channel is closed has gone: try the next.
        loop {
            let Some(idle) = state.idle.pop() else { break };
            match idle.send(job) {
                Ok(()) => {
                    drop(state);
                    return self.heard(key, &heard, deadline);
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
        self.heard(key, &heard, deadline)
    }

    /// The answer, if it comes by `deadline`. When it does not, the asker
    /// is about to be told "not answering", and the question is marked so
    /// that its answer, whenever it comes, is counted as a late one.
    fn heard<T>(&self, key: &str, heard: &mpsc::Receiver<T>, deadline: Instant) -> Option<T> {
        match heard.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(answer) => Some(answer),
            // The look panicked: there is no answer to come.
            Err(mpsc::RecvTimeoutError::Disconnected) => None,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let mut state = self.shared.state();
                if let Ok(answer) = heard.try_recv() {
                    return Some(answer);
                }
                match state.out.get_mut(key) {
                    Some(out) => out.given_up = true,
                    // It came back in this very moment, too late for this
                    // asker. (If another question has taken the key since,
                    // that one is marked instead: one count too many at
                    // worst, never one too few.)
                    None => {
                        self.shared.late.fetch_add(1, Ordering::SeqCst);
                    }
                }
                None
            }
        }
    }

    /// How many questions have been answered after an asker had been told
    /// "not answering" about them: whoever acted on that (left a disk out
    /// of a list) should look again when this moves. Counted whatever made
    /// the asker give up: its own look running long, or the time it spent
    /// behind an earlier question on the same key.
    #[must_use]
    pub fn late_answers(&self) -> u64 {
        self.shared.late.load(Ordering::SeqCst)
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
            .map(|(key, out)| (key.clone(), out.began.elapsed()))
            .collect()
    }
}

/// The mount `path` is on: the key to ask a [`Lookout`] under. See
/// [`Mounts::key`]; this reads the mount table for the one path.
#[must_use]
pub fn mount_of(path: &Path) -> String {
    Mounts::read().key(path)
}

/// Asks `look` about each of `paths`, the paths of one mount (`keys`, one
/// for each path, from [`Mounts::key`]) as one question under that mount's
/// key, each mount for at most `budget`. `None` for a path not answered for
/// in time: a mount that does not answer leaves its own paths unanswered
/// and no other mount's.
///
/// A mount's paths are looked at in order, and what was answered before
/// the budget ran out is kept. Once nobody is waiting the rest is left
/// unlooked at. Mounts with a question already out are asked last, so a
/// silent one delays no mount that answers.
pub fn each<A, F>(
    lookout: &Lookout,
    keys: &[String],
    paths: Vec<String>,
    budget: Duration,
    look: &Arc<F>,
) -> Vec<Option<A>>
where
    A: Send + 'static,
    F: Fn(&str) -> A + Send + Sync + 'static + ?Sized,
{
    let mut known: Vec<Option<A>> = paths.iter().map(|_| None).collect();
    let mut groups: BTreeMap<&str, Vec<(usize, String)>> = BTreeMap::new();
    for (index, path) in paths.into_iter().enumerate() {
        let key = keys.get(index).map_or("/", String::as_str);
        groups.entry(key).or_default().push((index, path));
    }
    let out: Vec<String> = lookout.out().into_iter().map(|(key, _)| key).collect();
    let mut order: Vec<_> = groups.into_iter().collect();
    order.sort_by_key(|(key, _)| out.iter().any(|silent| silent == key));
    for (key, group) in order {
        let (answers, heard) = mpsc::channel();
        let look = Arc::clone(look);
        let deadline = Instant::now() + budget;
        // Whether it finished is told by what came down the channel.
        let _ = lookout.ask(key, budget, move || {
            for (index, path) in group {
                let answer = look(&path);
                if answers.send((index, answer)).is_err() || Instant::now() >= deadline {
                    break;
                }
            }
        });
        for (index, answer) in heard.try_iter() {
            if let Some(slot) = known.get_mut(index) {
                *slot = Some(answer);
            }
        }
    }
    known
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

    /// The review's timeline: a second asker waits behind the first on a
    /// card reader that is waking, is told "not answering" at its own
    /// deadline while its own look is still short of the budget, and the
    /// look then completes. That is a late answer.
    #[test]
    fn an_answer_that_comes_after_its_asker_gave_up_is_counted_however_the_time_went() {
        let lookout = Arc::new(Lookout::new("test-lookout", 4));
        let budget = Duration::from_millis(400);
        let first = {
            let lookout = Arc::clone(&lookout);
            std::thread::spawn(move || {
                lookout.ask("/stick", budget, || {
                    std::thread::sleep(Duration::from_millis(250));
                    1
                })
            })
        };
        std::thread::sleep(Duration::from_millis(100));
        // Waits 150 ms behind the first, then looks for 350 ms: 500 ms
        // after it asked, with a 400 ms budget, and its own look within it.
        let second = lookout.ask("/stick", budget, || {
            std::thread::sleep(Duration::from_millis(350));
            2
        });
        assert_eq!(first.join().unwrap(), Some(1));
        assert_eq!(second, None);
        assert_eq!(lookout.late_answers(), 0, "not answered yet");
        idle(&lookout);
        assert_eq!(lookout.late_answers(), 1);

        // An answer in time is not a late one.
        assert_eq!(lookout.ask("/stick", budget, || 3), Some(3));
        idle(&lookout);
        assert_eq!(lookout.late_answers(), 1);
    }

    /// An asker turned away at once, because the question out is older
    /// than its budget, has given up on that question too.
    #[test]
    fn an_answer_after_an_asker_was_turned_away_at_once_is_a_late_one() {
        let lookout = Lookout::new("test-lookout", 4);
        let mount = DeadMount::new();
        let budget = Duration::from_millis(50);
        assert_eq!(lookout.ask("/mnt/dead", budget, mount.look()), None);
        mount.answer();
        idle(&lookout);
        assert_eq!(lookout.late_answers(), 1);
    }

    fn looks() -> Arc<dyn Fn(&str) -> bool + Send + Sync> {
        Arc::new(|path: &str| path.ends_with("gone.mp3"))
    }

    #[test]
    fn each_mounts_paths_are_asked_under_its_own_key_and_a_dead_mount_keeps_only_its_own() {
        let lookout = Lookout::new("test-lookout", 4);
        let (answer, held) = mpsc::channel::<()>();
        let held = Mutex::new(held);
        let look: Arc<dyn Fn(&str) -> bool + Send + Sync> = Arc::new(move |path: &str| {
            if path.starts_with("/drive/") {
                let _ = held.lock().unwrap().recv();
            }
            path.ends_with("gone.mp3")
        });
        let paths = || {
            [
                "/drive/a.mp3",
                "/music/b.mp3",
                "/drive/c.mp3",
                "/music/gone.mp3",
                "/stick/d.mp3",
            ]
            .map(str::to_owned)
            .to_vec()
        };
        let keys = ["/drive", "/", "/drive", "/", "/stick"].map(str::to_owned);
        let budget = Duration::from_millis(100);

        let asked = Instant::now();
        let known = each(&lookout, &keys, paths(), budget, &look);
        assert_eq!(known, [None, Some(false), None, Some(true), Some(false)]);
        assert!(
            asked.elapsed() < budget * 5,
            "it took {:?}",
            asked.elapsed()
        );

        // The dead mount is known to be out: nothing waits for it now.
        std::thread::sleep(budget);
        let asked = Instant::now();
        for _ in 0..100 {
            let known = each(&lookout, &keys, paths(), budget, &look);
            assert_eq!(known, [None, Some(false), None, Some(true), Some(false)]);
        }
        assert!(
            asked.elapsed() < budget,
            "100 rounds took {:?}",
            asked.elapsed()
        );
        assert_eq!(lookout.out().len(), 1);

        // It answers: its first path was looked at, the rest of that
        // question is left (nobody waits for it), and all are asked again.
        drop(answer);
        idle(&lookout);
        let known = each(&lookout, &keys, paths(), Duration::from_secs(30), &look);
        assert_eq!(
            known,
            [
                Some(false),
                Some(false),
                Some(false),
                Some(true),
                Some(false)
            ]
        );
    }

    #[test]
    fn what_a_slow_mount_answered_within_the_budget_is_kept() {
        let lookout = Lookout::new("test-lookout", 4);
        let look: Arc<dyn Fn(&str) -> bool + Send + Sync> = Arc::new(|path: &str| {
            std::thread::sleep(Duration::from_millis(40));
            path.ends_with("gone.mp3")
        });
        let paths: Vec<String> = (0..50).map(|n| format!("/slow/{n}.mp3")).collect();
        let keys = vec!["/slow".to_owned(); 50];
        let known = each(&lookout, &keys, paths, Duration::from_millis(200), &look);
        let answered = known.iter().filter(|answer| answer.is_some()).count();
        assert!((1..50).contains(&answered), "{answered} answered");
        assert!(known.iter().skip(answered).all(Option::is_none), "in order");
        idle(&lookout);
        assert_eq!(
            each(
                &lookout,
                &[],
                Vec::new(),
                Duration::from_millis(1),
                &looks()
            ),
            []
        );
    }
}
