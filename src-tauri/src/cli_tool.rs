//! Preferences › Advanced › Others › Command-line tool: puts the
//! `wreckordbox` CLI and the `wreckordbox-mcp` MCP server that ship inside
//! the macOS app (`wreckordbox.app/Contents/MacOS/`, beside the window's own
//! program) on the DJ's path, as links in `~/.local/bin`, and takes them
//! away again.
//!
//! Only links, only in `~/.local/bin` (made when missing): never
//! `/usr/local/bin`, never an administrator password. A file there that is
//! not one of our links (a CLI built by hand, someone else's program) is
//! never replaced or removed; the DJ is told what is in the way. A link of
//! ours to an app that has since moved (the app dragged from Downloads to
//! Applications) is replaced. An app Gatekeeper runs from a translocated
//! copy has no lasting path to link to, so it asks to be moved first.
//!
//! Offered on macOS only: on Linux the CLI is installed with the app's
//! package, and the window there never shows the section.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// The programs linked, by their name inside the bundle and on the path.
pub const PROGRAMS: [&str; 2] = ["wreckordbox", "wreckordbox-mcp"];

/// What the window shows in the section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliToolDto {
    /// Whether the section is offered: macOS, and the CLI is in the bundle.
    pub available: bool,
    /// Whether every program is linked, to this app.
    pub installed: bool,
    /// The folder the links go in: `~/.local/bin`, spelled out.
    pub folder: String,
    /// The link the DJ types, `~/.local/bin/wreckordbox`, spelled out.
    pub link: String,
    /// What it links to, inside this app.
    pub target: String,
    /// The line to add to `~/.zprofile` when the folder does not look like
    /// it is on the DJ's path; `None` when it does.
    pub path_line: Option<String>,
    /// Why it cannot be installed from here, when it cannot.
    pub problem: Option<String>,
}

/// Where things are: the folder holding this program, the DJ's home, and
/// the path this process was given. Separate so a test can stand them up.
#[derive(Debug, Clone)]
pub struct Layout {
    pub exe_dir: PathBuf,
    pub home: PathBuf,
    pub path_env: Option<OsString>,
    pub offered: bool,
}

impl Layout {
    /// This process's own layout. `None` when it cannot tell where it is.
    #[must_use]
    pub fn current() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        Some(Self {
            exe_dir: exe.parent()?.to_path_buf(),
            home: dirs::home_dir()?,
            path_env: std::env::var_os("PATH"),
            offered: cfg!(target_os = "macos"),
        })
    }

    fn folder(&self) -> PathBuf {
        self.home.join(".local").join("bin")
    }

    fn bundled(&self, name: &str) -> PathBuf {
        self.exe_dir.join(name)
    }

    fn translocated(&self) -> bool {
        self.exe_dir
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation")
    }
}

/// What is at `~/.local/bin/<name>` now.
#[derive(Debug, PartialEq, Eq)]
enum Present {
    Nothing,
    /// A link to this app's program.
    Ours,
    /// A link to the same program inside another (or a moved) wreckordbox
    /// app: ours to replace.
    OurStale,
    /// Anything else: never touched.
    Foreign(String),
}

fn present(layout: &Layout, name: &str) -> Present {
    let link = layout.folder().join(name);
    let Ok(meta) = std::fs::symlink_metadata(&link) else {
        return Present::Nothing;
    };
    if !meta.file_type().is_symlink() {
        return Present::Foreign(format!("{} is a file, not a link", link.display()));
    }
    let Ok(target) = std::fs::read_link(&link) else {
        return Present::Foreign(format!("{} cannot be read", link.display()));
    };
    if target == layout.bundled(name) {
        return Present::Ours;
    }
    // `…/<something>.app/Contents/MacOS/<name>`: the same program, in an
    // app bundle somewhere else.
    if in_app_bundle(&target, name) {
        Present::OurStale
    } else {
        Present::Foreign(format!(
            "{} already links to {}",
            link.display(),
            target.display()
        ))
    }
}

