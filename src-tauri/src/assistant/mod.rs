//! The Assistant (Preferences › Assistant): one click from the window to an
//! AI agent in a terminal that works on the window's own Library through
//! `wreckordbox-mcp`.
//!
//! What it does, and nothing more: it looks programs up, writes a few files
//! in the working folder the DJ chose (never in the Library, the Sidecar,
//! the app's own folders or on a Stick), and on a click opens a terminal
//! from a fixed list running a launcher it wrote. It sends nothing over the
//! network, edits nothing in the Library and never changes Library
//! Protection.

pub mod files;
pub mod launch;
pub mod lookup;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;

use crate::error::{AppError, AppResult, ErrorKind};
use crate::state::AppState;
use files::{Agent, Forbidden, PlannedFile, Seen, Server};
use launch::{Os, Runs, Terminal};

/// The variables that steer which Library, state and service the window
/// uses: whichever are set for this running app are given to the MCP
/// server, so it reaches the same Library. A default install sets none.
pub const PASSED_ENV: [&str; 7] = [
    "RBXPORT_OPTIONS",
    "RBXPORT_STATE_DIR",
    "RBXPORT_TEST",
    "RBXPORT_TEST_FIXTURE",
    "WRECKORDBOX_RUNTIME_DIR",
    "WRECKORDBOX_SIDECAR_DIR",
    "WRECKORDBOX_CLI",
];

/// [`PASSED_ENV`] as `get` answers them, the empty ones left out.
#[must_use]
pub fn passed_env(get: impl Fn(&str) -> Option<String>) -> BTreeMap<String, String> {
    PASSED_ENV
        .iter()
        .filter_map(|name| {
            get(name)
                .filter(|v| !v.is_empty())
                .map(|v| ((*name).to_owned(), v))
        })
        .collect()
}

fn this_env() -> BTreeMap<String, String> {
    passed_env(|name| std::env::var(name).ok())
}

/// The default working folder: `wreckordbox-assistant` in the home folder.
#[must_use]
pub fn default_folder() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join("wreckordbox-assistant"))
}

fn folder_or_default(folder: Option<String>) -> AppResult<PathBuf> {
    match folder.filter(|f| !f.trim().is_empty()) {
        Some(folder) => Ok(PathBuf::from(folder)),
        None => default_folder().ok_or_else(|| {
            AppError::new(
                ErrorKind::NotFound,
                "There is no home folder; choose a working folder.",
            )
        }),
    }
}

/// The program `agent` runs, by name or command line.
fn agent_command(agent: Agent, custom: Option<&str>) -> String {
    match agent {
        Agent::Claude => "claude".into(),
        // Linux's package; on a Mac it is an app ([`find_agent`]).
        Agent::ClaudeDesktop => "claude-desktop".into(),
        Agent::Codex => "codex".into(),
        Agent::Antigravity => "agy".into(),
        Agent::Grok => "grok".into(),
        Agent::Custom => custom.unwrap_or("").trim().to_owned(),
    }
}

/// Where the agent `command` runs is: the Claude desktop app is an app
/// bundle on a Mac, everything else a program.
fn find_agent(agent: Agent, command: &str) -> Option<PathBuf> {
    if agent == Agent::ClaudeDesktop && Os::current() == Os::Mac {
        return launch::claude_desktop_app(dirs::home_dir().as_deref());
    }
    lookup::find(&lookup::program_of(command))
}

/// Why the tools at `mcp` may not be written into a folder: a Mac app run
/// from the disk image it came in, or from where macOS puts a downloaded
/// app until it is moved, is gone from there the next time.
fn passing_place(mcp: &Path) -> Option<&'static str> {
    let path = mcp.to_string_lossy();
    (cfg!(target_os = "macos")
        && (path.contains("/AppTranslocation/") || path.starts_with("/Volumes/")))
    .then_some("Move wreckordbox to your Applications folder and open it from there first. Where it runs now, the assistant would lose its way to the Library when you quit.")
}

