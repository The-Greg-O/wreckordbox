//! Proposed first-beat fixes in Review.
//!
//! A `first_beat` Fact from an agent or tool waits for the DJ in Review with
//! field `first_beat`, reason `waits_for_dj`, and is NEVER applied
//! automatically regardless of confidence and NEVER accepted by a filter or
//! `--all` — only by naming its own row/Fact.
//!
//! Accepting applies `rbl_anlz::grid::Edit::Downbeat { time_ms }` through
//! [`OpenLibrary::apply_grid_downbeat`] (the same guarded, journalled,
//! history-recorded path as the window's grid editor), refusing with a clear
//! message if Library Protection is on, the grid is locked, or the track's
//! beat grid changed since the proposal was made.

use std::collections::HashSet;

use serde_json::{json, Value};
use wreckordbox_sidecar::review::Suggestion;
use wreckordbox_sidecar::{Fact, FactsSnapshot, SourceKind};

use crate::library::OpenLibrary;
use crate::projection::{Field, Held};
use crate::protocol::{LibraryChanged, ServiceError};
use crate::stems::Stems;

/// Built-in Fact kind name for first-beat proposals.
pub const KIND: &str = "first_beat";

/// Why every first-beat row waits: only the DJ decides.
pub(crate) const REASON: &str = "waits_for_dj";

/// Service event name published when a first-beat accept updates a track's
/// beat grid: `{"track_id": "<id>"}`. The hosting window forwards this as
/// `grid:changed` so any open Wave refreshes its bar lines.
pub const GRID_CHANGED_EVENT: &str = "grid_changed";

/// Whether `field` is `Field::FirstBeat`.
pub(crate) fn is_first_beat(field: Field) -> bool {
    field == Field::FirstBeat
}

/// Stable rejection key for a first-beat proposal (`time_ms` and `shift_beats`).
pub(crate) fn canonical(time_ms: u32, shift_beats: u8) -> i64 {
    i64::from(time_ms) * 4 + i64::from(shift_beats & 3)
}