/// Whether `folder` looks like it is on the DJ's path: on this process's
/// path, or named in one of the usual shell start-up files. A window
/// started from the Dock gets a short system path, so the files are what
/// usually tell.
fn on_path(layout: &Layout, folder: &Path) -> bool {
    if layout
        .path_env
        .as_ref()
        .is_some_and(|path| std::env::split_paths(path).any(|dir| dir == folder))
    {
        return true;
    }
    [
        ".zprofile",
        ".zshrc",
        ".zshenv",
        ".bash_profile",
        ".bashrc",
        ".profile",
    ]
    .iter()
    .filter_map(|file| std::fs::read_to_string(layout.home.join(file)).ok())
    .any(|text| {
        text.lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .any(|line| line.contains("PATH") && line.contains(".local/bin"))
    })
}

/// Whether `path` is `…/<something>.app/Contents/MacOS/<name>`: a program
/// inside an app bundle. Only such a program is offered for linking, so a
/// development build in `target/` never plants a link the installed app
/// would then refuse to replace.
fn in_app_bundle(path: &Path, name: &str) -> bool {
    let mut up = path.ancestors().skip(1);
    path.file_name().is_some_and(|f| f == name)
        && up
            .next()
            .and_then(Path::file_name)
            .is_some_and(|f| f == "MacOS")
        && up
            .next()
            .and_then(Path::file_name)
            .is_some_and(|f| f == "Contents")
        && up
            .next()
            .and_then(Path::extension)
            .is_some_and(|ext| ext == "app")
}

/// The section's state now.
#[must_use]
pub fn status(layout: &Layout) -> CliToolDto {
    let folder = layout.folder();
    let link = folder.join(PROGRAMS[0]);
    let target = layout.bundled(PROGRAMS[0]);
    let bundled = PROGRAMS.iter().all(|name| {
        let path = layout.bundled(name);
        in_app_bundle(&path, name) && path.is_file()
    });
    let installed = PROGRAMS
        .iter()
        .all(|name| present(layout, name) == Present::Ours);
    let problem = if layout.translocated() {
        Some(
            "macOS is running wreckordbox from a temporary copy. Move wreckordbox to the Applications folder, open it from there, and try again."
                .to_owned(),
        )
    } else {
        PROGRAMS
            .iter()
            .find_map(|name| match present(layout, name) {
                Present::Foreign(why) => {
                    Some(format!("{why}; remove it first if you want this app's."))
                }
                _ => None,
            })
    };
    CliToolDto {
        available: layout.offered && bundled,
        installed,
        folder: folder.display().to_string(),
        link: link.display().to_string(),
        target: target.display().to_string(),
        path_line: (!on_path(layout, &folder))
            .then(|| r#"export PATH="$HOME/.local/bin:$PATH""#.to_owned()),
        problem,
    }
}

/// Links every program into `~/.local/bin`, making the folder when it is
/// missing. Refuses, changing nothing, when something not ours is there.
pub fn install(layout: &Layout) -> Result<CliToolDto, String> {
    let now = status(layout);
    if !now.available {
        return Err("The command-line tool is not part of this copy of wreckordbox.".into());
    }
    if let Some(problem) = now.problem {
        return Err(problem);
    }
    let folder = layout.folder();
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("Could not make {}: {e}", folder.display()))?;
    for name in PROGRAMS {
        let link = folder.join(name);
        match present(layout, name) {
            Present::Ours => continue,
            Present::OurStale => std::fs::remove_file(&link)
                .map_err(|e| format!("Could not replace {}: {e}", link.display()))?,
            Present::Nothing => {}
            Present::Foreign(why) => return Err(why),
        }
        symlink(&layout.bundled(name), &link)
            .map_err(|e| format!("Could not make {}: {e}", link.display()))?;
    }
    Ok(status(layout))
}

