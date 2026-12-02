//! Bulk Intensity reads (`intensity.list`, `intensity.calibration`) that read
//! stored Sidecar Measurements without touching any audio file.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use wreckordbox_intensity::METHOD_VERSION;

use crate::intensity::{is_ours, INTENSITY};
use crate::library::OpenLibrary;
use crate::protocol::{codes as service_codes, Request, ServiceError};
use crate::stems::Stems;

/// Command names for bulk Intensity reads.
pub mod commands {
    /// Stored Intensity summaries across tracks, without reading audio.
    pub const INTENSITY_LIST: &str = "intensity.list";
    /// Per-Energy summary statistics (count, Q1, median, Q3) of Intensity
    /// across the DJ's rated tracks, for one method version only.
    pub const INTENSITY_CALIBRATION: &str = "intensity.calibration";
}

/// Arguments of `intensity.list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ListArgs {
    /// Only tracks that have an Energy rating (1 to 5).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rated: bool,
    /// Only these track IDs, in this order. Empty lists all measured tracks
    /// in collection order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<String>,
    /// Maximum number of rows returned. `None` returns every matching track.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

/// One track in `intensity.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntensityEntry {
    pub id: String,
    pub title: String,
    pub artist: String,
    /// The DJ's 1 to 5 Energy rating; `null` when unrated.
    pub energy: Option<u8>,
    /// Stored Intensity summary value (0 to 1), on the scale of the method
    /// version beside it; `null` when unmeasured. Values of different
    /// versions are not comparable.
    pub intensity: Option<f64>,
    /// The method version that produced `intensity`; `null` when unmeasured.
    pub method_version: Option<u32>,
}

/// Answer of `intensity.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntensityList {
    pub tracks: Vec<IntensityEntry>,
    /// Total matching tracks before `limit`.
    pub total: usize,
    /// Matching tracks with no stored Intensity (not included in `tracks`
    /// unless named explicitly with `tracks`).
    pub unmeasured: usize,
    /// The version of the method this service measures with.
    #[serde(default)]
    pub method_version: u32,
    /// Matching tracks whose stored Intensity is of another method version
    /// (see each row's `method_version`): their numbers are on another
    /// scale, and they are waiting to be measured again.
    #[serde(default)]
    pub waiting_remeasure: usize,
}

/// Arguments of `intensity.calibration`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CalibrationArgs {
    /// Which Intensity method version to calibrate over. Defaults to this
    /// build's [`METHOD_VERSION`]. Never mixes versions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method_version: Option<u32>,
}

/// One Energy level (1 to 5) in `intensity.calibration`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnergyBucket {
    pub energy: u8,
    pub count: usize,
    pub q1: Option<f64>,
    pub median: Option<f64>,
    pub q3: Option<f64>,
}

/// Answer of `intensity.calibration`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    pub method_version: u32,
    /// Total rated tracks included in this calibration (matching `method_version`).
    pub total: usize,
    /// Rated tracks with a stored Intensity of a different method version,
    /// excluded so versions are never mixed.
    pub skipped_other_versions: usize,
    /// Sorted list of other method versions seen on rated tracks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_versions: Vec<u32>,
    /// Always levels 1 to 5, in order.
    pub levels: Vec<EnergyBucket>,
}

/// Whether `command` is handled by this module.
pub(crate) fn answers(command: &str) -> bool {
    matches!(
        command,
        commands::INTENSITY_LIST | commands::INTENSITY_CALIBRATION
    )
}

/// Answers `intensity.list` and `intensity.calibration` without reading audio
/// or creating/writing the Sidecar.
pub(crate) fn answer(
    library: &OpenLibrary,
    stems: &Stems,
    request: &Request,
) -> Result<Value, ServiceError> {
    let bad = |e: serde_json::Error| {
        ServiceError::new(
            service_codes::BAD_REQUEST,
            format!("bad arguments to {}: {e}", request.command),
        )
    };
    let answer = if request.command == commands::INTENSITY_LIST {
        let args: ListArgs = if request.args.is_null() {
            ListArgs::default()
        } else {
            serde_json::from_value(request.args.clone()).map_err(bad)?
        };
        serde_json::to_value(list(library, stems, &args)?)
    } else {
        let args: CalibrationArgs = if request.args.is_null() {
            CalibrationArgs::default()
        } else {
            serde_json::from_value(request.args.clone()).map_err(bad)?
        };
        serde_json::to_value(calibration(library, stems, &args)?)
    };
    answer.map_err(|e| ServiceError::new(service_codes::SERVICE_FAILED, e.to_string()))
}

/// Stored `(summary.intensity, method.version)` keyed by track ID, newest live
/// non-stale Measurement per track.
pub(crate) fn stored_map(stems: &Stems) -> Result<HashMap<String, (f64, u32)>, ServiceError> {
    let facts =
        crate::mutant_reads::inspect(stems, |store| store.live_facts_of_kind(INTENSITY.name))?;
    let mut by_track: HashMap<String, (f64, u32)> = HashMap::new();
    for fact in facts.into_iter().filter(is_ours) {
        if by_track.contains_key(&fact.track_id) {
            continue;
        }
        if let Some(summary) = stored_summary(&fact.value) {
            by_track.insert(fact.track_id, summary);
        }
    }
    Ok(by_track)
}

