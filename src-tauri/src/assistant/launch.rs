//! Open in terminal: a new terminal window in the working folder running
//! the agent with the starter prompt as its first message.
//!
//! Nothing the DJ typed reaches a shell as code except a Custom agent's own
//! command line. The prompt is written to a file the launcher reads into a
//! quoted variable; the folder is found from the launcher's own location,
//! never written into it; the agent's path is single-quoted. The terminal
//! is started as an argument vector from a fixed list, and the one thing
//! it is given to run is that launcher.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::files::Agent;
use super::lookup;

/// The launcher's folder, inside the working folder.
pub const FOLDER: &str = ".wreckordbox";
/// The launcher. `.command` so that Terminal and iTerm run it when opened.
pub const SCRIPT: &str = "start-assistant.command";
/// The starter prompt, read by the launcher.
pub const PROMPT: &str = "first-message.txt";

/// The terminal to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Terminal {
    /// macOS: Terminal.app if nothing else is chosen; Linux: `$TERMINAL`,
    /// then `xdg-terminal-exec`, then the first of the others found.
    Auto,
    /// macOS Terminal.app.
    MacTerminal,
    /// macOS iTerm.
    Iterm,
    XdgTerminalExec,
    Ghostty,
    Alacritty,
    Kitty,
    Foot,
    GnomeTerminal,
    Konsole,
    Xterm,
    /// The DJ's own `Terminal command`.
    Custom,
}

impl Terminal {
    /// The Linux terminals, in the order Auto tries them after `$TERMINAL`.
    pub const LINUX: [Self; 8] = [
        Self::XdgTerminalExec,
        Self::Ghostty,
        Self::Alacritty,
        Self::Kitty,
        Self::Foot,
        Self::GnomeTerminal,
        Self::Konsole,
        Self::Xterm,
    ];

    /// The program a Linux terminal is started as.
    #[must_use]
    pub fn program(self) -> Option<&'static str> {
        Some(match self {
            Self::XdgTerminalExec => "xdg-terminal-exec",
            Self::Ghostty => "ghostty",
            Self::Alacritty => "alacritty",
            Self::Kitty => "kitty",
            Self::Foot => "foot",
            Self::GnomeTerminal => "gnome-terminal",
            Self::Konsole => "konsole",
            Self::Xterm => "xterm",
            Self::Auto | Self::MacTerminal | Self::Iterm | Self::Custom => return None,
        })
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            Self::MacTerminal => "Terminal",
            Self::Iterm => "iTerm",
            Self::XdgTerminalExec => "Default terminal (xdg-terminal-exec)",
            Self::Ghostty => "Ghostty",
            Self::Alacritty => "Alacritty",
            Self::Kitty => "kitty",
            Self::Foot => "foot",
            Self::GnomeTerminal => "GNOME Terminal",
            Self::Konsole => "Konsole",
            Self::Xterm => "xterm",
            Self::Custom => "Terminal command",
        }
    }

    fn of_program(name: &str) -> Option<Self> {
        Self::LINUX.into_iter().find(|t| t.program() == Some(name))
    }
}

/// The operating system the launch is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Linux,
}

impl Os {
    #[must_use]
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else {
            Self::Linux
        }
    }
}

/// POSIX single quotes around `text`: nothing inside is read by the shell.
#[must_use]
pub fn single_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// What the launcher runs: an agent found at a path, or the DJ's own command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Runs {
    Program(PathBuf),
    CommandLine(String),
}

/// How `agent` is given its first message, `$first_message` standing for
/// it, so that a prompt starting with `-` is never read as an option. Each
/// from the agent's own help on this machine:
/// - `claude [options] [prompt]`: `claude -- "-x"` takes `-x` as the
///   prompt (`claude "-x"` is "unknown option").
/// - `grok [OPTIONS] [PROMPT]`: the same; `grok mcp add --help` documents
///   `--` for the same parser.
/// - `codex [OPTIONS] [PROMPT]`: the same argument parser as Grok's
///   (`codex --help` itself did not start on the build Mac).
/// - `agy` has no prompt argument: `--prompt-interactive` ("run an initial
///   prompt interactively and continue the session"), given as one
///   `--flag=value` word, which its flag parser never reads as a flag.
/// - A Custom agent: its own command line, the prompt last.
#[must_use]
pub fn prompt_words(agent: Agent) -> &'static str {
    match agent {
        // The Claude desktop app is opened by a link ([`claude_desktop_link`]), never by the launcher.
        Agent::Claude | Agent::ClaudeDesktop | Agent::Codex | Agent::Grok => {
            "-- \"$first_message\""
        }
        Agent::Antigravity => "--prompt-interactive=\"$first_message\"",
        Agent::Custom => "\"$first_message\"",
    }
}

