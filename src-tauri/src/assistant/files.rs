//! The files Set up folder writes in the Assistant's working folder: the
//! agent's MCP configuration, pointing at this installation's
//! `wreckordbox-mcp` with the environment that reaches the window's own
//! Library, and a short `AGENTS.md` (with a `CLAUDE.md` importing it for
//! Claude Code). Nothing else. Each agent's file and format are the ones
//! its own `--help` and documentation give (see [`config_names`]).
//!
//! A plan is made first and shown; writing repeats the plan and refuses
//! when a file changed since it was shown. An existing file is never
//! replaced: `.mcp.json` and Codex's `config.toml` get the `wreckordbox`
//! server merged in (other servers kept), and an existing `AGENTS.md` or
//! `CLAUDE.md` is left as it is. None of this is a Library edit, and the
//! folder may not be inside the Library, the Sidecar, the app's state or
//! on a Stick.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The agent the folder is set up for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Agent {
    Claude,
    /// The Claude desktop app: its Code tab reads the folder as Claude Code does.
    ClaudeDesktop,
    Codex,
    /// Google's Antigravity CLI, `agy`.
    Antigravity,
    /// xAI's Grok CLI, `grok`.
    Grok,
    Custom,
}

impl Agent {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::ClaudeDesktop => "the Claude desktop app",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::Grok => "Grok",
            Self::Custom => "your agent",
        }
    }
}

/// The MCP server entry: the program and the environment it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub command: PathBuf,
    pub env: BTreeMap<String, String>,
}

/// The name the server is registered under.
pub const SERVER_NAME: &str = "wreckordbox";

/// What Set up does with one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    /// The file is not there and is written.
    Create,
    /// The file is there; the `wreckordbox` server is put into it, the rest kept.
    Merge,
    /// The file already says what it would.
    Unchanged,
    /// The file is there and is left as it is.
    Keep,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedFile {
    /// Relative to the folder, `/`-separated.
    pub name: String,
    pub action: Action,
    /// What the file holds now, when it is there.
    pub before: Option<String>,
    /// What it will hold (for `Keep`, what it holds).
    pub after: String,
}

/// The folders Set up refuses to write in, as this running app has them.
#[derive(Debug, Clone, Default)]
pub struct Forbidden {
    /// The Library's folders (the one `master.db` is in): the loaded one,
    /// and the one rekordbox is set to use, so a Library not loaded yet is
    /// refused as well.
    pub libraries: Vec<PathBuf>,
    pub sidecars: Vec<PathBuf>,
    /// The app's own folders: backup state, data, the service's socket folder.
    pub app: Vec<PathBuf>,
    /// The home folder itself (an `AGENTS.md` there speaks for every project in it).
    pub home: Option<PathBuf>,
}

/// `path` with its existing part resolved (links and all) and the rest
/// appended, so a folder not made yet compares as it will be. `None` for a
/// relative path or one with `..` in it.
#[must_use]
pub fn resolved(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let mut existing = path.to_path_buf();
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            let mut out = real;
            out.extend(rest.iter().rev());
            return Some(out);
        }
        rest.push(existing.file_name()?.to_os_string());
        existing = existing.parent()?.to_path_buf();
    }
}

fn within(path: &Path, folder: &Path) -> bool {
    resolved(folder).is_some_and(|folder| path.starts_with(folder))
}

/// Why the Assistant may not use `folder`, or `None` when it may.
/// `removable` answers whether a path is on a Stick or other removable drive.
#[must_use]
pub fn refusal(
    folder: &Path,
    forbidden: &Forbidden,
    removable: impl Fn(&Path) -> bool,
) -> Option<String> {
    let Some(path) = resolved(folder) else {
        return Some("Choose a folder by its full path.".into());
    };
    if path.parent().is_none() {
        return Some("Choose a folder of its own, not the top of the disk.".into());
    }
    if forbidden
        .home
        .as_deref()
        .and_then(resolved)
        .is_some_and(|home| home == path)
    {
        return Some("Choose a folder inside your home folder, not the home folder itself: the agent's notes there would apply to everything in it.".into());
    }
    if forbidden.libraries.is_empty() {
        return Some("No Library is known yet, so wreckordbox cannot tell whether that folder is in it. Open the Library first.".into());
    }
    if forbidden
        .libraries
        .iter()
        .any(|library| within(&path, library))
    {
        return Some("That folder is inside the Library. Choose one outside it: the agent's files never go in the Library.".into());
    }
    if forbidden
        .sidecars
        .iter()
        .any(|sidecar| within(&path, sidecar))
    {
        return Some("That folder is inside the Sidecar. Choose one outside it.".into());
    }
    if forbidden.app.iter().any(|app| within(&path, app)) {
        return Some("That folder is one of wreckordbox's own. Choose another.".into());
    }
    if removable(&path) {
        return Some("That folder is on a Stick or another removable drive. Choose a folder on this computer.".into());
    }
    None
}

