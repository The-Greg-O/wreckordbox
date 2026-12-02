//! Where a client is working: which Library the service has open and what
//! the window calls it, whether a window hosts the service, Library
//! Protection, and which build answers. `wreckordbox status` and the MCP
//! server's `read_status` say it first, in the same words ([`text`]), so an
//! agent started in a folder that points at another Library or an old build
//! sees it before it writes anything.
//!
//! A build is named by what can be read without a build script: the
//! version, the program's own file date, and the `COMMIT` file beside it
//! when the build was shipped with one.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// The command: no arguments; answers a [`Whereabouts`].
pub const COMMAND: &str = "whereabouts";

/// What the window's status line calls a practice copy of the Library.
pub const COPY_NAME: &str = "Copy of your Library";
/// What it calls a copy the DJ made their Library.
pub const MADE_MINE_NAME: &str = "wreckordbox Library";
/// The Library rekordbox's own files are: the window gives it no marker.
pub const OWN_NAME: &str = "Your Library";

/// The Library a service has open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichLibrary {
    /// The Library's `master.db`.
    pub path: PathBuf,
    /// What the window's status line calls it: [`COPY_NAME`],
    /// [`MADE_MINE_NAME`] or [`OWN_NAME`].
    pub name: String,
    /// A practice copy: nothing outside the copy is written.
    pub practice_copy: bool,
    pub tracks: u32,
}

/// One program's build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    pub version: String,
    /// The program file's date, `YYYY-MM-DD` (UTC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built: Option<String>,
    /// The first line of the `COMMIT` file beside the program, when there
    /// is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub program: PathBuf,
    /// A newer build of the same program installed beside this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newer: Option<Newer>,
}

/// A newer build of a program, found beside the one running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Newer {
    pub program: PathBuf,
    pub built: String,
}

/// The answer of [`COMMAND`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Whereabouts {
    pub library: WhichLibrary,
    /// The build of the process that owns the Library.
    pub service: Build,
    /// A window hosts the service: the DJ is looking at this Library.
    pub hosted_by_window: bool,
    pub library_protection: Option<bool>,
    #[serde(default)]
    pub window_showing_welcome: bool,
    #[serde(default)]
    pub backup_found: Option<bool>,
    pub pid: u32,
}

/// Hold this handle for as long as the window displays Welcome for this Library.
/// The kernel releases it if the window exits unexpectedly.
///
/// # Errors
/// The runtime directory or presence file could not be opened or locked.
pub fn show_welcome(database: &Path, config: &crate::Config) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(&config.runtime_dir)?;
    let marker = config
        .socket_for_database(database)
        .with_extension("welcome");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .read(true)
        .create(true)
        .truncate(false)
        .open(marker)?;
    file.lock_shared()?;
    Ok(file)
}

/// Whether a live window currently holds Welcome open for this socket.
#[must_use]
pub fn welcome_open(socket: &Path) -> bool {
    std::fs::File::open(socket.with_extension("welcome"))
        .is_ok_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

pub const WELCOME: &str =
    "Window: a window is running but showing Welcome; the DJ has not opened a Library in it.";

/// The name of the Library whose database is `master_db`, and whether it is
/// a practice copy: the copy's marker file beside it decides, as it does
/// for the window's status line.
#[must_use]
pub fn library_name(master_db: &Path) -> (&'static str, bool) {
    let marker = master_db
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(rbl_db::library_copy::MARKER_FILE);
    match std::fs::read(&marker) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (OWN_NAME, false),
        // A marker that cannot be read holds the copy's rules, on the safe side.
        Err(_) => (COPY_NAME, true),
        Ok(bytes) => match serde_json::from_slice::<rbl_db::library_copy::Marker>(&bytes) {
            Ok(marker) if marker.made_mine.is_some() => (MADE_MINE_NAME, false),
            _ => (COPY_NAME, true),
        },
    }
}

impl Whereabouts {
    /// Where the service of this process is.
    #[must_use]
    pub fn of(master_db: &Path, tracks: u32, hosted_by_window: bool, protected: bool) -> Self {
        let (name, practice_copy) = library_name(master_db);
        Self {
            library: WhichLibrary {
                path: master_db.to_path_buf(),
                name: name.to_owned(),
                practice_copy,
                tracks,
            },
            service: Build::of_this_program(),
            hosted_by_window,
            library_protection: Some(protected),
            window_showing_welcome: false,
            backup_found: None,
            pid: std::process::id(),
        }
    }
}

