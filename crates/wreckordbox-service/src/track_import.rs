//! Import from a client (`tracks.import`): audio files added to the Library
//! where they stand, as the window's File > Import adds them, with an answer
//! for each file.
//!
//! Three steps, so that no file is read under the Library's lock:
//!
//! 1. An import that is not a dry run is refused first, before anything is
//!    read, while Library Protection is on, the Library is on a protected
//!    Stick, or the caller may only propose.
//! 2. With no lock held, the paths are expanded (a folder is walked the way
//!    the window walks one: [`rbl_db::import::audio_files_in`]) and each
//!    file's tags are read, which is also what says a file cannot be
//!    imported and why.
//! 3. Under the Library lock: the files the Library already holds are found
//!    by path in the index, the rest are compared with the Library's tracks
//!    for a likely other copy, and (unless it is a dry run) one edit through
//!    the single edit path adds them ([`rbl_db::write::Writer::import_files`],
//!    the write the window's import makes). A dry run stops before the edit
//!    and writes nothing anywhere.
//!
//! The audio files are only read: nothing is copied, moved or renamed, and
//! the Library holds each file's own path. A file is already in the Library
//! when a track holds that path; a second copy of the same audio under
//! another path is a new track, named in `likely_copies` when its title and
//! artists are those of a track the Library holds.
//!
//! The edit is outside the window's edit history, as the window's own import
//! is, and the Ledger records it by name in the caller's Run (its own, or
//! the one named on the request). No before-values exist for a new row, so
//! `runs unwind` does not reverse it: `tracks.remove_from_collection` takes
//! an imported track back out, and the file stays where it is.
//!
//! Nothing here analyses: the new track has what its tags say and no tempo,
//! beat grid, waveform, analysed key or artwork until the window analyses it.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use rbl_db::import::{ImportError, TrackTags, WalkBudget};
use rbl_db::write::ImportOutcome;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::artwork::WithLibrary;
use crate::library::OpenLibrary;
use crate::lookup_match::{self, Side, Verdict};
use crate::protocol::{codes as shared_codes, LibraryChanged, ServiceError};

/// Files added to the Library where they stand: takes an [`Import`],
/// answers an [`Imported`].
pub const TRACKS_IMPORT: &str = "tracks.import";

/// The most files one import takes. An import is a few files at a time; a
/// folder that turns out to hold a whole collection is refused whole.
pub const MAX_FILES: usize = 200;

/// How deep a folder is walked and how many entries are looked at in all:
/// the window's own limits for an import.
const MAX_DEPTH: usize = 16;
const MAX_ENTRIES: usize = 500_000;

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

/// The error codes this command adds.
pub mod codes {
    /// More files than one import takes ([`MAX_FILES`](super::MAX_FILES)).
    pub const TOO_MANY_FILES: &str = "too_many_files";
}

/// Why a file was skipped, as `code` says it.
pub mod skipped {
    /// The path is not absolute: the service cannot know what it is
    /// relative to. (The CLI resolves a relative path before it asks.)
    pub const NOT_ABSOLUTE: &str = "not_absolute";
    /// Nothing is at the path.
    pub const MISSING: &str = "missing";
    /// Neither a file nor a folder.
    pub const NOT_A_FILE: &str = "not_a_file";
    /// Not a format rekordbox plays.
    pub const NOT_AUDIO: &str = "not_audio";
    /// Its tags could not be read.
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
    /// they were walked).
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
}

/// A file whose tags were read, waiting for the Library.
struct Ready {
    /// Its place in the answer.
    at: usize,
    path: PathBuf,
    tags: TrackTags,
}