fn forbidden(state: &AppState) -> Forbidden {
    // The loaded Library, and the one rekordbox is set to use (also when
    // none is loaded yet, or loading failed): never write in either.
    let mut libraries: Vec<PathBuf> = state
        .location()
        .ok()
        .and_then(|l| l.master_db.parent().map(Path::to_path_buf))
        .into_iter()
        .collect();
    if let Ok(sources) = rbl_db::locate::Sources::installed() {
        if let Some(dir) = sources.configured_master_db().parent() {
            libraries.push(dir.to_path_buf());
        }
        libraries.push(sources.default_dir);
    }
    let sidecars =
        match std::env::var_os(rbl_backup::sidecar_part::DIR_ENV).filter(|v| !v.is_empty()) {
            Some(dir) => vec![PathBuf::from(dir)],
            None => libraries
                .iter()
                .map(|l| l.join(rbl_backup::sidecar_part::FOLDER_NAME))
                .collect(),
        };
    let mut app = vec![rbl_backup::state_dir()];
    if let Some(data) = dirs::data_dir() {
        app.push(data.join("wreckordbox"));
    }
    if let Some(config) = dirs::config_dir() {
        app.push(config.join("wreckordbox"));
    }
    if let Some(parent) = wreckordbox_sources::sources_file()
        .as_deref()
        .and_then(Path::parent)
    {
        app.push(parent.to_path_buf());
    }
    if let Ok(config) = wreckordbox_service::Config::from_env() {
        app.push(config.runtime_dir);
    }
    Forbidden {
        libraries,
        sidecars,
        app,
        home: dirs::home_dir(),
    }
}

/// On a Stick, or another removable drive, as Stick Protection decides.
fn removable(path: &Path) -> bool {
    crate::stick_guard::stick_of(path).is_some()
        || wreckordbox_stick_protection::device_root(path).is_some()
}

fn folder_refusal(state: &AppState, folder: &Path) -> Option<String> {
    files::refusal(folder, &forbidden(state), removable)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalChoice {
    pub id: Terminal,
    pub label: String,
    pub found: bool,
}

/// What the pane shows: where things are, and what stands in the way.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantStatus {
    /// `"macos"` or `"linux"`.
    pub platform: &'static str,
    /// The command the agent choice runs (`claude`, `codex`, the custom one).
    pub agent_command: String,
    /// Where it was found, or `None`.
    pub agent_path: Option<String>,
    pub mcp_path: Option<String>,
    pub folder: String,
    pub default_folder: Option<String>,
    /// Why the folder cannot be used, for the DJ.
    pub folder_problem: Option<String>,
    /// Whether this window hosts the Library service the agent will reach.
    pub hosts_service: bool,
    /// What the MCP configuration will carry.
    pub env: Vec<EnvVar>,
    pub terminals: Vec<TerminalChoice>,
    /// For Antigravity: the command that adds the server to its own
    /// user-wide settings, offered beside the folder's plugin.
    pub register: Option<Registration>,
}

/// A command that adds the wreckordbox server to an agent's own settings
/// for every folder, run only when the DJ clicks the button that says so.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Registration {
    pub argv: Vec<String>,
    /// `argv` as one line to read or copy.
    pub shown: String,
    /// The file it changes.
    pub changes: String,
}