impl Build {
    /// The build of the running program.
    #[must_use]
    pub fn of_this_program() -> Self {
        let program = std::env::current_exe().unwrap_or_default();
        Self::of(&program, env!("CARGO_PKG_VERSION"))
    }

    /// The build of `program`, read from its file.
    #[must_use]
    pub fn of(program: &Path, version: &str) -> Self {
        let commit = program
            .parent()
            .and_then(|folder| std::fs::read_to_string(folder.join("COMMIT")).ok())
            .and_then(|text| text.lines().next().map(|line| line.trim().to_owned()))
            .filter(|line| !line.is_empty())
            .map(|line| line.chars().take(80).collect());
        Self {
            version: version.to_owned(),
            built: modified(program).map(date),
            commit,
            program: program.to_path_buf(),
            newer: newer_beside(program),
        }
    }

    /// `0.1.0, built 2026-12-01 (abc1234)`.
    #[must_use]
    pub fn named(&self) -> String {
        let mut text = self.version.clone();
        if let Some(built) = &self.built {
            text.push_str(", built ");
            text.push_str(built);
        }
        if let Some(commit) = &self.commit {
            text.push_str(" (");
            text.push_str(commit);
            text.push(')');
        }
        text
    }
}

fn modified(file: &Path) -> Option<u64> {
    let at = std::fs::metadata(file).ok()?.modified().ok()?;
    Some(at.duration_since(UNIX_EPOCH).ok()?.as_secs())
}

/// How much newer another build's file must be to count: a copy made in the
/// same minute is the same build.
const NEWER_BY_SECS: u64 = 60;
/// The most sibling folders looked at.
const SIBLINGS: usize = 200;

/// The newest build of the same program in a folder beside this one's
/// (`<root>/<build>/<program>`, as shipped builds are kept, with `current`
/// a link to one of them), when it is newer than this one.
fn newer_beside(program: &Path) -> Option<Newer> {
    let name = program.file_name()?;
    let own = std::fs::canonicalize(program).ok()?;
    let own_at = modified(&own)?;
    let root = own.parent()?.parent()?;
    let mut newest: Option<(u64, PathBuf)> = None;
    for entry in std::fs::read_dir(root).ok()?.take(SIBLINGS).flatten() {
        let other = entry.path().join(name);
        let Ok(resolved) = std::fs::canonicalize(&other) else {
            continue;
        };
        if resolved == own {
            continue;
        }
        let Some(at) = modified(&resolved) else {
            continue;
        };
        if at > own_at.saturating_add(NEWER_BY_SECS)
            && newest.as_ref().is_none_or(|(best, _)| at > *best)
        {
            newest = Some((at, other));
        }
    }
    newest.map(|(at, program)| Newer {
        program,
        built: date(at),
    })
}

/// Seconds since 1970 as `YYYY-MM-DD`, UTC.
#[must_use]
pub fn date(seconds: u64) -> String {
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    // Civil date from a day count (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Today, `YYYY-MM-DD`, UTC.
#[must_use]
pub fn today() -> String {
    date(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs()),
    )
}

/// Where a client is, in the lines `wreckordbox status` starts with and the
/// MCP server's `read_status` and instructions give: the Library, the
/// build, the window, Library Protection, the guide. `client` is the build
/// of the program asking (the command or the MCP server), `guide` the
/// version of the agent guide built into it.
#[must_use]
pub fn text(at: &Whereabouts, client: &Build, guide: u32) -> String {
    text_with_guide_hint(
        at,
        client,
        guide,
        "`wreckordbox guide`; `wreckordbox guide --since N` for what changed",
    )
}

/// Render the status with a guide hint in the calling client's syntax.
#[must_use]
pub fn text_with_guide_hint(at: &Whereabouts, client: &Build, guide: u32, hint: &str) -> String {
    let tracks = at.library.tracks;
    let mut lines = vec![
        format!(
            "Library: {} at {} ({tracks} {})",
            at.library.name,
            at.library.path.display(),
            if tracks == 1 { "track" } else { "tracks" },
        ),
        format!("Build: {}", client.named()),
    ];
    if at.library.practice_copy {
        lines.push(
            "This is a practice copy: nothing outside the copy is written, and the DJ's real \
             Library is not changed."
                .to_owned(),
        );
    }
    lines.push(if at.hosted_by_window {
        "Window: a window is open on this Library and hosts the service; the DJ sees every change at once."
            .to_owned()
    } else if at.window_showing_welcome {
        WELCOME.to_owned()
    } else {
        "Window: no window is open on this Library; the service runs by itself. If the DJ has a \
         window open, it is on another Library: stop and say so."
            .to_owned()
    });
    lines.push(if at.library_protection.is_none() {
        "Library Protection: unknown until the DJ opens a Library in the window.".to_owned()
    } else if at.library_protection == Some(true) {
        "Library Protection: on (every change to the Library is refused; reading and the Sidecar are not)."
            .to_owned()
    } else {
        "Library Protection: off.".to_owned()
    });
    lines.push(format!("Guide: version {guide} ({hint})."));
    lines.extend(warnings(Some(at), client));
    lines.join("\n")
}

