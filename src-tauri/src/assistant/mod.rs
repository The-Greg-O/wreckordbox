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
use std::process::{Command, Stdio};
use std::sync::Arc;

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
        Agent::Codex => "codex".into(),
        Agent::Custom => custom.unwrap_or("").trim().to_owned(),
    }
}

fn forbidden(state: &AppState) -> Forbidden {
    let library = state
        .location()
        .ok()
        .and_then(|l| l.master_db.parent().map(Path::to_path_buf));
    let sidecar = std::env::var_os(rbl_backup::sidecar_part::DIR_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            library
                .as_ref()
                .map(|l| l.join(rbl_backup::sidecar_part::FOLDER_NAME))
        });
    let mut app = vec![rbl_backup::state_dir()];
    if let Some(data) = dirs::data_dir() {
        app.push(data.join("wreckordbox"));
    }
    if let Ok(config) = wreckordbox_service::Config::from_env() {
        app.push(config.runtime_dir);
    }
    Forbidden {
        library,
        sidecar,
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
) -> AppResult<AssistantStatus> {
    let state = Arc::clone(&state);
    crate::commands::blocking("assistant_status", move || {
        let os = Os::current();
        let command = agent_command(agent, custom_command.as_deref());
        let agent_path =
            lookup::find(lookup::program_of(&command)).map(|p| p.to_string_lossy().into_owned());
        let folder = folder_or_default(folder)?;
        Ok(AssistantStatus {
            platform: if os == Os::Mac { "macos" } else { "linux" },
            agent_command: command,
            agent_path,
            mcp_path: lookup::mcp_server().map(|p| p.to_string_lossy().into_owned()),
            folder_problem: folder_refusal(&state, &folder),
            folder: folder.to_string_lossy().into_owned(),
            default_folder: default_folder().map(|p| p.to_string_lossy().into_owned()),
            hosts_service: state.with_service(|_| ()).is_some(),
            env: this_env()
                .into_iter()
                .map(|(name, value)| EnvVar { name, value })
                .collect(),
            terminals: terminals(os),
        })
    })
    .await
}

fn server() -> AppResult<Server> {
    let command = lookup::mcp_server().ok_or_else(|| {
        AppError::new(ErrorKind::NotFound, "wreckordbox-mcp was not found beside the app or on the PATH, so the agent would have no way to reach the Library.")
    })?;
    Ok(Server {
        command,
        env: this_env(),
    })
}

fn usable_folder(state: &AppState, folder: Option<String>) -> AppResult<PathBuf> {
    let folder = folder_or_default(folder)?;
    match folder_refusal(state, &folder) {
        Some(why) => Err(AppError::new(ErrorKind::ReadOnly, why)),
        None => Ok(folder),
    }
}

/// What Set up folder would write, for the DJ to see first.
#[tauri::command]
pub async fn assistant_plan(
    state: tauri::State<'_, Arc<AppState>>,
    agent: Agent,
    folder: Option<String>,
) -> AppResult<Vec<PlannedFile>> {
    let state = Arc::clone(&state);
    crate::commands::blocking("assistant_plan", move || {
        let folder = usable_folder(&state, folder)?;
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
        let folder = usable_folder(&state, folder)?;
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
/// without starting anything.
///
/// # Errors
///
/// The agent or the terminal cannot be found, or the files cannot be written.
pub fn prepare_launch(
    folder: &Path,
    agent: Agent,
    runs: &Runs,
    prompt: &str,
    argv_for: impl FnOnce(&Path) -> Result<Vec<String>, String>,
) -> Result<Launched, String> {
    let text = launch::launcher_script(runs, agent)?;
    let dir = folder.join(launch::FOLDER);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not make {}: {e}", launch::FOLDER))?;
    let script = dir.join(launch::SCRIPT);
    std::fs::write(dir.join(launch::PROMPT), prompt)
        .map_err(|e| format!("Could not write the starter prompt: {e}"))?;
    std::fs::write(&script, text).map_err(|e| format!("Could not write the launcher: {e}"))?;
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
) -> AppResult<Launched> {
    let state = Arc::clone(&state);
    crate::commands::blocking("assistant_launch", move || {
        let refuse = |why: String| AppError::new(ErrorKind::NotFound, why);
        let folder = usable_folder(&state, folder)?;
        // Without its MCP configuration the agent could not reach the Library.
        if !folder.join(files::config_name(agent)).is_file() {
            return Err(refuse(format!(
                "Set up the folder for {} first.",
                agent.label()
            )));
        }
        let command = agent_command(agent, custom_command.as_deref());
        let runs = match agent {
            Agent::Custom => {
                if lookup::find(lookup::program_of(&command)).is_none() {
                    return Err(refuse(format!(
                        "{} was not found.",
                        lookup::program_of(&command)
                    )));
                }
                Runs::CommandLine(command)
            }
            _ => Runs::Program(
                lookup::find(&command)
                    .ok_or_else(|| refuse(format!("{command} was not found. Install it first.")))?,
            ),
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
                let name = lookup::program_of(&terminal_command).to_owned();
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
            (Os::Mac, t) => (t, None),
        };
        let launched = prepare_launch(&folder, agent, &runs, &prompt, |script| {
            launch::terminal_argv(os, terminal, program.as_deref(), &terminal_command, script)
        })
        .map_err(refuse)?;
        tracing::info!(argv = ?launched.argv, "opening the assistant in a terminal");
        let (program, args) = launched
            .argv
            .split_first()
            .ok_or_else(|| refuse("Nothing to start.".into()))?;
        let mut child = Command::new(program)
            .args(args)
            .current_dir(&folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| refuse(format!("Could not open the terminal: {e}")))?;
        // Reaped when it exits (`open` at once; a Linux terminal when closed).
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(launched)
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
}
