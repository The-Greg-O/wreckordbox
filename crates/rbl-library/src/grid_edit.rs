//! Shared beat-grid Downbeat edit on [`LibraryCore`], matching the window's
//! `GridEditor` (`src-tauri/src/grid.rs`):
//!
//! - Enforces Library Protection, Stick Protection, rekordbox-running and
//!   restore guards via [`LibraryCore::file_edit`].
//! - Checks both rekordbox's native analysis lock (`djmdContent.Analysed & 0x80`)
//!   and the legacy local `grid-locks.json` list.
//! - Verifies the track's beat grid hash matches the proposal before writing.
//! - Stages before/after `.DAT`/`.EXT` files in [`crate::file_journal::FileJournal`],
//!   backs up the original analysis files once, records the `window_grid` Ledger
//!   intent, updates `djmdContent` via `save_grid_revision`, and records the
//!   [`LibraryEdit::Grid`] step in the shared Undo/Redo history.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rbl_anlz::grid::{apply_with_duration, tempo_x100, Edit};
use rbl_anlz::Beat;
use rbl_db::{DbError, LibraryLocation, OpenMode};

use crate::grid_step::{GridBeat, GridStep};
use crate::{Change, ChangeKind, Host, LibraryCore};

/// Folder inside a Library copy where the window's grid editor keeps its
/// legacy lock list and analysis backups (matches `src-tauri/src/grid.rs::COPY_FILES`).
const COPY_FILES: &str = "wreckordbox-app";

/// Maximum distance in milliseconds for an existing memory cue to count as
/// already sitting on the entry point (matches `src/lib/cues.ts::MEMORY_TOLERANCE_MS`).
pub const MEMORY_CUE_TOLERANCE_MS: u32 = 20;

/// Outcome of applying a Downbeat grid edit (and its companion entry-point
/// memory cue when requested).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownbeatOutcome {
    /// Whether the analysis files, database row, or cue table changed.
    pub written: bool,
    /// Whether the `.DAT`/`.EXT` beat grid itself changed.
    pub grid_written: bool,
    /// Whether `djmdContent.BPM` changed.
    pub bpm_changed: bool,
    /// The resulting beat grid.
    pub beats: Vec<Beat>,
    /// ID of the newly inserted memory cue, when one was added (`None` if a
    /// memory cue already sat within [`MEMORY_CUE_TOLERANCE_MS`] ms of the beat).
    pub memory_cue_id: Option<String>,
    /// Positions in ms of the memory cues that sat before the accepted beat
    /// (more than [`MEMORY_CUE_TOLERANCE_MS`] ms earlier) and were removed, so
    /// the entry point is the track's first memory cue. Ascending.
    pub removed_memory_cues_ms: Vec<u32>,
}

impl DownbeatOutcome {
    /// Whether a memory cue was added at the accepted beat.
    #[must_use]
    pub fn memory_cue_added(&self) -> bool {
        self.memory_cue_id.is_some()
    }

    /// Whether the track's cues changed at all (one added, or earlier ones removed).
    #[must_use]
    pub fn cues_changed(&self) -> bool {
        self.memory_cue_id.is_some() || !self.removed_memory_cues_ms.is_empty()
    }
}

/// What making a beat the track's entry point did to its cues.
struct EntryCueWrite {
    added: Option<String>,
    removed_ms: Vec<u32>,
    revision: Option<rbl_db::write::CueRevision>,
}

/// The live memory cues of `track` more than the tolerance before `time_ms`:
/// `(id, position)`, ascending by position. Hot cues are never included.
fn earlier_memory_cues(
    conn: &rusqlite::Connection,
    track: &str,
    time_ms: u32,
) -> Result<Vec<(String, u32)>, DbError> {
    let cutoff = i64::from(time_ms.saturating_sub(MEMORY_CUE_TOLERANCE_MS));
    let mut stmt = conn.prepare(
        "SELECT ID, InMsec FROM djmdCue WHERE ContentID = ?1 AND Kind IN (0, 4) \
         AND COALESCE(rb_local_deleted, 0) = 0 AND InMsec < ?2 ORDER BY InMsec, ID",
    )?;
    let rows = stmt
        .query_map(rusqlite::params![track, cutoff], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, ms)| u32::try_from(ms).ok().map(|ms| (id, ms)))
        .collect())
}