/// The `PATH` line of the launcher: `dirs` (the agent's own folder first,
/// then the usual install folders) before whatever `PATH` the terminal
/// gives, so an agent found outside an app's `PATH` (Homebrew, `~/.local/bin`,
/// an `npm` or version-manager folder, and the `node` beside it) also runs
/// in a terminal that does not start a login shell. A folder whose name
/// would break `PATH` (a `:`) is left out.
#[must_use]
pub fn path_line(dirs: &[PathBuf]) -> Option<String> {
    let mut seen = std::collections::BTreeSet::new();
    let joined: Vec<String> = dirs
        .iter()
        .filter(|d| d.is_absolute())
        .map(|d| d.to_string_lossy().into_owned())
        .filter(|d| !d.contains([':', '\n', '\r', '\0']) && seen.insert(d.clone()))
        .collect();
    (!joined.is_empty()).then(|| {
        format!(
            "PATH={}\"${{PATH:+:$PATH}}\"\nexport PATH\n",
            single_quoted(&joined.join(":"))
        )
    })
}

/// The launcher script. It changes to the folder it sits in (one up from
/// its own), puts the folders in `path_dirs` on `PATH`, reads the starter
/// prompt from its file and runs the agent with it as one argument (see
/// [`prompt_words`]), then waits for Return so a failure stays on screen.
///
/// # Errors
///
/// A Custom command line on more than one line, or empty.
pub fn launcher_script(runs: &Runs, agent: Agent, path_dirs: &[PathBuf]) -> Result<String, String> {
    let agent_command = match runs {
        Runs::Program(path) => single_quoted(&path.to_string_lossy()),
        Runs::CommandLine(line) => {
            let line = line.trim();
            if line.is_empty() || line.contains(['\n', '\r', '\0']) {
                return Err("The agent's command must be one line.".into());
            }
            line.to_owned()
        }
    };
    let label = single_quoted(agent.label());
    let path = path_line(path_dirs).unwrap_or_default();
    let prompt = prompt_words(agent);
    Ok(format!(
        "#!/bin/sh
# Written by wreckordbox when you clicked Open in terminal (Preferences >
# Assistant). It is written again every time; you may delete it.
cd -- \"$(dirname -- \"$0\")/..\" || exit 1
{path}first_message=$(cat ./{FOLDER}/{PROMPT} 2>/dev/null)
if [ -n \"$first_message\" ]; then
  {agent_command} {prompt}
else
  {agent_command}
fi
status=$?
printf '\\n%s has stopped (exit status %s). Press Return to close this window.\\n' {label} \"$status\"
read -r _
exit \"$status\"
"
    ))
}

/// Splits the DJ's `Terminal command` into words, keeping "double" or
/// 'single' quoted words whole. `{}` stands for the launcher; without it,
/// the launcher is added at the end.
#[must_use]
pub fn split_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

/// The argument vector that opens `terminal` running `script`. `program`
/// is the terminal's resolved path (Linux) and `custom` the DJ's `Terminal
/// command`. The script is always the one argument the terminal runs.
///
/// # Errors
///
/// The terminal does not belong to `os`, or the custom command is empty.
pub fn terminal_argv(
    os: Os,
    terminal: Terminal,
    program: Option<&Path>,
    custom: &str,
    script: &Path,
) -> Result<Vec<String>, String> {
    let script = script.to_string_lossy().into_owned();
    let named = |default: &str| {
        program.map_or_else(|| default.to_owned(), |p| p.to_string_lossy().into_owned())
    };
    Ok(match (os, terminal) {
        (Os::Mac, Terminal::Auto | Terminal::MacTerminal) => vec![
            "/usr/bin/open".into(),
            "-a".into(),
            "Terminal".into(),
            script,
        ],
        (Os::Mac, Terminal::Iterm) => {
            vec!["/usr/bin/open".into(), "-a".into(), "iTerm".into(), script]
        }
        (_, Terminal::Custom) => {
            let mut words = split_words(custom);
            if words.is_empty() {
                return Err("Type the terminal command first.".into());
            }
            if let Some(slot) = words.iter_mut().find(|w| *w == "{}") {
                *slot = script;
            } else {
                words.push(script);
            }
            if let Some(found) = program {
                words[0] = found.to_string_lossy().into_owned();
            }
            words
        }
        (Os::Linux, Terminal::XdgTerminalExec | Terminal::Kitty | Terminal::Foot) => {
            vec![named(terminal.program().unwrap_or_default()), script]
        }
        (Os::Linux, Terminal::GnomeTerminal) => vec![named("gnome-terminal"), "--".into(), script],
        (
            Os::Linux,
            Terminal::Ghostty | Terminal::Alacritty | Terminal::Konsole | Terminal::Xterm,
        ) => {
            vec![
                named(terminal.program().unwrap_or_default()),
                "-e".into(),
                script,
            ]
        }
        (Os::Linux, Terminal::Auto) => match program {
            // `$TERMINAL` naming a terminal not in the list: `-e`, as most take.
            Some(p) => vec![p.to_string_lossy().into_owned(), "-e".into(), script],
            None => {
                return Err("No terminal was found. Choose one, or type a Terminal command.".into())
            }
        },
        (Os::Linux, Terminal::MacTerminal | Terminal::Iterm) | (Os::Mac, _) => {
            return Err(format!(
                "{} is not available on this computer.",
                terminal.label()
            ))
        }
    })
}

/// What Linux's Automatic picks: `$TERMINAL`'s program when it is found,
/// then the first terminal of [`Terminal::LINUX`] found.
#[must_use]
pub fn auto_linux(
    terminal_var: Option<&str>,
    find: impl Fn(&str) -> Option<PathBuf>,
) -> Option<(Terminal, PathBuf)> {
    if let Some(var) = terminal_var {
        let name = lookup::program_of(var);
        if let Some(path) = find(&name) {
            let base = Path::new(&name)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&name);
            return Some((Terminal::of_program(base).unwrap_or(Terminal::Auto), path));
        }
    }
    Terminal::LINUX
        .into_iter()
        .find_map(|t| t.program().and_then(&find).map(|p| (t, p)))
}

