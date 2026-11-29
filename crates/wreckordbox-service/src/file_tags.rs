//! `tracks.file_tags`: read every tag frame/field and an interpreted summary
//! from one or more tracks' audio files.
//!
//! Strictly read-only: never modifies the Library, Sidecar, or audio files.
//! Reads from a track's offline copy when present (`wreckordbox-offline`),
//! otherwise probes the original through `wreckordbox-bounded::Lookout` so an
//! unresponsive network or cloud mount fails within a few seconds instead of
//! hanging.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::file_tags_read::{self, RawFrame, TagSummary};
use crate::library::OpenLibrary;
use crate::protocol::{codes, ServiceError};

/// Service command name.
pub const TRACKS_FILE_TAGS: &str = "tracks.file_tags";

/// Maximum number of track identifiers accepted in a single call.
pub const MAX_TRACKS: usize = 50;

/// Default per-mount probe budget for reading an original file on a potentially
/// unresponsive mount.
pub const DEADLINE: Duration = Duration::from_secs(5);

/// Test mode only: per-mount probe budget in milliseconds, instead of [`DEADLINE`].
pub const DEADLINE_ENV: &str = "WRECKORDBOX_FILE_TAGS_DEADLINE_MS";

/// Most mounts probed concurrently.
const MOST_MOUNTS_OUT: usize = 4;

/// Runs a closure on the service's Library under its lock.
pub(crate) type WithLibrary<'a> =
    dyn Fn(&mut dyn FnMut(&OpenLibrary)) -> Result<(), ServiceError> + 'a;

/// Request arguments for `tracks.file_tags`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileTagsRequest {
    /// Track identifiers to inspect (1 to [`MAX_TRACKS`]).
    #[serde(alias = "tracks")]
    pub ids: Vec<String>,
    /// When true, include every raw frame/field as found in the file.
    /// Defaults to false so MCP responses stay compact unless requested.
    #[serde(default)]
    pub raw: bool,
}

/// Response for `tracks.file_tags`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileTagsResponse {
    pub tracks: Vec<TrackFileTags>,
}

/// Tag reading result for one track.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackFileTags {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `"offline_copy"` when read from an offline copy, `"original"` otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag_formats: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<TagSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<Vec<RawFrame>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ServiceError>,
}

impl TrackFileTags {
    fn err(id: String, path: Option<String>, code: &str, message: impl Into<String>) -> Self {
        Self {
            id,
            path,
            read_from: None,
            format: None,
            tag_formats: None,
            summary: None,
            raw: None,
            error: Some(ServiceError::new(code, message)),
        }
    }
}

fn lookout() -> &'static wreckordbox_bounded::Lookout {
    static LOOKOUT: OnceLock<wreckordbox_bounded::Lookout> = OnceLock::new();
    LOOKOUT.get_or_init(|| wreckordbox_bounded::Lookout::new("file-tags", MOST_MOUNTS_OUT))
}

fn deadline() -> Duration {
    if rbl_db::test_mode() {
        if let Some(ms) = std::env::var(DEADLINE_ENV)
            .ok()
            .and_then(|ms| ms.trim().parse::<u64>().ok())
        {
            return Duration::from_millis(ms);
        }
    }
    DEADLINE
}

/// Answers `tracks.file_tags`. Takes the Library lock only to look up track
/// paths; all file I/O runs with the lock released.
pub(crate) fn answer(args: &Value, with: &WithLibrary<'_>) -> Result<Value, ServiceError> {
    let request: FileTagsRequest = serde_json::from_value(args.clone())
        .map_err(|e| ServiceError::new(codes::BAD_REQUEST, e.to_string()))?;

    if request.ids.is_empty() {
        return Err(ServiceError::new(
            codes::BAD_REQUEST,
            "at least one track id is required",
        ));
    }
    if request.ids.len() > MAX_TRACKS {
        return Err(ServiceError::new(
            codes::BAD_REQUEST,
            format!(
                "at most {MAX_TRACKS} tracks per call (got {}); split into smaller batches",
                request.ids.len()
            ),
        ));
    }

    let paths = lookup_paths(with, &request.ids)?;
    let budget = deadline();
    let mut mounts: Option<wreckordbox_bounded::Mounts> = None;

    let tracks: Vec<TrackFileTags> = request
        .ids
        .iter()
        .map(|id| {
            let Some(original_path) = paths.get(id) else {
                return TrackFileTags::err(
                    id.clone(),
                    None,
                    codes::TRACK_NOT_FOUND,
                    format!("track {id} is not in the Library"),
                );
            };
            if original_path.is_empty() {
                return TrackFileTags::err(
                    id.clone(),
                    Some(String::new()),
                    "audio_missing",
                    format!("track {id} has no audio file path in the Library"),
                );
            }
            read_one(id, original_path, request.raw, budget, &mut mounts)
        })
        .collect();

    serde_json::to_value(FileTagsResponse { tracks })
        .map_err(|e| ServiceError::new(codes::SERVICE_FAILED, e.to_string()))
}