/// What is wrong with the builds in use, one line each: the service is
/// another build than the client, or a newer build is installed beside one
/// of them.
#[must_use]
pub fn warnings(at: Option<&Whereabouts>, client: &Build) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(at) = at {
        match at.backup_found {
            Some(false) => lines.push("No backup of this Library was found.".to_owned()),
            None => lines.push("The backup state of this Library is unknown.".to_owned()),
            Some(true) => {}
        }
        let service = &at.service;
        if service.program.parent() != client.program.parent()
            && (service.built != client.built || service.commit != client.commit)
        {
            lines.push(format!(
                "Warning: the service is another build ({}, {}) than this program ({}). Commands the \
                 guide describes may be missing on one side.",
                service.named(),
                service.program.display(),
                client.program.display(),
            ));
        }
    }
    if let Some(newer) = &client.newer {
        lines.push(format!(
            "Warning: a newer build is installed beside this one ({}, built {}); this program is {}. \
             Tell the DJ: this folder's set-up points at an old build.",
            newer.program.display(),
            newer.built,
            client.program.display(),
        ));
    }
    lines
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_civil_utc_days() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date(1_796_083_200), "2026-12-01");
    }

    #[test]
    fn a_library_is_named_as_the_windows_status_line_names_it() {
        let dir = tempfile::tempdir().unwrap();
        let master_db = dir.path().join("master.db");
        assert_eq!(library_name(&master_db), (OWN_NAME, false));
        let marker = dir.path().join(rbl_db::library_copy::MARKER_FILE);
        std::fs::write(&marker, r#"{"copied_from":"/x/master.db","copied_at":1}"#).unwrap();
        assert_eq!(library_name(&master_db), (COPY_NAME, true));
        std::fs::write(
            &marker,
            r#"{"copied_from":"/x/master.db","copied_at":1,"made_mine":{"at":2,"source":"dj"}}"#,
        )
        .unwrap();
        assert_eq!(library_name(&master_db), (MADE_MINE_NAME, false));
        std::fs::write(&marker, "not json").unwrap();
        assert_eq!(library_name(&master_db), (COPY_NAME, true));
    }

    fn build_at(root: &Path, name: &str, age_secs: u64) -> PathBuf {
        let folder = root.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("wreckordbox-mcp");
        std::fs::write(&program, name).unwrap();
        let at = SystemTime::now() - std::time::Duration::from_secs(age_secs);
        std::fs::File::options()
            .write(true)
            .open(&program)
            .unwrap()
            .set_modified(at)
            .unwrap();
        program
    }

    #[test]
    fn a_newer_build_beside_this_one_is_named_and_an_older_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let old = build_at(&root, "aaa-debug", 5 * 86_400);
        let new = build_at(&root, "bbb-debug", 3_600);
        std::fs::write(new.with_file_name("COMMIT"), "bbb1234 a change\nmore\n").unwrap();
        std::os::unix::fs::symlink("bbb-debug", root.join("current")).unwrap();

        let stale = Build::of(&old, "0.1.0");
        let newer = stale.newer.clone().expect("a newer build is beside it");
        assert!(
            newer.program.starts_with(&root) && newer.program.ends_with("wreckordbox-mcp"),
            "{newer:?}"
        );
        assert!(warnings(None, &stale)[0].contains("a newer build is installed beside this one"));

        let current = Build::of(&root.join("current/wreckordbox-mcp"), "0.1.0");
        assert_eq!(current.newer, None);
        assert_eq!(current.commit.as_deref(), Some("bbb1234 a change"));
        assert!(
            current.named().starts_with("0.1.0, built 2"),
            "{}",
            current.named()
        );
        assert_eq!(warnings(None, &current), Vec::<String>::new());
    }
}
