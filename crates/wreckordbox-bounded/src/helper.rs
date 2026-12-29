//! The questions asked most of a mount, put from a process of their own.
//!
//! A [`Lookout`](crate::Lookout) keeps a mount that does not answer down to
//! one thread, but that thread is still the app's: the kernel will not
//! release a thread whose request the mount has taken until the mount
//! replies, not for a kill and not for the process exiting. A window closed
//! with such a thread left behind stayed as a husk (a zombie holding its
//! memory and its sockets) for as long as the mount stayed silent.
//!
//! So the questions that reach a mount in ordinary use ("is this file
//! there", "when was it created", "how big is this mount") are asked by a
//! helper: the app's own
//! program started again with [`ENV`] set, which does nothing but answer
//! them over a pipe. The app's thread waits on the pipe, which a kill or
//! an exit does release; a mount that never answers holds one small helper
//! and nothing of the app. The helper ends when the app's end of the pipe
//! closes, or when the mount lets it go after that.
//!
//! Off unless the program opts in ([`enable`], after [`serve_if_asked`] at
//! the very top of its `main`): the CLI, the tests and every other program
//! ask in-process, as before. A question no helper took (none could be
//! started, or every one is held by a mount) is also asked in-process,
//! never worse than before; an answer a helper gave is never asked again.
//!
//! A helper starts in the root folder and closes whatever was handed down
//! to it besides its three standard streams, so it keeps no folder busy
//! and holds none of the app's files, sockets or devices open.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Set to `1` in a helper's environment.
pub const ENV: &str = "WRECKORDBOX_MOUNT_HELPER";

/// What a helper says first, so anything its program printed before is
/// not taken for an answer.
const READY: &str = "wreckordbox mount helper ready";

/// The most helpers alive at once: one that answers serves everyone in
/// turn, so more exist only while mounts are holding the others.
const MOST: usize = 4;

/// What a mount says of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub total: u64,
    pub available: u64,
    /// The device number of the mount's root, when it could be read.
    pub dev: Option<u64>,
}

struct Helper {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Helper {
    fn start(program: &Path, args: &[OsString]) -> Option<Self> {
        let mut child = Command::new(program)
            .args(args)
            .env(ENV, "1")
            // Not the app's folder, which may be on a disk to eject.
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return None;
        };
        let mut helper = Self {
            child,
            to,
            from: BufReader::new(from),
        };
        // Whatever the program printed on its way to `serve_if_asked`.
        loop {
            match helper.line() {
                // At the end of a line: a test program has written the
                // test's name on it first.
                Some(line) if line.ends_with(READY) => return Some(helper),
                Some(_) => {}
                None => {
                    helper.end();
                    return None;
                }
            }
        }
    }

    fn line(&mut self) -> Option<String> {
        let mut line = String::new();
        match self.from.read_line(&mut line) {
            Ok(read) if read > 0 => Some(line.trim_end_matches('\n').to_owned()),
            _ => None,
        }
    }

    fn ask(&mut self, question: &str) -> Option<String> {
        self.to.write_all(question.as_bytes()).ok()?;
        self.to.write_all(b"\n").ok()?;
        self.to.flush().ok()?;
        self.line()
    }

    fn end(mut self) {
        let _ = self.child.kill();
        // Reaped if it has gone; one held by a mount goes when that does.
        let _ = self.child.try_wait();
    }
}

#[derive(Default)]
struct Pool {
    program: Option<(PathBuf, Vec<OsString>)>,
    idle: Vec<Helper>,
    alive: usize,
}

static POOL: Mutex<Pool> = Mutex::new(Pool {
    program: None,
    idle: Vec::new(),
    alive: 0,
});

fn pool() -> MutexGuard<'static, Pool> {
    POOL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on the questions here are put by helpers: `program` started
