//! Per-user storage for the DJ's outside lookup accounts and keys.
//!
//! Stored in one small file in wreckordbox's per-user configuration folder
//! (`sources.json`), written atomically with owner-only permissions (`0600` on
//! Unix; the containing folder is created `0700` when this crate creates it).
//! Never stored in the Library, the Sidecar, a backup, or the window's
//! `localStorage`.
//!
//! Secret values are never logged, never placed in error messages, never
//! returned by masked reads, and never exposed to the command line unless the
//! DJ explicitly turns on `allow_cli_read`.

pub mod catalog;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use catalog::{
    all_env_vars, find_field, find_source, FieldSpec, SourceLink, SourceSpec, SOURCES,
};

/// Exact file path override, for tests and custom setups (analogous to
/// `WRECKORDBOX_THEME_FILE`).
pub const SOURCES_FILE_ENV: &str = "WRECKORDBOX_SOURCES_FILE";

/// Configuration folder override, for tests and separate installs (analogous to
/// `WRECKORDBOX_DATA_DIR` and `RBXPORT_STATE_DIR`). Resolves to
/// `<dir>/sources.json`.
pub const CONFIG_DIR_ENV: &str = "WRECKORDBOX_CONFIG_DIR";

/// Test-mode environment flag shared with `rbl-db`. Under test mode the real
/// per-user configuration folder is never read or written unless one of the
/// explicit overrides above is set.
const TEST_MODE_ENV: &str = "RBXPORT_TEST";

/// File name inside wreckordbox's configuration folder.
pub const FILE_NAME: &str = "sources.json";

const CURRENT_VERSION: u32 = 1;
const MAX_FILE_BYTES: u64 = 64 * 1024;
const MAX_VALUE_BYTES: usize = 4096;

/// A secret value that always formats as `[REDACTED]` in `Debug` and `Display`,
/// preventing accidental leakage into logs or error strings.
#[derive(Clone, PartialEq, Eq)]
struct SecretString(String);

impl SecretString {
    fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Errors returned by Sources storage operations. None of these variants ever
/// embeds a secret value or raw file contents.
#[derive(Debug, thiserror::Error)]
pub enum SourcesError {
    #[error("Could not locate wreckordbox's configuration folder.")]
    NoConfigDir,

    #[error("Unknown source: {0}.")]
    UnknownSource(String),

    #[error("Unknown field '{field}' for source '{source_id}'.")]
    UnknownField { source_id: String, field: String },

    #[error("Invalid value for {source_id}.{field}: {reason}.")]
    InvalidValue {
        source_id: String,
        field: String,
        reason: &'static str,
    },

    #[error("The Sources file at {} could not be read ({reason}) and was left untouched.", path.display())]
    Corrupt { path: PathBuf, reason: String },

    #[error("Could not {action} {}: {source}", path.display())]
    Io {
        path: PathBuf,
        action: &'static str,
        #[source]
        source: std::io::Error,
    },

    #[error(
        "Command-line access to Sources keys is off. Turn on \"Let command-line tools read these keys\" in Preferences > Sources first."
    )]
    CliReadDisabled,
}

/// Resolves the Sources file path using `env` and `platform_config_dir`.
///
/// Precedence:
/// 1. `WRECKORDBOX_SOURCES_FILE` (non-empty)
/// 2. `WRECKORDBOX_CONFIG_DIR` (non-empty) -> `<dir>/sources.json`
/// 3. `None` when `RBXPORT_TEST` is set and non-empty (so tests never touch
///    the user's real configuration folder)
/// 4. `<platform_config_dir>/wreckordbox/sources.json` (on Linux `dirs::config_dir()`
///    honours `XDG_CONFIG_HOME`, falling back to `~/.config`; on macOS
///    `~/Library/Application Support`)
#[must_use]
pub fn resolve_sources_file(
    env: impl Fn(&str) -> Option<OsString>,
    platform_config_dir: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    let non_empty = |name: &str| env(name).filter(|v| !v.is_empty());
    if let Some(file) = non_empty(SOURCES_FILE_ENV) {
        return Some(PathBuf::from(file));
    }
    if let Some(dir) = non_empty(CONFIG_DIR_ENV) {
        return Some(PathBuf::from(dir).join(FILE_NAME));
    }
    if non_empty(TEST_MODE_ENV).is_some() {
        return None;
    }
    platform_config_dir().map(|dir| dir.join("wreckordbox").join(FILE_NAME))
}

