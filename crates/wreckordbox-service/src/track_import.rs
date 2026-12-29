//! Import from a client (`tracks.import`): audio files added to the Library
//! where they stand, as the window's File > Import adds them, with an answer
//! for each file.
//!
//! Four steps, so that no file is read under the Library's lock or its edit
//! gate:
//!
//! 1. An import that is not a dry run is refused first, before anything is
//!    read, while Library Protection is on, the Library is on a protected
//!    Stick, or the caller may only propose.
//! 2. With no lock held, the paths are resolved and expanded ([`expand`]): a
//!    folder is walked in the order the window walks one, within limits. A
//!    walk that a limit cuts short refuses the whole call ([`codes`]):
//!    nothing is answered, or written, from part of a folder.
//! 3. With no lock held, each file is opened once and its tags, size and
//!    file id are read from that one open file
//!    ([`rbl_db::import::ReadFile`]): which is also what says a file cannot
//!    be imported and why.
//! 4. Under the Library lock: each file read is compared with the Library's
//!    tracks for a likely other copy, and (unless it is a dry run) one edit
//!    through the single edit path adds them with what was already read
//!    ([`rbl_db::write::Writer::import_read_files`]). Which files the
//!    Library already holds is decided there, inside the edit gate, against
//!    the Library as it is at the write: a track removed while the files
//!    were being read is not answered as held, its file is imported. The
//!    writer opens no file and asks the file system nothing. A dry run
//!    stops before the edit, answers from the Library as it reads then,
//!    and writes nothing anywhere; so does an import none of whose files
//!    could be read. When no track is added the generation stays and no
//!    client is told.
//!
//! # What a path means
//!
//! A path is the file the file system opens for it, exactly as given. A
//! path the file system opens nothing for is that one file refused, with
//! the reason: nothing there or a link that leads nowhere (`missing`), a
//! name used as a folder that is a file, a file named with a trailing
//! separator, a loop of links (`unreadable`, with the system's own words).
//! A path with `..` in it is resolved on disk (the folders before its last
//! name, links followed), because taking `..` out of the text names another
//! file when a folder before it is a link; the resolved path is kept only
//! when it is the same file the path as given opens. Any other path is
//! kept as given, links and all: what the DJ chose is what the Library
//! holds. A path that is not Unicode cannot be held by the Library (or sent
//! to this service) as the path it is, so that one file is skipped
//! (`not_representable`), whether it was named or found in a folder; no
//! other file is imported in its place.
//!
//! A file is already in the Library when a track holds that path, compared
//! as text once resolved as above. The same audio under another path (a
//! copy, or the same file through a link) is a new track, named in
//! `likely_copies` when its title and artists are those of a track the
//! Library holds.
//!
//! # Limits
//!
//! One import takes [`MAX_FILES`] files, counted as folders are listed, and
//! looks at [`MAX_ENTRIES`] folder entries. A folder is walked
//! [`MAX_DEPTH`] levels down from the nearest folder that was named: the
//! same rule whatever order the folders were named in.
//!
//! # Recording
//!
//! The audio files are only read: nothing is copied, moved or renamed. The
//! edit is outside the window's edit history, as the window's own import
//! is. The Ledger records it by name in the caller's Run (its own, or the
//! one named on the request), with each added track's id and path
//! (`payload.added`). No before-values exist for a new row, so `runs
//! unwind` does not reverse it: `tracks.remove_from_collection` takes an
//! imported track back out, and the file stays where it is. In a Run named
//! on the request each added track counts toward the large-Run backup
//! (wbx-25) like any track the Run changes. When the entry could not be
//! written the tracks are in the Library all the same and the answer says
//! so (`recording_pending`): of this import's own entry, not of another
//! command's.
//!
//! Nothing here analyses: the new track has what its tags say and no tempo,
//! beat grid, waveform, analysed key or artwork until the window analyses it.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use rbl_db::import::{ImportError, ReadFile, TrackTags};
use rbl_db::write::ImportOutcome;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::artwork::WithLibrary;
use crate::library::OpenLibrary;
use crate::lookup_match::{self, Side, Verdict};
use crate::protocol::{codes as shared_codes, LibraryChanged, ServiceError, Track};

/// Files added to the Library where they stand: takes an [`Import`],
/// answers an [`Imported`].
pub const TRACKS_IMPORT: &str = "tracks.import";

/// The most files one import takes. An import is a few files at a time; a
/// folder that turns out to hold a whole collection is refused whole.
pub const MAX_FILES: usize = 200;

/// How deep the folders of one import are walked: a named folder and this
/// many levels of folders inside it, counted from the nearest folder named.
/// A music folder is a handful deep.
pub const MAX_DEPTH: usize = 16;

/// How many folder entries (files and folders, audio or not) one import
/// looks at in all. A hundred times the files it takes: a folder with more
/// is not a folder of downloads.
pub const MAX_ENTRIES: usize = 20_000;

/// The most likely copies named for one file.
const MAX_COPIES: usize = 5;

/// How far apart two durations may be and still be one recording, in
/// seconds: only for saying whether a likely copy is the same mix.
const SAME_LENGTH_SECONDS: f64 = 2.0;

/// What a new track lacks, said with every answer that imports.
pub const NOT_ANALYSED: &str = "Not analysed: a new track has what its file's tags say (title, artist, \
     album, genre, label, year, comment, a key the tag names) and its length, and no tempo, beat grid, \
     waveform, analysed key or artwork. The window analyses it (Track > Analyze Track, or its offer at launch \
     when Auto Analysis is on); `tracks artwork fill` takes the cover from the file.";

/// How an import is taken back, said with every answer that imports.
pub const TAKE_BACK: &str = "`runs unwind` does not reverse an import. To take a track back out, \
     `tracks remove ID --confirm`: the audio file stays where it is.";

