//! Fill missing Library sleeves from the audio files' embedded covers, as
//! one recorded edit like every other Library write.
//!
//! Three steps, so that nothing slow happens under a lock:
//!
//! 1. Under the service's Library lock, one database read: which tracks,
//!    their files and their sleeves. An apply is refused here first, before
//!    anything is read or begun, while Library Protection is on or the
//!    Library is on a protected Stick (review 1.1).
//! 2. With no lock held, the files are read one at a time, each on a thread
//!    of its own with a deadline ([`DEADLINE`]): a file on a network mount
//!    that does not answer is reported `not_read` rather than holding up the
//!    service, and the files after it on the same disk are not tried
//!    (review 4.1). A cover is checked to be a JPEG or PNG that decodes, and
//!    for an apply staged to a local temporary file. A dry run stops here.
//! 3. Under the Library lock again, the apply: Library Protection checked
//!    again, the MCP ceiling, the backup before a large Run
//!    ([`crate::large_run::before_write`]), then one recorded edit through
//!    the single edit path (`Track Edit`, as the window's Add Artwork), which
//!    re-reads each track's sleeve under the edit gate and fills only one
//!    still empty. So the fill is a step of the window's Undo, its entries
//!    are reversible (`runs unwind`), it joins a Run named on the request and
//!    its Run is answered on the wire (review 2.1).
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use rbl_library::history::{LibraryEdit, TRACK_EDIT};
use rbl_library::Touched;
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::library::OpenLibrary;
use crate::protocol::{codes, LibraryChanged, ServiceError};
use crate::stems::Stems;

pub const TRACKS_ARTWORK_FILL: &str = "tracks.artwork.fill";

/// How long one file may take to give up its cover before it is reported
/// `not_read`. A cold network mount answers a header read in seconds.
pub const DEADLINE: Duration = Duration::from_secs(15);

/// Test mode only: the deadline per file in milliseconds, instead of
/// [`DEADLINE`].
pub const DEADLINE_ENV: &str = "WRECKORDBOX_ARTWORK_READ_DEADLINE_MS";

/// Runs a closure on the service's Library, under its lock.
pub(crate) type WithLibrary<'a> =
    dyn Fn(&mut dyn FnMut(&OpenLibrary)) -> Result<(), ServiceError> + 'a;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fill {
    /// The tracks; none is every track. `tracks` is the MCP tool's name.
    #[serde(default, alias = "tracks")]
    ids: Vec<String>,
    #[serde(default = "yes")]
    dry_run: bool,
}

const fn yes() -> bool {
    true
}

/// One track as the database had it when the fill began.
struct Target {
    id: String,
    path: String,
    image: String,
}

/// What reading one file gave.
enum Gathered {
    /// A cover that decodes, staged at the path (`None` for a dry run).
    Cover(Option<PathBuf>),
    NoCover(Option<String>),
    Failed(String),
    NotRead(String),
}

