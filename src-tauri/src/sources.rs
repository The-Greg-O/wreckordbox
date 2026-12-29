//! Preferences › Sources: Tauri commands for the DJ's outside lookup accounts
//! and keys (`wreckordbox-sources`).
//!
//! Secret values are never logged, never placed in error messages, never
//! written to the Library, Sidecar or localStorage, and never returned to the
//! webview except through [`sources_read`], which returns them masked unless
//! a reveal is requested for one specific `(source, field)`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use wreckordbox_sources::{MaskedStore, SourceLink, SourcesError};

use crate::error::{AppError, AppResult, ErrorKind};

/// Identifies one field to reveal in [`sources_read`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevealTarget {
    pub source: String,
    pub field: String,
}

/// One field shown in Preferences › Sources.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcesFieldDto {
    pub id: String,
    pub label: String,
    pub hint: String,
    pub env_var: String,
    pub optional: bool,
    pub is_set: bool,
    pub masked: Option<String>,
    /// Present ONLY when [`sources_read`] was asked to reveal this exact
    /// `(source, field)`. Never populated by any other command or field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revealed_value: Option<String>,
}

/// One lookup source shown in Preferences › Sources.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcesItemDto {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub links: Vec<SourceLink>,
    pub fields: Vec<SourcesFieldDto>,
}

/// What Preferences › Sources renders.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcesViewDto {
    /// Where the values are kept on this computer.
    pub storage_path: String,
    /// Whether `wreckordbox sources env` may print the stored values.
    pub allow_cli_read: bool,
    pub sources: Vec<SourcesItemDto>,
    /// Set when the existing file on disk is corrupt and left untouched.
    pub corrupt_error: Option<String>,
}

fn map_error(err: &SourcesError) -> AppError {
    let kind = match err {
        SourcesError::NoConfigDir
        | SourcesError::UnknownSource(_)
        | SourcesError::UnknownField { .. } => ErrorKind::NotFound,
        SourcesError::InvalidValue { .. } | SourcesError::Corrupt { .. } => ErrorKind::Malformed,
        SourcesError::CliReadDisabled => ErrorKind::ReadOnly,
        SourcesError::Io { .. } => ErrorKind::Internal,
    };
    AppError::new(kind, err.to_string())
}

fn path_or_err() -> AppResult<PathBuf> {
    wreckordbox_sources::sources_file().ok_or_else(|| map_error(&SourcesError::NoConfigDir))
}

fn from_masked(
    path: &Path,
    store: MaskedStore,
    revealed: Option<(&str, &str, &str)>,
) -> SourcesViewDto {
    let sources = store
        .sources
        .into_iter()
        .map(|source| {
            let source_id = source.id.clone();
            let fields = source
                .fields
                .into_iter()
                .map(|field| {
                    let revealed_value = revealed.and_then(|(rs, rf, val)| {
                        (rs == source_id && rf == field.id).then(|| val.to_owned())
                    });
                    SourcesFieldDto {
                        id: field.id,
                        label: field.label,
                        hint: field.hint,
                        env_var: field.env_var,
                        optional: field.optional,
                        is_set: field.is_set,
                        masked: field.masked,
                        revealed_value,
                    }
                })
                .collect();
            SourcesItemDto {
                id: source.id,
                name: source.name,
                summary: source.summary,
                links: source.links,
                fields,
            }
        })
        .collect();
    SourcesViewDto {
        storage_path: path.to_string_lossy().into_owned(),
        allow_cli_read: store.allow_cli_read,
        sources,
        corrupt_error: None,
    }
}

fn empty_catalog_with_error(path: &Path, message: String) -> SourcesViewDto {
    let sources = wreckordbox_sources::SOURCES
        .iter()
        .map(|spec| SourcesItemDto {
            id: spec.id.to_owned(),
            name: spec.name.to_owned(),
            summary: spec.summary.to_owned(),
            links: spec.links.to_vec(),
            fields: spec
                .fields
                .iter()
                .map(|field| SourcesFieldDto {
                    id: field.id.to_owned(),
                    label: field.label.to_owned(),
                    hint: field.hint.to_owned(),
                    env_var: field.env_var.to_owned(),
                    optional: field.optional,
                    is_set: false,
                    masked: None,
                    revealed_value: None,
                })
                .collect(),
        })
        .collect();
    SourcesViewDto {
        storage_path: path.to_string_lossy().into_owned(),
        allow_cli_read: false,
        sources,
        corrupt_error: Some(message),
    }
}