/// Said when the tracks were added and their Ledger entry could not be
/// written yet.
pub const RECORDING_PENDING: &str = "The tracks were added, but the Ledger entry that names them is still \
     waiting to be written. `runs show` of the Run lists it under `pending_recording`; resolve Ledger \
     recording (`runs spills`) before changing the Library again.";

/// Said of a track the Library holds whose file is not at its path.
pub const FILE_MISSING: &str =
    "the file is missing: nothing is at this path now (the track is still in the Library)";

/// The error codes this command adds: each refuses the whole call before
/// anything is written.
pub mod codes {
    /// More files than one import takes ([`MAX_FILES`](super::MAX_FILES)),
    /// counted as the folders are listed.
    pub const TOO_MANY_FILES: &str = "too_many_files";
    /// A folder could not be walked to its end within the limits
    /// ([`MAX_ENTRIES`](super::MAX_ENTRIES) entries,
    /// [`MAX_DEPTH`](super::MAX_DEPTH) folders deep); the message says
    /// which. Answering from part of a folder would hide files.
    pub const WALK_LIMIT: &str = "walk_limit";
}

/// Why a file was skipped, as `code` says it.
pub mod skipped {
    /// The path is not absolute: the service cannot know what it is
    /// relative to. (The CLI resolves a relative path before it asks.)
    pub const NOT_ABSOLUTE: &str = "not_absolute";
    /// The path is not Unicode, so the Library cannot hold it as the path
    /// it is.
    pub const NOT_REPRESENTABLE: &str = "not_representable";
    /// Nothing is at the path, or it is a link that leads nowhere.
    pub const MISSING: &str = "missing";
    /// Neither a file nor a folder.
    pub const NOT_A_FILE: &str = "not_a_file";
    /// Not a format rekordbox plays.
    pub const NOT_AUDIO: &str = "not_audio";
    /// The file system would not open the path (a name in it used as a
    /// folder is a file, a file named with a trailing separator, a loop of
    /// links), its tags could not be read, or (a folder) it could not be
    /// listed. The reason says which.
    pub const UNREADABLE: &str = "unreadable";
    /// A folder with no audio file under it.
    pub const NO_AUDIO_FILES: &str = "no_audio_files";
}

/// The outcomes a file can have.
pub mod outcomes {
    pub const IMPORTED: &str = "imported";
    pub const WOULD_IMPORT: &str = "would_import";
    pub const ALREADY_IN_LIBRARY: &str = "already_in_library";
    pub const SKIPPED: &str = "skipped";
}

/// The arguments of `tracks.import`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    /// Files and folders, as absolute paths. A folder is walked for the
    /// audio files under it.
    pub paths: Vec<String>,
    /// Answer what an import would do, importing nothing and writing
    /// nothing.
    #[serde(default)]
    pub dry_run: bool,
    /// Places in `paths` (from 0) whose text is not the path the caller was
    /// given, because that path is not Unicode and this text is only how it
    /// reads. Each is skipped (`not_representable`) and never opened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_representable: Vec<usize>,
}

/// A track the Library holds whose title and artists are a file's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LikelyCopy {
    pub id: String,
    pub title: String,
    pub artist: String,
    /// Empty when the track has none.
    pub mix_name: String,
    pub duration_seconds: u32,
    /// Whether it also looks like the same mix: the same mix name (none
    /// and "Original Mix" are the same) and the same length to two seconds.
    pub same_mix: bool,
}

/// What happened to one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedFile {
    /// The file (or, for a folder with nothing to import, the folder).
    pub path: String,
    /// `imported`, `would_import` (a dry run), `already_in_library` or
    /// `skipped`.
    pub outcome: String,
    /// The track: the new one, or the one the Library already held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<u32>,
    /// Why it was skipped, as one of [`skipped`]'s names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Why it was skipped, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Something to know that changes no outcome: a track already in the
    /// Library whose file is missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Tracks the Library already held, under other paths, with this
    /// file's title and artists. Information only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub likely_copies: Vec<LikelyCopy>,
}

/// What `tracks.import` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    pub dry_run: bool,
    /// One for each file, in the order given (a folder's in the order
    /// they were walked). A file or folder named twice, or found again
    /// under another folder named, is answered once, where it came first.
    pub files: Vec<ImportedFile>,
    pub imported: usize,
    /// In a dry run: how many an import would add.
    pub would_import: usize,
    pub already_in_library: usize,
    pub skipped: usize,
    /// The generation after the import; left out when nothing was added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<u32>,
    /// Always `false`: an import does not analyse (see `not_analysed`).
    pub analysed: bool,
    /// What a new track has and lacks until the window analyses it.
    pub not_analysed: String,
    /// How an imported track is taken back out.
    pub take_back: String,
    /// The tracks were added and their Ledger entry is not written yet
    /// (see `warning`). Left out otherwise.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recording_pending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// What was decided about the backup of the Run this import joined
    /// (`--run`): put in by the service, never by this module.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_run: Option<Value>,
}

/// A place in the answer: a row already decided, or a file to settle.
enum Slot {
    Row(ImportedFile),
    File(PathBuf),
}

/// A file that was read, waiting for the Library.
struct Ready {
    /// Its place in the answer.
    at: usize,
    file: ReadFile,
}

/// A file that could not be read: skipped, unless it is a track the
/// Library holds (one whose file has gone).
struct Unread {
    /// Its place in the answer.
    at: usize,
    path: PathBuf,
    /// Why it was skipped.
    skip: ImportedFile,
}

