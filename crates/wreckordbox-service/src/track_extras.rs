//! What `tracks.query` knows of a track beyond its Library fields: how
//! many memory cues and hot cues it has, and its Intensity.
//!
//! The cue counts are read from the loaded index, so they are part of
//! every track record and a filter of every selection. Intensity is a
//! Measurement in the Sidecar: it is read once for the whole selection,
//! only when the query asks for it (a filter, or `with_intensity`), from
//! what was last recorded and without reading any audio. Only a value of
//! the method version this build measures with counts: a track measured
//! by an older version is waiting to be measured again and has none.

use std::collections::HashMap;

use rbl_index::Row;
use wreckordbox_intensity::METHOD_VERSION;

use crate::protocol::{codes, ServiceError};
use crate::stems::Stems;
use crate::tracks::TrackSelection;

fn bad_request(message: String) -> ServiceError {
    ServiceError::new(codes::BAD_REQUEST, message)
}

/// How many memory cues (loops included) and hot cues a track has.
pub(crate) fn cue_counts(index: &rbl_index::Library, row: Row) -> (u32, u32) {
    let cues = index.cues_of(row);
    let hot = cues.iter().filter(|cue| cue.hot_letter().is_some()).count();
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    (count(cues.len() - hot), count(hot))
}

/// A count, or an inclusive range of counts (`2`, `2..`, `..1`, `1..3`).
fn count_range(name: &str, text: &str) -> Result<(u32, u32), ServiceError> {
    let text = text.trim();
    let (low, high) = match text.split_once("..") {
        Some((low, high)) => (low.trim(), high.trim()),
        None => (text, text),
    };
    let end = |text: &str, open: u32| {
        if text.is_empty() {
            return Ok(open);
        }
        text.parse::<u32>().map_err(|_| {
            bad_request(format!(
                "{text:?} is not a whole number for {name}: give one, or a range like 2.. or 1..3"
            ))
        })
    };
    Ok((end(low, 0)?, end(high, u32::MAX)?))
}

/// Keeps the rows whose cue counts the selection asks for.
pub(crate) fn by_cues(
    index: &rbl_index::Library,
    selection: &TrackSelection,
    rows: &mut Vec<Row>,
) -> Result<(), ServiceError> {
    let memory = selection
        .memory_cues
        .as_deref()
        .map(|text| count_range("memory_cues", text))
        .transpose()?;
    let hot = selection
        .hot_cues
        .as_deref()
        .map(|text| count_range("hot_cues", text))
        .transpose()?;
    if memory.is_none() && hot.is_none() {
        return Ok(());
    }
    let within =
        |range: Option<(u32, u32)>, n: u32| range.is_none_or(|(low, high)| n >= low && n <= high);
    rows.retain(|&row| {
        let (m, h) = cue_counts(index, row);
        within(memory, m) && within(hot, h)
    });
    Ok(())
}

/// What a selection asks of Intensity.
pub(crate) enum IntensityFilter {
    /// Tracks with no current Intensity.
    None,
    /// Tracks whose Intensity is within the inclusive range.
    Within(f64, f64),
}

impl IntensityFilter {
    /// `none`, a value, or an inclusive range from 0 to 1 (`0.6..`,
    /// `..0.4`, `0.5..0.7`).
    pub(crate) fn parse(text: &str) -> Result<Self, ServiceError> {
        let text = text.trim();
        if text.eq_ignore_ascii_case("none") {
            return Ok(Self::None);
        }
        let (low, high) = match text.split_once("..") {
            Some((low, high)) => (low.trim(), high.trim()),
            None => (text, text),
        };
        let end = |text: &str, open: f64| {
            if text.is_empty() {
                return Ok(open);
            }
            text.parse::<f64>()
                .ok()
                .filter(|value| (0.0..=1.0).contains(value))
                .ok_or_else(|| {
                    bad_request(format!(
                        "{text:?} is not an Intensity: give a number from 0 to 1, a range like 0.6.. or 0.4..0.7, or none for tracks with no Intensity"
                    ))
                })
        };
        Ok(Self::Within(end(low, 0.0)?, end(high, 1.0)?))
    }

    pub(crate) fn admits(&self, intensity: Option<f64>) -> bool {
        match (self, intensity) {
            (Self::None, found) => found.is_none(),
            (Self::Within(low, high), Some(value)) => value >= *low - 1e-9 && value <= *high + 1e-9,
            (Self::Within(..), None) => false,
        }
    }
}

/// Every track's current Intensity (the track at its hardest, 0 to 1) of
/// this method version, by track identifier, as last recorded.
pub(crate) fn intensities(stems: &Stems) -> Result<HashMap<String, f64>, ServiceError> {
    Ok(crate::intensity_reads::stored_map(stems)?
        .into_iter()
        .filter(|(_, (_, version))| *version == METHOD_VERSION)
        .map(|(id, (value, _))| (id, value))
        .collect())
}

/// Refuses an Intensity filter where a command selects tracks without
/// reading the Sidecar: better said than silently ignored.
pub(crate) fn refuse_intensity(selection: &TrackSelection) -> Result<(), ServiceError> {
    if selection.intensity.is_some() {
        return Err(bad_request(
            "only `tracks query` filters on Intensity: query the tracks first, then name them by identifier".to_owned(),
        ));
    }
    Ok(())
}