/// The Sources file path for this process's environment.
#[must_use]
pub fn sources_file() -> Option<PathBuf> {
    resolve_sources_file(|name| std::env::var_os(name), dirs::config_dir)
}

/// Masks a secret for display: returns an empty string for empty input, eight
/// bullets for values of 8 characters or fewer (so short keys are never
/// partially revealed), and eight bullets plus the last 4 characters for
/// longer values. Never reflects the secret's exact length in bullet count.
#[must_use]
pub fn mask_secret(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    let count = value.chars().count();
    if count <= 8 {
        return "••••••••".to_owned();
    }
    let tail: String = value.chars().skip(count - 4).collect();
    format!("••••••••{tail}")
}

/// POSIX single-quoted representation of `text`, safe for `export NAME='...'`.
#[must_use]
pub fn shell_single_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Formats `vars` as POSIX `export NAME='value'` lines, one per variable.
#[must_use]
pub fn shell_export_lines(vars: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (name, value) in vars {
        out.push_str("export ");
        out.push_str(name);
        out.push('=');
        out.push_str(&shell_single_quote(value));
        out.push('\n');
    }
    out
}

/// Safe, masked representation of one field (never holds the raw secret).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskedField {
    pub id: String,
    pub label: String,
    pub hint: String,
    pub env_var: String,
    pub optional: bool,
    pub is_set: bool,
    pub masked: Option<String>,
}

/// Safe, masked representation of one source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskedSource {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub links: Vec<SourceLink>,
    pub fields: Vec<MaskedField>,
}

/// Safe, masked view of the whole Sources store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaskedStore {
    pub allow_cli_read: bool,
    pub sources: Vec<MaskedSource>,
}

#[derive(Debug, Default)]
struct StoredData {
    allow_cli_read: bool,
    sources: BTreeMap<String, BTreeMap<String, SecretString>>,
}

#[derive(Serialize)]
struct DiskWrite<'a> {
    version: u32,
    allow_cli_read: bool,
    sources: BTreeMap<&'a str, BTreeMap<&'a str, &'a str>>,
}

#[derive(Deserialize)]
struct DiskReadRaw {
    version: serde_json::Value,
    #[serde(default)]
    allow_cli_read: Option<serde_json::Value>,
    #[serde(default)]
    sources: Option<serde_json::Value>,
}

fn load_stored(path: &Path) -> Result<StoredData, SourcesError> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(StoredData::default()),
        Err(err) => {
            return Err(SourcesError::Io {
                path: path.to_path_buf(),
                action: "inspect",
                source: err,
            });
        }
    };
    if meta.file_type().is_symlink() {
        return Err(SourcesError::Corrupt {
            path: path.to_path_buf(),
            reason: "it is a symbolic link, not a regular file".to_owned(),
        });
    }
    if !meta.file_type().is_file() {
        return Err(SourcesError::Corrupt {
            path: path.to_path_buf(),
            reason: "it is not a regular file".to_owned(),
        });
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(SourcesError::Corrupt {
            path: path.to_path_buf(),
            reason: "file is larger than 64 KiB".to_owned(),
        });
    }
    let bytes = std::fs::read(path).map_err(|err| SourcesError::Io {
        path: path.to_path_buf(),
        action: "read",
        source: err,
    })?;
    parse_stored(path, &bytes)
}