/// Answers `tracks.import`, taking the Library only for the steps that
/// need it (see the module's documentation). `recording_pending` asks the
/// Ledger, after an import, whether this command's own entry is still to
/// be written.
pub(crate) fn answer(
    args: &Value,
    with: &WithLibrary<'_>,
    recording_pending: &dyn Fn() -> bool,
) -> Result<(Value, Option<LibraryChanged>), ServiceError> {
    let request: Import = serde_json::from_value(args.clone())
        .map_err(|e| ServiceError::new(shared_codes::BAD_REQUEST, e.to_string()))?;
    if request.paths.is_empty() {
        return Err(ServiceError::new(
            shared_codes::BAD_REQUEST,
            "name the files or folders to import",
        ));
    }
    if !request.dry_run {
        crate::artwork::with_library(with, crate::artwork::refuse_writes)?;
    }
    let slots = expand(&request, &Limits::default())?;
    let (mut files, ready, unread) = gather(slots);
    let changed = crate::artwork::with_library(with, |library| {
        settle(library, &mut files, ready, unread, request.dry_run)
    })?;
    let count = |outcome: &str| files.iter().filter(|file| file.outcome == outcome).count();
    let imported = count(outcomes::IMPORTED);
    let pending = imported > 0 && recording_pending();
    let answer = Imported {
        dry_run: request.dry_run,
        imported,
        would_import: count(outcomes::WOULD_IMPORT),
        already_in_library: count(outcomes::ALREADY_IN_LIBRARY),
        skipped: count(outcomes::SKIPPED),
        generation: changed.map(|changed| changed.generation),
        analysed: false,
        not_analysed: NOT_ANALYSED.to_owned(),
        take_back: TAKE_BACK.to_owned(),
        recording_pending: pending,
        warning: pending.then(|| RECORDING_PENDING.to_owned()),
        large_run: None,
        files,
    };
    let value = serde_json::to_value(&answer).map_err(|e| {
        ServiceError::new(
            shared_codes::SERVICE_FAILED,
            format!("could not answer: {e}"),
        )
    })?;
    Ok((value, changed))
}

fn row(path: &Path, outcome: &str) -> ImportedFile {
    ImportedFile {
        path: path.to_string_lossy().into_owned(),
        outcome: outcome.to_owned(),
        id: None,
        title: None,
        artist: None,
        duration_seconds: None,
        code: None,
        reason: None,
        note: None,
        likely_copies: Vec::new(),
    }
}

fn skip(path: &Path, code: &str, reason: impl Into<String>) -> ImportedFile {
    ImportedFile {
        code: Some(code.to_owned()),
        reason: Some(reason.into()),
        ..row(path, outcomes::SKIPPED)
    }
}

fn not_representable(path: &Path) -> ImportedFile {
    skip(
        path,
        skipped::NOT_REPRESENTABLE,
        "this path is not Unicode, so the Library cannot hold it as the path it is (shown here as it reads); \
         rename the file or folder",
    )
}

fn already(path: &Path, track: Track) -> ImportedFile {
    ImportedFile {
        id: Some(track.id),
        title: Some(track.title),
        artist: Some(track.artist),
        // Only said of a file that is not there: never read otherwise.
        note: (!path.exists()).then(|| FILE_MISSING.to_owned()),
        ..row(path, outcomes::ALREADY_IN_LIBRARY)
    }
}

/// The path the file system opens for `given`, as the Library is to hold
/// it, and whether it is a folder; or the row that says why it cannot be
/// imported (see "What a path means" in the module's documentation).
///
/// The file system is asked about the path exactly as it was given, before
/// its text is touched: only that says a name used as a folder is a file
/// (`a.wav/../b.wav`, `a.wav/`), which neither the text nor resolving the
/// folders before the last name does on every system.
fn resolve(given: &str) -> Result<(PathBuf, bool), Box<ImportedFile>> {
    let path = Path::new(given);
    if !path.is_absolute() {
        return Err(Box::new(skip(
            path,
            skipped::NOT_ABSOLUTE,
            "not an absolute path",
        )));
    }
    let gone = || {
        Box::new(skip(
            path,
            skipped::MISSING,
            "there is no file at this path",
        ))
    };
    let opened = match std::fs::metadata(path) {
        Ok(opened) => Some(opened),
        // Nothing there: still a path, which a track may hold.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(Box::new(skip(
                path,
                skipped::UNREADABLE,
                format!("the file system opens nothing for this path as it is written: {error}"),
            )))
        }
    };
    let resolved = if path
        .components()
        .any(|part| matches!(part, Component::ParentDir))
    {
        // Taking `..` out of the text is wrong past a linked folder: ask
        // the file system for the folders, and keep the last name.
        let resolved = match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => std::fs::canonicalize(parent)
                .map_err(|_| gone())?
                .join(name),
            _ => std::fs::canonicalize(path).map_err(|_| gone())?,
        };
        // Kept only as another name for the same file.
        let same = match (&opened, std::fs::metadata(&resolved)) {
            (Some(opened), Ok(there)) => same_file(opened, &there),
            (None, there) => there.is_err(),
            (Some(_), Err(_)) => false,
        };
        if !same {
            return Err(Box::new(skip(
                path,
                skipped::UNREADABLE,
                "this path could not be resolved to one file; name the file without `..`",
            )));
        }
        resolved
    } else {
        // `.` and a trailing separator mean nothing more to the file
        // system once it has opened the path as given.
        path.components()
            .filter(|part| !matches!(part, Component::CurDir))
            .collect()
    };
    if resolved.to_str().is_none() {
        return Err(Box::new(not_representable(&resolved)));
    }
    Ok((resolved, opened.is_some_and(|opened| opened.is_dir())))
}

#[cfg(unix)]
fn same_file(one: &std::fs::Metadata, other: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    one.dev() == other.dev() && one.ino() == other.ino()
}

