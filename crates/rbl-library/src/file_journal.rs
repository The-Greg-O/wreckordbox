//! Crash-recovery journal for edits spanning analysis files (`.DAT`, `.EXT`)
//! and a Library database row.
//!
//! Shares the exact `root/analysis-journal/<uuid>/manifest.json` format with
//! `src-tauri/src/file_journal.rs`, so interrupted edits from either the
//! window or the Library service recover seamlessly under either process.

use std::path::{Path, PathBuf};

use rbl_db::DbError;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct FileImage {
    path: PathBuf,
    existed: bool,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    library: PathBuf,
    track: String,
    before_usn: i64,
    analysis_update_before: i64,
    bpm_after: u32,
    path_after: Option<String>,
    changes_row: bool,
    committed: bool,
    files: Vec<FileImage>,
}

/// Prepared journal holding before/after images on disk until publication and
/// database commit finish.
pub struct FileJournal {
    dir: PathBuf,
    manifest: Manifest,
}

fn error(e: impl std::fmt::Display) -> DbError {
    DbError::WriteRefused(format!("Analysis recovery: {e}"))
}

fn row(db: &rbl_db::Library, track: &str) -> Result<(i64, u32, String, i64), DbError> {
    db.connection()
        .query_row(
            "SELECT COALESCE(rb_local_usn, 0), COALESCE(BPM, 0), COALESCE(AnalysisDataPath, ''), CAST(COALESCE(AnalysisUpdated, '0') AS INTEGER) FROM djmdContent WHERE ID = ?1 AND rb_local_deleted = 0",
            [track],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(error)
}

impl FileJournal {
    /// Stages before/after file images and writes `manifest.json` durably
    /// before any live analysis file is replaced.
    pub fn prepare(
        root: &Path,
        location: &rbl_db::LibraryLocation,
        track: &str,
        bpm_after: u32,
        path_after: Option<String>,
        changes_row: bool,
        files: &[(PathBuf, Vec<u8>)],
    ) -> Result<Self, DbError> {
        let db =
            rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly).map_err(error)?;
        let (before_usn, _, _, analysis_update_before) = row(&db, track)?;
        let dir = root
            .join("analysis-journal")
            .join(uuid::Uuid::new_v4().to_string());
        rbl_core::durable::create_dir_all(&dir).map_err(error)?;
        rbl_core::durable::sync_dir(root).map_err(error)?;
        let mut images = Vec::new();
        for (index, (path, after)) in files.iter().enumerate() {
            let before = match std::fs::read(path) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(error(e)),
            };
            if let Some(bytes) = &before {
                rbl_core::durable::write(&dir.join(format!("{index}.before")), bytes)
                    .map_err(error)?;
            }
            rbl_core::durable::write(&dir.join(format!("{index}.after")), after).map_err(error)?;
            images.push(FileImage {
                path: path.clone(),
                existed: before.is_some(),
            });
        }
        let journal = Self {
            dir,
            manifest: Manifest {
                library: location.master_db.clone(),
                track: track.into(),
                before_usn,
                analysis_update_before,
                bpm_after,
                path_after,
                changes_row,
                committed: false,
                files: images,
            },
        };
        journal.persist()?;
        rbl_core::durable::sync_dir(journal.dir.parent().unwrap_or(root)).map_err(error)?;
        Ok(journal)
    }

    fn persist(&self) -> Result<(), DbError> {
        rbl_core::durable::write(
            &self.dir.join("manifest.json"),
            &serde_json::to_vec(&self.manifest).map_err(error)?,
        )
        .map_err(error)
    }

    /// Publishes every staged `after` image into place.
    pub fn publish(&self) -> Result<(), DbError> {
        self.install(true, false)
    }

    fn install(&self, after: bool, check_external: bool) -> Result<(), DbError> {
        if check_external {
            for (index, file) in self.manifest.files.iter().enumerate() {
                let current = match std::fs::read(&file.path) {
                    Ok(bytes) => Some(bytes),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(e) => return Err(error(e)),
                };
                let before = if file.existed {
                    Some(std::fs::read(self.dir.join(format!("{index}.before"))).map_err(error)?)
                } else {
                    None
                };
                let next = std::fs::read(self.dir.join(format!("{index}.after"))).map_err(error)?;
                if current != before && current.as_deref() != Some(next.as_slice()) {
                    return Err(error(format!(
                        "{} changed outside this edit; recovery files remain in {}",
                        file.path.display(),
                        self.dir.display()
                    )));
                }
            }
        }
        for (index, file) in self.manifest.files.iter().enumerate() {
            if !after && !file.existed {
                match std::fs::remove_file(&file.path) {
                    Ok(()) => rbl_core::durable::sync_dir(
                        file.path.parent().unwrap_or_else(|| Path::new(".")),
                    )
                    .map_err(error)?,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(error(e)),
                }
            } else {
                let suffix = if after { "after" } else { "before" };
                let bytes =
                    std::fs::read(self.dir.join(format!("{index}.{suffix}"))).map_err(error)?;
                if let Some(parent) = file.path.parent() {
                    rbl_core::durable::create_dir_all(parent).map_err(error)?;
                }
                rbl_core::durable::write(&file.path, &bytes).map_err(error)?;
            }
        }
        Ok(())
    }

    fn remove(&self) -> Result<(), DbError> {
        std::fs::remove_file(self.dir.join("manifest.json")).map_err(error)?;
        rbl_core::durable::sync_dir(&self.dir).map_err(error)?;
        std::fs::remove_dir_all(&self.dir).map_err(error)?;
        rbl_core::durable::sync_dir(self.dir.parent().unwrap_or_else(|| Path::new(".")))
            .map_err(error)
    }

    /// Restores every original file and removes the journal.
    pub fn rollback(&self) -> Result<(), DbError> {
        self.install(false, false)?;
        self.remove()
    }

    /// Reconciles against the persisted DB row after a failed database write.
    pub fn reconcile(self, location: &rbl_db::LibraryLocation) -> Result<(), DbError> {
        let root = self
            .dir
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| error("invalid journal path"))?;
        recover(root, location)
    }

    /// Marks the journal committed and removes it.
    pub fn commit(mut self) -> Result<(), DbError> {
        self.manifest.committed = true;
        self.persist()?;
        if let Err(e) = self.remove() {
            tracing::warn!(error = %e, "committed analysis journal will be cleaned up on restart");
        }
        Ok(())
    }
}