/// Extracts `(time_ms, shift_beats)` from a `first_beat` Fact or row `after` value.
pub(crate) fn parsed_proposal(value: &Value) -> Option<(u32, u8, Vec<String>, Option<String>)> {
    let obj = value.as_object()?;
    let time_ms = u32::try_from(obj.get("time_ms")?.as_u64()?).ok()?;
    let shift_beats = u8::try_from(obj.get("shift_beats")?.as_u64()?).ok()?;
    if shift_beats == 0 || shift_beats > 3 {
        return None;
    }
    let flags: Vec<String> = obj
        .get("flags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let grid_hash = obj
        .get("grid_hash")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Some((time_ms, shift_beats, flags, grid_hash))
}

/// Canonical rejection key for a `Held` row of field `first_beat`.
pub(crate) fn rejection_canonical(held: &Held) -> i64 {
    parsed_proposal(&held.after).map_or(0, |(time_ms, shift_beats, _, _)| {
        canonical(time_ms, shift_beats)
    })
}

/// 1-based bar number of `beats[index]`.
fn bar_of(beats: &[rbl_anlz::Beat], index: usize) -> u32 {
    let mut bar = 1_u32;
    for (i, beat) in beats.iter().enumerate().take(index + 1) {
        if i > 0 && beat.beat_number == 1 {
            bar = bar.saturating_add(1);
        }
    }
    bar
}

/// Every waiting `first_beat` proposal of `tracks` (every track when empty),
/// in the Library's track order, newest Fact first. Read-only: never opens or
/// creates the Sidecar for writing.
pub(crate) fn waiting(
    library: &OpenLibrary,
    stems: &Stems,
    tracks: &[String],
) -> Result<Vec<Held>, ServiceError> {
    let (facts, rejected) = read(stems)?;
    if facts.is_empty() {
        return Ok(Vec::new());
    }
    let index = library.index()?;
    let share_root = library.share_root();
    let mut by_row: std::collections::BTreeMap<u32, Vec<Fact>> = std::collections::BTreeMap::new();
    for fact in facts {
        if !fact.is_live() || fact.source.kind == SourceKind::Dj {
            continue;
        }
        if !tracks.is_empty() && !tracks.contains(&fact.track_id) {
            continue;
        }
        let Some(row) = index.row_of(&fact.track_id) else {
            continue;
        };
        by_row.entry(row).or_default().push(fact);
    }

    let mut rows = Vec::new();
    for (row, track_facts) in by_row {
        let Some(track) = track_facts.first().map(|f| f.track_id.clone()) else {
            continue;
        };
        let at = row as usize;
        let relative = index.analysis_path.get(at);
        if relative.is_empty() {
            continue;
        }
        let dat = rbl_anlz::resolve(&share_root, relative);
        let Ok((_, beats)) = rbl_library::grid_edit::read_dat(&dat) else {
            continue;
        };
        let current_hash = rbl_library::grid_edit::grid_hash(&beats);
        let title = index.title.get(at).to_owned();

        let mut track_rows: Vec<Held> = track_facts
            .into_iter()
            .filter_map(|fact| {
                let (time_ms, shift_beats, flags, proposed_hash) = parsed_proposal(&fact.value)?;
                let suggestion =
                    Suggestion::new(&track, KIND, canonical(time_ms, shift_beats), &fact.source);
                if rejected.contains(&suggestion) {
                    return None;
                }
                let nearest_idx = rbl_anlz::grid::nearest_index(&beats, time_ms)?;
                let nearest = beats[nearest_idx];
                // Already beat 1 at the proposed beat: proposal has already
                // taken effect (by accept or by hand in the Wave).
                if nearest.beat_number == 1 && nearest.time_ms.abs_diff(time_ms) <= 15 {
                    return None;
                }
                let grid_bar = bar_of(&beats, nearest_idx);
                let expected_hash = proposed_hash.unwrap_or_else(|| current_hash.clone());
                Some(Held {
                    track: track.clone(),
                    title: title.clone(),
                    field: Field::FirstBeat,
                    before: json!({
                        "time_ms": nearest.time_ms,
                        "grid_bar": grid_bar,
                        "grid_beat": nearest.beat_number,
                        "grid_hash": current_hash,
                    }),
                    after: json!({
                        "time_ms": time_ms,
                        "shift_beats": shift_beats,
                        "flags": flags,
                        "grid_hash": expected_hash,
                    }),
                    fact: fact.id,
                    source: fact.source,
                    confidence: fact.confidence,
                    reason: REASON.to_owned(),
                    threshold: None,
                    fact_reason: fact.reason,
                })
            })
            .collect();
        track_rows.sort_by_key(|h| std::cmp::Reverse(h.fact));
        rows.extend(track_rows);
    }
    Ok(rows)
}

/// Applies each chosen `first_beat` proposal through
/// [`OpenLibrary::apply_grid_downbeat`], publishing `grid_changed` for every
/// track whose grid changed.
pub(crate) fn apply(
    library: &OpenLibrary,
    stems: &Stems,
    items: &[Held],
) -> Result<Option<LibraryChanged>, (Vec<i64>, Option<LibraryChanged>, ServiceError)> {
    let mut applied = Vec::new();
    let mut changed = None;
    for held in items {
        let Some((time_ms, _, _, expected_hash)) = parsed_proposal(&held.after) else {
            return Err((
                applied,
                changed,
                ServiceError::new(
                    crate::protocol::codes::SERVICE_FAILED,
                    format!(
                        "Fact {} does not carry a valid first_beat proposal",
                        held.fact
                    ),
                ),
            ));
        };
        let fallback_hash = held
            .before
            .get("grid_hash")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let expected = expected_hash.or(fallback_hash);
        match library.apply_grid_downbeat(&held.track, time_ms, expected.as_deref()) {
            Ok((outcome, next)) => {
                applied.push(held.fact);
                if outcome.written {
                    changed = Some(next);
                    stems.publish(GRID_CHANGED_EVENT, json!({ "track_id": held.track }));
                }
            }
            Err(error) => return Err((applied, changed, error)),
        }
    }
    Ok(changed)
}

type FirstBeatFacts = (Vec<Fact>, HashSet<Suggestion>);

fn read(stems: &Stems) -> Result<FirstBeatFacts, ServiceError> {
    let failed = |why: String| ServiceError::new(crate::stems::codes::SIDECAR_FAILED, why);
    stems
        .with_sidecar_wait(|open| -> Result<FirstBeatFacts, String> {
            let text = |e: wreckordbox_sidecar::SidecarError| e.to_string();
            match open {
                Some(sidecar) => Ok((
                    sidecar.facts_of_kind(KIND).map_err(text)?,
                    sidecar.rejected_suggestions().map_err(text)?,
                )),
                None => match FactsSnapshot::open(stems.sidecar_dir()).map_err(text)? {
                    FactsSnapshot::Absent => Ok((Vec::new(), HashSet::new())),
                    FactsSnapshot::Unknown(why) => Err(why),
                    FactsSnapshot::Open(reader) => Ok((
                        reader.facts_of_kind(KIND).map_err(text)?,
                        reader.rejected_suggestions().map_err(text)?,
                    )),
                },
            }
        })?
        .map_err(failed)
}