/// Where the file system's own numbers are not in a file's metadata.
#[cfg(not(unix))]
fn same_file(one: &std::fs::Metadata, other: &std::fs::Metadata) -> bool {
    one.is_dir() == other.is_dir() && one.len() == other.len()
}

/// How far one import walks ([`MAX_FILES`], [`MAX_DEPTH`], [`MAX_ENTRIES`]).
struct Limits {
    files: usize,
    depth: usize,
    entries: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            files: MAX_FILES,
            depth: MAX_DEPTH,
            entries: MAX_ENTRIES,
        }
    }
}

/// The walk of one import's folders: each folder is listed once however
/// often it is named or met, and every limit is one for the whole call.
struct Walk<'a> {
    limits: &'a Limits,
    entries: usize,
    files: usize,
    /// Every folder named: depth is counted from the nearest of them, so
    /// the order they were named in decides nothing.
    roots: HashSet<PathBuf>,
    /// Each folder listed, and whether audio was found under it.
    walked: HashMap<PathBuf, bool>,
    /// Each file given a place in the answer.
    seen: HashSet<PathBuf>,
    slots: Vec<Slot>,
}

impl Walk<'_> {
    /// Gives `path` its place in the answer, the first time it is met.
    fn file(&mut self, path: PathBuf) -> Result<(), ServiceError> {
        if !self.seen.insert(path.clone()) {
            return Ok(());
        }
        self.files += 1;
        if self.files > self.limits.files {
            return Err(self.too_many());
        }
        self.slots.push(Slot::File(path));
        Ok(())
    }

    fn too_many(&self) -> ServiceError {
        ServiceError::new(
            codes::TOO_MANY_FILES,
            format!(
                "more files than one import takes ({}); nothing was imported. Name fewer files or a \
                 smaller folder",
                self.limits.files
            ),
        )
    }

    /// Walks `dir` in the order the window's import walks a folder
    /// (`rbl_db::import::audio_files_in`: depth first, by name with case
    /// ignored, a subfolder's files where the subfolder sits, hidden names
    /// and links left out) and answers whether audio is under it. Unlike
    /// that walk it is bounded as it lists, before anything is sorted, and
    /// a limit met is an error, not a shorter list: the audio files are
    /// counted as they are listed, so a folder of too many is refused as
    /// that (`too_many_files`) at the first one too many.
    fn folder(&mut self, dir: &Path, depth: usize) -> Result<bool, ServiceError> {
        if let Some(&audio) = self.walked.get(dir) {
            return Ok(audio);
        }
        // A folder named is its own start, wherever it was met.
        let depth = if self.roots.contains(dir) { 0 } else { depth };
        let cut_short = |what: String| {
            ServiceError::new(
                codes::WALK_LIMIT,
                format!(
                    "{what}; nothing was imported, because the files past that would be left out unsaid. \
                     Name a smaller folder, or the files themselves"
                ),
            )
        };
        if depth > self.limits.depth {
            return Err(cut_short(format!(
                "{} is more than {} folders deep in a folder named, which is as deep as one import goes",
                dir.display(),
                self.limits.depth
            )));
        }
        let listing = match std::fs::read_dir(dir) {
            Ok(listing) => listing,
            Err(error) => {
                self.slots.push(Slot::Row(skip(
                    dir,
                    skipped::UNREADABLE,
                    format!("this folder could not be listed: {error}"),
                )));
                // Not "no audio files": that is not known.
                self.walked.insert(dir.to_path_buf(), true);
                return Ok(true);
            }
        };
        let mut entries = Vec::new();
        // Audio files of this folder that are yet to be given a place.
        let mut found = 0;
        for entry in listing.flatten() {
            let kind = entry.file_type().ok();
            let name = entry.file_name().to_string_lossy().into_owned();
            // `.Trashes`, and the `._Track.mp3` files macOS leaves on other
            // disks: hidden, so not walked.
            let hidden = name.starts_with('.');
            if !hidden && kind.is_some_and(|kind| kind.is_file()) {
                let path = entry.path();
                if rbl_db::import::is_audio(&path)
                    && path.to_str().is_some()
                    && !self.seen.contains(&path)
                {
                    found += 1;
                    if self.files + found > self.limits.files {
                        return Err(self.too_many());
                    }
                }
            }
            if self.entries == self.limits.entries {
                return Err(cut_short(format!(
                    "the folders named hold more than the {} entries one import looks at (reached in {})",
                    self.limits.entries,
                    dir.display()
                )));
            }
            self.entries += 1;
            if !hidden {
                entries.push((name.to_uppercase(), name, entry, kind));
            }
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let mut audio = false;
        for (_, _, entry, kind) in entries {
            let Some(kind) = kind else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                audio |= self.folder(&path, depth + 1)?;
            } else if kind.is_file() && rbl_db::import::is_audio(&path) {
                audio = true;
                if path.to_str().is_none() {
                    if self.seen.insert(path.clone()) {
                        self.slots.push(Slot::Row(not_representable(&path)));
                    }
                } else {
                    self.file(path)?;
                }
            }
        }
        self.walked.insert(dir.to_path_buf(), audio);
        Ok(audio)
    }
}