/// Starts the terminal `argv` in `folder` and waits up to `budget` for it
/// to fail: `open` answers at once, non-zero when the app is not there, so
/// on a Mac that is reported instead of a window that never opened. A
/// terminal still running after `budget` is taken as opened, and reaped
/// when it exits.
///
/// # Errors
///
/// It could not be started, or it stopped with a failure within `budget`
/// (what it printed on its error output is in the message).
pub fn start_terminal(
    argv: &[String],
    folder: &Path,
    extra_env: &std::collections::BTreeMap<String, String>,
    budget: std::time::Duration,
) -> Result<(), String> {
    use std::io::Read as _;
    use std::process::{Command, Stdio};
    let (program, rest) = argv.split_first().ok_or("Nothing to start.")?;
    let mut command = Command::new(program);
    command
        .args(rest)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // Clear any ambient Sources variables first so they only reach the child
    // process when explicitly supplied in `extra_env`.
    for name in wreckordbox_sources::all_env_vars() {
        command.env_remove(name);
    }
    command.envs(extra_env);
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not open the terminal: {e}"))?;
    // Read the error output on its own thread, so a chatty terminal never
    // blocks on a full pipe.
    let mut stderr = child.stderr.take();
    let said = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(stderr) = stderr.as_mut() {
            let _ = stderr.take(16 * 1024).read_to_string(&mut text);
        }
        text
    });
    let deadline = std::time::Instant::now() + budget;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let said = said.join().unwrap_or_default();
                let said = said.trim();
                return Err(if said.is_empty() {
                    format!("The terminal did not open ({status}).")
                } else {
                    format!("The terminal did not open: {said}")
                });
            }
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Ok(None) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
            Err(e) => return Err(format!("Could not open the terminal: {e}")),
        }
    }
}

/// The link that opens the Claude desktop app on a new Code session in
/// `folder` with `prompt` in its message box, unsent
/// (<https://support.claude.com/en/articles/14729294>). Claude asks before
/// it uses the folder.
#[must_use]
pub fn claude_desktop_link(folder: &Path, prompt: &str) -> String {
    let encoded = |text: &str| -> String {
        use std::fmt::Write as _;
        text.bytes().fold(String::new(), |mut out, byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                out.push(char::from(byte));
            } else {
                let _ = write!(out, "%{byte:02X}");
            }
            out
        })
    };
    format!(
        "claude://code/new?folder={}&q={}",
        encoded(&folder.to_string_lossy()),
        encoded(prompt)
    )
}