/// Parses `bytes` into `StoredData`, never placing any byte or string value
/// from `bytes` into an error message.
fn parse_stored(path: &Path, bytes: &[u8]) -> Result<StoredData, SourcesError> {
    let corrupt = |reason: String| SourcesError::Corrupt {
        path: path.to_path_buf(),
        reason,
    };
    let raw: DiskReadRaw = serde_json::from_slice(bytes).map_err(|err| {
        corrupt(format!(
            "not valid JSON at line {}, column {}",
            err.line(),
            err.column()
        ))
    })?;
    if raw.version.as_u64() != Some(u64::from(CURRENT_VERSION)) {
        return Err(corrupt("missing or unsupported version number".to_owned()));
    }
    let allow_cli_read = match raw.allow_cli_read {
        None => false,
        Some(val) => val
            .as_bool()
            .ok_or_else(|| corrupt("'allow_cli_read' must be true or false".to_owned()))?,
    };
    let mut sources = BTreeMap::new();
    if let Some(sources_val) = raw.sources {
        let map = sources_val
            .as_object()
            .ok_or_else(|| corrupt("'sources' must be a JSON object".to_owned()))?;
        for (source_id, fields_val) in map {
            let fields_obj = fields_val
                .as_object()
                .ok_or_else(|| corrupt(format!("source '{source_id}' must be a JSON object")))?;
            let mut field_map = BTreeMap::new();
            for (field_id, val) in fields_obj {
                let text = val.as_str().ok_or_else(|| {
                    corrupt(format!(
                        "field '{field_id}' of source '{source_id}' must be a string"
                    ))
                })?;
                if !text.is_empty() {
                    field_map.insert(field_id.clone(), SecretString(text.to_owned()));
                }
            }
            if !field_map.is_empty() {
                sources.insert(source_id.clone(), field_map);
            }
        }
    }
    Ok(StoredData {
        allow_cli_read,
        sources,
    })
}

fn validate_value(source_id: &str, field: &str, raw: &str) -> Result<Option<String>, SourcesError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.contains(['\n', '\r', '\0']) {
        return Err(SourcesError::InvalidValue {
            source_id: source_id.to_owned(),
            field: field.to_owned(),
            reason: "must be a single line with no null bytes",
        });
    }
    if trimmed.len() > MAX_VALUE_BYTES {
        return Err(SourcesError::InvalidValue {
            source_id: source_id.to_owned(),
            field: field.to_owned(),
            reason: "value is too long",
        });
    }
    Ok(Some(trimmed.to_owned()))
}

fn ensure_parent_dir(parent: &Path) -> Result<(), SourcesError> {
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    if let Ok(meta) = std::fs::symlink_metadata(parent) {
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err(SourcesError::Corrupt {
                path: parent.to_path_buf(),
                reason: "configuration path is not a directory".to_owned(),
            });
        }
        return Ok(());
    }
    // Create missing ancestors first, then create the final folder with 0700.
    if let Some(grandparent) = parent.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(grandparent).map_err(|err| SourcesError::Io {
            path: grandparent.to_path_buf(),
            action: "create",
            source: err,
        })?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        match builder.create(parent) {
            Ok(()) => {
                std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700)).map_err(
                    |err| SourcesError::Io {
                        path: parent.to_path_buf(),
                        action: "set permissions on",
                        source: err,
                    },
                )?;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => {
                return Err(SourcesError::Io {
                    path: parent.to_path_buf(),
                    action: "create",
                    source: err,
                });
            }
        }
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(parent).map_err(|err| SourcesError::Io {
            path: parent.to_path_buf(),
            action: "create",
            source: err,
        })?;
    }
    Ok(())
}

