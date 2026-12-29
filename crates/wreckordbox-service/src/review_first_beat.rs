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

/// Service event name published when a first-beat accept adds an entry-point
/// memory cue: `{"track_id": "<id>"}`. The hosting window forwards this as
/// `cues:changed` so any open deck refreshes its memory cue markers and list.
pub const CUES_CHANGED_EVENT: &str = "cues_changed";

/// Parsed `first_beat` Fact proposal (reads both legacy values without
/// phrase-evidence fields and current values with candidate/agreement/landmarks).
pub(crate) struct ParsedProposal {
    pub time_ms: u32,
    pub shift_beats: u8,
    pub flags: Vec<String>,
    pub grid_hash: Option<String>,
    pub candidate: Option<String>,
    pub agreement: Option<String>,
    pub agreeing_landmarks: Option<u64>,
    pub phrase_beats: Option<u64>,
}

/// Whether `field` is `Field::FirstBeat`.
pub(crate) fn is_first_beat(field: Field) -> bool {
    field == Field::FirstBeat
}

/// Stable rejection key for a first-beat proposal (`time_ms` and `shift_beats`).
pub(crate) fn canonical(time_ms: u32, shift_beats: u8) -> i64 {
    i64::from(time_ms) * 4 + i64::from(shift_beats & 3)
}