/// Why wreckordbox will not write `name` (relative, `/`-separated) in
/// `folder`: a part of it that is there is a link, which a write would
/// follow out of the folder (into the Library or onto a Stick, say).
#[must_use]
pub fn link_refusal(folder: &Path, name: &str) -> Option<String> {
    let mut path = folder.to_path_buf();
    let mut shown = String::new();
    for part in name.split('/') {
        path.push(part);
        if !shown.is_empty() {
            shown.push('/');
        }
        shown.push_str(part);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Some(format!("{shown} in that folder is a link to somewhere else, and wreckordbox does not write through links. Remove the link, or choose another folder."));
            }
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

/// The first of `names` in `folder` that [`link_refusal`] refuses.
///
/// # Errors
///
/// Why, for the DJ.
pub fn no_links<'a>(folder: &Path, names: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    match names
        .into_iter()
        .find_map(|name| link_refusal(folder, name))
    {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// An MCP JSON file's entry for the server: `.mcp.json` as Claude Code
/// reads it (with `type`), or Antigravity's `mcp_config.json` (without).
fn json_entry(server: &Server, typed: bool) -> serde_json::Value {
    let mut entry = serde_json::json!({
        "command": server.command.to_string_lossy(),
        "args": [],
        "env": server.env,
    });
    if typed {
        if let Some(map) = entry.as_object_mut() {
            map.insert("type".into(), "stdio".into());
        }
    }
    entry
}

/// `.mcp.json` with the server in it: `before`'s other servers and keys kept.
///
/// # Errors
///
/// `before` is not a JSON object with an object of servers.
pub fn merged_mcp_json(before: Option<&str>, server: &Server) -> Result<String, String> {
    merged_json(before, ".mcp.json", json_entry(server, true))
}

fn merged_json(
    before: Option<&str>,
    file: &str,
    entry: serde_json::Value,
) -> Result<String, String> {
    let mut root = match before {
        None => serde_json::Map::new(),
        Some(text) if text.trim().is_empty() => serde_json::Map::new(),
        Some(text) => match serde_json::from_str::<serde_json::Value>(text) {
            Ok(serde_json::Value::Object(map)) => map,
            _ => return Err(format!("The folder's {file} is not a JSON object, so it was left alone. Fix or move it, then set up again.")),
        },
    };
    let servers = root
        .entry("mcpServers")
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    let Some(servers) = servers.as_object_mut() else {
        return Err(format!("The folder's {file} has an \"mcpServers\" that is not an object, so it was left alone."));
    };
    servers.insert(SERVER_NAME.into(), entry);
    let mut text = serde_json::to_string_pretty(&serde_json::Value::Object(root))
        .map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

fn toml_entry(server: &Server, enabled: bool) -> toml::Table {
    let mut entry = toml::Table::new();
    entry.insert(
        "command".into(),
        toml::Value::String(server.command.to_string_lossy().into_owned()),
    );
    entry.insert("args".into(), toml::Value::Array(Vec::new()));
    if enabled {
        // Grok writes `enabled = true` itself (`grok mcp add --scope project`).
        entry.insert("enabled".into(), toml::Value::Boolean(true));
    }
    if !server.env.is_empty() {
        let env: toml::Table = server
            .env
            .iter()
            .map(|(k, v)| (k.clone(), toml::Value::String(v.clone())))
            .collect();
        entry.insert("env".into(), toml::Value::Table(env));
    }
    entry
}

fn wrapped(entry: toml::Table) -> toml::Table {
    let mut servers = toml::Table::new();
    servers.insert(SERVER_NAME.into(), toml::Value::Table(entry));
    let mut root = toml::Table::new();
    root.insert("mcp_servers".into(), toml::Value::Table(servers));
    root
}

/// Codex's project `.codex/config.toml` with the server in it.
///
/// # Errors
///
/// As [`merged_toml`].
pub fn merged_codex_toml(before: Option<&str>, server: &Server) -> Result<String, String> {
    merged_toml(before, ".codex/config.toml", &toml_entry(server, false))
}

/// A TOML file with `[mcp_servers.wreckordbox]` (Codex's and Grok's
/// project configuration). A file without the server keeps its text and
/// comments and gets the server's tables added at the end; when that would
/// not be TOML (an inline `mcp_servers = { ... }` cannot take more tables)
/// or the file has a different `wreckordbox` server, it is written again
/// from what it holds, with the server in it (shown before it is written,
/// and losing its comments). What is answered always parses, holds every
/// other key and server the file had, and holds the server exactly.
///
/// # Errors
///
/// `before` is not TOML, its `mcp_servers` is not a table, or no valid
/// file could be made (nothing is written then).
pub fn merged_toml(before: Option<&str>, file: &str, ours: &toml::Table) -> Result<String, String> {
    let Some(text) = before.filter(|t| !t.trim().is_empty()) else {
        let out = toml::to_string(&wrapped(ours.clone())).map_err(|e| e.to_string())?;
        return checked_toml(out, &toml::Table::new(), ours, file);
    };
    let original: toml::Table = text
        .parse()
        .map_err(|_| format!("The folder's {file} is not valid TOML, so it was left alone. Fix or move it, then set up again."))?;
    let mut root = original.clone();
    let servers = root
        .entry("mcp_servers")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let Some(servers) = servers.as_table_mut() else {
        return Err(format!(
            "The folder's {file} has an mcp_servers that is not a table, so it was left alone."
        ));
    };
    let existing = servers.insert(SERVER_NAME.into(), toml::Value::Table(ours.clone()));
    if existing.as_ref().and_then(toml::Value::as_table) == Some(ours) {
        return Ok(text.to_owned());
    }
    // Written again from what it holds, with the server replaced or added.
    let rewritten = || {
        let out = toml::to_string(&root).map_err(|e| e.to_string())?;
        checked_toml(out, &original, ours, file)
    };
    if existing.is_some() {
        return rewritten();
    }
    // No server of ours yet: the text kept, our tables added at the end.
    let addition = toml::to_string(&wrapped(ours.clone())).map_err(|e| e.to_string())?;
    let mut appended = text.to_owned();
    if !appended.ends_with('\n') {
        appended.push('\n');
    }
    appended.push('\n');
    appended.push_str(&addition);
    checked_toml(appended, &original, ours, file).or_else(|_| rewritten())
}

/// `out` when it parses as TOML, keeps every key of `original` but our
/// server as it was, and holds our server exactly; else a refusal.
fn checked_toml(
    out: String,
    original: &toml::Table,
    ours: &toml::Table,
    file: &str,
) -> Result<String, String> {
    let refused = || {
        format!("wreckordbox could not add its server to the folder's {file} and keep the file readable, so nothing was written. Add it by hand, or move the file and set up again.")
    };
    let parsed: toml::Table = out.parse().map_err(|_| refused())?;
    let servers = parsed.get("mcp_servers").and_then(toml::Value::as_table);
    if servers
        .and_then(|s| s.get(SERVER_NAME))
        .and_then(toml::Value::as_table)
        != Some(ours)
    {
        return Err(refused());
    }
    for (key, value) in original {
        let kept = if key == "mcp_servers" {
            value.as_table().is_some_and(|before| {
                before.iter().all(|(name, server)| {
                    name == SERVER_NAME || servers.and_then(|s| s.get(name)) == Some(server)
                })
            })
        } else {
            parsed.get(key) == Some(value)
        };
        if !kept {
            return Err(refused());
        }
    }
    Ok(out)
}

/// Where the agent guide is published.
pub const GUIDE_URL: &str =
    "https://github.com/The-Greg-O/wreckordbox/blob/main/docs/agents/guide.md";

/// The working folder's `AGENTS.md`: the rules of `docs/agents/guide.md`,
/// in short, for an agent driving the Library through the MCP tools.
#[must_use]
pub fn agents_md() -> String {
    format!(
        "# Helping a DJ with their wreckordbox Library

You are helping a DJ manage their wreckordbox Library (a rekordbox-compatible
DJ library) through the `wreckordbox` MCP tools. This folder is your working
folder; your own files go here, never in the Library. The tools are the only
way you reach the Library: read each tool's description before you use it.
The full guide for agents is at {GUIDE_URL}; read it in pieces with the
`read_guide` tool (its table of contents, one section, a search).

## First, say where you are

- At the start of every session call `read_status`, and say in your first
  answer, in one line, which Library and build you are working on (\"Working
  on Your Library at <path>, build 0.1.0 of 2026-12-01\").
- If it says no window is open on this Library while the DJ has a window
  open, or gives a warning (a newer build is installed, the service is
  another build), stop and tell the DJ before you change anything: this
  folder may point at another Library or an old build.
- `read_status` gives the guide's version. When it is later than the one
  you last read, call `read_guide` with `since` set to yours: it answers
  only the sections that changed.

## How to work

- Propose first. Read what you need, then tell the DJ what you would change:
  show the dry run when the tool has one, or describe the change. Wait for
  the DJ's yes before you change anything.
- Make the change as one Run (start one, pass its id to every change,
  finish it), so the DJ sees in one place what you changed, with every value
  before and after, and can undo the whole Run (Unwind).
- The DJ may tell you to go ahead with a kind of change from then on (\"tag
  the rest of Intake the same way\"). Then do that kind without asking each
  time, still as Runs, and say what you did. This never covers the DJ's own
  decisions below: ask for each of those every time.
- Record your work with your own agent source (`agent:<your name>`).
  Never claim to be the DJ: `--source dj` records a change as the DJ's own
  hand.
- When a tool refuses, tell the DJ the error's message. Do not retry the
  same change in another way to get round a refusal.
- When recording a Fact answers a warning (the DJ already rejected that
  value: it is recorded but not shown), or a proposal of yours is marked
  stale (`read_facts_stale`), say so. Measure again or propose a different
  value; do not record the same one again.
- A read that fails with a lost Library service was already asked twice:
  the window may be restarting. A change that fails that way may have been
  made: read the state back before you repeat it.

## Library Protection

Library Protection is on by default. While it is on, every change to the
Library is refused: that is the DJ saying \"not now\". Reading still works.
Never turn Library Protection off unless the DJ asked you to. Turning it
back on is always safe.

## The DJ's decisions, never yours

- Never unlock a Stick unless the DJ asked for that Stick, by name, to be
  unlocked.
- Never clear a Projection barrier unless the DJ asked for that barrier to
  be cleared.
- Never accept, reject or reopen a waiting Fact unless the DJ asked for that
  decision.
- Never discard a Ledger spill (`runs spills discard`), and never replay one
  with a manifest you made up: a replay manifest must repeat the source, Run
  and kind the Ledger already recorded; never substitute the DJ or guess.
- Never run a real stem separation without the DJ asking: it takes over
  twenty minutes a track.
- Never restore a backup, remove tracks, remove cues, or delete or merge
  MyTags without the DJ asking: these are destructive. Removed cues come
  back only with the DJ's Undo in the window, not with Unwind.
- Preview before you write to a Stick: show the DJ the dry run of that load
  first.
"
    )
}

/// `CLAUDE.md`: Claude Code reads it, and it reads `AGENTS.md`.
pub const CLAUDE_MD: &str = "@AGENTS.md\n";

/// Antigravity's plugin folder in the working folder. `agy` documents
/// `.agents/plugins/<name>/` (a `plugin.json` and an `mcp_config.json`) as
/// a workspace customization; its own MCP file is user-wide only.
pub const ANTIGRAVITY_PLUGIN: &str = ".agents/plugins/wreckordbox";

/// The files that carry the MCP configuration for `agent`, relative to the
/// folder, each from the agent's own help or documentation:
/// - Claude Code (and Custom): `.mcp.json`, `mcpServers` with `type`.
/// - Codex: `.codex/config.toml`, `[mcp_servers.<name>]`, read for a
///   folder Codex was told to trust.
/// - Antigravity: a workspace plugin, `plugin.json` and `mcp_config.json`
///   (`mcpServers`: `command`, `args`, `env`).
/// - Grok: `.grok/config.toml`, as `grok mcp add --scope project` writes it.
#[must_use]
pub fn config_names(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::Claude | Agent::ClaudeDesktop | Agent::Custom => &[".mcp.json"],
        Agent::Codex => &[".codex/config.toml"],
        Agent::Antigravity => &[
            ".agents/plugins/wreckordbox/plugin.json",
            ".agents/plugins/wreckordbox/mcp_config.json",
        ],
        Agent::Grok => &[".grok/config.toml"],
    }
}

/// The notes files Set up writes for `agent`, with what they hold.
fn notes_files(agent: Agent) -> Vec<(&'static str, String)> {
    let mut notes = vec![("AGENTS.md", agents_md())];
    if matches!(agent, Agent::Claude | Agent::ClaudeDesktop) {
        notes.push(("CLAUDE.md", CLAUDE_MD.to_owned()));
    }
    notes
}

/// Every file Set up writes for `agent`.
#[must_use]
pub fn written_names(agent: Agent) -> Vec<&'static str> {
    let mut names = config_names(agent).to_vec();
    names.extend(notes_files(agent).into_iter().map(|(name, _)| name));
    names
}

/// The plugin manifest Antigravity needs beside its `mcp_config.json`.
fn antigravity_manifest() -> String {
    let mut text = serde_json::to_string_pretty(&serde_json::json!({
        "name": SERVER_NAME,
        "version": "1.0.0",
    }))
    .unwrap_or_default();
    text.push('\n');
    text
}

/// What the configuration file `name` should hold for `agent`, from what
/// it holds now.
fn config_after(
    agent: Agent,
    name: &str,
    before: Option<&str>,
    server: &Server,
) -> Result<String, String> {
    match (agent, name.rsplit('/').next().unwrap_or(name)) {
        (Agent::Claude | Agent::ClaudeDesktop | Agent::Custom, _) => {
            merged_mcp_json(before, server)
        }
        (Agent::Codex, _) => merged_codex_toml(before, server),
        (Agent::Grok, _) => merged_toml(before, name, &toml_entry(server, true)),
        (Agent::Antigravity, "plugin.json") => Ok(match before {
            // The DJ's own manifest for this plugin, if they wrote one, stays.
            Some(text)
                if serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v.is_object()) =>
            {
                text.to_owned()
            }
            _ => antigravity_manifest(),
        }),
        (Agent::Antigravity, _) => merged_json(before, name, json_entry(server, false)),
    }
}

fn read_folder_file(folder: &Path, name: &str) -> Result<Option<String>, String> {
    match std::fs::read(folder.join(name)) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| format!("The folder's {name} is not text, so it was left alone.")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Could not read {name}: {e}")),
    }
}

/// What Set up would do in `folder` for `agent`.
///
/// # Errors
///
/// A file there could not be read, or a configuration there could not be
/// understood (it is then left alone).
pub fn plan_folder(
    folder: &Path,
    agent: Agent,
    server: &Server,
) -> Result<Vec<PlannedFile>, String> {
    no_links(folder, written_names(agent))?;
    let mut files = Vec::new();
    for &name in config_names(agent) {
        let before = read_folder_file(folder, name)?;
        let after = config_after(agent, name, before.as_deref(), server)?;
        let action = match &before {
            None => Action::Create,
            Some(text) if *text == after => Action::Unchanged,
            Some(_) => Action::Merge,
        };
        files.push(PlannedFile {
            name: name.into(),
            action,
            before,
            after,
        });
    }
    for (name, text) in notes_files(agent) {
        let before = read_folder_file(folder, name)?;
        let (action, after) = match &before {
            None => (Action::Create, text),
            Some(existing) if *existing == text => (Action::Unchanged, text),
            Some(existing) => (Action::Keep, existing.clone()),
        };
        files.push(PlannedFile {
            name: name.into(),
            action,
            before,
            after,
        });
    }
    Ok(files)
}

/// Whether `plan` leaves nothing to write: every file Set up writes is
/// there and says what it should (a notes file the DJ wrote counts).
#[must_use]
pub fn is_set_up(plan: &[PlannedFile]) -> bool {
    !plan.is_empty()
        && plan
            .iter()
            .all(|f| matches!(f.action, Action::Unchanged | Action::Keep))
}

/// The DJ's view of a file when the plan was shown: its name and what it held.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    pub name: String,
    pub before: Option<String>,
}