/// Reads the Sources view at `path`. Returns masked values unless `reveal`
/// asks for one specific `(source, field)`.
pub fn read_view(path: &Path, reveal: Option<&RevealTarget>) -> AppResult<SourcesViewDto> {
    match wreckordbox_sources::read_masked(path) {
        Ok(store) => {
            let revealed = match reveal {
                Some(target) => {
                    wreckordbox_sources::reveal_field(path, &target.source, &target.field)
                        .map_err(|e| map_error(&e))?
                }
                None => None,
            };
            let revealed_ref = reveal.and_then(|target| {
                revealed
                    .as_deref()
                    .map(|val| (target.source.as_str(), target.field.as_str(), val))
            });
            Ok(from_masked(path, store, revealed_ref))
        }
        Err(err @ SourcesError::Corrupt { .. }) if reveal.is_none() => {
            Ok(empty_catalog_with_error(path, err.to_string()))
        }
        Err(err) => Err(map_error(&err)),
    }
}

/// The single command that reads Sources for Preferences › Sources. Values are
/// always masked unless `reveal` names one specific `(source, field)`.
#[tauri::command]
pub async fn sources_read(reveal: Option<RevealTarget>) -> AppResult<SourcesViewDto> {
    crate::commands::blocking("sources_read", move || {
        let path = path_or_err()?;
        read_view(&path, reveal.as_ref())
    })
    .await
}

/// Saves one or more edited fields for `source`. Returns the updated view with
/// all fields masked.
#[tauri::command]
pub async fn sources_save(
    source: String,
    fields: BTreeMap<String, String>,
) -> AppResult<SourcesViewDto> {
    crate::commands::blocking("sources_save", move || {
        let path = path_or_err()?;
        let updated =
            wreckordbox_sources::save_source(&path, &source, &fields).map_err(|e| map_error(&e))?;
        tracing::info!(source = %source, "updated lookup source credentials");
        Ok(from_masked(&path, updated, None))
    })
    .await
}

/// Clears all stored fields for `source`. Returns the updated masked view.
#[tauri::command]
pub async fn sources_clear(source: String) -> AppResult<SourcesViewDto> {
    crate::commands::blocking("sources_clear", move || {
        let path = path_or_err()?;
        let updated =
            wreckordbox_sources::clear_source(&path, &source).map_err(|e| map_error(&e))?;
        tracing::info!(source = %source, "cleared lookup source credentials");
        Ok(from_masked(&path, updated, None))
    })
    .await
}

/// Sets the "Let command-line tools read these keys" switch. Returns the
/// updated masked view.
#[tauri::command]
pub async fn sources_set_cli_read(allow: bool) -> AppResult<SourcesViewDto> {
    crate::commands::blocking("sources_set_cli_read", move || {
        let path = path_or_err()?;
        let updated =
            wreckordbox_sources::set_allow_cli_read(&path, allow).map_err(|e| map_error(&e))?;
        tracing::info!(allow, "updated command-line access to lookup sources");
        Ok(from_masked(&path, updated, None))
    })
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn read_view_masks_everything_by_default_and_reveals_only_one_requested_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sources.json");

        wreckordbox_sources::save_source(
            &path,
            "musicbrainz",
            &BTreeMap::from([("contact".into(), "dj@example.test".into())]),
        )
        .unwrap();
        wreckordbox_sources::save_source(
            &path,
            "discogs",
            &BTreeMap::from([("token".into(), "discogs-secret-token-4321".into())]),
        )
        .unwrap();

        let masked = read_view(&path, None).unwrap();
        assert!(masked.corrupt_error.is_none());
        for source in &masked.sources {
            for field in &source.fields {
                assert!(field.revealed_value.is_none());
            }
        }
        let discogs_masked = masked.sources.iter().find(|s| s.id == "discogs").unwrap();
        assert_eq!(
            discogs_masked.fields[0].masked.as_deref(),
            Some("••••••••4321")
        );

        // Reveal ONLY discogs.token; musicbrainz.contact must remain unrevealed.
        let revealed = read_view(
            &path,
            Some(&RevealTarget {
                source: "discogs".into(),
                field: "token".into(),
            }),
        )
        .unwrap();
        let discogs = revealed.sources.iter().find(|s| s.id == "discogs").unwrap();
        assert_eq!(
            discogs.fields[0].revealed_value.as_deref(),
            Some("discogs-secret-token-4321")
        );
        let mb = revealed
            .sources
            .iter()
            .find(|s| s.id == "musicbrainz")
            .unwrap();
        assert!(mb.fields[0].revealed_value.is_none());
        assert_eq!(mb.fields[0].masked.as_deref(), Some("••••••••test"));
    }

    #[test]
    fn read_view_reports_corrupt_file_without_leaking_its_contents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sources.json");
        let secret = "NEVER_LEAK_THIS_TOKEN_8888";
        std::fs::write(&path, format!("{{ broken {secret}")).unwrap();

        let view = read_view(&path, None).unwrap();
        let err = view.corrupt_error.expect("corrupt file must be reported");
        assert!(!err.contains(secret), "{err}");
        assert!(err.contains("left untouched"), "{err}");
    }
}