/// Answers `tracks.artwork.fill`, taking the Library only for the two short
/// steps that need it (see the module's documentation).
pub(crate) fn answer(
    stems: &Stems,
    args: &Value,
    with: &WithLibrary<'_>,
) -> Result<(Value, Option<LibraryChanged>), ServiceError> {
    let request: Fill = serde_json::from_value(args.clone())
        .map_err(|e| ServiceError::new(codes::BAD_REQUEST, e.to_string()))?;
    let targets = with_library(with, |library| {
        if !request.dry_run {
            refuse_writes(library)?;
        }
        targets(library, &request.ids)
    })?;
    let staging = if request.dry_run {
        None
    } else {
        Some(
            tempfile::Builder::new()
                .prefix("artwork-fill-")
                .tempdir_in(stems.state_dir())
                .map_err(|e| {
                    ServiceError::new(
                        codes::SERVICE_FAILED,
                        format!("could not make a place to read covers into: {e}"),
                    )
                })?,
        )
    };
    let read = gather(&targets, staging.as_ref().map(tempfile::TempDir::path));
    let mut results = Vec::new();
    let mut pending = Vec::new();
    for (target, read) in targets.iter().zip(read) {
        let (outcome, reason) = match read {
            None => ("kept", None),
            Some(Gathered::Cover(staged)) => {
                if let Some(staged) = staged {
                    pending.push((target.id.clone(), staged));
                }
                ("would_fill", None)
            }
            Some(Gathered::NoCover(why)) => ("no_cover", why),
            Some(Gathered::Failed(why)) => ("failed", Some(why)),
            Some(Gathered::NotRead(why)) => ("not_read", Some(why)),
        };
        results.push(json!({"id": target.id, "outcome": outcome, "reason": reason}));
    }
    if request.dry_run || pending.is_empty() {
        return Ok((
            json!({"dry_run": request.dry_run, "tracks": results, "filled": 0}),
            None,
        ));
    }
    // Test mode: a pause between the read and the write (review 4.1: the
    // write's own re-check is what keeps a sleeve set meanwhile).
    crate::projection::pause();
    let (outcomes, changed) = with_library(with, |library| apply(library, stems, &pending))?;
    let mut by_id: HashMap<String, (&str, Option<String>)> = outcomes.into_iter().collect();
    for row in &mut results {
        let id = row["id"].as_str().unwrap_or_default().to_owned();
        if let Some((outcome, reason)) = by_id.remove(&id) {
            *row = json!({"id": id, "outcome": outcome, "reason": reason});
        }
    }
    let filled = results.iter().filter(|r| r["outcome"] == "filled").count();
    Ok((
        json!({"dry_run": false, "tracks": results, "filled": filled, "generation": changed.generation}),
        Some(changed),
    ))
}

pub(crate) fn with_library<T>(
    with: &WithLibrary<'_>,
    f: impl FnOnce(&OpenLibrary) -> Result<T, ServiceError>,
) -> Result<T, ServiceError> {
    let mut f = Some(f);
    let mut out = None;
    with(&mut |library| {
        if let Some(f) = f.take() {
            out = Some(f(library));
        }
    })?;
    out.unwrap_or_else(|| {
        Err(ServiceError::new(
            codes::SERVICE_FAILED,
            "the Library was not read",
        ))
    })
}

/// Refuses an apply before anything is begun: Library Protection on, or the
/// Library on a Stick that is protected now. The edit path refuses both
/// again under its gate; this is so that a refusal comes first, and also
/// when there would be nothing to fill.
pub(crate) fn refuse_writes(library: &OpenLibrary) -> Result<(), ServiceError> {
    library.check_propose_only()?;
    if library.protection().protect_library {
        return Err(crate::protection::refusal());
    }
    let (state_dir, location, _) = library.for_backup();
    let folder = location
        .as_ref()
        .and_then(|location| location.master_db.parent().map(Path::to_path_buf));
    if let Some(root) = folder.and_then(|f| wreckordbox_stick_protection::stick_root(&f)) {
        if wreckordbox_stick_protection::status(state_dir, &root).protected {
            return Err(ServiceError::new(
                codes::STICK_PROTECTED,
                wreckordbox_stick_protection::refusal(&root),
            ));
        }
    }
    Ok(())
}

/// The tracks asked for (every one when `ids` is empty), with their files
/// and sleeves: one read of the database.
fn targets(library: &OpenLibrary, ids: &[String]) -> Result<Vec<Target>, ServiceError> {
    let rows = library.with_db(|db| {
        let read = || -> Result<Vec<Target>, rusqlite::Error> {
            let mut stmt = db.connection().prepare(
                "SELECT ID, COALESCE(FolderPath, ''), COALESCE(ImagePath, '') FROM djmdContent \
                 WHERE rb_local_deleted = 0 ORDER BY ID",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    let path: String = r.get(1)?;
                    Ok(Target {
                        id: r.get(0)?,
                        path: db.real_folder_path(&path),
                        image: r.get(2)?,
                    })
                })?
                .collect();
            rows
        };
        read().map_err(|e| ServiceError::new(codes::LIBRARY_DAMAGED, e.to_string()))
    })?;
    if ids.is_empty() {
        return Ok(rows);
    }
    let mut by_id: HashMap<&str, &Target> = rows.iter().map(|t| (t.id.as_str(), t)).collect();
    for id in ids {
        if !by_id.contains_key(id.as_str()) {
            return Err(ServiceError::new(
                codes::TRACK_NOT_FOUND,
                format!("track {id} is not in the Library"),
            ));
        }
    }
    let mut wanted = Vec::new();
    for id in ids {
        if let Some(target) = by_id.remove(id.as_str()) {
            wanted.push(Target {
                id: target.id.clone(),
                path: target.path.clone(),
                image: target.image.clone(),
            });
        }
    }
    wanted.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(wanted)
}