/// Carries out the plan for `folder`, after checking every file still holds
/// what the DJ was shown (`seen`). Answers what was done.
///
/// # Errors
///
/// A file changed since it was shown, or a write failed. A file made in
/// the meantime is never replaced.
pub fn set_up_folder(
    folder: &Path,
    agent: Agent,
    server: &Server,
    seen: &[Seen],
) -> Result<Vec<PlannedFile>, String> {
    let files = plan_folder(folder, agent, server)?;
    for file in &files {
        let shown = seen.iter().find(|s| s.name == file.name);
        if shown.is_none_or(|s| s.before != file.before) {
            return Err(format!("{} changed since it was shown. Nothing was written; look at what Set up will do again.", file.name));
        }
    }
    std::fs::create_dir_all(folder).map_err(|e| format!("Could not make the folder: {e}"))?;
    for file in &files {
        // Again right before writing: a link made since the plan is refused.
        if let Some(why) = link_refusal(folder, &file.name) {
            return Err(why);
        }
        let path = folder.join(&file.name);
        match file.action {
            Action::Create => {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("Could not make {}: {e}", file.name))?;
                }
                // `create_new`: one made since the plan is kept, not replaced.
                let mut out = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .map_err(|e| format!("Could not write {}: {e}", file.name))?;
                out.write_all(file.after.as_bytes())
                    .map_err(|e| format!("Could not write {}: {e}", file.name))?;
            }
            Action::Merge => replace_folder_file(&path, &file.after)
                .map_err(|e| format!("Could not write {}: {e}", file.name))?,
            Action::Unchanged | Action::Keep => {}
        }
    }
    Ok(files)
}