/// Resolves and expands the paths, with no lock held and no file opened:
/// a place in the answer for each file, in the order given, or the refusal
/// of the whole call when a limit is met.
fn expand(request: &Import, limits: &Limits) -> Result<Vec<Slot>, ServiceError> {
    let mut given_before: HashSet<&str> = HashSet::new();
    // Every path is resolved before any folder is walked, so that the walk
    // knows each folder named, whichever comes first.
    let resolved: Vec<_> = request
        .paths
        .iter()
        .enumerate()
        .filter_map(|(at, given)| {
            if request.not_representable.contains(&at) {
                return Some(Err(Box::new(not_representable(Path::new(given)))));
            }
            given_before.insert(given).then(|| resolve(given))
        })
        .collect();
    let mut walk = Walk {
        limits,
        entries: 0,
        files: 0,
        roots: resolved
            .iter()
            .filter_map(|path| match path {
                Ok((path, true)) => Some(path.clone()),
                _ => None,
            })
            .collect(),
        walked: HashMap::new(),
        seen: HashSet::new(),
        slots: Vec::new(),
    };
    let mut said_empty: HashSet<PathBuf> = HashSet::new();
    for path in resolved {
        match path {
            Err(row) => walk.slots.push(Slot::Row(*row)),
            // A folder walked already (named again under another spelling,
            // or met inside another) is not listed again; one with no
            // audio under it is said so once.
            Ok((path, true)) => {
                if !walk.folder(&path, 0)? && said_empty.insert(path.clone()) {
                    walk.slots.push(Slot::Row(skip(
                        &path,
                        skipped::NO_AUDIO_FILES,
                        "a folder with no audio file under it",
                    )));
                }
            }
            Ok((path, false)) => walk.file(path)?,
        }
    }
    Ok(walk.slots)
}

/// Reads each file, with no lock held: one row for each place in the
/// answer, the files that can be imported, and the ones that could not be
/// read. A file is opened here, once, and nowhere else: what the Library
/// already holds is not asked yet, because that is decided at the write.
fn gather(slots: Vec<Slot>) -> (Vec<ImportedFile>, Vec<Ready>, Vec<Unread>) {
    let mut rows = Vec::with_capacity(slots.len());
    let mut ready = Vec::new();
    let mut unread = Vec::new();
    for slot in slots {
        let path = match slot {
            Slot::Row(row) => {
                rows.push(row);
                continue;
            }
            Slot::File(path) => path,
        };
        match read(&path) {
            Ok(file) => {
                ready.push(Ready {
                    at: rows.len(),
                    file,
                });
                // Settled against the Library; a skip until then, so a
                // file is never answered as imported by default.
                rows.push(skip(&path, skipped::UNREADABLE, "not settled"));
            }
            Err((code, reason)) => {
                let skip = skip(&path, code, reason);
                unread.push(Unread {
                    at: rows.len(),
                    path,
                    skip: skip.clone(),
                });
                rows.push(skip);
            }
        }
    }
    (rows, ready, unread)
}

/// A file as it was read through one open handle, or why it cannot be
/// imported.
fn read(path: &Path) -> Result<ReadFile, (&'static str, String)> {
    if !path.exists() {
        return Err((skipped::MISSING, "there is no file at this path".to_owned()));
    }
    ReadFile::open(path).map_err(|error| {
        let code = match &error {
            ImportError::NotAFile(_) => skipped::NOT_A_FILE,
            ImportError::UnsupportedFormat { .. } => skipped::NOT_AUDIO,
            ImportError::Unreadable { .. } => skipped::UNREADABLE,
        };
        let reason = match &error {
            ImportError::UnsupportedFormat { .. } => format!(
                "not an audio file rekordbox plays ({})",
                rbl_db::import::AUDIO_EXTENSIONS.join(", ")
            ),
            other => other.reason(),
        };
        (code, reason)
    })
}

/// The Library's tracks by the title they are compared by, for
/// [`copies`]: made once for an import.
struct Held<'a> {
    index: &'a rbl_index::Library,
    by_path: HashMap<&'a str, rbl_index::Row>,
    by_title: HashMap<String, Vec<rbl_index::Row>>,
}

impl<'a> Held<'a> {
    /// By path and by title.
    fn of(index: &'a rbl_index::Library) -> Self {
        let mut by_path = HashMap::new();
        let mut by_title: HashMap<String, Vec<rbl_index::Row>> = HashMap::new();
        for at in 0..index.len() {
            let Ok(row) = rbl_index::Row::try_from(at) else {
                break;
            };
            by_path.entry(index.folder_path.get(at)).or_insert(row);
            // A title with nothing left to compare (only punctuation) is
            // the same as every other such title: no evidence of a copy.
            let title = bare_title(index.title.get(at));
            if !title.is_empty() {
                by_title.entry(title).or_default().push(row);
            }
        }
        Self {
            index,
            by_path,
            by_title,
        }
    }

    /// The track that holds `path`, as text. A path that is not Unicode
    /// is no track's.
    fn at(&self, path: &Path) -> Option<rbl_index::Row> {
        self.by_path.get(path.to_str()?).copied()
    }

    /// The tracks whose title and artists are `tags`'s, by the comparison
    /// a lookup makes ([`lookup_match::check`]): the same title once a mix
    /// name at its end is set aside, and the same artist names in any
    /// order. A file with no artist in its tags matches nothing, and
    /// neither does a title with nothing to compare once it is normalised
    /// ("!!!").
    fn copies(&self, tags: &TrackTags) -> Vec<LikelyCopy> {
        let title = bare_title(&tags.title);
        if title.is_empty() {
            return Vec::new();
        }
        let Some(rows) = self.by_title.get(&title) else {
            return Vec::new();
        };
        let file = Side {
            artist: tags.artist.clone(),
            title: tags.title.clone(),
            duration_seconds: Some(f64::from(tags.duration_sec)),
            ..Side::default()
        };
        let mut copies = Vec::new();
        for &row in rows {
            let at = row as usize;
            let length = self.index.length_sec.get(at).copied().unwrap_or(0);
            let track = Side {
                artist: self.index.artist_name(row).to_owned(),
                title: self.index.title.get(at).to_owned(),
                mix_name: self.index.mix_name(row).to_owned(),
                duration_seconds: Some(f64::from(length)),
                ..Side::default()
            };
            let checked = lookup_match::check(&track, &file, SAME_LENGTH_SECONDS);
            let same = |field: &str| {
                checked
                    .findings
                    .iter()
                    .any(|found| found.field == field && found.verdict == Verdict::Accepted)
            };
            if !(same("title") && same("artist")) {
                continue;
            }
            copies.push(LikelyCopy {
                id: self.index.ids.get(at).copied().unwrap_or(0).to_string(),
                title: track.title,
                artist: track.artist,
                mix_name: track.mix_name,
                duration_seconds: length,
                same_mix: same("mix_name") && same("duration"),
            });
            if copies.len() == MAX_COPIES {
                break;
            }
        }
        copies
    }
}