fn write_stored(path: &Path, data: &StoredData) -> Result<(), SourcesError> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(SourcesError::Corrupt {
                path: path.to_path_buf(),
                reason: "target is not a regular file".to_owned(),
            });
        }
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure_parent_dir(parent)?;

    let mut disk_sources: BTreeMap<&str, BTreeMap<&str, &str>> = BTreeMap::new();
    for (source_id, fields) in &data.sources {
        let mut inner = BTreeMap::new();
        for (field_id, secret) in fields {
            if !secret.as_str().is_empty() {
                inner.insert(field_id.as_str(), secret.as_str());
            }
        }
        if !inner.is_empty() {
            disk_sources.insert(source_id.as_str(), inner);
        }
    }
    let payload = DiskWrite {
        version: CURRENT_VERSION,
        allow_cli_read: data.allow_cli_read,
        sources: disk_sources,
    };
    let mut bytes = serde_json::to_vec_pretty(&payload).map_err(|_| SourcesError::Corrupt {
        path: path.to_path_buf(),
        reason: "could not encode Sources data".to_owned(),
    })?;
    bytes.push(b'\n');

    let mut temp = tempfile::Builder::new()
        .prefix(".sources-")
        .suffix(".tmp")
        .tempfile_in(parent)
        .map_err(|err| SourcesError::Io {
            path: path.to_path_buf(),
            action: "stage",
            source: err,
        })?;
    // Enforce owner-only permissions before writing any secret bytes.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|err| SourcesError::Io {
                path: path.to_path_buf(),
                action: "set permissions on",
                source: err,
            })?;
    }
    temp.write_all(&bytes).map_err(|err| SourcesError::Io {
        path: path.to_path_buf(),
        action: "write",
        source: err,
    })?;
    rbl_core::durable::flush(temp.as_file()).map_err(|err| SourcesError::Io {
        path: path.to_path_buf(),
        action: "flush",
        source: err,
    })?;
    temp.persist(path).map_err(|err| SourcesError::Io {
        path: path.to_path_buf(),
        action: "save",
        source: err.error,
    })?;
    rbl_core::durable::sync_dir(parent).map_err(|err| SourcesError::Io {
        path: parent.to_path_buf(),
        action: "sync",
        source: err,
    })?;
    Ok(())
}

fn to_masked(data: &StoredData) -> MaskedStore {
    let sources = SOURCES
        .iter()
        .map(|spec| {
            let stored_fields = data.sources.get(spec.id);
            let fields = spec
                .fields
                .iter()
                .map(|field| {
                    let secret = stored_fields.and_then(|m| m.get(field.id));
                    MaskedField {
                        id: field.id.to_owned(),
                        label: field.label.to_owned(),
                        hint: field.hint.to_owned(),
                        env_var: field.env_var.to_owned(),
                        optional: field.optional,
                        is_set: secret.is_some(),
                        masked: secret.map(|s| mask_secret(s.as_str())),
                    }
                })
                .collect();
            MaskedSource {
                id: spec.id.to_owned(),
                name: spec.name.to_owned(),
                summary: spec.summary.to_owned(),
                links: spec.links.to_vec(),
                fields,
            }
        })
        .collect();
    MaskedStore {
        allow_cli_read: data.allow_cli_read,
        sources,
    }
}

/// Reads the Sources store and returns only masked values.
pub fn read_masked(path: &Path) -> Result<MaskedStore, SourcesError> {
    Ok(to_masked(&load_stored(path)?))
}

/// Reveals the raw value of ONE field for Preferences › Sources.
pub fn reveal_field(
    path: &Path,
    source_id: &str,
    field_id: &str,
) -> Result<Option<String>, SourcesError> {
    if find_source(source_id).is_none() {
        return Err(SourcesError::UnknownSource(source_id.to_owned()));
    }
    if find_field(source_id, field_id).is_none() {
        return Err(SourcesError::UnknownField {
            source_id: source_id.to_owned(),
            field: field_id.to_owned(),
        });
    }
    let data = load_stored(path)?;
    Ok(data
        .sources
        .get(source_id)
        .and_then(|fields| fields.get(field_id))
        .map(|secret| secret.as_str().to_owned()))
}

/// Updates one or more fields of a single source, writing atomically with `0600`
/// permissions. Untouched fields on the source are preserved; an empty or
/// whitespace-only value clears that field. Refuses without modifying the file
/// if an existing file is corrupt.
pub fn save_source(
    path: &Path,
    source_id: &str,
    updates: &BTreeMap<String, String>,
) -> Result<MaskedStore, SourcesError> {
    if find_source(source_id).is_none() {
        return Err(SourcesError::UnknownSource(source_id.to_owned()));
    }
    let mut validated: Vec<(&str, Option<String>)> = Vec::with_capacity(updates.len());
    for (field_id, raw) in updates {
        let Some(spec) = find_field(source_id, field_id) else {
            return Err(SourcesError::UnknownField {
                source_id: source_id.to_owned(),
                field: field_id.clone(),
            });
        };
        let cleaned = validate_value(source_id, spec.id, raw)?;
        validated.push((spec.id, cleaned));
    }
    let mut data = load_stored(path)?;
    let entry = data.sources.entry(source_id.to_owned()).or_default();
    for (field_id, value) in validated {
        match value {
            Some(v) => {
                entry.insert(field_id.to_owned(), SecretString(v));
            }
            None => {
                entry.remove(field_id);
            }
        }
    }
    if entry.is_empty() {
        data.sources.remove(source_id);
    }
    write_stored(path, &data)?;
    Ok(to_masked(&data))
}