/// `agy mcp add` for `server`, from `agy mcp add --help`: flags before the
/// name, `--` before the command.
#[must_use]
pub fn antigravity_registration(agy: &Path, server: &files::Server) -> Registration {
    let mut argv = vec![
        agy.to_string_lossy().into_owned(),
        "mcp".into(),
        "add".into(),
    ];
    for (name, value) in &server.env {
        argv.push("-e".into());
        argv.push(format!("{name}={value}"));
    }
    argv.push(files::SERVER_NAME.into());
    argv.push("--".into());
    argv.push(server.command.to_string_lossy().into_owned());
    let shown = argv
        .iter()
        .map(|word| {
            if !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "/._-=+:@".contains(c))
            {
                word.clone()
            } else {
                launch::single_quoted(word)
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    Registration {
        argv,
        shown,
        changes: "~/.gemini/config/mcp_config.json".into(),
    }
}

fn terminals(os: Os) -> Vec<TerminalChoice> {
    let choice = |id: Terminal, found: bool| TerminalChoice {
        id,
        label: id.label().into(),
        found,
    };
    match os {
        Os::Mac => vec![
            choice(Terminal::MacTerminal, true),
            choice(
                Terminal::Iterm,
                launch::iterm_installed(dirs::home_dir().as_deref()),
            ),
            choice(Terminal::Custom, true),
        ],
        Os::Linux => {
            let mut all = vec![choice(Terminal::Auto, auto_terminal().is_some())];
            all.extend(
                Terminal::LINUX
                    .iter()
                    .map(|t| choice(*t, t.program().and_then(lookup::find).is_some())),
            );
            all.push(choice(Terminal::Custom, true));
            all
        }
    }
}

fn auto_terminal() -> Option<(Terminal, PathBuf)> {
    launch::auto_linux(std::env::var("TERMINAL").ok().as_deref(), lookup::find)
}

/// Where the agent, the MCP server and the folder stand. May ask the login
/// shell (bounded, once per program), so it runs off the main thread.
#[tauri::command]
pub async fn assistant_status(
    state: tauri::State<'_, Arc<AppState>>,
    agent: Agent,
    custom_command: Option<String>,
    folder: Option<String>,
    fresh: Option<bool>,
) -> AppResult<AssistantStatus> {
    let state = Arc::clone(&state);
    crate::commands::blocking("assistant_status", move || {
        if fresh == Some(true) {
            // Check again: ask the login shell afresh.
            lookup::forget_shell_answers();
        }
        let os = Os::current();
        let command = agent_command(agent, custom_command.as_deref());
        let found = find_agent(agent, &command);
        let register = match (agent, &found) {
            (Agent::Antigravity, Some(agy)) => server()
                .ok()
                .map(|server| antigravity_registration(agy, &server)),
            _ => None,
        };
        let agent_path = found.map(|p| p.to_string_lossy().into_owned());
        let folder = folder_or_default(folder)?;
        let mcp = lookup::mcp_server();
        Ok(AssistantStatus {
            platform: if os == Os::Mac { "macos" } else { "linux" },
            agent_command: command,
            agent_path,
            folder_problem: folder_refusal(&state, &folder)
                .or_else(|| mcp.as_deref().and_then(passing_place).map(str::to_owned)),
            mcp_path: mcp.map(|p| p.to_string_lossy().into_owned()),
            folder: folder.to_string_lossy().into_owned(),
            default_folder: default_folder().map(|p| p.to_string_lossy().into_owned()),
            hosts_service: state.with_service(|_| ()).is_some(),
            env: this_env()
                .into_iter()
                .map(|(name, value)| EnvVar { name, value })
                .collect(),
            terminals: terminals(os),
            register,
        })
    })
    .await
}

fn server() -> AppResult<Server> {
    let command = lookup::mcp_server().ok_or_else(|| {
        AppError::new(ErrorKind::NotFound, "wreckordbox-mcp was not found beside the app or on the PATH, so the agent would have no way to reach the Library.")
    })?;
    if let Some(why) = passing_place(&command) {
        return Err(AppError::new(ErrorKind::ReadOnly, why));
    }
    Ok(Server {
        command,
        env: this_env(),
    })
}

/// The folder, resolved (so plan, write and launch all use the place that
/// was checked), when it may be used and none of `names` in it is a link.
fn usable_folder<'a>(
    state: &AppState,
    folder: Option<String>,
    names: impl IntoIterator<Item = &'a str>,
) -> AppResult<PathBuf> {
    let folder = folder_or_default(folder)?;
    if let Some(why) = folder_refusal(state, &folder) {
        return Err(AppError::new(ErrorKind::ReadOnly, why));
    }
    let resolved = files::resolved(&folder)
        .ok_or_else(|| AppError::new(ErrorKind::ReadOnly, "Choose a folder by its full path."))?;
    files::no_links(&resolved, names).map_err(|why| AppError::new(ErrorKind::ReadOnly, why))?;
    Ok(resolved)
}

/// The launcher's files, relative to the folder.
const LAUNCH_NAMES: [&str; 2] = [
    ".wreckordbox/start-assistant.command",
    ".wreckordbox/first-message.txt",
];

/// What Set up folder would write, for the DJ to see first.
#[tauri::command]
pub async fn assistant_plan(
    state: tauri::State<'_, Arc<AppState>>,
    agent: Agent,
    folder: Option<String>,
) -> AppResult<Vec<PlannedFile>> {
    let state = Arc::clone(&state);
    crate::commands::blocking("assistant_plan", move || {
        let folder = usable_folder(&state, folder, files::written_names(agent))?;
        files::plan_folder(&folder, agent, &server()?)
            .map_err(|why| AppError::new(ErrorKind::Malformed, why))
    })
    .await
}

/// Writes what [`assistant_plan`] showed, if every file still holds what
/// it held then (`seen`). Not a Library edit: files in the DJ's folder only.
#[tauri::command]
pub async fn assistant_set_up(
    state: tauri::State<'_, Arc<AppState>>,
    agent: Agent,
    folder: Option<String>,
    seen: Vec<Seen>,
) -> AppResult<Vec<PlannedFile>> {
    let state = Arc::clone(&state);
    crate::commands::blocking("assistant_set_up", move || {
        let folder = usable_folder(&state, folder, files::written_names(agent))?;
        let done = files::set_up_folder(&folder, agent, &server()?, &seen)
            .map_err(|why| AppError::new(ErrorKind::Conflict, why))?;
        tracing::info!(agent = ?agent, folder = %folder.display(), "assistant folder set up");
        Ok(done)
    })
    .await
}

/// What Open in terminal started, for the log and the pane.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Launched {
    pub argv: Vec<String>,
    pub script: String,
}