fn stored_summary(value: &Value) -> Option<(f64, u32)> {
    let intensity = value.get("summary")?.get("intensity")?.as_f64()?;
    if !intensity.is_finite() {
        return None;
    }
    Some((intensity, crate::intensity::version_of(value)?))
}

fn list(
    library: &OpenLibrary,
    stems: &Stems,
    args: &ListArgs,
) -> Result<IntensityList, ServiceError> {
    let index = library.index()?;
    let stored = stored_map(stems)?;
    let entry_of = |row: rbl_index::Row| -> IntensityEntry {
        let at = row as usize;
        let id = index.ids.get(at).copied().unwrap_or(0).to_string();
        let rating = index.rating.get(at).copied().unwrap_or(0);
        let energy = (rating > 0).then_some(rating);
        let (intensity, method_version) =
            stored.get(&id).map_or((None, None), |&(value, version)| {
                (Some(value), Some(version))
            });
        IntensityEntry {
            id,
            title: index.title.get(at).to_owned(),
            artist: index.artist_name(row).to_owned(),
            energy,
            intensity,
            method_version,
        }
    };

    let mut entries = Vec::new();
    let mut unmeasured = 0;

    if args.tracks.is_empty() {
        let view = index.open_view(&rbl_index::ViewSpec {
            source: rbl_index::TrackSource::Collection,
            sort: rbl_index::SortColumn::TrackNo,
            descending: false,
            query: String::new(),
            filter: rbl_index::TrackFilter::default(),
        });
        for row in view.rows {
            let entry = entry_of(row);
            if args.rated && entry.energy.is_none() {
                continue;
            }
            if entry.intensity.is_none() {
                unmeasured += 1;
                continue;
            }
            entries.push(entry);
        }
    } else {
        for id in &args.tracks {
            let Some(row) = index.row_of(id) else {
                return Err(ServiceError::new(
                    service_codes::TRACK_NOT_FOUND,
                    format!("there is no track {id} in the Library"),
                ));
            };
            let entry = entry_of(row);
            if args.rated && entry.energy.is_none() {
                continue;
            }
            if entry.intensity.is_none() {
                unmeasured += 1;
            }
            entries.push(entry);
        }
    }

    let total = entries.len();
    let waiting_remeasure = entries
        .iter()
        .filter(|entry| {
            entry
                .method_version
                .is_some_and(|version| version != METHOD_VERSION)
        })
        .count();
    if let Some(limit) = args.limit {
        entries.truncate(limit);
    }
    Ok(IntensityList {
        tracks: entries,
        total,
        unmeasured,
        method_version: METHOD_VERSION,
        waiting_remeasure,
    })
}

fn calibration(
    library: &OpenLibrary,
    stems: &Stems,
    args: &CalibrationArgs,
) -> Result<Calibration, ServiceError> {
    let target_version = args.method_version.unwrap_or(METHOD_VERSION);
    let index = library.index()?;
    let stored = stored_map(stems)?;

    let mut buckets: [Vec<f64>; 5] = Default::default();
    let mut skipped_other_versions = 0;
    let mut other_versions = BTreeSet::new();

    for row in 0..index.len() {
        let rating = index.rating.get(row).copied().unwrap_or(0);
        if !(1..=5).contains(&rating) {
            continue;
        }
        let id = index.ids.get(row).copied().unwrap_or(0).to_string();
        let Some(&(intensity, version)) = stored.get(&id) else {
            continue;
        };
        if version == target_version {
            buckets[usize::from(rating - 1)].push(intensity);
        } else {
            skipped_other_versions += 1;
            other_versions.insert(version);
        }
    }

    let mut total = 0;
    let mut levels = Vec::with_capacity(5);
    for (idx, values) in buckets.iter_mut().enumerate() {
        values.sort_by(f64::total_cmp);
        let count = values.len();
        total += count;
        let energy = u8::try_from(idx + 1).unwrap_or(5);
        let (q1, median, q3) = if values.is_empty() {
            (None, None, None)
        } else {
            (
                Some(round4(quantile(values, 0.25))),
                Some(round4(quantile(values, 0.50))),
                Some(round4(quantile(values, 0.75))),
            )
        };
        levels.push(EnergyBucket {
            energy,
            count,
            q1,
            median,
            q3,
        });
    }

    Ok(Calibration {
        method_version: target_version,
        total,
        skipped_other_versions,
        other_versions: other_versions.into_iter().collect(),
        levels,
    })
}

/// Linear-interpolated quantile on a non-empty sorted slice (`p` in `0.0..=1.0`).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "slice lengths and indices convert between usize and f64"
)]
fn quantile(sorted: &[f64], p: f64) -> f64 {
    if sorted.len() <= 1 {
        return sorted.first().copied().unwrap_or(0.0);
    }
    let pos = p * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let frac = pos - lo as f64;
    sorted[lo] + (sorted[hi] - sorted[lo]) * frac
}

fn round4(value: f64) -> f64 {
    let rounded = (value * 10_000.0).round() / 10_000.0;
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}