/// with `args` (and [`ENV`] set), which must reach [`serve_if_asked`]
/// before it does anything else.
///
/// One helper is started straight away, on a thread of its own so the
/// caller does not wait for it: started this early (first thing in the
/// program's life) it inherits nothing the program opens later, and it is
/// the one a mount that stops answering will hold.
pub fn enable(program: PathBuf, args: Vec<OsString>) {
    {
        let mut pool = pool();
        pool.program = Some((program.clone(), args.clone()));
        pool.alive += 1;
    }
    let started = std::thread::Builder::new()
        .name("mount-helper".into())
        .spawn(move || {
            let helper = Helper::start(&program, &args);
            let mut pool = self::pool();
            match helper {
                Some(helper) => pool.idle.push(helper),
                None => pool.alive -= 1,
            }
        });
    if started.is_err() {
        pool().alive -= 1;
    }
}

/// How many helpers are alive (answering, idle, or held by a mount).
#[must_use]
pub fn alive() -> usize {
    pool().alive
}

/// Puts `question` to a helper; `None` when helpers are off, none could be
/// started, or [`MOST`] are already held.
fn remote(question: &str) -> Option<String> {
    let mut helper = {
        let mut pool = pool();
        let (program, args) = pool.program.clone()?;
        match pool.idle.pop() {
            Some(helper) => helper,
            None if pool.alive >= MOST => return None,
            None => {
                pool.alive += 1;
                drop(pool);
                let Some(helper) = Helper::start(&program, &args) else {
                    self::pool().alive -= 1;
                    return None;
                };
                helper
            }
        }
    };
    // Here this thread may wait for as long as the mount takes: on a pipe,
    // which an exit releases, not in the mount.
    let Some(answer) = helper.ask(question) else {
        pool().alive -= 1;
        helper.end();
        return None;
    };
    pool().idle.push(helper);
    Some(answer)
}

/// What a helper said to `question`; `None` when no helper took it.
fn asked(kind: char, path: &Path) -> Option<String> {
    remote(&format!("{kind}{}", escape(path.to_str()?)))
}

/// Whether something is at `path` (`Path::exists`).
///
/// Asked in-process only when no helper took the question. What a helper
/// answered stands: `0` is "nothing there", and anything else is not that
/// (a file is never called gone on an answer that did not say so).
#[must_use]
pub fn exists(path: &Path) -> bool {
    match asked('E', path) {
        Some(answer) => answer != "0",
        // perf-ok: the same one `stat` the helper would have made.
        None => path.exists(),
    }
}

/// Seconds since the Unix epoch at which the file at `path` was created;
/// `None` when there is no such file or its file system keeps no creation
/// time. Asked in-process only when no helper took the question.
#[must_use]
pub fn created(path: &Path) -> Option<i64> {
    match asked('C', path) {
        Some(answer) => answer.parse().ok(),
        None => created_here(path),
    }
}

fn created_here(path: &Path) -> Option<i64> {
    // perf-ok: this is the look itself, in a helper or a bounded lookout.
    let created = std::fs::metadata(path).ok()?.created().ok()?;
    Some(match created.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_secs()).map_or(i64::MIN, |secs| -secs),
    })
}

/// The size in bytes of the file at `path` and when it was last modified,
/// in nanoseconds since the Unix epoch; `None` when there is no such file.
/// Asked in-process only when no helper took the question.
#[must_use]
pub fn stamp(path: &Path) -> Option<(u64, i64)> {
    match asked('M', path) {
        Some(answer) => parse_stamp(&answer),
        None => stamp_here(path),
    }
}

fn stamp_here(path: &Path) -> Option<(u64, i64)> {
    // perf-ok: this is the look itself, in a helper or a bounded lookout.
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let nanos = match modified.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |ns| -ns),
    };
    Some((meta.len(), nanos))
}

fn parse_stamp(answer: &str) -> Option<(u64, i64)> {
    let (size, modified) = answer.split_once(' ')?;
    Some((size.parse().ok()?, modified.parse().ok()?))
}

/// The size of the mount at `point` (`statvfs`), and its root's device.
#[cfg(target_os = "linux")]
#[must_use]
pub fn space(point: &Path) -> Option<Space> {
    match point
        .to_str()
        .and_then(|text| remote(&format!("S{}", escape(text))))
    {
        Some(answer) => parse_space(&answer),
        None => space_here(point),
    }
}