/// Clears all fields of one source. Refuses without modifying a corrupt file.
pub fn clear_source(path: &Path, source_id: &str) -> Result<MaskedStore, SourcesError> {
    if find_source(source_id).is_none() {
        return Err(SourcesError::UnknownSource(source_id.to_owned()));
    }
    let mut data = load_stored(path)?;
    data.sources.remove(source_id);
    write_stored(path, &data)?;
    Ok(to_masked(&data))
}

/// Sets the "Let command-line tools read these keys" switch. Refuses without
/// modifying a corrupt file.
pub fn set_allow_cli_read(path: &Path, allow: bool) -> Result<MaskedStore, SourcesError> {
    let mut data = load_stored(path)?;
    data.allow_cli_read = allow;
    write_stored(path, &data)?;
    Ok(to_masked(&data))
}

/// Returns the `(ENV_VAR, value)` map of all currently stored fields, for use
/// by the Assistant launcher when the DJ enabled "Give the assistant my Sources
/// keys".
pub fn env_vars(path: &Path) -> Result<BTreeMap<String, String>, SourcesError> {
    let data = load_stored(path)?;
    Ok(collect_env(&data))
}

/// Returns the `(ENV_VAR, value)` map for `wreckordbox sources env`, refusing
/// with [`SourcesError::CliReadDisabled`] unless `allow_cli_read` is true.
pub fn cli_env_vars(path: &Path) -> Result<BTreeMap<String, String>, SourcesError> {
    let data = load_stored(path)?;
    if !data.allow_cli_read {
        return Err(SourcesError::CliReadDisabled);
    }
    Ok(collect_env(&data))
}

