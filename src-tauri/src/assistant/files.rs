//! The files Set up folder writes in the Assistant's working folder: the
//! agent's MCP configuration, pointing at this installation's
//! `wreckordbox-mcp` with the environment that reaches the window's own
//! Library, and a short `AGENTS.md` (with a `CLAUDE.md` importing it for
//! Claude Code). Nothing else.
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
    Codex,
    Custom,
}

impl Agent {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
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
    /// The Library's folder (the one `master.db` is in).
    pub library: Option<PathBuf>,
    pub sidecar: Option<PathBuf>,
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
    if forbidden
        .library
        .as_deref()
        .is_some_and(|library| within(&path, library))
    {
        return Some("That folder is inside the Library. Choose one outside it: the agent's files never go in the Library.".into());
    }
    if forbidden
        .sidecar
        .as_deref()
        .is_some_and(|sidecar| within(&path, sidecar))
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

/// `.mcp.json`'s entry for the server, as Claude Code reads it.
fn json_entry(server: &Server) -> serde_json::Value {
    serde_json::json!({
        "type": "stdio",
        "command": server.command.to_string_lossy(),
        "args": [],
        "env": server.env,
    })
}

/// `.mcp.json` with the server in it: `before`'s other servers and keys kept.
///
/// # Errors
///
/// `before` is not a JSON object with an object of servers.
pub fn merged_mcp_json(before: Option<&str>, server: &Server) -> Result<String, String> {
    let mut root = match before {
        None => serde_json::Map::new(),
        Some(text) if text.trim().is_empty() => serde_json::Map::new(),
        Some(text) => match serde_json::from_str::<serde_json::Value>(text) {
            Ok(serde_json::Value::Object(map)) => map,
            _ => return Err("The folder's .mcp.json is not a JSON object, so it was left alone. Fix or move it, then set up again.".into()),
        },
    };
    let servers = root
        .entry("mcpServers")
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    let Some(servers) = servers.as_object_mut() else {
        return Err("The folder's .mcp.json has an \"mcpServers\" that is not an object, so it was left alone.".into());
    };
    servers.insert(SERVER_NAME.into(), json_entry(server));
    let mut text = serde_json::to_string_pretty(&serde_json::Value::Object(root))
        .map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

fn toml_entry(server: &Server) -> toml::Table {
    let mut entry = toml::Table::new();
    entry.insert(
        "command".into(),
        toml::Value::String(server.command.to_string_lossy().into_owned()),
    );
    entry.insert("args".into(), toml::Value::Array(Vec::new()));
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

/// Codex's project `.codex/config.toml` with the server in it. A file
/// without the server keeps its text and gets the server's tables added at
/// the end; one with a different `wreckordbox` server is written again
/// with that entry replaced (shown before it is written).
///
/// # Errors
///
/// `before` is not TOML Codex could read, or its `mcp_servers` is not a table.
pub fn merged_codex_toml(before: Option<&str>, server: &Server) -> Result<String, String> {
    let ours = toml_entry(server);
    let Some(text) = before.filter(|t| !t.trim().is_empty()) else {
        return toml::to_string(&wrapped(ours)).map_err(|e| e.to_string());
    };
    let mut root: toml::Table = text
        .parse()
        .map_err(|_| "The folder's .codex/config.toml is not valid TOML, so it was left alone. Fix or move it, then set up again.".to_owned())?;
    let servers = root
        .entry("mcp_servers")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let Some(servers) = servers.as_table_mut() else {
        return Err("The folder's .codex/config.toml has an mcp_servers that is not a table, so it was left alone.".into());
    };
    match servers.get(SERVER_NAME) {
        Some(existing) if existing.as_table() == Some(&ours) => Ok(text.to_owned()),
        Some(_) => {
            servers.insert(SERVER_NAME.into(), toml::Value::Table(ours));
            toml::to_string(&root).map_err(|e| e.to_string())
        }
        None => {
            let addition = toml::to_string(&wrapped(ours)).map_err(|e| e.to_string())?;
            let mut out = text.to_owned();
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
            out.push_str(&addition);
            Ok(out)
        }
    }
}

/// Where the agent guide is published.
pub const GUIDE_URL: &str =
    "https://github.com/The-Greg-O/wreckordbox/blob/foundation/docs/agents/guide.md";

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
The full guide for agents is at {GUIDE_URL}.

## How to work

- Start every piece of work with a read or a dry run, and tell the DJ what
  will change before you change anything. Wait for the DJ to say yes.
- Group your changes in a Run (start one, pass its id, finish it), so the DJ
  can see in one place what you changed and take it back.
- Record your work with your own agent source (`agent:<your name>`). Never
  claim to be the DJ: the DJ source is the DJ's own hand.
- When a tool refuses, tell the DJ the error's message. Do not try the same
  change another way to get round a refusal.

## Library Protection

Library Protection is on by default. While it is on, every change to the
Library is refused: that is the DJ saying \"not now\". Reading still works.
Turning it back on is always safe. Turning it off is the DJ's decision.

## The DJ's decisions, never yours

Do these only when the DJ asks, in so many words, for exactly that:

- unlock a Stick (and only the Stick the DJ named);
- clear a Projection barrier;
- accept, reject or reopen a waiting Fact;
- turn Library Protection off;
- remove tracks, or delete or merge MyTags (these cannot be undone);
- restore a backup, discard Ledger records, or run a real stem separation.

Before anything is written to a Stick, show the DJ the dry run of that load.
"
    )
}

/// `CLAUDE.md`: Claude Code reads it, and it reads `AGENTS.md`.
pub const CLAUDE_MD: &str = "@AGENTS.md\n";

/// The MCP configuration's file for `agent`, relative to the folder.
#[must_use]
pub fn config_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude | Agent::Custom => ".mcp.json",
        Agent::Codex => ".codex/config.toml",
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
    let mut files = Vec::new();
    let config = config_name(agent);
    let before = read_folder_file(folder, config)?;
    let after = match agent {
        Agent::Claude | Agent::Custom => merged_mcp_json(before.as_deref(), server)?,
        Agent::Codex => merged_codex_toml(before.as_deref(), server)?,
    };
    let action = match &before {
        None => Action::Create,
        Some(text) if *text == after => Action::Unchanged,
        Some(_) => Action::Merge,
    };
    files.push(PlannedFile {
        name: config.into(),
        action,
        before,
        after,
    });
    let mut notes = vec![("AGENTS.md", agents_md())];
    if agent == Agent::Claude {
        notes.push(("CLAUDE.md", CLAUDE_MD.to_owned()));
    }
    for (name, text) in notes {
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
fn replace_folder_file(path: &Path, text: &str) -> std::io::Result<()> {
    let folder = path.parent().unwrap_or_else(|| Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
    temporary.write_all(text.as_bytes())?;
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(temporary.path(), meta.permissions());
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
            library: Some(root.join("Pioneer/rekordbox")),
            sidecar: Some(root.join("sidecar")),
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
}