/// Makes `cue_time_ms` the track's entry point: removes the memory cues before
/// it and adds a memory cue on it unless one is there. One cue revision covers
/// both, so one Undo puts every cue back. Hot cues are never touched.
fn write_entry_cue(
    writer: &mut rbl_db::write::Writer,
    track: &str,
    cue_time_ms: u32,
) -> Result<EntryCueWrite, DbError> {
    let (has_at, _) = memory_cue_state(writer.library().connection(), track, cue_time_ms)?;
    let earlier = earlier_memory_cues(writer.library().connection(), track, cue_time_ms)?;
    if has_at && earlier.is_empty() {
        return Ok(EntryCueWrite {
            added: None,
            removed_ms: Vec::new(),
            revision: None,
        });
    }
    let before = writer.cue_rows(track)?;
    for (id, _) in &earlier {
        writer.delete_cue(id)?;
    }
    let added = if has_at {
        None
    } else {
        Some(writer.add_cue(track, 0, cue_time_ms)?)
    };
    let after = writer.cue_rows(track)?;
    Ok(EntryCueWrite {
        added,
        removed_ms: earlier.into_iter().map(|(_, ms)| ms).collect(),
        revision: Some(rbl_db::write::CueRevision::between(track, &before, &after)),
    })
}

/// Inspects live memory cues (`Kind IN (0, 4)`, never touching hot cues) for
/// `track` around `time_ms`: returns `(has_memory_cue_at, earliest_earlier_ms)`.
pub fn memory_cue_state(
    conn: &rusqlite::Connection,
    track: &str,
    time_ms: u32,
) -> Result<(bool, Option<u32>), DbError> {
    let mut stmt = conn.prepare(
        "SELECT InMsec FROM djmdCue WHERE ContentID = ?1 AND Kind IN (0, 4) AND COALESCE(rb_local_deleted, 0) = 0",
    )?;
    let positions = stmt
        .query_map([track], |r| r.get::<_, Option<i64>>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut has_at = false;
    let mut earliest_earlier: Option<u32> = None;
    let earlier_cutoff = time_ms.saturating_sub(MEMORY_CUE_TOLERANCE_MS);
    for pos in positions.into_iter().flatten() {
        let Ok(ms) = u32::try_from(pos) else {
            continue;
        };
        if ms.abs_diff(time_ms) <= MEMORY_CUE_TOLERANCE_MS {
            has_at = true;
        } else if ms < earlier_cutoff {
            earliest_earlier = Some(earliest_earlier.map_or(ms, |cur| cur.min(ms)));
        }
    }
    Ok((has_at, earliest_earlier))
}

/// Checks `track`'s live memory cues in `location` around `time_ms`.
pub fn inspect_memory_cues(
    location: &LibraryLocation,
    track: &str,
    time_ms: u32,
) -> Result<(bool, Option<u32>), DbError> {
    let db = rbl_db::Library::open(location.clone(), OpenMode::ReadOnly)?;
    memory_cue_state(db.connection(), track, time_ms)
}

/// Stable FNV-1a hash of a track's beat grid (`bg1:...`).
#[must_use]
pub fn grid_hash(beats: &[Beat]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    feed(&(beats.len() as u64).to_le_bytes());
    for beat in beats {
        feed(&beat.time_ms.to_le_bytes());
        feed(&beat.beat_number.to_le_bytes());
        feed(&beat.tempo_x100.to_le_bytes());
    }
    format!("bg1:{hash:016x}")
}

/// Reads a track's `.DAT` file and returns `(parsed, beats)` with `grid_offset`
/// applied, matching `src-tauri/src/grid.rs::read_dat`.
pub fn read_dat(dat: &Path) -> Result<(rbl_anlz::Anlz, Vec<Beat>), DbError> {
    let parsed = rbl_anlz::Anlz::read(dat).map_err(|e| {
        DbError::WriteRefused(format!(
            "That track's analysis file could not be read ({}): {e}",
            dat.display()
        ))
    })?;
    let Some(beats) = parsed.beat_grid().filter(|b| !b.is_empty()) else {
        return Err(DbError::WriteRefused(
            "That track has no beat grid to edit.".into(),
        ));
    };
    let offset = i64::from(parsed.grid_offset().unwrap_or(0));
    let beats: Vec<Beat> = beats
        .into_iter()
        .filter_map(|beat| {
            u32::try_from(i64::from(beat.time_ms) + offset)
                .ok()
                .map(|time_ms| Beat { time_ms, ..beat })
        })
        .collect();
    if beats.is_empty() {
        return Err(DbError::WriteRefused(
            "That track has no beat grid to edit.".into(),
        ));
    }
    Ok((parsed, beats))
}

/// Whether `track` is locked in `djmdContent.Analysed` (bit `0x80`).
pub fn database_locked(location: &LibraryLocation, track: &str) -> Result<bool, DbError> {
    let db = rbl_db::Library::open(location.clone(), OpenMode::ReadOnly)?;
    let locked: bool = db.connection().query_row(
        "SELECT (COALESCE(Analysed, 0) & 128) != 0 FROM djmdContent WHERE ID=?1 AND rb_local_deleted=0",
        [track],
        |r| r.get(0),
    )?;
    Ok(locked)
}

/// Where the window's `GridEditor` keeps `grid-locks.json` and `backups/analysis`
/// for `location`.
fn editor_root(location: &LibraryLocation, recovery_dir: &Path) -> PathBuf {
    if rbl_db::library_copy::is_copy(location) {
        if let Some(dir) = location.master_db.parent() {
            return dir.join(COPY_FILES);
        }
    }
    recovery_dir
        .parent()
        .map_or_else(|| recovery_dir.to_path_buf(), Path::to_path_buf)
}

fn legacy_locked(root: &Path, track: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(root.join("grid-locks.json")) else {
        return false;
    };
    serde_json::from_str::<BTreeSet<String>>(&text).is_ok_and(|locks| locks.contains(track))
}

/// Every track whose analysis is locked, by rekordbox's mark on its row or
/// the window's legacy lock list.
pub(crate) fn locked(
    db: &rbl_db::Library,
    location: &LibraryLocation,
    recovery_dir: &Path,
) -> Result<BTreeSet<String>, DbError> {
    let mut tracks: BTreeSet<String> =
        std::fs::read_to_string(editor_root(location, recovery_dir).join("grid-locks.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
    let mut marked = db
        .connection()
        .prepare("SELECT ID FROM djmdContent WHERE (Analysed & 128) != 0")?;
    for id in marked.query_map([], |row| row.get(0))? {
        tracks.insert(id?);
    }
    Ok(tracks)
}

fn back_up_once(
    backup_dir: &Path,
    file: &Path,
    relative: &str,
    extension: &str,
) -> Result<(), DbError> {
    if !file.is_file() {
        return Ok(());
    }
    let copy = backup_dir
        .join(relative.trim_start_matches(['/', '\\']))
        .with_extension(extension);
    if !copy.exists() {
        if let Some(parent) = copy.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                DbError::WriteRefused(format!("The analysis file could not be backed up: {e}"))
            })?;
        }
        std::fs::copy(file, &copy).map_err(|e| {
            DbError::WriteRefused(format!("The analysis file could not be backed up: {e}"))
        })?;
    }
    Ok(())
}