fn collect_env(data: &StoredData) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for spec in SOURCES {
        let Some(fields) = data.sources.get(spec.id) else {
            continue;
        };
        for field in spec.fields {
            if let Some(secret) = fields.get(field.id) {
                if !secret.as_str().is_empty() {
                    out.insert(field.env_var.to_owned(), secret.as_str().to_owned());
                }
            }
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_save_reveal_masked_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("wreckordbox").join(FILE_NAME);

        // Missing file reads as empty with CLI read off.
        let initial = read_masked(&file).unwrap();
        assert!(!initial.allow_cli_read);
        assert_eq!(initial.sources.len(), 3);
        assert!(initial
            .sources
            .iter()
            .all(|s| s.fields.iter().all(|f| !f.is_set && f.masked.is_none())));
        assert!(!file.exists(), "reading a missing file creates nothing");

        // Save MusicBrainz contact and AcoustID application key.
        let mb_updates = BTreeMap::from([("contact".into(), "  dj@example.test  ".into())]);
        let after_mb = save_source(&file, "musicbrainz", &mb_updates).unwrap();
        let mb = after_mb
            .sources
            .iter()
            .find(|s| s.id == "musicbrainz")
            .unwrap();
        assert!(mb.fields[0].is_set);
        assert_eq!(mb.fields[0].masked.as_deref(), Some("••••••••test"));
        assert_eq!(
            reveal_field(&file, "musicbrainz", "contact")
                .unwrap()
                .as_deref(),
            Some("dj@example.test")
        );

        let aid_updates = BTreeMap::from([("application_key".into(), "app123456789".into())]);
        save_source(&file, "acoustid", &aid_updates).unwrap();
        // Partial update of user_key keeps application_key intact.
        let aid_user = BTreeMap::from([("user_key".into(), "usr987654321".into())]);
        let after_aid = save_source(&file, "acoustid", &aid_user).unwrap();
        let aid = after_aid
            .sources
            .iter()
            .find(|s| s.id == "acoustid")
            .unwrap();
        assert_eq!(aid.fields[0].masked.as_deref(), Some("••••••••6789"));
        assert_eq!(aid.fields[1].masked.as_deref(), Some("••••••••4321"));

        // Env vars reflect all stored values.
        let env = env_vars(&file).unwrap();
        assert_eq!(
            env,
            BTreeMap::from([
                (
                    "WRECKORDBOX_MUSICBRAINZ_CONTACT".into(),
                    "dj@example.test".into()
                ),
                ("WRECKORDBOX_ACOUSTID_KEY".into(), "app123456789".into()),
                (
                    "WRECKORDBOX_ACOUSTID_USER_KEY".into(),
                    "usr987654321".into()
                ),
            ])
        );

        // CLI read is refused until explicitly enabled.
        assert!(matches!(
            cli_env_vars(&file),
            Err(SourcesError::CliReadDisabled)
        ));
        set_allow_cli_read(&file, true).unwrap();
        assert_eq!(cli_env_vars(&file).unwrap(), env);

        // Clear AcoustID leaves MusicBrainz and allow_cli_read intact.
        let after_clear = clear_source(&file, "acoustid").unwrap();
        assert!(after_clear.allow_cli_read);
        let aid_cleared = after_clear
            .sources
            .iter()
            .find(|s| s.id == "acoustid")
            .unwrap();
        assert!(aid_cleared.fields.iter().all(|f| !f.is_set));
        assert_eq!(
            reveal_field(&file, "musicbrainz", "contact")
                .unwrap()
                .as_deref(),
            Some("dj@example.test")
        );
    }

    #[cfg(unix)]
    #[test]
    fn created_folder_is_0700_and_file_is_0600() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let config_dir = dir.path().join("nested").join("wreckordbox");
        let file = config_dir.join(FILE_NAME);
        let updates = BTreeMap::from([("token".into(), "discogs-secret-token-9999".into())]);
        save_source(&file, "discogs", &updates).unwrap();

        let dir_mode = std::fs::metadata(&config_dir).unwrap().permissions().mode() & 0o777;
        let file_mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700, "created config folder must be 0700");
        assert_eq!(file_mode, 0o600, "sources file must be 0600");

        // Re-saving preserves 0600 on the replacement file too.
        set_allow_cli_read(&file, true).unwrap();
        let file_mode_after = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode_after, 0o600);
    }

    #[test]
    fn corrupt_file_is_reported_without_leaking_contents_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE_NAME);
        let secret = "SUPER_SECRET_TOKEN_XYZ_987654";

        // Case 1: invalid JSON containing a secret.
        let bad_json = format!(
            "{{\"version\": 1, \"sources\": {{\"discogs\": {{\"token\": \"{secret}\"}}}} BROKEN"
        );
        std::fs::write(&file, &bad_json).unwrap();
        let err = read_masked(&file).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("left untouched"), "{msg}");
        assert!(
            !msg.contains(secret),
            "error must never leak file contents: {msg}"
        );

        // Saving/clearing/toggling refuses and leaves the corrupt file untouched.
        let updates = BTreeMap::from([("token".into(), "new-token-123456789".into())]);
        assert!(matches!(
            save_source(&file, "discogs", &updates),
            Err(SourcesError::Corrupt { .. })
        ));
        assert!(matches!(
            clear_source(&file, "discogs"),
            Err(SourcesError::Corrupt { .. })
        ));
        assert!(matches!(
            set_allow_cli_read(&file, true),
            Err(SourcesError::Corrupt { .. })
        ));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), bad_json);

        // Case 2: valid JSON with wrong field type (would cause serde to quote value if exposed).
        let wrong_type =
            format!("{{\"version\": 1, \"allow_cli_read\": \"{secret}\", \"sources\": {{}}}}");
        std::fs::write(&file, &wrong_type).unwrap();
        let err2 = read_masked(&file).unwrap_err();
        let msg2 = err2.to_string();
        assert!(
            !msg2.contains(secret),
            "type error must never leak value: {msg2}"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), wrong_type);
    }

    #[test]
    fn masking_hides_short_values_and_keeps_last_four_chars_of_longer_ones() {
        assert_eq!(mask_secret(""), "");
        assert_eq!(mask_secret("a"), "••••••••");
        assert_eq!(mask_secret("12345678"), "••••••••");
        assert_eq!(mask_secret("123456789"), "••••••••6789");
        assert_eq!(mask_secret("discogs_personal_token_abcd"), "••••••••abcd");
        // Multi-byte UTF-8 safe.
        assert_eq!(mask_secret("héllo-wörld-éèêë"), "••••••••éèêë");
    }

    #[test]
    fn secret_string_redacts_debug_and_display() {
        let secret = SecretString("very-secret-value".into());
        assert_eq!(format!("{secret}"), "[REDACTED]");
        assert_eq!(format!("{secret:?}"), "[REDACTED]");
    }

    #[test]
    fn invalid_values_are_rejected_without_echoing_the_secret() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE_NAME);
        let bad = "my-secret\nexport EVIL=1";
        let err = save_source(
            &file,
            "discogs",
            &BTreeMap::from([("token".into(), bad.into())]),
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(!msg.contains("my-secret") && !msg.contains("EVIL"), "{msg}");
        assert!(!file.exists());
    }

    #[test]
    fn path_resolution_honours_overrides_and_isolates_test_mode() {
        let platform = || Some(PathBuf::from("/real/config"));
        assert_eq!(
            resolve_sources_file(
                |k| (k == SOURCES_FILE_ENV).then(|| OsString::from("/custom/my.json")),
                platform
            ),
            Some(PathBuf::from("/custom/my.json"))
        );
        assert_eq!(
            resolve_sources_file(
                |k| (k == CONFIG_DIR_ENV).then(|| OsString::from("/custom/cfg")),
                platform
            ),
            Some(PathBuf::from("/custom/cfg/sources.json"))
        );
        // Under RBXPORT_TEST with no override, never falls back to real config.
        assert_eq!(
            resolve_sources_file(
                |k| (k == TEST_MODE_ENV).then(|| OsString::from("1")),
                platform
            ),
            None
        );
        // Under RBXPORT_TEST with an explicit override, uses the override.
        assert_eq!(
            resolve_sources_file(
                |k| match k {
                    TEST_MODE_ENV => Some(OsString::from("1")),
                    CONFIG_DIR_ENV => Some(OsString::from("/tmp/test-cfg")),
                    _ => None,
                },
                platform
            ),
            Some(PathBuf::from("/tmp/test-cfg/sources.json"))
        );
        // Normal run uses platform config dir.
        assert_eq!(
            resolve_sources_file(|_| None, platform),
            Some(PathBuf::from("/real/config/wreckordbox/sources.json"))
        );
    }

    #[test]
    fn shell_export_lines_quotes_special_characters_safely() {
        let vars = BTreeMap::from([
            (
                "WRECKORDBOX_DISCOGS_TOKEN".into(),
                "a'b$(rm -rf /) `id`".into(),
            ),
            (
                "WRECKORDBOX_MUSICBRAINZ_CONTACT".into(),
                "dj@example.test".into(),
            ),
        ]);
        assert_eq!(
            shell_export_lines(&vars),
            "export WRECKORDBOX_DISCOGS_TOKEN='a'\\''b$(rm -rf /) `id`'\nexport WRECKORDBOX_MUSICBRAINZ_CONTACT='dj@example.test'\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_target_is_refused_and_never_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, "keep me").unwrap();
        let link = dir.path().join(FILE_NAME);
        std::os::unix::fs::symlink(&outside, &link).unwrap();

        assert!(matches!(
            read_masked(&link),
            Err(SourcesError::Corrupt { .. })
        ));
        let updates = BTreeMap::from([("token".into(), "secret-token-12345".into())]);
        assert!(matches!(
            save_source(&link, "discogs", &updates),
            Err(SourcesError::Corrupt { .. })
        ));
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep me");
    }
}