/// Writes `text` beside `path` and moves it into place, so a reader never
/// sees half a file.
/// A link at `path` is replaced, never followed.
pub fn replace_folder_file(path: &Path, text: &str) -> std::io::Result<()> {
    let folder = path.parent().unwrap_or_else(|| Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
    temporary.write_all(text.as_bytes())?;
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.is_file() {
            let _ = std::fs::set_permissions(temporary.path(), meta.permissions());
        }
    }
    temporary.persist(path).map(|_| ()).map_err(|e| e.error)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn server() -> Server {
        Server {
            command: PathBuf::from("/Applications/wreckordbox.app/Contents/MacOS/wreckordbox-mcp"),
            env: BTreeMap::new(),
        }
    }

    fn seen(files: &[PlannedFile]) -> Vec<Seen> {
        files
            .iter()
            .map(|f| Seen {
                name: f.name.clone(),
                before: f.before.clone(),
            })
            .collect()
    }

    fn text(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_fresh_folder_gets_the_mcp_json_agents_md_and_claude_md_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("wreckordbox-assistant");
        let planned = plan_folder(&folder, Agent::Claude, &server()).unwrap();
        assert!(planned.iter().all(|f| f.action == Action::Create));
        set_up_folder(&folder, Agent::Claude, &server(), &seen(&planned)).unwrap();
        let mut names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, [".mcp.json", "AGENTS.md", "CLAUDE.md"]);
        let config: serde_json::Value =
            serde_json::from_str(&text(&folder.join(".mcp.json"))).unwrap();
        assert_eq!(
            config,
            serde_json::json!({"mcpServers": {"wreckordbox": {
                "type": "stdio",
                "command": "/Applications/wreckordbox.app/Contents/MacOS/wreckordbox-mcp",
                "args": [], "env": {}}}})
        );
        assert_eq!(text(&folder.join("CLAUDE.md")), "@AGENTS.md\n");
        let agents = text(&folder.join("AGENTS.md"));
        for rule in [
            "unlock a Stick",
            "Projection barrier",
            "waiting Fact",
            "turn Library Protection off",
            "remove tracks",
            "agent:",
            "dry run",
            "on by default",
            "Propose first",
            "Wait for",
            "one Run",
            "undo the whole Run (Unwind)",
            "go ahead with a kind of change from then on",
            "ask for each of those every time",
            "runs spills discard",
            "a manifest you made up",
            "Never claim to be the DJ",
            "stem separation",
            "call `read_status`",
            "which Library and build you are working on",
            "`read_guide` with `since`",
            GUIDE_URL,
        ] {
            assert!(agents.contains(rule), "AGENTS.md says {rule}");
        }
        // A second Set up changes nothing.
        let again = plan_folder(&folder, Agent::Claude, &server()).unwrap();
        assert!(
            again.iter().all(|f| f.action == Action::Unchanged),
            "{again:?}"
        );
    }

    #[test]
    fn the_environment_set_for_this_app_is_written_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let mut with_env = server();
        with_env
            .env
            .insert("RBXPORT_OPTIONS".into(), "/tmp/x/options.json".into());
        with_env
            .env
            .insert("WRECKORDBOX_RUNTIME_DIR".into(), "/tmp/rt".into());
        let planned = plan_folder(dir.path(), Agent::Claude, &with_env).unwrap();
        let config: serde_json::Value = serde_json::from_str(&planned[0].after).unwrap();
        assert_eq!(
            config["mcpServers"]["wreckordbox"]["env"],
            serde_json::json!({"RBXPORT_OPTIONS": "/tmp/x/options.json", "WRECKORDBOX_RUNTIME_DIR": "/tmp/rt"})
        );
    }

    #[test]
    fn an_existing_mcp_json_keeps_its_other_servers_and_is_shown_before_it_is_merged() {
        let dir = tempfile::tempdir().unwrap();
        let existing = r#"{"mcpServers": {"other": {"command": "other-mcp"}}, "extra": 1}"#;
        std::fs::write(dir.path().join(".mcp.json"), existing).unwrap();
        let planned = plan_folder(dir.path(), Agent::Claude, &server()).unwrap();
        assert_eq!(planned[0].action, Action::Merge);
        assert_eq!(planned[0].before.as_deref(), Some(existing));
        set_up_folder(dir.path(), Agent::Claude, &server(), &seen(&planned)).unwrap();
        let config: serde_json::Value =
            serde_json::from_str(&text(&dir.path().join(".mcp.json"))).unwrap();
        assert_eq!(
            config["mcpServers"]["other"],
            serde_json::json!({"command": "other-mcp"})
        );
        assert_eq!(config["extra"], 1);
        assert!(config["mcpServers"]["wreckordbox"]["command"]
            .as_str()
            .unwrap()
            .ends_with("wreckordbox-mcp"));
    }

    #[test]
    fn an_mcp_json_that_cannot_be_read_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        for broken in ["{not json", "[1, 2]", r#"{"mcpServers": 3}"#] {
            std::fs::write(dir.path().join(".mcp.json"), broken).unwrap();
            assert!(
                plan_folder(dir.path(), Agent::Claude, &server()).is_err(),
                "{broken}"
            );
            assert_eq!(text(&dir.path().join(".mcp.json")), broken);
        }
    }

    #[test]
    fn existing_notes_are_kept_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("AGENTS.md"), "my own notes\n").unwrap();
        std::fs::write(dir.path().join("CLAUDE.md"), "mine too\n").unwrap();
        let planned = plan_folder(dir.path(), Agent::Claude, &server()).unwrap();
        assert_eq!(planned[1].action, Action::Keep);
        assert_eq!(planned[2].action, Action::Keep);
        set_up_folder(dir.path(), Agent::Claude, &server(), &seen(&planned)).unwrap();
        assert_eq!(text(&dir.path().join("AGENTS.md")), "my own notes\n");
        assert_eq!(text(&dir.path().join("CLAUDE.md")), "mine too\n");
    }

    #[test]
    fn a_file_changed_since_the_plan_was_shown_stops_set_up_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let planned = plan_folder(dir.path(), Agent::Claude, &server()).unwrap();
        std::fs::write(dir.path().join(".mcp.json"), "{}").unwrap();
        let error =
            set_up_folder(dir.path(), Agent::Claude, &server(), &seen(&planned)).unwrap_err();
        assert!(error.contains("changed since"), "{error}");
        assert_eq!(text(&dir.path().join(".mcp.json")), "{}");
        assert!(!dir.path().join("AGENTS.md").exists());
    }

    #[test]
    fn codex_gets_a_project_config_toml_and_no_claude_md() {
        let dir = tempfile::tempdir().unwrap();
        let mut with_env = server();
        with_env.env.insert(
            "WRECKORDBOX_SIDECAR_DIR".into(),
            "/tmp/side car/\"q\"".into(),
        );
        let planned = plan_folder(dir.path(), Agent::Codex, &with_env).unwrap();
        assert_eq!(
            planned.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            [".codex/config.toml", "AGENTS.md"]
        );
        set_up_folder(dir.path(), Agent::Codex, &with_env, &seen(&planned)).unwrap();
        let config: toml::Table = text(&dir.path().join(".codex/config.toml"))
            .parse()
            .unwrap();
        let entry = &config["mcp_servers"]["wreckordbox"];
        assert!(entry["command"]
            .as_str()
            .unwrap()
            .ends_with("wreckordbox-mcp"));
        assert_eq!(entry["args"].as_array().unwrap().len(), 0);
        assert_eq!(
            entry["env"]["WRECKORDBOX_SIDECAR_DIR"].as_str(),
            Some("/tmp/side car/\"q\"")
        );
    }

    #[test]
    fn a_codex_config_without_the_server_keeps_its_text_and_comments() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".codex")).unwrap();
        let existing = "# my settings\nmodel = \"x\"\n\n[mcp_servers.other]\ncommand = \"other\"\n";
        std::fs::write(dir.path().join(".codex/config.toml"), existing).unwrap();
        let planned = plan_folder(dir.path(), Agent::Codex, &server()).unwrap();
        assert_eq!(planned[0].action, Action::Merge);
        assert!(planned[0].after.starts_with(existing));
        let parsed: toml::Table = planned[0].after.parse().unwrap();
        assert_eq!(
            parsed["mcp_servers"]["other"]["command"].as_str(),
            Some("other")
        );
        assert!(parsed["mcp_servers"]["wreckordbox"]["command"].is_str());
        // Once merged, the same Set up again is unchanged.
        set_up_folder(dir.path(), Agent::Codex, &server(), &seen(&planned)).unwrap();
        assert_eq!(
            plan_folder(dir.path(), Agent::Codex, &server()).unwrap()[0].action,
            Action::Unchanged
        );
    }

    /// An inline `mcp_servers = { ... }` cannot take a `[mcp_servers.x]`
    /// table after it: the merge must still be TOML Codex can read.
    #[test]
    fn a_codex_config_with_an_inline_mcp_servers_table_stays_valid_toml() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".codex")).unwrap();
        std::fs::write(
            dir.path().join(".codex/config.toml"),
            "model = \"x\"\nmcp_servers = { other = { command = \"other\" } }\n",
        )
        .unwrap();
        let planned = plan_folder(dir.path(), Agent::Codex, &server()).unwrap();
        assert_eq!(planned[0].action, Action::Merge);
        let parsed: toml::Table = planned[0]
            .after
            .parse()
            .unwrap_or_else(|e| panic!("{e}\n{}", planned[0].after));
        assert_eq!(
            parsed["mcp_servers"]["other"]["command"].as_str(),
            Some("other")
        );
        assert!(parsed["mcp_servers"]["wreckordbox"]["command"].is_str());
        assert_eq!(parsed["model"].as_str(), Some("x"));
    }

    /// A link inside the folder (here `.codex` pointing at another folder)
    /// is never written through: Set up refuses before reading or writing.
    #[cfg(unix)]
    #[test]
    fn a_link_inside_the_folder_is_refused_and_nothing_is_written_through_it() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let folder = dir.path().join("assistant");
        std::fs::create_dir(&folder).unwrap();
        std::os::unix::fs::symlink(&elsewhere, folder.join(".codex")).unwrap();
        let why = plan_folder(&folder, Agent::Codex, &server()).unwrap_err();
        assert!(why.contains(".codex") && why.contains("link"), "{why}");
        // A linked notes file is refused too.
        let other = dir.path().join("other");
        std::fs::create_dir(&other).unwrap();
        std::os::unix::fs::symlink(elsewhere.join("AGENTS.md"), other.join("AGENTS.md")).unwrap();
        assert!(plan_folder(&other, Agent::Claude, &server()).is_err());
        assert!(
            set_up_folder(&other, Agent::Claude, &server(), &[]).is_err(),
            "nothing is written through a link"
        );
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
    }

    #[test]
    fn a_codex_config_with_an_old_wreckordbox_server_has_it_replaced() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".codex")).unwrap();
        std::fs::write(
            dir.path().join(".codex/config.toml"),
            "[mcp_servers.wreckordbox]\ncommand = \"/old/wreckordbox-mcp\"\n",
        )
        .unwrap();
        let planned = plan_folder(dir.path(), Agent::Codex, &server()).unwrap();
        assert_eq!(planned[0].action, Action::Merge);
        let parsed: toml::Table = planned[0].after.parse().unwrap();
        assert!(parsed["mcp_servers"]["wreckordbox"]["command"]
            .as_str()
            .unwrap()
            .starts_with("/Applications"));
        std::fs::write(dir.path().join(".codex/config.toml"), "not = [toml").unwrap();
        assert!(plan_folder(dir.path(), Agent::Codex, &server()).is_err());
    }

    #[test]
    fn custom_gets_the_same_mcp_json_as_claude_code() {
        let dir = tempfile::tempdir().unwrap();
        let planned = plan_folder(dir.path(), Agent::Custom, &server()).unwrap();
        assert_eq!(
            planned.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            [".mcp.json", "AGENTS.md"]
        );
        assert_eq!(
            planned[0].after,
            plan_folder(dir.path(), Agent::Claude, &server()).unwrap()[0].after
        );
    }

    #[test]
    fn odd_characters_in_the_folder_and_server_path_are_kept_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("DJ's \"set\" — ñandú 🎧\nnext line");
        let odd = Server {
            command: dir.path().join("my apps/it's \"mcp\"\\x"),
            env: BTreeMap::new(),
        };
        let planned = plan_folder(&folder, Agent::Claude, &odd).unwrap();
        set_up_folder(&folder, Agent::Claude, &odd, &seen(&planned)).unwrap();
        let config: serde_json::Value =
            serde_json::from_str(&text(&folder.join(".mcp.json"))).unwrap();
        assert_eq!(
            config["mcpServers"]["wreckordbox"]["command"].as_str(),
            Some(odd.command.to_str().unwrap())
        );
        let planned = plan_folder(&folder, Agent::Codex, &odd).unwrap();
        let parsed: toml::Table = planned[0].after.parse().unwrap();
        assert_eq!(
            parsed["mcp_servers"]["wreckordbox"]["command"].as_str(),
            Some(odd.command.to_str().unwrap())
        );
    }

    fn forbidden(root: &Path) -> Forbidden {
        Forbidden {
            libraries: vec![root.join("Pioneer/rekordbox")],
            sidecars: vec![root.join("sidecar")],
            app: vec![root.join("state")],
            home: Some(root.to_path_buf()),
        }
    }

    #[test]
    fn set_up_refuses_the_library_the_sidecar_the_apps_state_and_a_stick() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for made in ["Pioneer/rekordbox", "sidecar", "state", "music"] {
            std::fs::create_dir_all(root.join(made)).unwrap();
        }
        let f = forbidden(root);
        let never = |_: &Path| false;
        for (inside, says) in [
            ("Pioneer/rekordbox", "inside the Library"),
            ("Pioneer/rekordbox/new/assistant", "inside the Library"),
            ("sidecar/agent", "Sidecar"),
            ("state", "wreckordbox's own"),
        ] {
            let why = refusal(&root.join(inside), &f, never).unwrap_or_default();
            assert!(why.contains(says), "{inside}: {why}");
        }
        assert!(refusal(root, &f, never)
            .unwrap()
            .contains("home folder itself"));
        assert!(refusal(Path::new("relative/folder"), &f, never).is_some());
        assert!(refusal(&root.join("music/../Pioneer/rekordbox"), &f, never).is_some());
        assert!(refusal(Path::new("/"), &f, never).is_some());
        let stick = root.join("music");
        let on_stick = |p: &Path| p.starts_with(resolved(&stick).unwrap());
        assert!(refusal(&stick.join("assistant"), &f, on_stick)
            .unwrap()
            .contains("Stick"));
        assert_eq!(
            refusal(&root.join("wreckordbox-assistant"), &f, never),
            None
        );
        // A Library folder next door, sharing a prefix, is not the Library.
        assert_eq!(
            refusal(&root.join("Pioneer/rekordbox-notes"), &f, never),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_into_the_library_is_refused_as_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Pioneer/rekordbox")).unwrap();
        std::os::unix::fs::symlink(root.join("Pioneer/rekordbox"), root.join("shortcut")).unwrap();
        let why = refusal(&root.join("shortcut/assistant"), &forbidden(root), |_| {
            false
        })
        .unwrap_or_default();
        assert!(why.contains("inside the Library"), "{why}");
    }

    #[test]
    fn the_guide_link_is_the_published_guide_on_main() {
        assert_eq!(
            GUIDE_URL,
            "https://github.com/The-Greg-O/wreckordbox/blob/main/docs/agents/guide.md"
        );
    }

    /// Grok's project file, as `grok mcp add --scope project` writes it
    /// (`[mcp_servers.<name>]` with `command`, `args`, `enabled`, `env`).
    #[test]
    fn grok_gets_a_project_grok_config_toml_with_the_server_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let mut with_env = server();
        with_env.env.insert("RBXPORT_TEST".into(), "1".into());
        let planned = plan_folder(dir.path(), Agent::Grok, &with_env).unwrap();
        assert_eq!(
            planned.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            [".grok/config.toml", "AGENTS.md"]
        );
        set_up_folder(dir.path(), Agent::Grok, &with_env, &seen(&planned)).unwrap();
        let config: toml::Table = text(&dir.path().join(".grok/config.toml")).parse().unwrap();
        let entry = &config["mcp_servers"]["wreckordbox"];
        assert!(entry["command"]
            .as_str()
            .unwrap()
            .ends_with("wreckordbox-mcp"));
        assert_eq!(entry["enabled"].as_bool(), Some(true));
        assert_eq!(entry["env"]["RBXPORT_TEST"].as_str(), Some("1"));
        let again = plan_folder(dir.path(), Agent::Grok, &with_env).unwrap();
        assert!(is_set_up(&again), "{again:?}");
    }

    /// Antigravity's workspace plugin: `.agents/plugins/wreckordbox/`, a
    /// `plugin.json` and an `mcp_config.json` in the shape `agy mcp add`
    /// writes (`mcpServers`, `command`, `env`).
    #[test]
    fn antigravity_gets_a_workspace_plugin_with_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let planned = plan_folder(dir.path(), Agent::Antigravity, &server()).unwrap();
        assert_eq!(
            planned.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            [
                ".agents/plugins/wreckordbox/plugin.json",
                ".agents/plugins/wreckordbox/mcp_config.json",
                "AGENTS.md"
            ]
        );
        set_up_folder(dir.path(), Agent::Antigravity, &server(), &seen(&planned)).unwrap();
        let plugin = dir.path().join(ANTIGRAVITY_PLUGIN);
        let manifest: serde_json::Value =
            serde_json::from_str(&text(&plugin.join("plugin.json"))).unwrap();
        assert_eq!(manifest["name"], "wreckordbox");
        let config: serde_json::Value =
            serde_json::from_str(&text(&plugin.join("mcp_config.json"))).unwrap();
        assert_eq!(
            config,
            serde_json::json!({"mcpServers": {"wreckordbox": {
                "command": "/Applications/wreckordbox.app/Contents/MacOS/wreckordbox-mcp",
                "args": [], "env": {}}}})
        );
        assert!(is_set_up(
            &plan_folder(dir.path(), Agent::Antigravity, &server()).unwrap()
        ));
        // When `WBX_KEEP_AGENT_FOLDERS` names a folder, a copy is kept there
        // for checking with the agents' own tools (`agy plugin validate`,
        // `grok mcp list`), outside the test run.
        if let Some(keep) = std::env::var_os("WBX_KEEP_AGENT_FOLDERS") {
            let keep = PathBuf::from(keep);
            for agent in [Agent::Antigravity, Agent::Grok, Agent::Codex, Agent::Claude] {
                let folder = keep.join(agent.label().replace(' ', "-"));
                let planned = plan_folder(&folder, agent, &server()).unwrap();
                set_up_folder(&folder, agent, &server(), &seen(&planned)).unwrap();
            }
        }
    }

    #[test]
    fn set_up_is_done_only_when_every_file_it_writes_is_there() {
        let file = |name: &str, action| PlannedFile {
            name: name.into(),
            action,
            before: None,
            after: String::new(),
        };
        assert!(!is_set_up(&[]));
        assert!(!is_set_up(&[
            file(".mcp.json", Action::Unchanged),
            file("AGENTS.md", Action::Unchanged),
            file("CLAUDE.md", Action::Create),
        ]));
        assert!(is_set_up(&[
            file(".mcp.json", Action::Unchanged),
            file("AGENTS.md", Action::Keep),
        ]));
        // A folder set up for Custom is not set up for Claude Code (no CLAUDE.md).
        let dir = tempfile::tempdir().unwrap();
        let planned = plan_folder(dir.path(), Agent::Custom, &server()).unwrap();
        set_up_folder(dir.path(), Agent::Custom, &server(), &seen(&planned)).unwrap();
        assert!(is_set_up(
            &plan_folder(dir.path(), Agent::Custom, &server()).unwrap()
        ));
        assert!(!is_set_up(
            &plan_folder(dir.path(), Agent::Claude, &server()).unwrap()
        ));
    }

    #[test]
    fn with_no_library_known_every_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let none = Forbidden {
            libraries: Vec::new(),
            ..forbidden(dir.path())
        };
        let why = refusal(&dir.path().join("assistant"), &none, |_| false).unwrap_or_default();
        assert!(why.contains("No Library is known"), "{why}");
    }
}
