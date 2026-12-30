//! `tracks.analyze`: tracks analysed as the window's Track > Analyze Track
//! does, for a client with no window: BPM, beat grid, key, length and
//! waveforms, the analysis files and the rows that name them.
//!
//! Three steps, so that nothing slow happens under a lock:
//!
//! 1. Under the service's Library lock, which tracks, and which of them are
//!    analysed or locked already. A call that writes is refused here first
//!    ([`crate::artwork::refuse_writes`]).
//! 2. With no lock held, the files are decoded and analysed, a few at once
//!    ([`workers`]), from a track's offline copy when it has one. A dry run
//!    only looks whether each file is there.
//! 3. Under the Library lock again, every result is kept
//!    ([`rbl_library::analysis`]) through the single edit path, one write
//!    and one Ledger entry per track, then the index is read again once. A
//!    track that was analysed or locked meanwhile is left alone.
//!
//! One file that cannot be analysed is answered `failed` and does not stop
//! the others. Nothing here is reversible: an analysis replaces its files,
//! as the window's does, so an analysed track is only analysed again when
//! the caller says so (`again`), and a locked one never.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use rbl_db::DbError;
use rbl_library::analysis::{self, Analysed, Kept, Settings};
use rbl_library::LibraryCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::artwork::WithLibrary;
use crate::library::OpenLibrary;
use crate::protocol::{codes as shared_codes, LibraryChanged, ServiceError};
use crate::stems::Stems;

pub const TRACKS_ANALYZE: &str = "tracks.analyze";

/// The most tracks one call analyses. It answers when all are done, so a
/// client asks for a few at a time and can stop between calls. A dry run
/// takes any number.
pub const MAX_TRACKS: usize = 50;

/// How an analysis is taken back, said with every answer that wrote one.
pub const TAKE_BACK: &str =
    "`runs unwind` does not reverse an analysis. The Run's Ledger entries keep each \
     track's earlier BPM and key; its earlier beat grid and waveforms are only in a backup.";

/// Said of a track that has waveforms now and no beat grid.
pub const NO_TEMPO: &str =
    "No steady tempo was found in this BPM range, so the track has no beat grid. \
     Analyse it again with another range.";

/// The error codes this command adds.
pub mod codes {
    /// More tracks than one call analyses ([`MAX_TRACKS`](super::MAX_TRACKS)).
    pub const TOO_MANY_TRACKS: &str = "too_many_tracks";
    /// The settings cannot be used: the BPM range.
    pub const INVALID_SETTINGS: &str = "invalid_settings";
    /// Said of one track: its analysis could not be saved.
    pub const NOT_SAVED: &str = "not_saved";
}

/// The outcomes a track can have.
pub mod outcomes {
    pub const ANALYSED: &str = "analysed";
    pub const WOULD_ANALYSE: &str = "would_analyse";
    pub const ALREADY_ANALYSED: &str = "already_analysed";
    pub const LOCKED: &str = "locked";
    pub const FAILED: &str = "failed";
}

/// The arguments of `tracks.analyze`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Analyze {
    /// The tracks. `tracks` is the MCP tool's name for them.
    #[serde(default, alias = "tracks")]
    pub ids: Vec<String>,
    /// Every track not analysed yet, instead of `ids`. Dry run only: it
    /// answers the ids to analyse.
    #[serde(default)]
    pub unanalysed: bool,
    /// Answer what would be analysed, decoding and writing nothing.
    #[serde(default)]
    pub dry_run: bool,
    /// Analyse a track that is analysed already, replacing its grid.
    #[serde(default)]
    pub again: bool,
    /// Instead of the stored BPM range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_bpm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bpm: Option<f64>,
    /// Instead of the stored choice: find the key too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detect_key: Option<bool>,
    /// Instead of the stored choice: a memory cue on the first beat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_beat_cue: Option<bool>,
}

/// Whose settings an answer used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingsFrom {
    /// The window's Preferences, as it last stored them.
    Window,
    /// The window has stored none here: its defaults.
    Defaults,
}

/// What happened to one track.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AnalysedTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    /// One of [`outcomes`]' names.
    pub outcome: String,
    /// Left out when no steady tempo was found (see `warnings`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    /// The key the Library now names; left out for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<u32>,
    /// Where a memory cue was added on the first beat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_beat_cue_ms: Option<u32>,
    /// The file's cover was added, for a track that had none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub artwork_filled: bool,
    /// Why it failed, as a code and in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What could not be done after the analysis was saved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// What `tracks.analyze` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answered {
    pub dry_run: bool,
    /// One for each track, in the order given.
    pub tracks: Vec<AnalysedTrack>,
    pub analysed: usize,
    pub would_analyse: usize,
    pub already_analysed: usize,
    pub locked: usize,
    pub failed: usize,
    /// The settings used, and whose they are.
    pub settings: Settings,
    pub settings_from: SettingsFrom,
    /// The generation after the analysis; left out when nothing was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take_back: Option<String>,
    /// What was decided about the backup of a large Run: put in by the
    /// service, never by this module.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_run: Option<Value>,
}

