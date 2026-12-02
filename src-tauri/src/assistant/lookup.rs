//! Finding a program the Assistant pane starts or points at: the agent
//! (`claude`, `codex`, the DJ's own command), the terminal, and the
//! `wreckordbox-mcp` server.
//!
//! An app started from Finder or a desktop launcher does not inherit the
//! shell's `PATH`, so the lookup also tries the usual install folders and,
//! once per name and bounded, the DJ's login shell (`command -v`).

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long the login shell may take to answer `command -v`.
pub const SHELL_BUDGET: Duration = Duration::from_secs(3);

/// The usual install folders, beyond `PATH`, for a program installed by a
/// package manager or an installer that edits the shell's start-up files.
#[must_use]
pub fn usual_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"]
        .iter()
        .map(PathBuf::from)
        .collect();
    if let Some(home) = home {
        for relative in [
            ".local/bin",
            ".npm-global/bin",
            ".claude/local",
            ".bun/bin",
            ".cargo/bin",
        ] {
            dirs.push(home.join(relative));
        }
    }
    dirs
}

/// Whether `path` is a file someone may run.
#[must_use]
pub fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// A bare program name the shell lookup may be asked about: no path, no
/// space, nothing a shell would read as more than a word.
#[must_use]
pub fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// `name` found in `path_var`'s folders, then in `extra`: the first file
/// there that may be run. A name with a `/` is taken as the path itself.
#[must_use]
pub fn find_in(name: &str, path_var: Option<&OsString>, extra: &[PathBuf]) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.contains('/') {
        let path = PathBuf::from(name);
        return (path.is_absolute() && is_executable(&path)).then_some(path);
    }
    let from_path = path_var
        .map(|p| std::env::split_paths(p).collect::<Vec<_>>())
        .unwrap_or_default();
    from_path
        .iter()
        .chain(extra)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

/// The arguments that ask `shell` (a login, interactive shell) where `name`
/// is. The name rides as an argument, never inside the script.
#[must_use]
pub fn shell_lookup_args(shell: &Path, name: &str) -> Vec<OsString> {
    let fish = shell.file_name().is_some_and(|n| n == "fish");
    let mut args: Vec<OsString> = vec!["-l".into(), "-i".into(), "-c".into()];
    if fish {
        args.push("command -v -- $argv[1]".into());
    } else {
        args.push("command -v -- \"$1\"".into());
        // `$0` for the script.
        args.push("wreckordbox".into());
    }
    args.push(name.into());
    args
}

/// What a login shell printed for `command -v`: its last line that is an
/// absolute path to a file that may be run (start-up files may print more).
#[must_use]
pub fn path_from_shell_output(output: &str) -> Option<PathBuf> {
    output
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| line.starts_with('/'))
        .map(PathBuf::from)
        .find(|path| is_executable(path))
}

/// What the login shell answered, by name. An answer is kept until Check
/// again ([`ShellAnswers::forget_all`]), so the pane does not ask the shell
/// again for each terminal and each keystroke; a path kept is used only
/// while it can still be run.
#[derive(Debug, Default)]
pub struct ShellAnswers {
    known: HashMap<String, Option<PathBuf>>,
}

impl ShellAnswers {
    /// `name`'s answer, asking `ask` when there is none (or the path kept
    /// cannot be run any more).
    pub fn answer_for(
        &mut self,
        name: &str,
        ask: impl FnOnce(&str) -> Option<PathBuf>,
    ) -> Option<PathBuf> {
        match self.known.get(name) {
            Some(Some(path)) if is_executable(path) => return Some(path.clone()),
            Some(None) => return None,
            _ => {}
        }
        let found = ask(name);
        self.known.insert(name.to_owned(), found.clone());
        found
    }

    /// Forgets every answer: the next lookup asks the shell again.
    pub fn forget_all(&mut self) {
        self.known.clear();
    }
}

static ASKED: Mutex<Option<ShellAnswers>> = Mutex::new(None);

/// Asks the DJ's login shell where `name` is, within [`SHELL_BUDGET`],
/// once until [`forget_shell_answers`].
fn from_login_shell(name: &str) -> Option<PathBuf> {
    if !is_plain_name(name) {
        return None;
    }
    let mut asked = ASKED.lock().ok()?;
    asked
        .get_or_insert_with(ShellAnswers::default)
        .answer_for(name, |name| ask_shell(name, SHELL_BUDGET))
}

/// Check again: the login shell is asked afresh, so a program installed
/// since the pane first looked is found.
pub fn forget_shell_answers() {
    if let Ok(mut asked) = ASKED.lock() {
        if let Some(answers) = asked.as_mut() {
            answers.forget_all();
        }
    }
}

