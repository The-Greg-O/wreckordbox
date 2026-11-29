//! The track information panel's Lyrics tab.
//!
//! Lyrics live in the Sidecar and are read through the hosted Library
//! service (`lyrics.show`); nothing here reads the Sidecar by itself and
//! nothing is written.

use std::sync::Arc;

use serde_json::{json, Value};
use wreckordbox_service::lyrics;

use crate::commands::blocking;
use crate::error::{AppError, AppResult, ErrorKind};
use crate::state::AppState;

/// The lyrics the Sidecar holds for `track`: the service's `TrackLyrics`
/// (`status`, the `standing` record and every source's `records`).
pub fn lyrics_of(state: &Arc<AppState>, track: &str) -> AppResult<Value> {
    state
        .with_service(|service| service.call(lyrics::commands::LYRICS_SHOW, json!({ "id": track })))
        .ok_or_else(|| {
            AppError::new(
                ErrorKind::NotFound,
                "The Library service is not running in this window, so the lyrics cannot be read.",
            )
        })?
        .map_err(|error| {
            AppError::new(
                ErrorKind::Internal,
                format!("The lyrics could not be read: {}", error.message),
            )
            .with_detail(error.code.clone())
        })
}

/// The lyrics stored for one track. Read-only.
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "a command is handed its state by value"
)]
pub async fn track_lyrics(
    state: tauri::State<'_, Arc<AppState>>,
    track: String,
) -> AppResult<Value> {
    let state = Arc::clone(&state);
    blocking("track_lyrics", move || lyrics_of(&state, &track)).await
}
