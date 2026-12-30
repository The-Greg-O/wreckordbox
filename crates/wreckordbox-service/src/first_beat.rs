//! First-beat measurement command (`grid.first_beat`): read-only measurement
//! of where each requested track's first bar really starts against its
//! existing beat grid.
//!
//! Writes nothing to the Library, the Sidecar, or any Stick. Uses a track's
//! offline copy via `wreckordbox-offline` when one exists; otherwise probes
//! the original path through `wreckordbox-bounded` so a silent cloud/network
//! mount never blocks the service.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

pub use rbl_analysis::first_beat::{
    CandidateAgreement, ChosenCandidate, FirstBeat, UncertaintyFlag,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::library::OpenLibrary;
use crate::protocol::{codes as service_codes, Request, ServiceError};

/// The names of the grid measurement commands.
pub mod commands {
    /// Measures the first beat of one or more tracks. Read-only.
    pub const FIRST_BEAT: &str = "grid.first_beat";
}

/// Error codes specific to per-track first-beat measurement.
pub mod codes {
    /// The track has no beat grid to measure against.
    pub const NO_GRID: &str = "grid_missing";
    /// The track's audio file is missing.
    pub const AUDIO_MISSING: &str = "audio_missing";
    /// The disk holding the track's audio did not answer within the probe budget.
    pub const AUDIO_UNANSWERED: &str = "audio_unanswered";
    /// The track's audio could not be decoded.
    pub const DECODE_FAILED: &str = "audio_decode_failed";
}

/// How long to wait for a mount probe before calling the disk unanswered.
const PROBE_BUDGET: Duration = Duration::from_secs(5);

/// Maximum seconds of audio decoded per track (matches `rbl_analysis::first_beat`).
const MAX_DECODE_SECS: f64 = 180.0;

/// Arguments of `grid.first_beat`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MeasureArgs {
    pub ids: Vec<String>,
}

/// What a track's measurement comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Confident and something to do: the entry point is not on beat 1
    /// (`shift_beats` 1..=3), or it is but has no memory cue on it or has one
    /// before it (`shift_beats` 0, a cue-only proposal). No uncertainty flags were raised.
    Propose,
    /// Confident and nothing to do: the entry point is on beat 1, a memory
    /// cue already sits on it and none sits before it.
    Aligned,
    /// One or more uncertainty flags were raised; held back for the DJ.
    Uncertain,
    /// Track could not be measured (missing grid, missing/unreadable audio, silent mount).
    Error,
}

/// The proposal value carried in a `first_beat` Fact and shown in Review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalValue {
    pub time_ms: u32,
    pub shift_beats: u8,
    pub grid_bar: u32,
    pub grid_beat: u16,
    #[serde(default)]
    pub flags: Vec<UncertaintyFlag>,
    pub grid_hash: String,
    /// Which candidate was proposed (`both`, `phrase_anchored`, or `first_kick`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<ChosenCandidate>,
    /// Agreement between the first-kick and phrase-anchored candidates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agreement: Option<CandidateAgreement>,
    /// Number of structural landmarks agreeing with the phrase phase, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agreeing_landmarks: Option<usize>,
    /// Phrase length in beats used to anchor the entry point (32 or 16), when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phrase_beats: Option<u16>,
    /// Present when `time_ms` is not on a beat of the grid: how far the grid
    /// moves (ms, positive is later) so that a beat lands there. Accepting
    /// slides the whole grid by that much and makes that beat bar 1, beat 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide_ms: Option<i32>,
}

/// Where a track's memory cues stand against its measured entry point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryCue {
    /// A memory cue already sits on the entry point.
    pub present: bool,
    /// The earliest memory cue before the entry point, if any: a player set
    /// to load at the first memory cue would load there instead. Accepting a
    /// `first_beat` proposal removes the memory cues before the entry point.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub earlier_memory_cue_ms: Option<u32>,
}

/// Measurement outcome for one track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackFirstBeat {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub status: Status,
    /// `"offline"` when read from the track's offline copy, `"original"` otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_source: Option<String>,
    /// Stable hash of the track's beat grid as measured (`bg1:...`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measurement: Option<FirstBeat>,
    /// The track's memory cues around the measured entry point.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry_cue: Option<EntryCue>,
    /// Present whenever accepting would change something: a bar-line shift
    /// (1..=3 beats), or a missing memory cue on the entry point (shift 0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal: Option<ProposalValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ServiceError>,
}

/// Answer of `grid.first_beat`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeasuredFirstBeats {
    pub tracks: Vec<TrackFirstBeat>,
}

/// One track resolved from the Library index, ready to measure with the Library
/// lock released.
pub(crate) struct Target {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub original_audio: PathBuf,
    pub analysis_dat: Option<PathBuf>,
    /// Positions of the track's memory cues, as the index holds them.
    pub memory_cues_ms: Vec<u32>,
}

/// Stable FNV-1a hash of a track's beat grid (`bg1:...`), used to verify
/// that the grid has not changed between measurement/proposal and accept.
#[must_use]
pub fn grid_hash(beats: &[rbl_anlz::Beat]) -> String {
    rbl_library::grid_edit::grid_hash(beats)
}