/// The deadline per file in force.
fn deadline() -> Duration {
    if rbl_db::test_mode() {
        if let Some(ms) = std::env::var(DEADLINE_ENV)
            .ok()
            .and_then(|ms| ms.trim().parse::<u64>().ok())
        {
            return Duration::from_millis(ms);
        }
    }
    DEADLINE
}

/// Reads each target's file in turn, with no lock held: `None` for a track
/// that has a sleeve already (its file is not read).
fn gather(targets: &[Target], staging: Option<&Path>) -> Vec<Option<Gathered>> {
    let deadline = deadline();
    let mounts = mount_points();
    let mut quiet: Vec<PathBuf> = Vec::new();
    targets
        .iter()
        .map(|target| {
            if !target.image.is_empty() {
                return None;
            }
            // Read from its offline copy when it has one (wreckordbox_offline).
            let file = wreckordbox_offline::readable(Path::new(&target.path));
            let volume = volume_of(&mounts, &file);
            if quiet.contains(&volume) {
                return Some(Gathered::NotRead(
                    "not tried: an earlier file on the same disk did not answer".to_owned(),
                ));
            }
            let staged = staging.map(|dir| dir.join(&target.id));
            let read = read_one(file, staged, deadline);
            if matches!(read, Gathered::NotRead(_)) {
                quiet.push(volume);
            }
            Some(read)
        })
        .collect()
}