fn ask_shell(name: &str, budget: Duration) -> Option<PathBuf> {
    let shell = std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|s| s.is_absolute() && is_executable(s))
        .or_else(|| {
            ["/bin/zsh", "/bin/bash", "/bin/sh"]
                .iter()
                .map(PathBuf::from)
                .find(|s| is_executable(s))
        })?;
    let mut child = Command::new(&shell)
        .args(shell_lookup_args(&shell, name))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + budget;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                tracing::info!(program = name, "the login shell did not answer in time");
                return None;
            }
        }
    }
    // Read on a thread with what is left of the budget: a background job
    // the start-up files left running may hold the pipe open.
    let mut stdout = child.stdout.take()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = String::new();
        let _ = (&mut stdout).take(64 * 1024).read_to_string(&mut out);
        let _ = send.send(out);
    });
    let left = deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(200));
    let out = receive.recv_timeout(left).ok()?;
    path_from_shell_output(&out)
}

/// `name` found the way the pane looks for it: `PATH`, the usual folders,
/// then the login shell.
#[must_use]
pub fn find(name: &str) -> Option<PathBuf> {
    let home = dirs::home_dir();
    find_in(
        name,
        std::env::var_os("PATH").as_ref(),
        &usual_dirs(home.as_deref()),
    )
    .or_else(|| from_login_shell(name))
}

/// The `wreckordbox-mcp` this installation runs: the one beside the running
/// window binary (the install folder; `Contents/MacOS/` in the macOS app,
/// where Tauri puts external binaries), else one found as [`find`] does.
#[must_use]
pub fn mcp_server() -> Option<PathBuf> {
    beside_current_exe("wreckordbox-mcp")
        .map(|beside| stable(&beside))
        .or_else(|| find("wreckordbox-mcp"))
}

/// The path to write for `program` that does not go stale when a newer
/// build is installed: where builds are kept side by side
/// (`<root>/<build>/<program>`) with `<root>/current` a link to the one in
/// use, and `program` is in that one, the path through `current`. Otherwise
/// `program` itself. A folder set up with the pinned path would go on
/// starting the old build's MCP server after the window moved to a new one.
#[must_use]
pub fn stable(program: &Path) -> PathBuf {
    let through_current = || {
        let name = program.file_name()?;
        let folder = std::fs::canonicalize(program.parent()?).ok()?;
        let current = folder.parent()?.join("current");
        (std::fs::canonicalize(&current).ok()? == folder)
            .then(|| current.join(name))
            .filter(|path| is_executable(path))
    };
    through_current().unwrap_or_else(|| program.to_path_buf())
}

fn beside_current_exe(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let beside = exe.with_file_name(name);
    is_executable(&beside).then_some(beside)
}