/// Reads the beat grid (with `grid_offset` applied, matching `src-tauri/src/grid.rs`)
/// and any `PSSI` phrase start beat indices (0-based) from sibling `.EXT`.
pub(crate) fn read_grid(dat: &Path) -> Result<(Vec<rbl_anlz::Beat>, Vec<usize>), ServiceError> {
    let parsed = rbl_anlz::Anlz::read(dat).map_err(|e| {
        ServiceError::new(
            codes::NO_GRID,
            format!("analysis file could not be read: {e}"),
        )
    })?;
    let Some(beats) = parsed.beat_grid().filter(|b| !b.is_empty()) else {
        return Err(ServiceError::new(
            codes::NO_GRID,
            "the track has no beat grid",
        ));
    };
    let offset = i64::from(parsed.grid_offset().unwrap_or(0));
    let beats: Vec<rbl_anlz::Beat> = beats
        .into_iter()
        .filter_map(|beat| {
            u32::try_from(i64::from(beat.time_ms) + offset)
                .ok()
                .map(|time_ms| rbl_anlz::Beat { time_ms, ..beat })
        })
        .collect();
    if beats.is_empty() {
        return Err(ServiceError::new(
            codes::NO_GRID,
            "the track has no beat grid",
        ));
    }
    let ext_path = rbl_anlz::sibling(dat, "EXT");
    let phrases = rbl_anlz::Anlz::read(&ext_path)
        .ok()
        .and_then(|ext| ext.phrases())
        .map(|list| {
            list.into_iter()
                .filter_map(|p| usize::from(p.beat).checked_sub(1))
                .collect()
        })
        .unwrap_or_default();
    Ok((beats, phrases))
}

/// Looks up the requested tracks in the Library index. The only part that
/// holds the Library lock.
pub(crate) fn targets(library: &OpenLibrary, ids: &[String]) -> Result<Vec<Target>, ServiceError> {
    if ids.is_empty() {
        return Err(ServiceError::new(
            service_codes::BAD_REQUEST,
            "give at least one track id",
        ));
    }
    let index = library.index()?;
    let share_root = library.share_root();
    let mut out = Vec::with_capacity(ids.len());
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(row) = index.row_of(id) else {
            return Err(ServiceError::new(
                service_codes::TRACK_NOT_FOUND,
                format!("there is no track {id} in the Library"),
            ));
        };
        let at = row as usize;
        let analysis = index.analysis_path.get(at);
        out.push(Target {
            track_id: id.clone(),
            title: index.title.get(at).to_owned(),
            artist: index.artist_name(row).to_owned(),
            original_audio: PathBuf::from(index.folder_path.get(at)),
            analysis_dat: (!analysis.is_empty()).then(|| rbl_anlz::resolve(&share_root, analysis)),
            memory_cues_ms: index
                .cues_of(row)
                .iter()
                .filter(|cue| cue.is_memory())
                .map(|cue| cue.position_ms)
                .collect(),
        });
    }
    Ok(out)
}

/// Looks up tracks in the Library index for [`answer`].
pub(crate) type Lookup<'a> = &'a dyn Fn(&[String]) -> Result<Vec<Target>, ServiceError>;

/// Answers `grid.first_beat`. Read-only.
pub(crate) fn answer(request: &Request, lookup: Lookup<'_>) -> Result<Value, ServiceError> {
    let args: MeasureArgs = serde_json::from_value(request.args.clone()).map_err(|e| {
        ServiceError::new(
            service_codes::BAD_REQUEST,
            format!("bad arguments to {}: {e}", request.command),
        )
    })?;
    let targets = lookup(&args.ids)?;
    let tracks: Vec<TrackFirstBeat> = targets.iter().map(measure_one).collect();
    serde_json::to_value(MeasuredFirstBeats { tracks })
        .map_err(|e| ServiceError::new(service_codes::SERVICE_FAILED, e.to_string()))
}

fn lookout() -> &'static wreckordbox_bounded::Lookout {
    static LOOKOUT: OnceLock<wreckordbox_bounded::Lookout> = OnceLock::new();
    LOOKOUT.get_or_init(|| wreckordbox_bounded::Lookout::new("first-beat-probe", 4))
}

/// Resolves the readable audio file: offline copy first (never touches the
/// original's mount), otherwise checks the original through the bounded-probe
/// lookout before decoding.
pub(crate) fn resolve_audio(original: &Path) -> Result<(PathBuf, &'static str), ServiceError> {
    if original.as_os_str().is_empty() {
        return Err(ServiceError::new(
            codes::AUDIO_MISSING,
            "the track has no audio file path in the Library",
        ));
    }
    if let Some(copy) = wreckordbox_offline::shared().and_then(|s| s.resolve_path(original)) {
        return Ok((copy, "offline"));
    }
    let key = wreckordbox_bounded::mount_of(original);
    let probe_path = original.to_path_buf();
    let exists = lookout().ask(&key, PROBE_BUDGET, move || {
        wreckordbox_bounded::helper::exists(&probe_path)
    });
    match exists {
        Some(true) => Ok((original.to_path_buf(), "original")),
        Some(false) => Err(ServiceError::new(
            codes::AUDIO_MISSING,
            format!("the audio file is missing: {}", original.display()),
        )),
        None => Err(ServiceError::new(
            codes::AUDIO_UNANSWERED,
            "the disk holding the audio file did not answer in time",
        )),
    }
}