/// A title as two copies of a track share it: without a mix name at its
/// end, compared as a lookup compares titles.
fn bare_title(title: &str) -> String {
    lookup_match::title_key(&lookup_match::split_title(title).0)
}

/// Settles each file against the Library and, unless it is a dry run,
/// imports the ones it does not hold with what was already read: one edit.
/// What to tell clients, when a track was added.
///
/// A dry run, and an import with no file that could be read, answer from
/// the Library as it reads now and write nothing. Otherwise which files
/// the Library holds is decided by the writer inside the edit gate (its
/// outcomes, and for a file that could not be read the track at its path),
/// and what was read here before the gate only says how many tracks the
/// edit may add at most.
fn settle(
    library: &OpenLibrary,
    files: &mut [ImportedFile],
    ready: Vec<Ready>,
    unread: Vec<Unread>,
    dry_run: bool,
) -> Result<Option<LibraryChanged>, ServiceError> {
    let index = library.index()?;
    let held = Held::of(&index);
    for file in &unread {
        if let (Some(row), Some(existing)) = (files.get_mut(file.at), held.at(&file.path)) {
            *row = already(&file.path, crate::library::track(&index, existing));
        }
    }
    // Each file read as it is answered when it is added, and the paths the
    // Library does not seem to hold.
    let mut new_rows = Vec::with_capacity(ready.len());
    let mut fresh = Vec::new();
    for file in &ready {
        let (path, tags) = (file.file.path(), file.file.tags());
        let new_row = ImportedFile {
            title: Some(tags.title.clone()),
            artist: Some(tags.artist.clone()),
            duration_seconds: Some(tags.duration_sec),
            likely_copies: held.copies(tags),
            ..self::row(path, outcomes::WOULD_IMPORT)
        };
        if let Some(row) = files.get_mut(file.at) {
            *row = if let Some(existing) = held.at(path) {
                already(path, crate::library::track(&index, existing))
            } else {
                fresh.push(path.to_string_lossy().into_owned());
                new_row.clone()
            };
        }
        new_rows.push(new_row);
    }
    if dry_run || ready.is_empty() {
        return Ok(None);
    }
    crate::mcp_guard::ceiling(fresh.len())?;
    let places: Vec<(usize, PathBuf)> = ready
        .iter()
        .map(|file| (file.at, file.file.path().to_path_buf()))
        .collect();
    let read: Vec<ReadFile> = ready.into_iter().map(|file| file.file).collect();
    // The track at the path of each file that could not be read, asked
    // inside the gate.
    let mut held_unread: Vec<Option<String>> = Vec::new();
    let (written, changed) = library.import_edit(fresh, |writer| {
        for file in &unread {
            held_unread.push(writer.track_id_at(&file.path)?);
        }
        let written = writer.import_read_files(read)?;
        // For the entry the Ledger makes of this write, once it is made.
        let added: Vec<(String, String)> = written
            .iter()
            .zip(&places)
            .filter_map(|(outcome, (_, path))| match outcome {
                ImportOutcome::Added(id) => Some((id.clone(), path.to_string_lossy().into_owned())),
                _ => None,
            })
            .collect();
        crate::ledger::name_added(&added);
        Ok(written)
    })?;
    // Read back from the index the edit refreshed, not assumed.
    let after = library.index()?;
    let held_now = |path: &Path, id: String| match after.row_of(&id) {
        Some(found) => already(path, crate::library::track(&after, found)),
        None => ImportedFile {
            id: Some(id),
            ..row(path, outcomes::ALREADY_IN_LIBRARY)
        },
    };
    for (file, id) in unread.into_iter().zip(held_unread) {
        if let Some(row) = files.get_mut(file.at) {
            *row = match id {
                Some(id) => held_now(&file.path, id),
                None => file.skip,
            };
        }
    }
    for (((at, path), outcome), new_row) in places.into_iter().zip(written).zip(new_rows) {
        let Some(row) = files.get_mut(at) else {
            continue;
        };
        *row = match outcome {
            ImportOutcome::Added(id) => {
                let mut added = ImportedFile {
                    outcome: outcomes::IMPORTED.to_owned(),
                    id: Some(id.clone()),
                    ..new_row
                };
                if let Some(found) = after.row_of(&id) {
                    let track = crate::library::track(&after, found);
                    added.title = Some(track.title);
                    added.artist = Some(track.artist);
                }
                // A track removed since the copies were looked for is no
                // copy to name.
                added
                    .likely_copies
                    .retain(|copy| after.row_of(&copy.id).is_some());
                added
            }
            // The Library holds the path, as the write found it.
            ImportOutcome::Existing(id) => held_now(&path, id),
            ImportOutcome::Refused(reason) => skip(&path, skipped::UNREADABLE, reason),
        };
    }
    Ok(changed)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, reason = "test fixtures")]
mod tests {
    use super::*;

    fn asked(paths: &[&Path]) -> Import {
        Import {
            paths: paths
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect(),
            dry_run: true,
            not_representable: Vec::new(),
        }
    }