/// The first word of a command line the DJ typed: the program it runs,
/// quotes read as the launcher's terminal command reads them.
#[must_use]
pub fn program_of(command: &str) -> String {
    super::launch::split_words(command)
        .into_iter()
        .next()
        .unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn executable(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    #[test]
    fn a_build_that_is_the_current_one_is_named_through_the_current_link() {
        let root = tempfile::tempdir().unwrap();
        let root_path = std::fs::canonicalize(root.path()).unwrap();
        let old = root_path.join("aaa-debug");
        let new = root_path.join("bbb-debug");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        let pinned_old = executable(&old, "wreckordbox-mcp");
        let pinned_new = executable(&new, "wreckordbox-mcp");
        std::os::unix::fs::symlink("bbb-debug", root_path.join("current")).unwrap();
        // The build in use: the path that follows the next build.
        assert_eq!(
            stable(&pinned_new),
            root_path.join("current").join("wreckordbox-mcp")
        );
        // A build that is not the current one stays as it is.
        assert_eq!(stable(&pinned_old), pinned_old);
        // And so does a program installed where there is no `current`.
        let alone = tempfile::tempdir().unwrap();
        let only = executable(alone.path(), "wreckordbox-mcp");
        assert_eq!(stable(&only), only);
    }

    #[test]
    fn finds_a_program_on_path_before_the_usual_folders() {
        let on_path = tempfile::tempdir().unwrap();
        let usual = tempfile::tempdir().unwrap();
        let first = executable(on_path.path(), "claude");
        executable(usual.path(), "claude");
        let path = std::env::join_paths([on_path.path()]).unwrap();
        assert_eq!(
            find_in("claude", Some(&path), &[usual.path().to_path_buf()]),
            Some(first)
        );
    }

    #[test]
    fn finds_a_program_only_in_a_usual_folder_when_path_lacks_it() {
        // What an app started from Finder sees: a PATH without Homebrew.
        let empty = tempfile::tempdir().unwrap();
        let usual = tempfile::tempdir().unwrap();
        let there = executable(usual.path(), "codex");
        let path = std::env::join_paths([empty.path()]).unwrap();
        assert_eq!(
            find_in("codex", Some(&path), &[usual.path().to_path_buf()]),
            Some(there)
        );
        assert_eq!(find_in("codex", Some(&path), &[]), None);
    }

    #[test]
    fn a_file_that_cannot_be_run_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("claude"), "not a program").unwrap();
        assert_eq!(find_in("claude", None, &[dir.path().to_path_buf()]), None);
        // A folder of that name is not a program either.
        std::fs::create_dir(dir.path().join("codex")).unwrap();
        assert_eq!(find_in("codex", None, &[dir.path().to_path_buf()]), None);
    }

    #[test]
    fn a_path_is_taken_as_itself_and_must_be_absolute() {
        let dir = tempfile::tempdir().unwrap();
        let program = executable(dir.path(), "my agent");
        assert_eq!(find_in(program.to_str().unwrap(), None, &[]), Some(program));
        assert_eq!(find_in("./claude", None, &[dir.path().to_path_buf()]), None);
        assert_eq!(find_in("", None, &[dir.path().to_path_buf()]), None);
    }

    #[test]
    fn the_shell_is_asked_with_the_name_as_an_argument_never_in_the_script() {
        let args = shell_lookup_args(Path::new("/bin/zsh"), "claude");
        assert_eq!(
            args,
            [
                "-l",
                "-i",
                "-c",
                "command -v -- \"$1\"",
                "wreckordbox",
                "claude"
            ]
        );
        let fish = shell_lookup_args(Path::new("/opt/homebrew/bin/fish"), "codex");
        assert_eq!(fish, ["-l", "-i", "-c", "command -v -- $argv[1]", "codex"]);
    }

    #[test]
    fn only_a_plain_name_is_asked_of_the_shell() {
        assert!(is_plain_name("claude"));
        assert!(is_plain_name("my-agent_2.1"));
        for odd in [
            "", "a b", "x;rm", "$(x)", "-c", "a/b", "名前", "a\nb", "`x`",
        ] {
            assert!(!is_plain_name(odd), "{odd:?}");
        }
    }

    #[test]
    fn the_shell_answer_is_its_last_runnable_absolute_path() {
        let dir = tempfile::tempdir().unwrap();
        let program = executable(dir.path(), "claude");
        let printed = format!("Welcome to my shell\n{}\n", program.display());
        assert_eq!(path_from_shell_output(&printed), Some(program.clone()));
        // An alias or a function is not a program.
        assert_eq!(path_from_shell_output("alias claude='x'\n"), None);
        assert_eq!(path_from_shell_output("/no/such/program\n"), None);
    }

    #[test]
    fn the_usual_folders_include_homebrew_and_the_users_own() {
        let dirs = usual_dirs(Some(Path::new("/home/dj")));
        for expected in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/home/dj/.local/bin",
            "/home/dj/.npm-global/bin",
            "/home/dj/.claude/local",
        ] {
            assert!(dirs.contains(&PathBuf::from(expected)), "{expected}");
        }
    }

    #[test]
    fn a_command_lines_program_is_its_first_word() {
        assert_eq!(program_of("  aider --model x "), "aider");
        assert_eq!(program_of(""), "");
        assert_eq!(
            program_of("'/Applications/My Agent/agent' --x"),
            "/Applications/My Agent/agent"
        );
    }

    #[test]
    fn a_shell_answer_of_not_found_is_asked_again_after_check_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut answers = ShellAnswers::default();
        let mut asked = 0;
        assert_eq!(
            answers.answer_for("claude", |_| {
                asked += 1;
                None
            }),
            None
        );
        // Kept until Check again: the pane looks often.
        assert_eq!(
            answers.answer_for("claude", |_| {
                asked += 1;
                None
            }),
            None
        );
        assert_eq!(asked, 1);
        // Installed meanwhile, then Check again.
        let installed = executable(dir.path(), "claude");
        answers.forget_all();
        assert_eq!(
            answers.answer_for("claude", |_| Some(installed.clone())),
            Some(installed.clone())
        );
        assert_eq!(
            answers.answer_for("claude", |_| panic!("kept")),
            Some(installed.clone())
        );
        // A path kept that cannot be run any more is asked about again.
        std::fs::remove_file(&installed).unwrap();
        assert_eq!(answers.answer_for("claude", |_| None), None);
    }
}
