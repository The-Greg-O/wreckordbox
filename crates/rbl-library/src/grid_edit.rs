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

/// Outcome of applying a Downbeat grid edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownbeatOutcome {
    /// Whether the analysis files and database row were rewritten (`false` if
    /// the beat at `time_ms` was already beat 1 and nothing changed).
    pub written: bool,
    /// Whether `djmdContent.BPM` changed.
    pub bpm_changed: bool,
    /// The resulting beat grid.
    pub beats: Vec<Beat>,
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
    /// Applies `Edit::Downbeat { time_ms }` to `track` through the same
    /// guarded, journalled, history-recorded path as the window's grid editor.
    ///
    /// Refuses with `DbError::WriteRefused` when the grid is locked (database
    /// bit `0x80` or legacy `grid-locks.json`) or Library Protection is on,
    /// and with `DbError::Conflict` when `expected_grid_hash` does not match
    /// the current `.DAT` grid on disk.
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
        if next == beats {
            return Ok((
                DownbeatOutcome {
                    written: false,
                    bpm_changed: false,
                    beats,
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
                "step": "write",
            }),
        )?;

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
        if let Err(refused) =
            record.write_history_row(host, |writer| writer.save_grid_revision(track, new_bpm))
        {
            journal.reconcile(&location)?;
            return Err(refused);
        }
        journal.commit()?;
        record.written_in_history();

        self.history().lock().record_grid(
            GridStep {
                track: track.to_owned(),
                before: shared_beats(&beats),
                after: shared_beats(&next),
                transaction: None,
            },
            "Set Downbeat",
        );
        host.history_changed();

        Ok((
            DownbeatOutcome {
                written: true,
                bpm_changed,
                beats: next,
            },
            Change {
                kind: ChangeKind::Library,
                generation: self.generation(),
            },
        ))
    }
}