impl Answered {
    /// Counts `tracks` by outcome again.
    pub fn count(&mut self) {
        let of = |outcome: &str| self.tracks.iter().filter(|t| t.outcome == outcome).count();
        let counts = [
            of(outcomes::ANALYSED),
            of(outcomes::WOULD_ANALYSE),
            of(outcomes::ALREADY_ANALYSED),
            of(outcomes::LOCKED),
            of(outcomes::FAILED),
        ];
        [
            self.analysed,
            self.would_analyse,
            self.already_analysed,
            self.locked,
            self.failed,
        ] = counts;
    }
}

/// One track to analyse.
struct Target {
    /// Its place in the answer.
    at: usize,
    id: String,
    path: PathBuf,
}

/// One file decoded, waiting for the Library.
struct Ready {
    at: usize,
    id: String,
    result: Result<(Analysed, Option<PathBuf>), ServiceError>,
}

/// Answers `tracks.analyze`, taking the Library only for the steps that
/// need it (see the module's documentation).
pub(crate) fn answer(
    stems: &Stems,
    args: &Value,
    with: &WithLibrary<'_>,
) -> Result<(Value, Option<LibraryChanged>), ServiceError> {
    let request: Analyze = serde_json::from_value(args.clone())
        .map_err(|e| ServiceError::new(shared_codes::BAD_REQUEST, e.to_string()))?;
    check(&request)?;
    let (settings, settings_from, mut tracks, targets) =
        crate::artwork::with_library(with, |library| {
            if !request.dry_run {
                crate::artwork::refuse_writes(library)?;
            }
            let (settings, from) = settings(library, &request)?;
            let (tracks, targets) = resolve(library, &request)?;
            Ok((settings, from, tracks, targets))
        })?;
    let options = settings
        .options()
        .map_err(|why| ServiceError::new(codes::INVALID_SETTINGS, why))?;

    let mut changed = None;
    if request.dry_run {
        for target in &targets {
            if let Err(error) = crate::first_beat::resolve_audio(&target.path) {
                fail(&mut tracks[target.at], &error);
            }
        }
    } else if !targets.is_empty() {
        let staging = tempfile::Builder::new()
            .prefix("analyze-covers-")
            .tempdir_in(stems.state_dir())
            .map_err(|e| {
                ServiceError::new(
                    shared_codes::SERVICE_FAILED,
                    format!("could not make a place to read covers into: {e}"),
                )
            })?;
        let ready = compute(&targets, &options, staging.path());
        let mut keep = Vec::new();
        for one in ready {
            match one.result {
                Ok((analysed, cover)) => keep.push((one.at, one.id, analysed, cover)),
                Err(error) => fail(&mut tracks[one.at], &error),
            }
        }
        if !keep.is_empty() {
            changed = crate::artwork::with_library(with, |library| {
                apply(library, stems, &settings, request.again, &keep, &mut tracks)
            })?;
        }
    }
    let mut answered = Answered {
        dry_run: request.dry_run,
        tracks,
        analysed: 0,
        would_analyse: 0,
        already_analysed: 0,
        locked: 0,
        failed: 0,
        settings,
        settings_from,
        generation: changed.as_ref().map(|changed| changed.generation),
        take_back: changed.is_some().then(|| TAKE_BACK.to_owned()),
        large_run: None,
    };
    answered.count();
    // An open deck draws the grid and cues it has: tell it they are new.
    for track in &answered.tracks {
        if track.outcome == outcomes::ANALYSED {
            let about = json!({ "track_id": track.id });
            stems.publish(crate::review_first_beat::GRID_CHANGED_EVENT, about.clone());
            if track.first_beat_cue_ms.is_some() {
                stems.publish(crate::review_first_beat::CUES_CHANGED_EVENT, about);
            }
        }
    }
    Ok((json!(answered), changed))
}