#[cfg(target_os = "linux")]
fn space_here(point: &Path) -> Option<Space> {
    use std::os::unix::fs::MetadataExt as _;
    let stat = rustix::fs::statvfs(point).ok()?;
    Some(Space {
        total: stat.f_bsize.saturating_mul(stat.f_blocks),
        available: stat.f_bsize.saturating_mul(stat.f_bavail),
        dev: std::fs::metadata(point).ok().map(|meta| meta.dev()),
    })
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_space(answer: &str) -> Option<Space> {
    let mut fields = answer.split(' ');
    let total = fields.next()?.parse().ok()?;
    let available = fields.next()?.parse().ok()?;
    let dev = fields.next().and_then(|dev| dev.parse().ok());
    Some(Space {
        total,
        available,
        dev,
    })
}

/// A path on one line: a backslash and a newline are written escaped.
fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n")
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// If this process was started as a helper ([`ENV`] is `1`): answers
/// questions until its standard input closes, then exits. Otherwise
/// returns at once. Call it first thing in `main`, before anything is
/// printed or opened.
pub fn serve_if_asked() {
    if std::env::var_os(ENV).is_some_and(|value| value == "1") {
        serve();
        std::process::exit(0);
    }
}

/// Closes every descriptor handed down to this process besides its three
/// standard streams: whatever the app had open without close-on-exec when
/// it started this helper (a device, a socket, a file of the Library).
/// Called first thing in a helper, before it has opened anything itself.
#[cfg(target_os = "linux")]
#[allow(
    unsafe_code,
    reason = "taking ownership of an inherited descriptor is the only way to close it"
)]
fn close_inherited() {
    use std::os::fd::{FromRawFd as _, OwnedFd, RawFd};
    let Ok(open) = std::fs::read_dir("/proc/self/fd") else {
        return;
    };
    let inherited: Vec<RawFd> = open
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|&fd| fd > 2)
        .collect();
    for fd in inherited {
        // The listing's own descriptor is in the list and gone by now.
        if std::fs::read_link(format!("/proc/self/fd/{fd}")).is_err() {
            continue;
        }
        // SAFETY: the descriptor is open (checked above), was inherited,
        // and nothing in this process, which has only just started and
        // runs this one thread, owns or uses it.
        drop(unsafe { OwnedFd::from_raw_fd(fd) });
    }
}

fn serve() {
    #[cfg(target_os = "linux")]
    close_inherited();
    let input = std::io::stdin();
    let mut output = std::io::stdout().lock();
    if writeln!(output, "{READY}")
        .and_then(|()| output.flush())
        .is_err()
    {
        return;
    }
    for line in input.lock().lines() {
        let Ok(line) = line else { return };
        let answer = answer(&line);
        if writeln!(output, "{answer}")
            .and_then(|()| output.flush())
            .is_err()
        {
            return;
        }
    }
}