/// Where the Claude desktop app is installed on this Mac.
#[must_use]
pub fn claude_desktop_app(home: Option<&Path>) -> Option<PathBuf> {
    [
        Some(PathBuf::from("/Applications/Claude.app")),
        home.map(|home| home.join("Applications/Claude.app")),
    ]
    .into_iter()
    .flatten()
    .find(|app| app.is_dir())
}

/// Whether iTerm is installed.
#[must_use]
pub fn iterm_installed(home: Option<&Path>) -> bool {
    let mut places = vec![PathBuf::from("/Applications/iTerm.app")];
    if let Some(home) = home {
        places.push(home.join("Applications/iTerm.app"));
    }
    places.iter().any(|p| p.is_dir())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const SCRIPT_PATH: &str = "/home/dj/My Folder/.wreckordbox/start-assistant.command";

    fn argv(os: Os, terminal: Terminal, program: Option<&str>, custom: &str) -> Vec<String> {
        terminal_argv(
            os,
            terminal,
            program.map(Path::new),
            custom,
            Path::new(SCRIPT_PATH),
        )
        .unwrap()
    }

    #[test]
    fn the_claude_desktop_link_carries_the_folder_and_prompt_whole() {
        assert_eq!(
            claude_desktop_link(Path::new("/Users/dj/my folder"), "Hi! 1 & 2 = ñ?\n#x"),
            "claude://code/new?folder=%2FUsers%2Fdj%2Fmy%20folder&q=Hi%21%201%20%26%202%20%3D%20%C3%B1%3F%0A%23x"
        );
    }

    #[test]
    fn macos_opens_terminal_by_default_and_iterm_when_chosen() {
        assert_eq!(
            argv(Os::Mac, Terminal::Auto, None, ""),
            ["/usr/bin/open", "-a", "Terminal", SCRIPT_PATH]
        );
        assert_eq!(
            argv(Os::Mac, Terminal::MacTerminal, None, ""),
            ["/usr/bin/open", "-a", "Terminal", SCRIPT_PATH]
        );
        assert_eq!(
            argv(Os::Mac, Terminal::Iterm, None, ""),
            ["/usr/bin/open", "-a", "iTerm", SCRIPT_PATH]
        );
        assert!(
            terminal_argv(Os::Mac, Terminal::Ghostty, None, "", Path::new(SCRIPT_PATH)).is_err()
        );
    }

    #[test]
    fn each_linux_terminal_runs_the_launcher_as_one_argument() {
        let cases: [(Terminal, &str, &[&str]); 8] = [
            (Terminal::XdgTerminalExec, "/usr/bin/xdg-terminal-exec", &[]),
            (Terminal::Ghostty, "/usr/bin/ghostty", &["-e"]),
            (Terminal::Alacritty, "/usr/bin/alacritty", &["-e"]),
            (Terminal::Kitty, "/usr/bin/kitty", &[]),
            (Terminal::Foot, "/usr/bin/foot", &[]),
            (Terminal::GnomeTerminal, "/usr/bin/gnome-terminal", &["--"]),
            (Terminal::Konsole, "/usr/bin/konsole", &["-e"]),
            (Terminal::Xterm, "/usr/bin/xterm", &["-e"]),
        ];
        for (terminal, program, middle) in cases {
            let mut expected = vec![program.to_owned()];
            expected.extend(middle.iter().map(|s| (*s).to_owned()));
            expected.push(SCRIPT_PATH.into());
            assert_eq!(
                argv(Os::Linux, terminal, Some(program), ""),
                expected,
                "{terminal:?}"
            );
        }
        assert!(terminal_argv(
            Os::Linux,
            Terminal::MacTerminal,
            None,
            "",
            Path::new(SCRIPT_PATH)
        )
        .is_err());
        assert!(
            terminal_argv(Os::Linux, Terminal::Auto, None, "", Path::new(SCRIPT_PATH)).is_err()
        );
    }

    #[test]
    fn a_terminal_command_gets_the_launcher_at_its_placeholder_or_at_the_end() {
        assert_eq!(
            argv(Os::Linux, Terminal::Custom, None, "wezterm start --"),
            ["wezterm", "start", "--", SCRIPT_PATH]
        );
        assert_eq!(
            argv(
                Os::Linux,
                Terminal::Custom,
                Some("/usr/bin/term"),
                "term --title \"My DJ agent\" -x {} --hold"
            ),
            [
                "/usr/bin/term",
                "--title",
                "My DJ agent",
                "-x",
                SCRIPT_PATH,
                "--hold"
            ]
        );
        assert!(terminal_argv(
            Os::Mac,
            Terminal::Custom,
            None,
            "   ",
            Path::new(SCRIPT_PATH)
        )
        .is_err());
    }

    #[test]
    fn automatic_on_linux_takes_terminal_then_xdg_terminal_exec_then_the_list() {
        let have = |names: &'static [&'static str]| {
            move |n: &str| {
                names
                    .contains(&n)
                    .then(|| PathBuf::from(format!("/usr/bin/{n}")))
            }
        };
        assert_eq!(
            auto_linux(Some("alacritty"), have(&["alacritty", "xdg-terminal-exec"])),
            Some((Terminal::Alacritty, "/usr/bin/alacritty".into()))
        );
        assert_eq!(
            auto_linux(Some("weird-term --x"), have(&["weird-term"])),
            Some((Terminal::Auto, "/usr/bin/weird-term".into()))
        );
        assert_eq!(
            auto_linux(Some("missing"), have(&["xdg-terminal-exec", "ghostty"])),
            Some((
                Terminal::XdgTerminalExec,
                "/usr/bin/xdg-terminal-exec".into()
            ))
        );
        assert_eq!(
            auto_linux(None, have(&["foot", "xterm"])),
            Some((Terminal::Foot, "/usr/bin/foot".into()))
        );
        assert_eq!(auto_linux(None, have(&[])), None);
        // `$TERMINAL` naming a terminal of the list picks its own arguments.
        let (terminal, program) = auto_linux(Some("ghostty"), have(&["ghostty"])).unwrap();
        assert_eq!(
            argv(Os::Linux, terminal, program.to_str(), ""),
            ["/usr/bin/ghostty", "-e", SCRIPT_PATH]
        );
    }

    #[test]
    fn the_launcher_never_holds_the_prompt_or_the_folder_and_quotes_the_agent() {
        let text = launcher_script(
            &Runs::Program("/Users/dj/it's here/claude".into()),
            Agent::Claude,
            &[],
        )
        .unwrap();
        assert!(text.starts_with("#!/bin/sh\n"));
        assert!(
            text.contains(r#"'/Users/dj/it'\''s here/claude' -- "$first_message""#),
            "{text}"
        );
        assert!(text.contains("cd -- \"$(dirname -- \"$0\")/..\""));
        assert!(text.contains("first_message=$(cat ./.wreckordbox/first-message.txt"));
        assert!(!text.contains("Users/dj/it's"), "only quoted");
    }

    #[test]
    fn a_custom_agent_runs_its_own_command_line_which_must_be_one_line() {
        let text = launcher_script(
            &Runs::CommandLine("aider --model local".into()),
            Agent::Custom,
            &[],
        )
        .unwrap();
        assert!(
            text.contains("  aider --model local \"$first_message\"\n"),
            "{text}"
        );
        assert!(launcher_script(
            &Runs::CommandLine("aider\nrm -rf x".into()),
            Agent::Custom,
            &[]
        )
        .is_err());
        assert!(launcher_script(&Runs::CommandLine("  ".into()), Agent::Custom, &[]).is_err());
    }

    #[test]
    fn single_quotes_survive_every_odd_character() {
        assert_eq!(single_quoted("a'b"), r"'a'\''b'");
        assert_eq!(single_quoted("$(x) `y` \"z\"\n🎧"), "'$(x) `y` \"z\"\n🎧'");
    }

    #[test]
    fn split_words_keeps_quoted_words_whole() {
        assert_eq!(
            split_words(r#"a "b c" 'd "e"' f"#),
            ["a", "b c", r#"d "e""#, "f"]
        );
        assert_eq!(split_words(r#"x """#), ["x", ""]);
        assert_eq!(split_words("   "), Vec::<String>::new());
    }

    /// The launcher, run by a real shell against a stand-in agent that
    /// prints its arguments: the prompt arrives as one argument, exactly.
    #[cfg(unix)]
    #[test]
    fn the_launcher_hands_the_prompt_over_exactly_as_one_argument() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("DJ's \"folder\" $(x) 🎧");
        std::fs::create_dir_all(folder.join(FOLDER)).unwrap();
        let agent = dir.path().join("fake agent");
        let out = dir.path().join("args.txt");
        std::fs::write(
            &agent,
            format!(
                "#!/bin/sh\nprintf '%s|' \"$#\" \"$(pwd -P)\" \"$@\" > {}\n",
                single_quoted(&out.to_string_lossy())
            ),
        )
        .unwrap();
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
        // A prompt written as a list starts with "-": it is still the prompt.
        let prompt = "- Hi! Say \"what's\" `here` $(touch /tmp/never) & ;\nsecond line ñ";
        std::fs::write(folder.join(FOLDER).join(PROMPT), prompt).unwrap();
        let launcher = folder.join(FOLDER).join(SCRIPT);
        std::fs::write(
            &launcher,
            launcher_script(&Runs::Program(agent), Agent::Claude, &[]).unwrap(),
        )
        .unwrap();
        let status = std::process::Command::new("/bin/sh")
            .arg(&launcher)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let printed = std::fs::read_to_string(&out).unwrap();
        let real = folder.canonicalize().unwrap();
        assert_eq!(printed, format!("2|{}|--|{prompt}|", real.display()));
    }

    #[test]
    fn each_agent_takes_its_first_message_so_a_leading_dash_is_never_an_option() {
        let line = |agent| {
            launcher_script(&Runs::Program("/bin/agent".into()), agent, &[])
                .unwrap()
                .lines()
                .find(|l| l.contains("$first_message\"") && l.contains("/bin/agent"))
                .unwrap()
                .trim()
                .to_owned()
        };
        assert_eq!(line(Agent::Claude), r#"'/bin/agent' -- "$first_message""#);
        assert_eq!(line(Agent::Codex), r#"'/bin/agent' -- "$first_message""#);
        assert_eq!(line(Agent::Grok), r#"'/bin/agent' -- "$first_message""#);
        assert_eq!(
            line(Agent::Antigravity),
            r#"'/bin/agent' --prompt-interactive="$first_message""#
        );
    }

    /// An app started from Finder has `PATH=/usr/bin:/bin`; the launcher
    /// puts the folder the agent was found in first, so a Custom command
    /// by name, or an agent that needs the `node` beside it, still runs.
    #[cfg(unix)]
    #[test]
    fn the_folder_the_agent_was_found_in_reaches_the_terminal() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("work");
        std::fs::create_dir_all(folder.join(FOLDER)).unwrap();
        let bin = dir.path().join("my bin");
        std::fs::create_dir(&bin).unwrap();
        let out = dir.path().join("ran.txt");
        let agent = bin.join("my-agent");
        std::fs::write(
            &agent,
            format!(
                "#!/bin/sh\nprintf '%s|' \"$@\" > {}\n",
                single_quoted(&out.to_string_lossy())
            ),
        )
        .unwrap();
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(folder.join(FOLDER).join(PROMPT), "hello").unwrap();
        let launcher = folder.join(FOLDER).join(SCRIPT);
        std::fs::write(
            &launcher,
            launcher_script(
                &Runs::CommandLine("my-agent --flag".into()),
                Agent::Custom,
                &[
                    bin.clone(),
                    PathBuf::from("/odd:folder"),
                    PathBuf::from("relative"),
                ],
            )
            .unwrap(),
        )
        .unwrap();
        let text = std::fs::read_to_string(&launcher).unwrap();
        assert!(!text.contains("odd:folder") && !text.contains("relative"));
        let status = std::process::Command::new("/bin/sh")
            .arg(&launcher)
            .env("PATH", "/usr/bin:/bin")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "--flag|hello|");
    }

    #[cfg(unix)]
    #[test]
    fn a_terminal_that_fails_at_once_is_reported_and_one_still_running_is_opened() {
        let here = std::env::temp_dir();
        let none = std::collections::BTreeMap::new();
        let failing: Vec<String> = [
            "/bin/sh",
            "-c",
            "echo 'Unable to find application named iTerm' >&2; exit 1",
        ]
        .map(String::from)
        .into();
        let why = start_terminal(&failing, &here, &none, std::time::Duration::from_secs(5))
            .unwrap_err();
        assert!(
            why.contains("Unable to find application named iTerm"),
            "{why}"
        );
        let fine: Vec<String> = ["/bin/sh", "-c", "exit 0"].map(String::from).into();
        start_terminal(&fine, &here, &none, std::time::Duration::from_secs(5)).unwrap();
        let running: Vec<String> = ["/bin/sh", "-c", "sleep 3"].map(String::from).into();
        let started = std::time::Instant::now();
        start_terminal(&running, &here, &none, std::time::Duration::from_millis(200)).unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert!(start_terminal(&[], &here, &none, std::time::Duration::ZERO).is_err());
    }
}