/// Extracts fields from a `first_beat` Fact or row `after` value, staying
/// backwards-compatible with values recorded before phrase-anchored fields existed.
pub(crate) fn parsed_proposal(value: &Value) -> Option<ParsedProposal> {
    let obj = value.as_object()?;
    let time_ms = u32::try_from(obj.get("time_ms")?.as_u64()?).ok()?;
    let shift_beats = u8::try_from(obj.get("shift_beats")?.as_u64()?).ok()?;
    if shift_beats > 3 {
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
    let candidate = obj
        .get("candidate")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let agreement = obj
        .get("agreement")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let agreeing_landmarks = obj.get("agreeing_landmarks").and_then(Value::as_u64);
    let phrase_beats = obj.get("phrase_beats").and_then(Value::as_u64);
    Some(ParsedProposal {
        time_ms,
        shift_beats,
        flags,
        grid_hash,
        candidate,
        agreement,
        agreeing_landmarks,
        phrase_beats,
    })
}

/// Canonical rejection key for a `Held` row of field `first_beat`.
pub(crate) fn rejection_canonical(held: &Held) -> i64 {
    parsed_proposal(&held.after).map_or(0, |p| canonical(p.time_ms, p.shift_beats))
}

fn format_cue_time(ms: u32) -> String {
    let total_hundredths = (u64::from(ms) + 5) / 10;
    let mins = total_hundredths / 6000;
    let rem = total_hundredths % 6000;
    let secs = rem / 100;
    let hundredths = rem % 100;
    format!("{mins}:{secs:02}.{hundredths:02}")
}

/// Plain-English note of the earlier memory cues an accept removed, so the
/// entry point is the first memory cue (the player's load point).
pub(crate) fn removed_cues_notice(removed_ms: &[u32]) -> String {
    let times: Vec<String> = removed_ms.iter().map(|ms| format_cue_time(*ms)).collect();
    if times.len() == 1 {
        format!("removed the earlier memory cue at {}", times[0])
    } else {
        format!(
            "removed {} earlier memory cues ({})",
            times.len(),
            times.join(", ")
        )
    }
}

/// Positions of the memory cues before `time_ms` (beyond the accept tolerance), ascending.
pub(crate) fn earlier_memory_cues_ms(
    memory_cues_ms: impl IntoIterator<Item = u32>,
    time_ms: u32,
) -> Vec<u32> {
    let cutoff = time_ms.saturating_sub(rbl_library::grid_edit::MEMORY_CUE_TOLERANCE_MS);
    let mut out: Vec<u32> = memory_cues_ms
        .into_iter()
        .filter(|ms| *ms < cutoff)
        .collect();
    out.sort_unstable();
    out
}

/// Inspects a track's memory cues from the loaded index around `time_ms`:
/// returns `(has_memory_cue_at, earliest_earlier_ms)`.
fn index_memory_cue_state(cues: &[rbl_index::Cue], time_ms: u32) -> (bool, Option<u32>) {
    memory_cue_state(
        cues.iter()
            .filter(|cue| cue.is_memory())
            .map(|cue| cue.position_ms),
        time_ms,
    )
}

/// The same question over memory cue positions alone: is there one on
/// `time_ms` (within the accept tolerance), and where is the earliest one
/// before it.
pub(crate) fn memory_cue_state(
    memory_cues_ms: impl IntoIterator<Item = u32>,
    time_ms: u32,
) -> (bool, Option<u32>) {
    let tol = rbl_library::grid_edit::MEMORY_CUE_TOLERANCE_MS;
    let earlier_cutoff = time_ms.saturating_sub(tol);
    let mut has_at = false;
    let mut earliest_earlier: Option<u32> = None;
    for position_ms in memory_cues_ms {
        if position_ms.abs_diff(time_ms) <= tol {
            has_at = true;
        } else if position_ms < earlier_cutoff {
            earliest_earlier =
                Some(earliest_earlier.map_or(position_ms, |cur| cur.min(position_ms)));
        }
    }
    (has_at, earliest_earlier)
}

/// How far the grid moves (ms, positive is later) when `time_ms` becomes a
/// beat: the distance from the nearest beat, less whole beats, so a beat
/// just before the start of the audio reads as a small slide later.
fn slide_ms(beats: &[rbl_anlz::Beat], nearest_idx: usize, time_ms: u32) -> i64 {
    let nearest = beats[nearest_idx];
    let mut slide = f64::from(time_ms) - f64::from(nearest.time_ms);
    if nearest.tempo_x100 > 0 {
        let period = 6_000_000.0 / f64::from(nearest.tempo_x100);
        while slide > period / 2.0 {
            slide -= period;
        }
        while slide < -period / 2.0 {
            slide += period;
        }
    }
    #[allow(clippy::cast_possible_truncation, reason = "under one beat, in ms")]
    let rounded = slide.round() as i64;
    rounded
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
        let track_cues = index.cues_of(row);

        let mut track_rows: Vec<Held> = track_facts
            .into_iter()
            .filter_map(|fact| {
                let parsed = parsed_proposal(&fact.value)?;
                let suggestion = Suggestion::new(
                    &track,
                    KIND,
                    canonical(parsed.time_ms, parsed.shift_beats),
                    &fact.source,
                );
                if rejected.contains(&suggestion) {
                    return None;
                }
                let nearest_idx = rbl_anlz::grid::nearest_index(&beats, parsed.time_ms)?;
                let nearest = beats[nearest_idx];
                let grid_aligned =
                    nearest.beat_number == 1 && nearest.time_ms.abs_diff(parsed.time_ms) <= 15;
                let (has_memory_cue_at, earlier_memory_cue_ms) =
                    index_memory_cue_state(&track_cues, nearest.time_ms);
                let removes = earlier_memory_cues_ms(
                    track_cues
                        .iter()
                        .filter(|cue| cue.is_memory())
                        .map(|cue| cue.position_ms),
                    nearest.time_ms,
                );
                // Already beat 1, a memory cue on the entry point and none
                // before it: the proposal has already taken effect (by accept
                // or by hand).
                if grid_aligned && has_memory_cue_at && removes.is_empty() {
                    return None;
                }
                let slide_ms = slide_ms(&beats, nearest_idx, parsed.time_ms);
                let grid_bar = bar_of(&beats, nearest_idx);
                let expected_hash = parsed.grid_hash.unwrap_or_else(|| current_hash.clone());
                let mut before_obj = serde_json::Map::new();
                before_obj.insert("time_ms".into(), json!(nearest.time_ms));
                before_obj.insert("grid_bar".into(), json!(grid_bar));
                before_obj.insert("grid_beat".into(), json!(nearest.beat_number));
                before_obj.insert("grid_hash".into(), json!(current_hash));
                before_obj.insert("has_memory_cue_at".into(), json!(has_memory_cue_at));
                if let Some(earlier) = earlier_memory_cue_ms {
                    before_obj.insert("earlier_memory_cue_ms".into(), json!(earlier));
                }

                let mut after_obj = serde_json::Map::new();
                after_obj.insert("time_ms".into(), json!(parsed.time_ms));
                after_obj.insert("shift_beats".into(), json!(parsed.shift_beats));
                after_obj.insert("flags".into(), json!(parsed.flags));
                after_obj.insert("grid_hash".into(), json!(expected_hash));
                after_obj.insert("adds_memory_cue".into(), json!(!has_memory_cue_at));
                if slide_ms != 0 {
                    after_obj.insert("slide_ms".into(), json!(slide_ms));
                }
                if let Some(candidate) = parsed.candidate {
                    after_obj.insert("candidate".into(), json!(candidate));
                }
                if let Some(agreement) = parsed.agreement {
                    after_obj.insert("agreement".into(), json!(agreement));
                }
                if let Some(landmarks) = parsed.agreeing_landmarks {
                    after_obj.insert("agreeing_landmarks".into(), json!(landmarks));
                }
                if let Some(phrase_beats) = parsed.phrase_beats {
                    after_obj.insert("phrase_beats".into(), json!(phrase_beats));
                }
                if !removes.is_empty() {
                    after_obj.insert("removes_memory_cues_ms".into(), json!(removes));
                }

                Some(Held {
                    track: track.clone(),
                    title: title.clone(),
                    field: Field::FirstBeat,
                    before: Value::Object(before_obj),
                    after: Value::Object(after_obj),
                    fact: fact.id,
                    source: fact.source,
                    confidence: fact.confidence,
                    reason: REASON.to_owned(),
                    threshold: None,
                    held: crate::review_text::lookup_held(fact.reason.as_deref()),
                    fact_reason: fact.reason,
                })
            })
            .collect();
        track_rows.sort_by_key(|h| std::cmp::Reverse(h.fact));
        rows.extend(track_rows);
    }
    Ok(rows)
}