fn read_one(
    id: &str,
    original_path: &str,
    include_raw: bool,
    budget: Duration,
    mounts: &mut Option<wreckordbox_bounded::Mounts>,
) -> TrackFileTags {
    let original = Path::new(original_path);

    // Prefer an offline copy: never touches the original's mount.
    if let Some(copy_path) =
        wreckordbox_offline::shared().and_then(|store| store.resolve(original_path))
    {
        return finish_read(
            id,
            original_path,
            "offline_copy",
            include_raw,
            file_tags_read::read_file(&copy_path, original),
        );
    }

    // Otherwise probe the original through Lookout so a silent mount fails fast.
    let mount_key = mounts
        .get_or_insert_with(wreckordbox_bounded::Mounts::read)
        .key(original);
    let owned_path = PathBuf::from(original_path);
    let probed = lookout().ask(&mount_key, budget, move || {
        if !owned_path.is_file() {
            return Err((
                "audio_missing",
                format!("audio file not found: {}", owned_path.display()),
            ));
        }
        file_tags_read::read_file(&owned_path, &owned_path).map_err(|msg| ("file_unreadable", msg))
    });

    match probed {
        Some(Ok(read)) => finish_read(id, original_path, "original", include_raw, Ok(read)),
        Some(Err((code, msg))) => {
            TrackFileTags::err(id.to_owned(), Some(original_path.to_owned()), code, msg)
        }
        None => TrackFileTags::err(
            id.to_owned(),
            Some(original_path.to_owned()),
            "mount_unresponsive",
            format!(
                "the disk holding {} did not answer within {}s",
                original_path,
                budget.as_secs()
            ),
        ),
    }
}

fn finish_read(
    id: &str,
    original_path: &str,
    read_from: &str,
    include_raw: bool,
    outcome: Result<file_tags_read::ReadResult, String>,
) -> TrackFileTags {
    match outcome {
        Ok(read) => TrackFileTags {
            id: id.to_owned(),
            path: Some(original_path.to_owned()),
            read_from: Some(read_from.to_owned()),
            format: Some(read.format),
            tag_formats: Some(read.tag_formats),
            summary: Some(read.summary),
            raw: include_raw.then_some(read.raw),
            error: None,
        },
        Err(msg) => TrackFileTags::err(
            id.to_owned(),
            Some(original_path.to_owned()),
            "file_unreadable",
            msg,
        ),
    }
}

fn lookup_paths(
    with: &WithLibrary<'_>,
    ids: &[String],
) -> Result<HashMap<String, String>, ServiceError> {
    let mut out: Option<Result<HashMap<String, String>, ServiceError>> = None;
    with(&mut |library| {
        out = Some(library.with_db(|db| {
            let mut map = HashMap::with_capacity(ids.len());
            let mut stmt = db
                .connection()
                .prepare(
                    "SELECT COALESCE(FolderPath, '') FROM djmdContent \
                     WHERE ID = ?1 AND rb_local_deleted = 0",
                )
                .map_err(|e| ServiceError::new(codes::LIBRARY_DAMAGED, e.to_string()))?;
            for id in ids {
                if map.contains_key(id) {
                    continue;
                }
                let row: Option<String> = stmt.query_row([id.as_str()], |r| r.get(0)).ok();
                if let Some(raw_path) = row {
                    let real = if raw_path.is_empty() {
                        String::new()
                    } else {
                        db.real_folder_path(&raw_path)
                    };
                    map.insert(id.clone(), real);
                }
            }
            Ok(map)
        }));
    })?;
    out.unwrap_or_else(|| {
        Err(ServiceError::new(
            codes::SERVICE_FAILED,
            "the Library was not read",
        ))
    })
}