fn measure_one(target: &Target) -> TrackFirstBeat {
    let fail =
        |error: ServiceError, audio_source: Option<String>, hash: Option<String>| TrackFirstBeat {
            track_id: target.track_id.clone(),
            title: target.title.clone(),
            artist: target.artist.clone(),
            status: Status::Error,
            audio_source,
            grid_hash: hash,
            measurement: None,
            entry_cue: None,
            proposal: None,
            error: Some(error),
        };

    let Some(dat) = target.analysis_dat.as_deref() else {
        return fail(
            ServiceError::new(codes::NO_GRID, "the track has not been analysed"),
            None,
            None,
        );
    };

    let (anlz_beats, phrases) = match read_grid(dat) {
        Ok(found) => found,
        Err(error) => return fail(error, None, None),
    };
    let hash = grid_hash(&anlz_beats);

    let (audio_path, audio_source) = match resolve_audio(&target.original_audio) {
        Ok(found) => found,
        Err(error) => return fail(error, None, Some(hash)),
    };

    let decoded = match rbl_audio::decode_mono(&audio_path, Some(MAX_DECODE_SECS)) {
        Ok(audio) => audio,
        Err(error) => {
            return fail(
                ServiceError::new(
                    codes::DECODE_FAILED,
                    format!("the audio could not be decoded: {error}"),
                ),
                Some(audio_source.to_owned()),
                Some(hash),
            );
        }
    };

    let analysis_beats: Vec<rbl_analysis::Beat> = anlz_beats
        .iter()
        .map(|b| rbl_analysis::Beat {
            beat_number: b.beat_number,
            tempo_x100: b.tempo_x100,
            time_ms: b.time_ms,
        })
        .collect();

    // A kick on the very first sample, one beat before the grid's first
    // beat, is an entry point the grid has no beat for: the proposal is then
    // to slide the grid onto it.
    let head = rbl_analysis::first_beat::head_beat(
        &decoded.samples,
        decoded.sample_rate,
        &analysis_beats,
        &phrases,
    );
    let slide_ms = head
        .as_ref()
        .and_then(|found| i32::try_from(found.slide_ms).ok());
    let measurement = head.map_or_else(
        || {
            rbl_analysis::first_beat::measure(
                &decoded.samples,
                decoded.sample_rate,
                &analysis_beats,
                &phrases,
            )
        },
        |found| found.measurement,
    );

    let needs_entry_cue_after_bar1 = measurement.chosen == ChosenCandidate::PhraseAnchored
        && measurement.grid_bar.is_some_and(|bar| bar > 1);

    let entry_cue = measurement.time_ms.map(|time_ms| {
        let (present, earlier_memory_cue_ms) = crate::review_first_beat::memory_cue_state(
            target.memory_cues_ms.iter().copied(),
            time_ms,
        );
        EntryCue {
            present,
            earlier_memory_cue_ms,
        }
    });
    // Accepting a `first_beat` proposal also puts a memory cue on the entry
    // point, so a right grid with no cue there is still worth proposing.
    let needs_entry_cue =
        entry_cue.is_some_and(|cue| !cue.present || cue.earlier_memory_cue_ms.is_some());

    let proposal = match (
        measurement.time_ms,
        measurement.shift_beats,
        measurement.grid_bar,
        measurement.grid_beat,
    ) {
        (Some(time_ms), Some(shift_beats), Some(grid_bar), Some(grid_beat))
            if shift_beats > 0
                || needs_entry_cue_after_bar1
                || needs_entry_cue
                || slide_ms.is_some() =>
        {
            Some(ProposalValue {
                time_ms,
                shift_beats,
                grid_bar,
                grid_beat,
                flags: measurement.flags.clone(),
                grid_hash: hash.clone(),
                candidate: Some(measurement.chosen),
                agreement: Some(measurement.agreement),
                agreeing_landmarks: measurement
                    .phrase_anchored
                    .as_ref()
                    .map(|p| p.agreeing_landmarks),
                phrase_beats: measurement.phrase_anchored.as_ref().map(|p| p.phrase_beats),
                slide_ms,
            })
        }
        _ => None,
    };

    let status = if measurement.has_blocking_flags() {
        Status::Uncertain
    } else if proposal.is_none() && measurement.shift_beats == Some(0) {
        Status::Aligned
    } else if proposal.is_some() {
        Status::Propose
    } else {
        Status::Uncertain
    };

    TrackFirstBeat {
        track_id: target.track_id.clone(),
        title: target.title.clone(),
        artist: target.artist.clone(),
        status,
        audio_source: Some(audio_source.to_owned()),
        grid_hash: Some(hash),
        measurement: Some(measurement),
        entry_cue,
        proposal,
        error: None,
    }
}