/// Takes away the links this app made (or an earlier copy of it), and
/// nothing else. The folder stays.
pub fn remove(layout: &Layout) -> Result<CliToolDto, String> {
    let folder = layout.folder();
    for name in PROGRAMS {
        if matches!(present(layout, name), Present::Ours | Present::OurStale) {
            let link = folder.join(name);
            std::fs::remove_file(&link)
                .map_err(|e| format!("Could not remove {}: {e}", link.display()))?;
        }
    }
    Ok(status(layout))
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(unix))]
fn symlink(_target: &Path, _link: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "links are made on macOS only",
    ))
}

fn current() -> Result<Layout, String> {
    Layout::current().ok_or_else(|| "Could not tell where wreckordbox is installed.".to_owned())
}

#[tauri::command]
pub fn cli_tool_status() -> CliToolDto {
    current().map_or_else(
        |problem| CliToolDto {
            available: false,
            installed: false,
            folder: String::new(),
            link: String::new(),
            target: String::new(),
            path_line: None,
            problem: Some(problem),
        },
        |layout| status(&layout),
    )
}

#[tauri::command]
pub fn cli_tool_install() -> Result<CliToolDto, String> {
    install(&current()?)
}

#[tauri::command]
pub fn cli_tool_remove() -> Result<CliToolDto, String> {
    remove(&current()?)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// A home and an app bundle in a temporary folder.
    fn stand_up() -> (tempfile::TempDir, Layout) {
        let dir = tempfile::tempdir().unwrap();
        let exe_dir = dir
            .path()
            .join("Applications/wreckordbox.app/Contents/MacOS");
        std::fs::create_dir_all(&exe_dir).unwrap();
        for name in ["wreckordbox-desktop", "wreckordbox", "wreckordbox-mcp"] {
            std::fs::write(exe_dir.join(name), "#!/bin/sh\n").unwrap();
        }
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let layout = Layout {
            exe_dir,
            home,
            path_env: Some("/usr/bin:/bin".into()),
            offered: true,
        };
        (dir, layout)
    }

    /// A development build in `target/debug/` holds all three programs side by
    /// side too, but is no app bundle: it must not be offered, or its links
    /// would block the installed app later.
    #[test]
    fn a_development_build_outside_an_app_bundle_is_not_offered() {
        let dir = tempfile::tempdir().unwrap();
        let exe_dir = dir.path().join("src/wreckordbox/target/debug");
        std::fs::create_dir_all(&exe_dir).unwrap();
        for name in ["wreckordbox-desktop", "wreckordbox", "wreckordbox-mcp"] {
            std::fs::write(exe_dir.join(name), "#!/bin/sh\n").unwrap();
        }
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let layout = Layout {
            exe_dir,
            home,
            path_env: Some("/usr/bin:/bin".into()),
            offered: true,
        };
        let state = status(&layout);
        assert!(!state.available, "{state:?}");
    }

    #[test]
    fn install_makes_the_folder_and_links_both_programs_and_remove_takes_them_away() {
        let (_dir, layout) = stand_up();
        let before = status(&layout);
        assert!(before.available && !before.installed, "{before:?}");
        assert_eq!(
            before.link,
            layout
                .home
                .join(".local/bin/wreckordbox")
                .display()
                .to_string()
        );
        assert!(
            before.path_line.is_some(),
            "not on the path yet: {before:?}"
        );

        let after = install(&layout).unwrap();
        assert!(after.installed, "{after:?}");
        for name in PROGRAMS {
            assert_eq!(
                std::fs::read_link(layout.home.join(".local/bin").join(name)).unwrap(),
                layout.exe_dir.join(name)
            );
        }
        // Twice is the same.
        assert!(install(&layout).unwrap().installed);

        let removed = remove(&layout).unwrap();
        assert!(!removed.installed);
        for name in PROGRAMS {
            assert!(std::fs::symlink_metadata(layout.home.join(".local/bin").join(name)).is_err());
        }
        assert!(layout.home.join(".local/bin").is_dir(), "the folder stays");
    }

    #[test]
    fn a_file_that_is_not_ours_is_never_replaced_or_removed() {
        let (_dir, layout) = stand_up();
        let folder = layout.home.join(".local/bin");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("wreckordbox"), "built by hand").unwrap();
        std::os::unix::fs::symlink(
            "/opt/elsewhere/wreckordbox-mcp",
            folder.join("wreckordbox-mcp"),
        )
        .unwrap();

        let shown = status(&layout);
        assert!(
            shown
                .problem
                .as_deref()
                .is_some_and(|p| p.contains("is a file")),
            "{shown:?}"
        );
        let refused = install(&layout).unwrap_err();
        assert!(refused.contains("is a file"), "{refused}");
        assert!(std::fs::symlink_metadata(folder.join("wreckordbox-mcp"))
            .unwrap()
            .file_type()
            .is_symlink());

        remove(&layout).unwrap();
        assert_eq!(
            std::fs::read_to_string(folder.join("wreckordbox")).unwrap(),
            "built by hand"
        );
        assert_eq!(
            std::fs::read_link(folder.join("wreckordbox-mcp")).unwrap(),
            Path::new("/opt/elsewhere/wreckordbox-mcp")
        );
    }

    #[test]
    fn a_link_to_a_moved_app_is_replaced() {
        let (_dir, layout) = stand_up();
        let folder = layout.home.join(".local/bin");
        std::fs::create_dir_all(&folder).unwrap();
        for name in PROGRAMS {
            std::os::unix::fs::symlink(
                Path::new("/Users/someone/Downloads/wreckordbox.app/Contents/MacOS").join(name),
                folder.join(name),
            )
            .unwrap();
        }
        assert!(status(&layout).problem.is_none());
        assert!(install(&layout).unwrap().installed);
        assert_eq!(
            std::fs::read_link(folder.join("wreckordbox")).unwrap(),
            layout.exe_dir.join("wreckordbox")
        );
    }

    #[test]
    fn a_translocated_app_asks_to_be_moved_first() {
        let (dir, mut layout) = stand_up();
        let moved = dir
            .path()
            .join("private/var/folders/x/T/AppTranslocation/ABCD/d/wreckordbox.app/Contents/MacOS");
        std::fs::create_dir_all(&moved).unwrap();
        for name in PROGRAMS {
            std::fs::write(moved.join(name), "").unwrap();
        }
        layout.exe_dir = moved;
        let refused = install(&layout).unwrap_err();
        assert!(refused.contains("Applications"), "{refused}");
        assert!(!layout.home.join(".local/bin").exists());
    }

    #[test]
    fn the_folder_on_the_path_or_in_a_shell_file_needs_no_path_line() {
        let (_dir, mut layout) = stand_up();
        assert!(status(&layout).path_line.is_some());
        std::fs::write(
            layout.home.join(".zshrc"),
            "# export PATH=$HOME/.local/bin:$PATH\n",
        )
        .unwrap();
        assert!(
            status(&layout).path_line.is_some(),
            "a comment does not count"
        );
        std::fs::write(
            layout.home.join(".zshrc"),
            "export PATH=\"$HOME/.local/bin:$PATH\"\n",
        )
        .unwrap();
        assert!(status(&layout).path_line.is_none());
        std::fs::remove_file(layout.home.join(".zshrc")).unwrap();
        layout.path_env = Some(
            std::env::join_paths([layout.home.join(".local/bin"), "/usr/bin".into()]).unwrap(),
        );
        assert!(status(&layout).path_line.is_none());
    }

    #[test]
    fn not_offered_where_the_programs_are_not_in_the_bundle_or_off_macos() {
        let (_dir, mut layout) = stand_up();
        std::fs::remove_file(layout.exe_dir.join("wreckordbox-mcp")).unwrap();
        assert!(!status(&layout).available);
        assert!(install(&layout).is_err());
        std::fs::write(layout.exe_dir.join("wreckordbox-mcp"), "").unwrap();
        layout.offered = false;
        assert!(!status(&layout).available);
    }
}