fn shared_beats(beats: &[Beat]) -> Arc<[GridBeat]> {
    beats
        .iter()
        .map(|b| GridBeat {
            time_ms: b.time_ms,
            beat_number: b.beat_number,
            tempo_x100: b.tempo_x100,
        })
        .collect()
}

impl LibraryCore {
    /// Applies `Edit::Downbeat { time_ms }` to `track` and ensures a plain
    /// memory cue sits on the accepted beat through the same guarded,
    /// journalled, history-recorded path as the window's grid editor.
    ///
    /// Both the downbeat shift and any added memory cue share Library
    /// Protection, Stick Protection, the grid lock check, the grid hash check,
    /// one `window_grid` Ledger intent, and one [`LibraryEdit::Grid`] Undo/Redo
    /// step. Existing memory cues and all hot cues are never moved or deleted.
    ///
    /// Note on SQLite commit boundary (ADR 0003): `rbl-db`'s `Writer::add_cue`
    /// and `Writer::save_grid_revision` each commit their own SQLite
    /// transaction. On any returned error from `save_grid_revision`, the added
    /// cue is immediately compensated via `undo_cue_revision` and the analysis
    /// file journal rolls back `.DAT`/`.EXT`. Only a hard crash between those
    /// two local SQLite commits can leave the cue inserted while recovery rolls
    /// `.DAT`/`.EXT` back (recorded as an unconfirmed `window_grid` intent).
    ///
    /// Refuses with `DbError::WriteRefused` when the grid is locked (database
    /// bit `0x80` or legacy `grid-locks.json`) or Library Protection is on,
    /// and with `DbError::Conflict` when `expected_grid_hash` does not match
    /// the current `.DAT` grid on disk.
    #[allow(
        clippy::too_many_lines,
        reason = "single atomic-guarded grid + cue edit path"
    )]
    pub fn apply_grid_downbeat(
        &self,
        host: &dyn Host,
        track: &str,
        time_ms: u32,
        expected_grid_hash: Option<&str>,
    ) -> Result<(DownbeatOutcome, Change), DbError> {
        let mut guard = self.file_edit()?;
        let location = self
            .location()
            .map_err(|e| DbError::NotInstalled(e.to_string()))?;
        let library = self
            .library()
            .map_err(|e| DbError::NotInstalled(e.to_string()))?;

        crate::file_journal::recover(self.recovery_dir(), &location)?;

        let ed_root = editor_root(&location, self.recovery_dir());
        if legacy_locked(&ed_root, track) || database_locked(&location, track)? {
            return Err(DbError::WriteRefused(
                "The beat grid is locked. Unlock it to edit.".into(),
            ));
        }

        let row = library.row_of(track).ok_or_else(|| {
            DbError::WriteRefused(format!("Track {track} is not in the Library."))
        })?;
        let relative = library.analysis_path.get(row as usize).to_owned();
        if relative.is_empty() {
            return Err(DbError::WriteRefused(
                "That track has not been analysed, so it has no grid to edit.".into(),
            ));
        }
        let dat = rbl_anlz::resolve(&location.share_root, &relative);
        let ext = rbl_anlz::sibling(&dat, "EXT");
        let (parsed, beats) = read_dat(&dat)?;

        if let Some(expected) = expected_grid_hash {
            let current = grid_hash(&beats);
            if current != expected {
                return Err(DbError::Conflict(
                    "the track's beat grid has changed since this first-beat proposal was made"
                        .into(),
                ));
            }
        }

        let edit = Edit::Downbeat { time_ms };
        rbl_anlz::grid::validate(&beats, None, edit)
            .map_err(|msg| DbError::WriteRefused(msg.to_owned()))?;
        let duration_ms = library.length_sec.get(row as usize).map_or_else(
            || beats.last().map_or(0, |b| b.time_ms),
            |s| s.saturating_mul(1000),
        );
        let next = apply_with_duration(&beats, None, edit, duration_ms);
        if next.is_empty() {
            return Err(DbError::WriteRefused(
                "That edit would leave the track without a beat.".into(),
            ));
        }
        // The entry cue goes on the beat as it sits after the edit: a time
        // that is not on a beat slides the grid so its nearest beat lands there.
        let cue_time_ms = rbl_anlz::grid::nearest_index(&next, time_ms)
            .map_or(time_ms, |idx| next[idx].time_ms);
        let (has_cue_at, earlier_memory_cue_ms) =
            inspect_memory_cues(&location, track, cue_time_ms)?;
        let grid_changed = next != beats;

        if !grid_changed && has_cue_at && earlier_memory_cue_ms.is_none() {
            return Ok((
                DownbeatOutcome {
                    written: false,
                    grid_written: false,
                    bpm_changed: false,
                    beats,
                    memory_cue_id: None,
                    removed_memory_cues_ms: Vec::new(),
                },
                Change {
                    kind: ChangeKind::Library,
                    generation: self.generation(),
                },
            ));
        }

        let values = |bs: &[Beat]| {
            bs.iter()
                .map(|b| (b.time_ms, b.beat_number, b.tempo_x100))
                .collect::<Vec<_>>()
        };
        let record = guard.recording_values(
            "window_grid",
            track,
            &serde_json::json!({
                "analysis": relative,
                "before": values(&beats),
                "after": values(&next),
                "memory_cue_ms": (!has_cue_at).then_some(cue_time_ms),
                "removes_earlier_memory_cues": earlier_memory_cue_ms.is_some(),
                "step": "write",
            }),
        )?;

        if !grid_changed {
            // Bar lines are already aligned at this beat, but the entry-point
            // memory cue is not there yet: add the cue under the same guarded
            // grid-edit intent and history step.
            let cue_result = record.write_history_row(host, |writer| {
                let wrote = write_entry_cue(writer, track, cue_time_ms)?;
                if wrote.revision.is_some() {
                    rbl_index::reload_cues_of(writer.library(), &library, track)?;
                }
                Ok(wrote)
            });
            let wrote = match cue_result {
                Ok(found) => found,
                Err(refused) => {
                    record.cancelled();
                    return Err(refused);
                }
            };
            let cues_changed = wrote.revision.is_some();
            if cues_changed {
                record.written_in_history();
                self.history().lock().record_grid(
                    GridStep {
                        track: track.to_owned(),
                        before: shared_beats(&beats),
                        after: shared_beats(&beats),
                        transaction: None,
                        cues: wrote.revision,
                    },
                    "Set Entry Point",
                );
                host.history_changed();
            } else {
                record.cancelled();
            }
            return Ok((
                DownbeatOutcome {
                    written: cues_changed,
                    grid_written: false,
                    bpm_changed: false,
                    beats,
                    memory_cue_id: wrote.added,
                    removed_memory_cues_ms: wrote.removed_ms,
                },
                Change {
                    kind: ChangeKind::Library,
                    generation: self.generation(),
                },
            ));
        }

        let backup_dir = ed_root.join("backups/analysis");
        back_up_once(&backup_dir, &dat, &relative, "DAT")?;
        back_up_once(&backup_dir, &ext, &relative, "EXT")?;

        let mut changed_files = vec![(dat, parsed.with_beat_grid(&next))];
        if ext.exists() {
            let ext_parsed = rbl_anlz::Anlz::read(&ext)
                .map_err(|e| DbError::WriteRefused(format!("EXT analysis read failed: {e}")))?;
            if let Some(cleared) = ext_parsed.with_extended_grid_edit(
                &parsed.beat_grid().unwrap_or_default(),
                &next,
                parsed.grid_offset().unwrap_or(0),
            ) {
                changed_files.push((ext, cleared));
            }
        }

        let old_bpm = u32::from(tempo_x100(&beats));
        let new_bpm = u32::from(tempo_x100(&next));
        let bpm_changed = new_bpm != old_bpm;

        let journal = match crate::file_journal::FileJournal::prepare(
            self.recovery_dir(),
            &location,
            track,
            new_bpm,
            None,
            true,
            &changed_files,
        ) {
            Ok(j) => j,
            Err(err) => {
                record.cancelled();
                return Err(err);
            }
        };
        if let Err(err) = journal.publish() {
            journal.rollback()?;
            record.cancelled();
            return Err(err);
        }
        let db_result = record.write_history_row(host, |writer| {
            let wrote = write_entry_cue(writer, track, cue_time_ms)?;
            if let Err(err) = writer.save_grid_revision(track, new_bpm) {
                if let Some(rev) = &wrote.revision {
                    if let Err(back) = writer.undo_cue_revision(rev) {
                        tracing::error!(
                            error = %back,
                            "could not roll back the entry-point cue change after grid save failed"
                        );
                    }
                }
                return Err(err);
            }
            if wrote.revision.is_some() {
                rbl_index::reload_cues_of(writer.library(), &library, track)?;
            }
            Ok(wrote)
        });
        let wrote = match db_result {
            Ok(found) => found,
            Err(refused) => {
                journal.reconcile(&location)?;
                return Err(refused);
            }
        };
        journal.commit()?;
        record.written_in_history();

        let memory_cue_id = wrote.added;
        let cue_rev = wrote.revision;
        let removed_memory_cues_ms = wrote.removed_ms;

        self.history().lock().record_grid(
            GridStep {
                track: track.to_owned(),
                before: shared_beats(&beats),
                after: shared_beats(&next),
                transaction: None,
                cues: cue_rev,
            },
            "Set Downbeat",
        );
        host.history_changed();

        Ok((
            DownbeatOutcome {
                written: true,
                grid_written: true,
                bpm_changed,
                beats: next,
                memory_cue_id,
                removed_memory_cues_ms,
            },
            Change {
                kind: ChangeKind::Library,
                generation: self.generation(),
            },
        ))
    }
}