/// Answers `tracks.import`, taking the Library only for the steps that
/// need it (see the module's documentation).
pub(crate) fn answer(
    args: &Value,
    with: &WithLibrary<'_>,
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
    let (mut files, ready) = gather(&request.paths)?;
    let changed = crate::artwork::with_library(with, |library| {
        settle(library, &mut files, ready, request.dry_run)
    })?;
    let count = |outcome: &str| files.iter().filter(|file| file.outcome == outcome).count();
    let answer = Imported {
        dry_run: request.dry_run,
        imported: count(outcomes::IMPORTED),
        would_import: count(outcomes::WOULD_IMPORT),
        already_in_library: count(outcomes::ALREADY_IN_LIBRARY),
        skipped: count(outcomes::SKIPPED),
        generation: changed.map(|changed| changed.generation),
        analysed: false,
        not_analysed: NOT_ANALYSED.to_owned(),
        take_back: TAKE_BACK.to_owned(),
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

/// A path as the Library's writer cleans one before it keeps it (`.` and
/// `..` taken out, nothing resolved on disk), so that "already in the
/// Library" here is what it is there.
fn cleaned(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn skip(path: &Path, code: &str, reason: impl Into<String>) -> ImportedFile {
    ImportedFile {
        path: path.to_string_lossy().into_owned(),
        outcome: outcomes::SKIPPED.to_owned(),
        id: None,
        title: None,
        artist: None,
        duration_seconds: None,
        code: Some(code.to_owned()),
        reason: Some(reason.into()),
        likely_copies: Vec::new(),
    }
}

/// Expands the paths and reads each file's tags, with no lock held. One
/// row for each file (skipped, or still to settle against the Library) and
/// the files that can be imported.
fn gather(paths: &[String]) -> Result<(Vec<ImportedFile>, Vec<Ready>), ServiceError> {
    let mut budget = WalkBudget::new(MAX_DEPTH, MAX_ENTRIES);
    let mut rows: Vec<ImportedFile> = Vec::new();
    let mut found: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    // A row's place is kept for a file by a `None` here.
    let mut places: Vec<Option<ImportedFile>> = Vec::new();
    for given in paths {
        let path = cleaned(Path::new(given));
        if !path.is_absolute() {
            places.push(Some(skip(
                &path,
                skipped::NOT_ABSOLUTE,
                "not an absolute path",
            )));
            continue;
        }
        if path.is_dir() {
            let under = rbl_db::import::audio_files_in(&path, &mut budget);
            if under.is_empty() {
                places.push(Some(skip(
                    &path,
                    skipped::NO_AUDIO_FILES,
                    "a folder with no audio file under it",
                )));
            }
            for file in under {
                if seen.insert(file.clone()) {
                    found.push(file);
                    places.push(None);
                }
            }
            continue;
        }
        if seen.insert(path.clone()) {
            found.push(path);
            places.push(None);
        }
    }
    if found.len() > MAX_FILES {
        return Err(ServiceError::new(
            codes::TOO_MANY_FILES,
            format!(
                "{} files is more than one import takes ({MAX_FILES}); nothing was imported. Name fewer \
                 files or a smaller folder",
                found.len()
            ),
        ));
    }
    let mut ready = Vec::new();
    let mut found = found.into_iter();
    for place in places {
        if let Some(row) = place {
            rows.push(row);
            continue;
        }
        let Some(path) = found.next() else { break };
        match read(&path) {
            Ok(tags) => {
                ready.push(Ready {
                    at: rows.len(),
                    path: path.clone(),
                    tags,
                });
                // Settled against the Library; a skip until then, so a
                // file is never answered as imported by default.
                rows.push(skip(&path, skipped::UNREADABLE, "not settled"));
            }
            Err((code, reason)) => rows.push(skip(&path, code, reason)),
        }
    }
    Ok((rows, ready))
}

/// A file's tags, or why it cannot be imported.
fn read(path: &Path) -> Result<TrackTags, (&'static str, String)> {
    if !path.exists() {
        return Err((skipped::MISSING, "there is no file at this path".to_owned()));
    }
    rbl_db::import::read_tags(path).map_err(|error| {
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
    fn of(index: &'a rbl_index::Library) -> Self {
        let mut by_path = HashMap::new();
        let mut by_title: HashMap<String, Vec<rbl_index::Row>> = HashMap::new();
        for at in 0..index.len() {
            let Ok(row) = rbl_index::Row::try_from(at) else {
                break;
            };
            by_path.entry(index.folder_path.get(at)).or_insert(row);
            by_title
                .entry(bare_title(index.title.get(at)))
                .or_default()
                .push(row);
        }
        Self {
            index,
            by_path,
            by_title,
        }
    }

    fn at(&self, path: &Path) -> Option<rbl_index::Row> {
        self.by_path.get(&*path.to_string_lossy()).copied()
    }

    /// The tracks whose title and artists are `tags`'s, by the comparison
    /// a lookup makes ([`lookup_match::check`]): the same title once a mix
    /// name at its end is set aside, and the same artist names in any
    /// order. A file with no artist in its tags matches nothing.
    fn copies(&self, tags: &TrackTags) -> Vec<LikelyCopy> {
        let Some(rows) = self.by_title.get(&bare_title(&tags.title)) else {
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

/// Settles each readable file against the Library and, unless it is a dry
/// run, imports the ones it does not hold: one edit, or none when there is
/// nothing to add.
fn settle(
    library: &OpenLibrary,
    files: &mut [ImportedFile],
    ready: Vec<Ready>,
    dry_run: bool,
) -> Result<Option<LibraryChanged>, ServiceError> {
    let index = library.index()?;
    let held = Held::of(&index);
    let mut fresh = Vec::new();
    for file in ready {
        let Some(row) = files.get_mut(file.at) else {
            continue;
        };
        row.code = None;
        row.reason = None;
        if let Some(existing) = held.at(&file.path) {
            let known = crate::library::track(&index, existing);
            outcomes::ALREADY_IN_LIBRARY.clone_into(&mut row.outcome);
            row.id = Some(known.id);
            row.title = Some(known.title);
            row.artist = Some(known.artist);
            continue;
        }
        outcomes::WOULD_IMPORT.clone_into(&mut row.outcome);
        row.title = Some(file.tags.title.clone());
        row.artist = Some(file.tags.artist.clone());
        row.duration_seconds = Some(file.tags.duration_sec);
        row.likely_copies = held.copies(&file.tags);
        fresh.push(file);
    }
    if dry_run || fresh.is_empty() {
        return Ok(None);
    }
    crate::mcp_guard::ceiling(fresh.len())?;
    let paths: Vec<PathBuf> = fresh.iter().map(|file| file.path.clone()).collect();
    let (written, changed) = library.import_edit(move |writer| writer.import_files(&paths))?;
    // Read back from the index the edit refreshed, not assumed.
    let after = library.index()?;
    for (file, outcome) in fresh.iter().zip(written) {
        let Some(row) = files.get_mut(file.at) else {
            continue;
        };
        let read_back = |id: &str, row: &mut ImportedFile| {
            if let Some(found) = after.row_of(id) {
                let track = crate::library::track(&after, found);
                row.title = Some(track.title);
                row.artist = Some(track.artist);
            }
            row.id = Some(id.to_owned());
        };
        match outcome {
            ImportOutcome::Added(id) => {
                outcomes::IMPORTED.clone_into(&mut row.outcome);
                read_back(&id, row);
            }
            // Added by someone else between the read and the write.
            ImportOutcome::Existing(id) => {
                outcomes::ALREADY_IN_LIBRARY.clone_into(&mut row.outcome);
                row.duration_seconds = None;
                row.likely_copies.clear();
                read_back(&id, row);
            }
            // Changed on disk between the read and the write.
            ImportOutcome::Refused(reason) => {
                *row = skip(&file.path, skipped::UNREADABLE, reason);
            }
        }
    }
    Ok(Some(changed))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_cleaned_as_the_writer_cleans_it() {
        assert_eq!(
            cleaned(Path::new("/music/./new/../bought/one.wav")),
            PathBuf::from("/music/bought/one.wav")
        );
        assert_eq!(
            cleaned(Path::new("../one.wav")),
            PathBuf::from("../one.wav")
        );
    }

    #[test]
    fn a_relative_path_and_a_missing_file_are_skipped_with_their_codes() {
        let (rows, ready) = gather(&[
            "near.wav".to_owned(),
            "/nowhere-at-all/there/gone.wav".to_owned(),
        ])
        .unwrap();
        assert!(ready.is_empty());
        assert_eq!(rows[0].code.as_deref(), Some(skipped::NOT_ABSOLUTE));
        assert_eq!(rows[1].code.as_deref(), Some(skipped::MISSING));
    }

    #[test]
    fn more_files_than_one_import_takes_are_refused_whole() {
        let dir = tempfile::tempdir().unwrap();
        for at in 0..=MAX_FILES {
            std::fs::write(dir.path().join(format!("{at}.wav")), b"").unwrap();
        }
        let refused = gather(&[dir.path().to_string_lossy().into_owned()])
            .err()
            .unwrap();
        assert_eq!(refused.code, codes::TOO_MANY_FILES);
    }

    #[test]
    fn a_title_is_shared_with_or_without_its_mix_name() {
        assert_eq!(
            bare_title("Night Signal (Extended Mix)"),
            bare_title("night signal")
        );
        assert_ne!(bare_title("Night Signal"), bare_title("Day Signal"));
    }
}