/// Finishes or rolls back any interrupted analysis-file edit for `location`.
pub fn recover(root: &Path, location: &rbl_db::LibraryLocation) -> Result<(), DbError> {
    let directory = root.join("analysis-journal");
    let entries = match std::fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(error(e)),
    };
    for entry in entries {
        let dir = entry.map_err(error)?.path();
        let bytes = match std::fs::read(dir.join("manifest.json")) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(error(e)),
        };
        let manifest: Manifest = serde_json::from_slice(&bytes).map_err(error)?;
        if manifest.library != location.master_db {
            continue;
        }
        let _stick = crate::stick::leave(root, location)?;
        if location.is_real_install && rbl_db::is_rekordbox_running() {
            return Err(error(
                "Quit rekordbox so an interrupted analysis edit can be recovered.",
            ));
        }
        let journal = FileJournal { dir, manifest };
        let db =
            rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly).map_err(error)?;
        let (usn, bpm, path, analysis_updated) = row(&db, &journal.manifest.track)?;
        let changed = usn != journal.manifest.before_usn;
        let expected = bpm == journal.manifest.bpm_after
            && journal.manifest.path_after.as_ref().is_none_or(|p| {
                *p == path && analysis_updated == journal.manifest.analysis_update_before + 1
            });
        if !journal.manifest.committed && journal.manifest.changes_row && changed && !expected {
            return Err(error(format!(
                "the library row changed outside the interrupted edit; journal retained at {}",
                journal.dir.display()
            )));
        }
        let committed =
            journal.manifest.committed || (journal.manifest.changes_row && changed && expected);
        journal.install(committed, true)?;
        journal.remove()?;
    }
    Ok(())
}
