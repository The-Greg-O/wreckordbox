//! Read-only adapters for the Set plan view. All data queries already exist
//! in the service; the only window data added is the player's `RowDto`.
use crate::commands::blocking;
use crate::error::{AppError, AppResult, ErrorKind};
use crate::state::{rows_to_dto, AppState};
use serde_json::{json, Value};
use std::sync::Arc;

pub fn read(state: &AppState, command: &str, args: Value) -> AppResult<Value> {
    if !matches!(
        command,
        "setplans.playlist"
            | "setplans.list"
            | "setplans.show"
            | "setplans.history"
            | "setplans.suggest"
            | "setplans.check"
            | "intensity.show"
            | "facts.standing"
            | "runs.list"
    ) {
        return Err(AppError::new(ErrorKind::Internal, "Not a Set plan read"));
    }
    state
        .with_service(|service| service.call(command, args))
        .ok_or_else(|| AppError::new(ErrorKind::NotFound, "The Library service is not running"))?
        .map_err(|e| AppError::new(ErrorKind::Internal, e.message).with_detail(e.code))
}

pub fn change(state: &AppState, command: &str, mut args: Value) -> AppResult<Value> {
    if !matches!(
        command,
        "setplans.edit"
            | "setplans.delete"
            | "setplans.rename"
            | "setplans.unlink"
            | "setplans.to_playlist"
            | "setplans.from_playlist"
            | "intensity.measure"
    ) {
        return Err(AppError::new(ErrorKind::Internal, "Not a Set plan change"));
    }
    if command == "intensity.measure" {
        if let Some(map) = args.as_object_mut() {
            if !map.contains_key("ids") {
                if let Some(tracks) = map.remove("tracks") {
                    map.insert("ids".to_owned(), tracks);
                }
            }
            map.remove("source");
        }
    }
    state
        .with_service(|service| service.call(command, args))
        .ok_or_else(|| AppError::new(ErrorKind::NotFound, "The Library service is not running"))?
        .map_err(|e| AppError::new(ErrorKind::Internal, e.message).with_detail(e.code))
}

pub fn rows(state: &AppState, ids: &[String]) -> AppResult<Value> {
    let library = state.library()?;
    let found: Vec<_> = ids.iter().filter_map(|id| library.row_of(id)).collect();
    Ok(json!(rows_to_dto(&library, &found, 0)))
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri command state")]
pub async fn set_plan_read(
    state: tauri::State<'_, Arc<AppState>>,
    command: String,
    args: Value,
) -> AppResult<Value> {
    let state = Arc::clone(&state);
    blocking("set_plan_read", move || read(&state, &command, args)).await
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri command state")]
pub async fn set_plan_change(
    state: tauri::State<'_, Arc<AppState>>,
    command: String,
    args: Value,
) -> AppResult<Value> {
    let state = Arc::clone(&state);
    blocking("set_plan_change", move || change(&state, &command, args)).await
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri command state")]
pub async fn set_plan_rows(
    state: tauri::State<'_, Arc<AppState>>,
    ids: Vec<String>,
) -> AppResult<Value> {
    let state = Arc::clone(&state);
    blocking("set_plan_rows", move || rows(&state, &ids)).await
}