/// One question answered, in-process: the only place a helper touches a
/// mount.
fn answer(question: &str) -> String {
    let (kind, rest) = question.split_at(question.len().min(1));
    let path = PathBuf::from(unescape(rest));
    match kind {
        // perf-ok: this is the look itself.
        "E" => if path.exists() { "1" } else { "0" }.to_owned(),
        "C" => created_here(&path).map_or_else(|| "-".to_owned(), |secs| secs.to_string()),
        "M" => {
            stamp_here(&path).map_or_else(|| "-".to_owned(), |(size, ns)| format!("{size} {ns}"))
        }
        #[cfg(target_os = "linux")]
        "S" => space_here(&path).map_or_else(
            || "-".to_owned(),
            |space| match space.dev {
                Some(dev) => format!("{} {} {dev}", space.total, space.available),
                None => format!("{} {}", space.total, space.available),
            },
        ),
        // A mount that never answers, for the tests.
        "H" if std::env::var_os("WRECKORDBOX_MOUNT_HELPER_TEST").is_some() => {
            std::thread::sleep(std::time::Duration::from_secs(45));
            "?".to_owned()
        }
        _ => "?".to_owned(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// Not a test of anything: the helper, when the test program is started
    /// as one (`--exact helper::tests::the_helper_itself`).
    #[test]
    fn the_helper_itself() {
        serve_if_asked();
    }

    #[test]
    fn paths_survive_the_line() {
        for path in [
            "/music/a b.mp3",
            "/odd/back\\slash",
            "/odd/new\nline",
            "/odd/both\\n",
        ] {
            assert_eq!(unescape(&escape(path)), path);
            assert!(!escape(path).contains('\n'));
        }
        assert_eq!(answer("X/what"), "?");
    }

    /// One test for everything that needs helpers on: the pool is the
    /// process's own, so it is switched on once.
    #[test]
    fn questions_are_answered_by_a_helper_and_a_mount_that_never_answers_holds_only_helpers() {
        let dir = tempfile::tempdir().unwrap();
        let there = dir.path().join("there.mp3");
        std::fs::write(&there, b"x").unwrap();
        let gone = dir.path().join("gone.mp3");

        // In-process while helpers are off.
        assert!(exists(&there) && !exists(&gone));
        assert_eq!(alive(), 0);

        std::env::set_var("WRECKORDBOX_MOUNT_HELPER_TEST", "1");
        enable(
            std::env::current_exe().unwrap(),
            [
                "--exact",
                "helper::tests::the_helper_itself",
                "--nocapture",
                "--test-threads=1",
            ]
            .into_iter()
            .map(OsString::from)
            .collect(),
        );
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while pool().idle.is_empty() {
            assert!(
                std::time::Instant::now() < until,
                "the first helper never started"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // What the helper itself said, not what a fallback made of it.
        let said = |kind: char, path: &Path| asked(kind, path);
        assert_eq!(said('E', &there).as_deref(), Some("1"));
        assert_eq!(said('E', &gone).as_deref(), Some("0"));
        assert_eq!(said('C', &gone).as_deref(), Some("-"));
        assert_eq!(
            said('C', &there).and_then(|secs| secs.parse::<i64>().ok()),
            created_here(&there),
            "the creation time, where this file system keeps one"
        );
        assert_eq!(created(&there), created_here(&there));
        assert_eq!(said('M', &gone).as_deref(), Some("-"));
        assert_eq!(stamp(&there), stamp_here(&there));
        assert_eq!(stamp(&there).map(|(size, _)| size), Some(1));
        assert_eq!(stamp(&gone), None);
        assert!(exists(&there));
        assert!(!exists(&gone));
        // An answer that does not say "nothing there" stands as it is: the
        // question is not put again in-process behind the helper's back.
        assert_eq!(remote("X/what").as_deref(), Some("?"));
        assert_eq!(alive(), 1, "one helper serves every question in turn");
        // It was started in the root folder and holds nothing handed down.
        #[cfg(target_os = "linux")]
        {
            let pid = pool().idle[0].child.id();
            assert_eq!(
                std::fs::read_link(format!("/proc/{pid}/cwd")).unwrap(),
                Path::new("/")
            );
            let open: Vec<String> = std::fs::read_dir(format!("/proc/{pid}/fd"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert!(
                open.iter().all(|fd| ["0", "1", "2"].contains(&fd.as_str())),
                "the helper holds {open:?}"
            );
        }
        #[cfg(target_os = "linux")]
        {
            let asked = space(dir.path()).unwrap();
            let here = space_here(dir.path()).unwrap();
            assert_eq!((asked.total, asked.dev), (here.total, here.dev));
            assert!(asked.total > 0 && asked.dev.is_some());
            assert_eq!(space(&gone), None);
        }
        assert_eq!(alive(), 1);

        // Mounts that never answer: each asker is left waiting on its
        // helper's pipe, and the next question goes to another helper.
        let taken = || {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !pool().idle.is_empty() {
                assert!(
                    std::time::Instant::now() < until,
                    "the helper never took the question"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        for held in 1..MOST {
            std::thread::spawn(|| remote("H/mnt/dead"));
            taken();
            assert_eq!(alive(), held);
            assert!(
                exists(&there) && !exists(&gone),
                "still answered with {held} held"
            );
            assert_eq!(alive(), held + 1);
        }
        // With every helper held, the question is answered in-process:
        // never worse than before.
        std::thread::spawn(|| remote("H/mnt/dead"));
        taken();
        assert_eq!(remote("E/"), None);
        assert!(exists(&there) && !exists(&gone));
        assert_eq!(alive(), MOST, "and no more helpers are started");
    }
}