fn check(request: &Analyze) -> Result<(), ServiceError> {
    let bad = |why: &str| Err(ServiceError::new(shared_codes::BAD_REQUEST, why));
    if request.unanalysed && !request.ids.is_empty() {
        return bad("name tracks or ask for every unanalysed one, not both");
    }
    if request.unanalysed && !request.dry_run {
        return bad("unanalysed answers which tracks to analyse (dry_run); then name them");
    }
    if request.ids.is_empty() && !request.unanalysed {
        return bad("name the tracks to analyse");
    }
    if !request.dry_run && request.ids.len() > MAX_TRACKS {
        return Err(ServiceError::new(
            codes::TOO_MANY_TRACKS,
            format!(
                "one call analyses at most {MAX_TRACKS} tracks, and this names {}: nothing was analysed",
                request.ids.len()
            ),
        ));
    }
    Ok(())
}

/// The window's stored settings, or its defaults, with the caller's own
/// choices over them.
fn settings(
    library: &OpenLibrary,
    request: &Analyze,
) -> Result<(Settings, SettingsFrom), ServiceError> {
    let (state_dir, _, _) = library.for_backup();
    let (mut settings, from) = Settings::stored(state_dir).map_or_else(
        || (Settings::default(), SettingsFrom::Defaults),
        |stored| (stored, SettingsFrom::Window),
    );
    settings.min_bpm = request.min_bpm.unwrap_or(settings.min_bpm);
    settings.max_bpm = request.max_bpm.unwrap_or(settings.max_bpm);
    settings.detect_key = request.detect_key.unwrap_or(settings.detect_key);
    settings.first_beat_cue = request.first_beat_cue.unwrap_or(settings.first_beat_cue);
    settings
        .options()
        .map_err(|why| ServiceError::new(codes::INVALID_SETTINGS, why))?;
    Ok((settings, from))
}

/// Whether the index says `row` still needs an analysis: rekordbox's mark
/// for one, which a locked track never carries.
fn unanalysed(index: &rbl_index::Library, row: rbl_index::Row) -> bool {
    index.unanalysed_rows(row).next() == Some(row)
}

/// The tracks asked for, answered as far as the Library alone can, and the
/// ones left to analyse.
fn resolve(
    library: &OpenLibrary,
    request: &Analyze,
) -> Result<(Vec<AnalysedTrack>, Vec<Target>), ServiceError> {
    let index = library.index()?;
    let rows: Vec<rbl_index::Row> = if request.unanalysed {
        index.unanalysed_rows(0).collect()
    } else {
        let mut seen = std::collections::HashSet::new();
        request
            .ids
            .iter()
            .filter(|id| seen.insert(id.as_str()))
            .map(|id| {
                index.row_of(id).ok_or_else(|| {
                    ServiceError::new(
                        shared_codes::TRACK_NOT_FOUND,
                        format!("there is no track {id} in the Library"),
                    )
                })
            })
            .collect::<Result<_, _>>()?
    };
    let locked = library.locked_analyses()?;
    let mut tracks = Vec::with_capacity(rows.len());
    let mut targets = Vec::new();
    for row in rows {
        let track = crate::library::track(&index, row);
        let path = PathBuf::from(index.folder_path.get(row as usize));
        let mut answer = AnalysedTrack {
            id: track.id.clone(),
            title: index.title.get(row as usize).to_owned(),
            artist: index.artist_name(row).to_owned(),
            outcome: outcomes::WOULD_ANALYSE.to_owned(),
            ..AnalysedTrack::default()
        };
        // No file path is not "analysed already": it fails below, said so.
        if !request.again && !path.as_os_str().is_empty() && !unanalysed(&index, row) {
            outcomes::ALREADY_ANALYSED.clone_into(&mut answer.outcome);
        } else if locked.contains(&track.id) {
            lock(&mut answer);
        } else {
            targets.push(Target {
                at: tracks.len(),
                id: track.id,
                path,
            });
        }
        tracks.push(answer);
    }
    Ok((tracks, targets))
}

fn lock(track: &mut AnalysedTrack) {
    outcomes::LOCKED.clone_into(&mut track.outcome);
    track.reason = Some(analysis::LOCKED.to_owned());
}

fn fail(track: &mut AnalysedTrack, error: &ServiceError) {
    outcomes::FAILED.clone_into(&mut track.outcome);
    track.code = Some(error.code.clone());
    track.reason = Some(error.message.clone());
}

/// How many files are analysed at once: half the cores, four at most, so
/// the window and a playing deck keep the rest. Each holds up to half an
/// hour of samples.
fn workers(files: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    (cores / 2).clamp(1, 4).min(files)
}