pub(crate) type ApplyResult =
    Result<(Option<LibraryChanged>, Vec<String>), (Vec<i64>, Option<LibraryChanged>, ServiceError)>;

/// Applies each chosen `first_beat` proposal through
/// [`OpenLibrary::apply_grid_downbeat`], publishing `grid_changed` and
/// `cues_changed` as needed and returning any notices (such as an earlier
/// memory cue that the player will still load at).
pub(crate) fn apply(library: &OpenLibrary, stems: &Stems, items: &[Held]) -> ApplyResult {
    let mut applied = Vec::new();
    let mut changed = None;
    let mut notices = Vec::new();
    for held in items {
        let Some(parsed) = parsed_proposal(&held.after) else {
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
        let expected = parsed.grid_hash.or(fallback_hash);
        match library.apply_grid_downbeat(&held.track, parsed.time_ms, expected.as_deref()) {
            Ok((outcome, next)) => {
                applied.push(held.fact);
                if outcome.written {
                    changed = Some(next);
                }
                if outcome.grid_written {
                    stems.publish(GRID_CHANGED_EVENT, json!({ "track_id": held.track }));
                }
                if outcome.cues_changed() {
                    stems.publish(CUES_CHANGED_EVENT, json!({ "track_id": held.track }));
                }
                if !outcome.removed_memory_cues_ms.is_empty() {
                    notices.push(removed_cues_notice(&outcome.removed_memory_cues_ms));
                }
            }
            Err(error) => return Err((applied, changed, error)),
        }
    }
    Ok((changed, notices))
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