/// Reads one file's cover on a thread of its own, waiting at most
/// `deadline`. A read that does not end in time is left to end by itself
/// (a thread blocked in the kernel cannot be stopped); its answer is not
/// waited for.
fn read_one(path: PathBuf, staged: Option<PathBuf>, deadline: Duration) -> Gathered {
    let (answer, answered) = mpsc::sync_channel(1);
    let shown = path.display().to_string();
    let spawned = std::thread::Builder::new()
        .name("artwork-read".to_owned())
        .spawn(move || {
            let _ = answer.send(cover(&path, staged.as_deref()));
        });
    if let Err(error) = spawned {
        return Gathered::NotRead(format!("{shown} could not be read: {error}"));
    }
    match answered.recv_timeout(deadline) {
        Ok(read) => read,
        Err(mpsc::RecvTimeoutError::Timeout) => Gathered::NotRead(format!(
            "{shown} did not answer within {} s: the disk holding it may be offline",
            deadline.as_secs_f32()
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Gathered::Failed(format!("{shown} could not be read"))
        }
    }
}

/// The embedded cover of the file at `path`, checked to be a JPEG or PNG
/// that decodes (rekordbox draws nothing else), staged at `staged` with its
/// extension when given.
fn cover(path: &Path, staged: Option<&Path>) -> Gathered {
    let bytes = match rbl_db::import::read_artwork(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Gathered::NoCover(None),
        Err(error) => return Gathered::Failed(error.to_string()),
    };
    let extension = match image::guess_format(&bytes) {
        Ok(image::ImageFormat::Jpeg) => "jpg",
        Ok(image::ImageFormat::Png) => "png",
        _ => {
            return Gathered::NoCover(Some("its embedded picture is not a JPEG or PNG".to_owned()))
        }
    };
    if let Err(error) = image::load_from_memory(&bytes) {
        return Gathered::Failed(format!("invalid embedded artwork: {error}"));
    }
    let Some(staged) = staged else {
        return Gathered::Cover(None);
    };
    let staged = staged.with_extension(extension);
    match std::fs::write(&staged, &bytes) {
        Ok(()) => Gathered::Cover(Some(staged)),
        Err(error) => {
            Gathered::Failed(format!("the cover could not be kept for the fill: {error}"))
        }
    }
}

/// The cover of the file at `path`, staged at `staged` with its extension;
/// `None` when it has none that can be read within the deadline.
pub(crate) fn staged_cover(path: &Path, staged: &Path) -> Option<PathBuf> {
    match read_one(path.to_path_buf(), Some(staged.to_path_buf()), deadline()) {
        Gathered::Cover(staged) => staged,
        _ => None,
    }
}

/// The mount points this process sees, longest first; empty where the
/// mount table cannot be read without touching the mounts themselves
/// (then every file counts as on one disk).
fn mount_points() -> Vec<PathBuf> {
    let Ok(table) = std::fs::read_to_string("/proc/self/mounts") else {
        return Vec::new();
    };
    let mut points: Vec<PathBuf> = table
        .lines()
        .filter_map(|line| line.split(' ').nth(1))
        .map(|point| PathBuf::from(unescape(point)))
        .collect();
    points.sort_by_key(|p| std::cmp::Reverse(p.as_os_str().len()));
    points
}

/// A mount table field as the kernel escapes it (`\040` for a space).
fn unescape(field: &str) -> String {
    let mut out = String::new();
    let mut chars = field.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            let digits: String = chars.clone().take(3).collect();
            if digits.len() == 3 {
                if let Ok(code) = u8::from_str_radix(&digits, 8) {
                    out.push(char::from(code));
                    chars.nth(2);
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

/// The disk `path` is on, as far as the mount table says: its longest
/// mount point, by name alone (nothing on the disk is touched).
fn volume_of(mounts: &[PathBuf], path: &Path) -> PathBuf {
    mounts
        .iter()
        .find(|point| path.starts_with(point))
        .cloned()
        .unwrap_or_default()
}

/// What an apply answers per track.
type Outcome = (String, (&'static str, Option<String>));

/// The apply: refusals first, the backup before a large Run, then the one
/// recorded edit, which fills each track whose sleeve is still empty.
fn apply(
    library: &OpenLibrary,
    stems: &Stems,
    pending: &[(String, PathBuf)],
) -> Result<(Vec<Outcome>, LibraryChanged), ServiceError> {
    // Again: the switch may have been turned while the files were read.
    refuse_writes(library)?;
    crate::mcp_guard::ceiling(pending.len())?;
    let ids: Vec<String> = pending.iter().map(|(id, _)| id.clone()).collect();
    crate::ledger::name_tracks(&ids);
    crate::large_run::before_write(library, stems, ids.iter().cloned())?;
    // The backup, if one was taken, is still of the moment before the
    // write; the gate is held from here through the write (reentrant).
    let _gate = crate::large_run::bound(library, stems, &ids)?;
    library.recorded_edit(Touched::Metadata(ids.clone()), TRACK_EDIT, |writer| {
        let mut edits = Vec::new();
        let mut outcomes = Vec::new();
        for (id, staged) in pending {
            // Read under the edit gate: an earlier read, or another client
            // meanwhile, never authorises replacing a sleeve.
            let now: Result<Option<String>, rusqlite::Error> = writer
                .library()
                .connection()
                .query_row(
                    "SELECT COALESCE(ImagePath, '') FROM djmdContent \
                     WHERE ID = ?1 AND rb_local_deleted = 0",
                    [id],
                    |r| r.get(0),
                )
                .optional();
            let outcome = match now {
                Ok(None) => (
                    "failed",
                    Some("the track is no longer in the Library".to_owned()),
                ),
                Ok(Some(image)) if !image.is_empty() => ("kept", None),
                Ok(Some(_)) => match writer.set_artwork_with_undo(id, Some(staged)) {
                    Ok((_, edit)) => {
                        edits.push(edit);
                        ("filled", None)
                    }
                    // What was written stays recorded; this track is
                    // reported, not hidden.
                    Err(error) => ("failed", Some(error.to_string())),
                },
                Err(error) => ("failed", Some(error.to_string())),
            };
            outcomes.push((id.clone(), outcome));
        }
        Ok((outcomes, LibraryEdit::Track(edits)))
    })
}