    fn files(slots: &[Slot]) -> Vec<&Path> {
        slots
            .iter()
            .filter_map(|slot| match slot {
                Slot::File(path) => Some(path.as_path()),
                Slot::Row(_) => None,
            })
            .collect()
    }

    fn rows(slots: &[Slot]) -> Vec<&ImportedFile> {
        slots
            .iter()
            .filter_map(|slot| match slot {
                Slot::Row(row) => Some(row),
                Slot::File(_) => None,
            })
            .collect()
    }

    #[test]
    fn a_path_keeps_its_text_unless_it_goes_up_a_folder() {
        assert_eq!(
            resolve("/music/./bought/one.wav").unwrap().0,
            PathBuf::from("/music/bought/one.wav")
        );
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("new")).unwrap();
        let up = dir.path().join("new/../one.wav");
        assert_eq!(
            resolve(up.to_str().unwrap()).unwrap().0,
            std::fs::canonicalize(dir.path()).unwrap().join("one.wav")
        );
        // Up from a folder that is not there: no file is at that path.
        let nowhere = dir.path().join("absent/../one.wav");
        assert_eq!(
            resolve(nowhere.to_str().unwrap())
                .unwrap_err()
                .code
                .as_deref(),
            Some(skipped::MISSING)
        );
    }

    #[test]
    fn a_relative_path_and_a_missing_file_are_skipped_with_their_codes() {
        let request = Import {
            paths: vec![
                "near.wav".to_owned(),
                "/nowhere-at-all/there/gone.wav".to_owned(),
            ],
            dry_run: true,
            not_representable: Vec::new(),
        };
        let slots = expand(&request, &Limits::default()).unwrap();
        let (rows, ready, unread) = gather(slots);
        assert!(ready.is_empty());
        assert_eq!(unread.len(), 1, "the missing file may still be a track");
        assert_eq!(rows[0].code.as_deref(), Some(skipped::NOT_ABSOLUTE));
        assert_eq!(rows[1].code.as_deref(), Some(skipped::MISSING));
    }

    #[test]
    fn more_files_than_one_import_takes_are_refused_whole() {
        let dir = tempfile::tempdir().unwrap();
        for at in 0..=MAX_FILES {
            std::fs::write(dir.path().join(format!("{at}.wav")), b"").unwrap();
        }
        let Err(refused) = expand(&asked(&[dir.path()]), &Limits::default()) else {
            panic!("one file too many was taken");
        };
        assert_eq!(refused.code, codes::TOO_MANY_FILES);
    }

    #[test]
    fn a_folder_is_walked_in_the_windows_order() {
        let dir = tempfile::tempdir().unwrap();
        for path in [
            "b.mp3",
            "A.mp3",
            "c.wav",
            "cover.jpg",
            "._b.mp3",
            "B Side/2.mp3",
            "B Side/1.flac",
            "B Side/Deeper/x.aiff",
            ".hidden/secret.mp3",
            "Empty/notes.txt",
        ] {
            let full = dir.path().join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, b"").unwrap();
        }
        let slots = expand(&asked(&[dir.path()]), &Limits::default()).unwrap();
        let mut budget = rbl_db::import::WalkBudget::new(MAX_DEPTH, MAX_ENTRIES);
        let theirs = rbl_db::import::audio_files_in(dir.path(), &mut budget);
        assert_eq!(theirs.len(), 6);
        assert_eq!(
            files(&slots),
            theirs.iter().map(PathBuf::as_path).collect::<Vec<_>>()
        );
        assert_eq!(rows(&slots).len(), 0);
    }

    #[test]
    fn each_limit_refuses_the_walk_where_it_is_met_and_says_which() {
        let dir = tempfile::tempdir().unwrap();
        for path in ["one/a.wav", "one/two/b.wav", "one/two/three/c.wav"] {
            let full = dir.path().join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, b"").unwrap();
        }
        let within = Limits {
            files: 3,
            depth: 3,
            entries: 6,
        };
        assert_eq!(
            files(&expand(&asked(&[dir.path()]), &within).unwrap()).len(),
            3
        );
        for (limits, code, says) in [
            (
                Limits {
                    depth: 2,
                    ..Limits::default()
                },
                codes::WALK_LIMIT,
                "2 folders deep",
            ),
            (
                Limits {
                    entries: 5,
                    ..Limits::default()
                },
                codes::WALK_LIMIT,
                "5 entries",
            ),
            (
                Limits {
                    files: 2,
                    ..Limits::default()
                },
                codes::TOO_MANY_FILES,
                "(2)",
            ),
        ] {
            let Err(refused) = expand(&asked(&[dir.path()]), &limits) else {
                panic!("a walk past {says} was answered");
            };
            assert_eq!(refused.code, code);
            assert!(refused.message.contains(says), "{}", refused.message);
        }
    }

    #[test]
    fn audio_files_are_counted_as_a_folder_is_listed_before_the_entries_run_out() {
        let dir = tempfile::tempdir().unwrap();
        for at in 0..6 {
            std::fs::write(dir.path().join(format!("{at}.wav")), b"").unwrap();
        }
        // Both limits are passed by this folder: too many files is the
        // truer refusal, and the one met first.
        let limits = Limits {
            files: 2,
            entries: 4,
            ..Limits::default()
        };
        let Err(refused) = expand(&asked(&[dir.path()]), &limits) else {
            panic!("six files were taken");
        };
        assert_eq!(refused.code, codes::TOO_MANY_FILES);
        // Entries that are not audio still run out as entries.
        for at in 0..6 {
            std::fs::rename(
                dir.path().join(format!("{at}.wav")),
                dir.path().join(format!("{at}.txt")),
            )
            .unwrap();
        }
        let Err(refused) = expand(&asked(&[dir.path()]), &limits) else {
            panic!("six entries were looked at");
        };
        assert_eq!(refused.code, codes::WALK_LIMIT);
    }

    #[test]
    fn depth_is_counted_from_the_nearest_folder_named_in_any_order() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("one/two/three");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("c.wav"), b"").unwrap();
        let near = dir.path().join("one/two");
        let limits = Limits {
            depth: 1,
            ..Limits::default()
        };
        assert!(expand(&asked(&[dir.path()]), &limits).is_err());
        for order in [[dir.path(), near.as_path()], [near.as_path(), dir.path()]] {
            let slots = expand(&asked(&order), &limits).unwrap();
            assert_eq!(files(&slots), vec![deep.join("c.wav")]);
        }
        // Two levels below the nearest folder named is still too deep.
        let far = dir.path().join("one");
        for order in [[dir.path(), far.as_path()], [far.as_path(), dir.path()]] {
            let Err(refused) = expand(&asked(&order), &limits) else {
                panic!("a folder two levels down was walked");
            };
            assert_eq!(refused.code, codes::WALK_LIMIT);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_path_is_asked_of_the_file_system_as_it_was_given() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("plain.wav"), b"").unwrap();
        std::fs::write(root.join("clip.wav"), b"").unwrap();
        std::fs::create_dir(root.join("folder")).unwrap();
        std::os::unix::fs::symlink(root.join("nowhere"), root.join("dangling.wav")).unwrap();
        std::os::unix::fs::symlink(root.join("round.wav"), root.join("round.wav")).unwrap();
        let code = |tail: &str| {
            resolve(&format!("{}/{tail}", root.display()))
                .map(|(path, folder)| (path.strip_prefix(&root).unwrap().to_path_buf(), folder))
                .map_err(|row| row.code.unwrap())
        };
        // A file used as a folder, and a file named as one.
        assert_eq!(
            code("plain.wav/../clip.wav"),
            Err(skipped::UNREADABLE.to_owned())
        );
        assert_eq!(code("clip.wav/"), Err(skipped::UNREADABLE.to_owned()));
        assert_eq!(code("clip.wav/."), Err(skipped::UNREADABLE.to_owned()));
        assert_eq!(code("round.wav"), Err(skipped::UNREADABLE.to_owned()));
        // Nothing there is still a path a track may hold; it is answered
        // `missing` when it is read.
        assert_eq!(
            code("dangling.wav"),
            Ok((PathBuf::from("dangling.wav"), false))
        );
        assert_eq!(code("gone.wav"), Ok((PathBuf::from("gone.wav"), false)));
        assert_eq!(
            code("folder/../gone.wav"),
            Ok((PathBuf::from("gone.wav"), false))
        );
        // What does open keeps its meaning.
        assert_eq!(
            code("folder/../clip.wav"),
            Ok((PathBuf::from("clip.wav"), false))
        );
        assert_eq!(code("folder/"), Ok((PathBuf::from("folder"), true)));
        assert_eq!(code("./clip.wav"), Ok((PathBuf::from("clip.wav"), false)));
    }

    #[test]
    fn a_folder_named_again_or_inside_another_spends_nothing_more() {
        let dir = tempfile::tempdir().unwrap();
        for path in ["a.wav", "inner/b.wav", "inner/notes.txt"] {
            let full = dir.path().join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, b"").unwrap();
        }
        let inner = dir.path().join("inner");
        // Four entries in all: just enough to list each folder once.
        let limits = Limits {
            entries: 4,
            ..Limits::default()
        };
        let request = asked(&[&inner, dir.path(), &inner, dir.path()]);
        let slots = expand(&request, &limits).unwrap();
        assert_eq!(
            files(&slots),
            vec![inner.join("b.wav"), dir.path().join("a.wav")]
        );
        assert!(
            rows(&slots).is_empty(),
            "no folder is said to hold no audio"
        );
    }

    #[test]
    fn an_argument_marked_as_not_the_path_given_is_never_opened() {
        let dir = tempfile::tempdir().unwrap();
        let decoy = dir.path().join("b\u{fffd}d.wav");
        std::fs::write(&decoy, b"").unwrap();
        let request = Import {
            not_representable: vec![0],
            ..asked(&[&decoy])
        };
        let slots = expand(&request, &Limits::default()).unwrap();
        assert_eq!(files(&slots).len(), 0);
        assert_eq!(
            rows(&slots)[0].code.as_deref(),
            Some(skipped::NOT_REPRESENTABLE)
        );
    }

    /// Only where a file's name can be something other than Unicode.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_found_in_a_folder_whose_name_is_not_unicode_is_skipped_by_itself() {
        use std::os::unix::ffi::OsStrExt as _;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("good.wav"), b"").unwrap();
        std::fs::write(dir.path().join("b\u{fffd}d.wav"), b"").unwrap();
        let odd = dir.path().join(std::ffi::OsStr::from_bytes(b"b\xffd.wav"));
        std::fs::write(&odd, b"").unwrap();
        let slots = expand(&asked(&[dir.path()]), &Limits::default()).unwrap();
        assert_eq!(files(&slots).len(), 2);
        let skipped_rows = rows(&slots);
        assert_eq!(skipped_rows.len(), 1);
        assert_eq!(
            skipped_rows[0].code.as_deref(),
            Some(skipped::NOT_REPRESENTABLE)
        );
    }

    #[test]
    fn a_title_is_shared_with_or_without_its_mix_name() {
        assert_eq!(
            bare_title("Night Signal (Extended Mix)"),
            bare_title("night signal")
        );
        assert_ne!(bare_title("Night Signal"), bare_title("Day Signal"));
        // Nothing to compare: no title to share.
        assert_eq!(bare_title("!!!"), "");
        assert_eq!(bare_title("!!!"), bare_title("???"));
    }
}