/// Writes the launcher and the starter prompt in the folder's `.wreckordbox`
/// and answers the terminal's argument vector (`argv_for` the launcher),
/// without starting anything. `path_dirs` go on the launcher's `PATH`. A
/// link among those files is refused, never written through.
///
/// # Errors
///
/// The agent or the terminal cannot be found, or the files cannot be written.
pub fn prepare_launch(
    folder: &Path,
    agent: Agent,
    runs: &Runs,
    path_dirs: &[PathBuf],
    prompt: &str,
    argv_for: impl FnOnce(&Path) -> Result<Vec<String>, String>,
) -> Result<Launched, String> {
    let text = launch::launcher_script(runs, agent, path_dirs)?;
    files::no_links(folder, LAUNCH_NAMES)?;
    let dir = folder.join(launch::FOLDER);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not make {}: {e}", launch::FOLDER))?;
    let script = dir.join(launch::SCRIPT);
    files::replace_folder_file(&dir.join(launch::PROMPT), prompt)
        .map_err(|e| format!("Could not write the starter prompt: {e}"))?;
    files::replace_folder_file(&script, &text)
        .map_err(|e| format!("Could not write the launcher: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    let argv = argv_for(&script)?;
    Ok(Launched {
        argv,
        script: script.to_string_lossy().into_owned(),
    })
}

/// The folders the launcher puts on `PATH`: where the agent was found,
/// then the usual install folders.
fn launch_path(agent_path: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = agent_path
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .collect();
    dirs.extend(lookup::usual_dirs(dirs::home_dir().as_deref()));
    dirs
}

/// Sources environment variables to set on the launched terminal process when
/// the DJ turned on "Give the assistant my Sources keys". Empty when off;
/// never written into any file in the working folder.
pub fn sources_launch_env(
    pass_sources_keys: bool,
    sources_path: Option<&Path>,
) -> Result<BTreeMap<String, String>, String> {
    if !pass_sources_keys {
        return Ok(BTreeMap::new());
    }
    let Some(path) = sources_path else {
        return Ok(BTreeMap::new());
    };
    wreckordbox_sources::env_vars(path).map_err(|e| e.to_string())
}

/// Opens a terminal in the working folder running the agent with `prompt`
/// as its first message. Only on the DJ's click; only the terminal chosen,
/// running the launcher written here.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn assistant_launch(
    state: tauri::State<'_, Arc<AppState>>,
    agent: Agent,
    custom_command: Option<String>,
    folder: Option<String>,
    prompt: String,
    terminal: Terminal,
    terminal_command: Option<String>,
    pass_sources_keys: Option<bool>,
) -> AppResult<Launched> {
    let state = Arc::clone(&state);
    crate::commands::blocking("assistant_launch", move || {
        let refuse = |why: String| AppError::new(ErrorKind::NotFound, why);
        let mut names = files::written_names(agent);
        names.extend(LAUNCH_NAMES);
        let folder = usable_folder(&state, folder, names)?;
        // Every file Set up writes must be there: without its MCP
        // configuration the agent could not reach the Library, and without
        // its notes it would not know the DJ's rules.
        let plan = files::plan_folder(&folder, agent, &server()?).map_err(refuse)?;
        if !files::is_set_up(&plan) {
            return Err(refuse(format!(
                "Set up the folder for {} first.",
                agent.label()
            )));
        }
        let command = agent_command(agent, custom_command.as_deref());
        let program = lookup::program_of(&command);
        let found = find_agent(agent, &command).ok_or_else(|| {
            refuse(if agent == Agent::Custom {
                format!("{program} was not found.")
            } else if agent == Agent::ClaudeDesktop {
                "The Claude desktop app was not found. Install it first.".into()
            } else {
                format!("{command} was not found. Install it first.")
            })
        })?;
        if agent == Agent::ClaudeDesktop {
            let link = launch::claude_desktop_link(&folder, &prompt);
            let argv = match Os::current() {
                Os::Mac => vec!["/usr/bin/open".to_owned(), link],
                Os::Linux => vec!["xdg-open".to_owned(), link],
            };
            tracing::info!(folder = %folder.display(), "opening the assistant in the Claude desktop app");
            launch::start_terminal(&argv, &folder, &BTreeMap::new(), Duration::from_secs(10))
                .map_err(refuse)?;
            return Ok(Launched { argv, script: String::new() });
        }
        let path_dirs = launch_path(&found);
        let runs = match agent {
            Agent::Custom => Runs::CommandLine(command),
            _ => Runs::Program(found),
        };
        let os = Os::current();
        let terminal_command = terminal_command.unwrap_or_default();
        let (terminal, program) = match (os, terminal) {
            (Os::Linux, Terminal::Auto) => {
                let (t, p) = auto_terminal().ok_or_else(|| {
                    refuse("No terminal was found. Choose one, or type a Terminal command.".into())
                })?;
                (t, Some(p))
            }
            (_, Terminal::Custom) => {
                let name = lookup::program_of(&terminal_command);
                (
                    Terminal::Custom,
                    Some(
                        lookup::find(&name)
                            .ok_or_else(|| refuse(format!("The terminal {name} was not found.")))?,
                    ),
                )
            }
            (Os::Linux, t) => (
                t,
                Some(
                    t.program()
                        .and_then(lookup::find)
                        .ok_or_else(|| refuse(format!("{} was not found.", t.label())))?,
                ),
            ),
            (Os::Mac, Terminal::Iterm) if !launch::iterm_installed(dirs::home_dir().as_deref()) => {
                return Err(refuse(
                    "iTerm was not found. Choose another terminal.".into(),
                ));
            }
            (Os::Mac, t) => (t, None),
        };
        let sources_env = sources_launch_env(
            pass_sources_keys.unwrap_or(false),
            wreckordbox_sources::sources_file().as_deref(),
        )
        .map_err(|why| AppError::new(ErrorKind::Malformed, why))?;
        let launched = prepare_launch(&folder, agent, &runs, &path_dirs, &prompt, |script| {
            launch::terminal_argv(os, terminal, program.as_deref(), &terminal_command, script)
        })
        .map_err(refuse)?;
        tracing::info!(argv = ?launched.argv, "opening the assistant in a terminal");
        // macOS `open` answers at once (non-zero when the app is missing);
        // a Linux terminal or the DJ's own keeps running while it is open.
        let budget = if os == Os::Mac && terminal != Terminal::Custom {
            Duration::from_secs(10)
        } else {
            Duration::from_secs(1)
        };
        launch::start_terminal(&launched.argv, &folder, &sources_env, budget).map_err(refuse)?;
        Ok(launched)
    })
    .await
}

/// Adds the wreckordbox server to Antigravity's own settings, for every
/// folder (`agy mcp add`): only when the DJ clicks the button that says so.
/// Answers what `agy` printed.
#[tauri::command]
pub async fn assistant_register(agent: Agent) -> AppResult<String> {
    crate::commands::blocking("assistant_register", move || {
        let refuse = |why: String| AppError::new(ErrorKind::NotFound, why);
        if agent != Agent::Antigravity {
            return Err(refuse(format!("{} is set up in the folder only.", agent.label())));
        }
        let agy = lookup::find("agy").ok_or_else(|| refuse("agy was not found. Install it first.".into()))?;
        let registration = antigravity_registration(&agy, &server()?);
        let (program, args) = registration
            .argv
            .split_first()
            .ok_or_else(|| refuse("Nothing to run.".into()))?;
        let output = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| refuse(format!("Could not run agy: {e}")))?;
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .trim()
        .to_owned();
        tracing::info!(argv = ?registration.argv, ok = output.status.success(), "added the wreckordbox server to Antigravity's settings");
        if output.status.success() {
            Ok(said)
        } else {
            Err(AppError::new(ErrorKind::Internal, format!("agy mcp add failed: {said}")))
        }
    })
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn only_the_variables_set_for_this_app_are_passed_on() {
        assert!(
            passed_env(|_| None).is_empty(),
            "a default install writes none"
        );
        let env = passed_env(|name| match name {
            "RBXPORT_OPTIONS" => Some("/tmp/fixture/options.json".into()),
            "WRECKORDBOX_RUNTIME_DIR" => Some(String::new()),
            "HOME" => Some("/home/dj".into()),
            _ => None,
        });
        assert_eq!(
            env,
            BTreeMap::from([(
                "RBXPORT_OPTIONS".to_owned(),
                "/tmp/fixture/options.json".to_owned()
            )])
        );
    }

    #[test]
    fn the_agents_run_their_own_commands() {
        assert_eq!(agent_command(Agent::Claude, Some("ignored")), "claude");
        assert_eq!(agent_command(Agent::Codex, None), "codex");
        assert_eq!(agent_command(Agent::Antigravity, None), "agy");
        assert_eq!(agent_command(Agent::Grok, None), "grok");
        assert_eq!(
            agent_command(Agent::Custom, Some("  aider --x ")),
            "aider --x"
        );
    }

    #[test]
    fn preparing_a_launch_writes_the_launcher_and_prompt_and_answers_the_argv_without_starting_anything(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("my 'assistant'");
        std::fs::create_dir(&folder).unwrap();
        let prompt = "Hello \"agent\"\n$(nothing) ñ";
        for (os, terminal, program, first) in [
            (Os::Mac, Terminal::MacTerminal, None, "/usr/bin/open"),
            (
                Os::Linux,
                Terminal::Ghostty,
                Some(Path::new("/usr/bin/ghostty")),
                "/usr/bin/ghostty",
            ),
        ] {
            let launched = prepare_launch(
                &folder,
                Agent::Claude,
                &Runs::Program("/opt/claude".into()),
                &[PathBuf::from("/opt")],
                prompt,
                |script| launch::terminal_argv(os, terminal, program, "", script),
            )
            .unwrap();
            assert_eq!(launched.argv[0], first);
            assert_eq!(launched.argv.last().unwrap(), &launched.script);
            assert!(launched
                .script
                .ends_with(".wreckordbox/start-assistant.command"));
        }
        assert_eq!(
            std::fs::read_to_string(folder.join(".wreckordbox/first-message.txt")).unwrap(),
            prompt
        );
        let script =
            std::fs::read_to_string(folder.join(".wreckordbox/start-assistant.command")).unwrap();
        assert!(
            !script.contains("Hello"),
            "the prompt is read from its file"
        );
        assert!(
            !script.contains("assistant'"),
            "the folder is not written into the launcher"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_launcher_file_that_is_a_link_is_refused_and_its_target_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("work");
        std::fs::create_dir_all(folder.join(".wreckordbox")).unwrap();
        let target = dir.path().join("library-file");
        std::fs::write(&target, "the DJ's").unwrap();
        std::os::unix::fs::symlink(&target, folder.join(".wreckordbox/first-message.txt")).unwrap();
        let why = prepare_launch(
            &folder,
            Agent::Claude,
            &Runs::Program("/opt/claude".into()),
            &[],
            "hi",
            |_| Ok(vec!["/usr/bin/true".into()]),
        )
        .unwrap_err();
        assert!(why.contains("link"), "{why}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "the DJ's");
    }

    #[test]
    fn antigravitys_own_settings_get_the_server_by_agy_mcp_add_with_flags_before_the_name() {
        let server = files::Server {
            command: PathBuf::from("/Apps/wreckordbox.app/Contents/MacOS/wreckordbox-mcp"),
            env: BTreeMap::from([("RBXPORT_TEST".to_owned(), "1".to_owned())]),
        };
        let r = antigravity_registration(Path::new("/opt/bin/agy"), &server);
        assert_eq!(
            r.argv,
            [
                "/opt/bin/agy",
                "mcp",
                "add",
                "-e",
                "RBXPORT_TEST=1",
                "wreckordbox",
                "--",
                "/Apps/wreckordbox.app/Contents/MacOS/wreckordbox-mcp"
            ]
        );
        assert_eq!(
            r.shown,
            "/opt/bin/agy mcp add -e RBXPORT_TEST=1 wreckordbox -- /Apps/wreckordbox.app/Contents/MacOS/wreckordbox-mcp"
        );
        let spaced = files::Server {
            command: PathBuf::from("/My Apps/wreckordbox-mcp"),
            env: BTreeMap::new(),
        };
        assert!(antigravity_registration(Path::new("/agy"), &spaced)
            .shown
            .ends_with("-- '/My Apps/wreckordbox-mcp'"));
    }

    #[cfg(unix)]
    #[test]
    fn sources_keys_reach_the_launched_process_only_when_enabled_and_never_enter_folder_files() {
        use std::os::unix::fs::PermissionsExt;

        fn walk_files(root: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(root).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk_files(&path, found);
                } else if path.is_file() {
                    found.push(path);
                }
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let sources_file = dir.path().join("config").join("sources.json");
        let secrets = [
            ("musicbrainz", "contact", "dj@example.test"),
            ("acoustid", "application_key", "acoustid-app-key-999"),
            ("acoustid", "user_key", "acoustid-user-key-888"),
            ("discogs", "token", "discogs-secret-token-777"),
        ];
        for (source, field, value) in secrets {
            wreckordbox_sources::save_source(
                &sources_file,
                source,
                &BTreeMap::from([(field.into(), value.into())]),
            )
            .unwrap();
        }

        // Set up a working folder (including .mcp.json, AGENTS.md, CLAUDE.md).
        let folder = dir.path().join("work");
        std::fs::create_dir(&folder).unwrap();
        let server = files::Server {
            command: PathBuf::from("/opt/bin/wreckordbox-mcp"),
            env: BTreeMap::new(),
        };
        let plan = files::plan_folder(&folder, Agent::Claude, &server).unwrap();
        let seen: Vec<Seen> = plan
            .iter()
            .map(|p| Seen {
                name: p.name.clone(),
                before: p.before.clone(),
            })
            .collect();
        files::set_up_folder(&folder, Agent::Claude, &server, &seen).unwrap();

        // A stand-in agent that writes the four Sources env vars to a file.
        let env_out = dir.path().join("seen-env.txt");
        let agent = dir.path().join("fake-agent");
        std::fs::write(
            &agent,
            format!(
                "#!/bin/sh\nprintf 'MB=%s\\nAK=%s\\nAU=%s\\nDT=%s\\n' \
                 \"$WRECKORDBOX_MUSICBRAINZ_CONTACT\" \
                 \"$WRECKORDBOX_ACOUSTID_KEY\" \
                 \"$WRECKORDBOX_ACOUSTID_USER_KEY\" \
                 \"$WRECKORDBOX_DISCOGS_TOKEN\" > {}\n",
                launch::single_quoted(&env_out.to_string_lossy())
            ),
        )
        .unwrap();
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();

        let launched = prepare_launch(
            &folder,
            Agent::Claude,
            &Runs::Program(agent),
            &[],
            "hello",
            |script| Ok(vec!["/bin/sh".into(), script.to_string_lossy().into_owned()]),
        )
        .unwrap();

        // 1. Switch OFF: none of the variables reach the launched process.
        let off_env = sources_launch_env(false, Some(&sources_file)).unwrap();
        assert!(off_env.is_empty());
        launch::start_terminal(&launched.argv, &folder, &off_env, Duration::from_secs(5)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&env_out).unwrap(),
            "MB=\nAK=\nAU=\nDT=\n"
        );

        // 2. Switch ON: all four variables reach the launched process.
        let on_env = sources_launch_env(true, Some(&sources_file)).unwrap();
        assert_eq!(on_env.len(), 4);
        launch::start_terminal(&launched.argv, &folder, &on_env, Duration::from_secs(5)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&env_out).unwrap(),
            "MB=dj@example.test\nAK=acoustid-app-key-999\nAU=acoustid-user-key-888\nDT=discogs-secret-token-777\n"
        );

        // 3. Every file in the working folder contains none of the secrets.
        let mut written = Vec::new();
        walk_files(&folder, &mut written);
        assert_ne!(written.len(), 0);
        for path in written {
            let text = std::fs::read_to_string(&path).unwrap();
            for (_, _, secret) in secrets {
                assert!(
                    !text.contains(secret),
                    "{} must never contain secret values",
                    path.display()
                );
            }
        }
    }
}