/// Decodes and analyses every target, with no lock held. In the targets'
/// order.
fn compute(
    targets: &[Target],
    options: &rbl_analysis::AnalysisOptions,
    staging: &Path,
) -> Vec<Ready> {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(targets.len()));
    std::thread::scope(|scope| {
        for _ in 0..workers(targets.len()) {
            scope.spawn(|| {
                while let Some(target) = targets.get(next.fetch_add(1, Ordering::Relaxed)) {
                    // A decoder that gives up on one file does not take the
                    // others with it.
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        analyse_one(target, options, staging)
                    }))
                    .unwrap_or_else(|_| {
                        Err(ServiceError::new(
                            crate::first_beat::codes::DECODE_FAILED,
                            "the audio could not be analysed",
                        ))
                    });
                    done.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(Ready {
                            at: target.at,
                            id: target.id.clone(),
                            result,
                        });
                }
            });
        }
    });
    let mut done = done
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    done.sort_by_key(|ready| ready.at);
    done
}

fn analyse_one(
    target: &Target,
    options: &rbl_analysis::AnalysisOptions,
    staging: &Path,
) -> Result<(Analysed, Option<PathBuf>), ServiceError> {
    let (path, _) = crate::first_beat::resolve_audio(&target.path)?;
    let analysed = analysis::analyse(&path, options).map_err(|error| {
        ServiceError::new(
            crate::first_beat::codes::DECODE_FAILED,
            format!("the audio could not be decoded: {error}"),
        )
    })?;
    // The window's analysis adds the file's cover to a track with none; one
    // that cannot be read is no reason to lose the analysis.
    let cover = crate::artwork::staged_cover(&path, &staging.join(&target.id));
    Ok((analysed, cover))
}

/// Keeps the results: refusals first, the backup before a large Run, then
/// one write per track.
fn apply(
    library: &OpenLibrary,
    stems: &Stems,
    settings: &Settings,
    again: bool,
    keep: &[(usize, String, Analysed, Option<PathBuf>)],
    tracks: &mut [AnalysedTrack],
) -> Result<Option<LibraryChanged>, ServiceError> {
    // Again: the switch may have been turned while the files were decoded.
    crate::artwork::refuse_writes(library)?;
    crate::mcp_guard::ceiling(keep.len())?;
    let ids: Vec<String> = keep.iter().map(|(_, id, _, _)| id.clone()).collect();
    crate::ledger::name_tracks(&ids);
    crate::large_run::before_write(library, stems, ids.iter().cloned())?;
    let _gate = crate::large_run::bound(library, stems, &ids)?;
    library.keep_analyses(ids, |core, host| {
        // What refuses every track refuses the call, not each of them.
        drop(core.file_edit()?);
        let mut kept_any = false;
        for (at, id, analysed, cover) in keep {
            let answer = &mut tracks[*at];
            // Analysed in the window while this was decoding: that one
            // stands, and may have been corrected already.
            if !again && !still_unanalysed(core, id) {
                outcomes::ALREADY_ANALYSED.clone_into(&mut answer.outcome);
                continue;
            }
            crate::ledger::name_tracks(std::slice::from_ref(id));
            match core.keep_analysis(host, id, analysed, settings, cover.as_deref(), &|kept| {
                crate::ledger::name_analysed(id, kept);
            }) {
                Ok(kept) => {
                    kept_any = true;
                    done(answer, kept);
                }
                Err(DbError::WriteRefused(why)) if why == analysis::LOCKED => lock(answer),
                Err(error) => fail(
                    answer,
                    &ServiceError::new(codes::NOT_SAVED, error.to_string()),
                ),
            }
        }
        kept_any.then(|| core.refresh_tracks(host)).transpose()
    })
}

/// [`unanalysed`] now, under the edit gate.
fn still_unanalysed(core: &LibraryCore, id: &str) -> bool {
    core.library()
        .is_ok_and(|index| index.row_of(id).is_some_and(|row| unanalysed(&index, row)))
}

fn done(answer: &mut AnalysedTrack, kept: Kept) {
    outcomes::ANALYSED.clone_into(&mut answer.outcome);
    answer.bpm = (kept.after.bpm_x100 > 0).then(|| f64::from(kept.after.bpm_x100) / 100.0);
    answer.key = Some(kept.after.key).filter(|key| !key.is_empty());
    answer.beats = Some(kept.beats);
    answer.duration_seconds = Some(kept.duration_sec);
    answer.first_beat_cue_ms = kept.first_beat_cue_ms;
    answer.artwork_filled = kept.artwork_filled;
    answer.warnings = kept.warnings;
    if kept.beats == 0 {
        answer.warnings.push(NO_TEMPO.to_owned());
    }
}
