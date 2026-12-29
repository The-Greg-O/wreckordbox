//! `wreckordbox sources list` and `wreckordbox sources env`.
//!
//! Answered directly from the per-user Sources file (`wreckordbox-sources`),
//! without starting a Library service or opening a Library. Keeps secrets out
//! of the Library service process and preserves ADR 0005.

use std::fmt::Write as _;

use clap::Subcommand;
use serde_json::json;
use wreckordbox_service::ServiceError;
use wreckordbox_sources::SourcesError;

#[derive(Subcommand)]
pub enum SourcesCommands {
    /// List the lookup sources and whether each field is set (never prints values).
    List,
    /// Print `export NAME='value'` lines for each stored lookup key.
    ///
    /// Refused unless the DJ turned on "Let command-line tools read these keys"
    /// in Preferences › Sources.
    Env,
}

fn map_error(err: &SourcesError) -> ServiceError {
    let code = match err {
        SourcesError::CliReadDisabled => "sources_cli_disabled",
        SourcesError::Corrupt { .. } => "sources_corrupt",
        SourcesError::NoConfigDir => "sources_unavailable",
        SourcesError::Io { .. } => "sources_io_error",
        SourcesError::UnknownSource(_)
        | SourcesError::UnknownField { .. }
        | SourcesError::InvalidValue { .. } => "bad_request",
    };
    ServiceError::new(code, err.to_string())
}

pub fn run(command: &SourcesCommands, as_json: bool) -> Result<String, ServiceError> {
    let path = wreckordbox_sources::sources_file().ok_or_else(|| {
        ServiceError::new(
            "sources_unavailable",
            "Could not locate wreckordbox's configuration folder.",
        )
    })?;
    match command {
        SourcesCommands::List => {
            let store = wreckordbox_sources::read_masked(&path).map_err(|e| map_error(&e))?;
            if as_json {
                let sources: Vec<_> = store
                    .sources
                    .iter()
                    .map(|source| {
                        let fields: Vec<_> = source
                            .fields
                            .iter()
                            .map(|field| {
                                json!({
                                    "id": field.id,
                                    "label": field.label,
                                    "env": field.env_var,
                                    "optional": field.optional,
                                    "set": field.is_set,
                                })
                            })
                            .collect();
                        json!({
                            "id": source.id,
                            "name": source.name,
                            "fields": fields,
                        })
                    })
                    .collect();
                return Ok(json!({
                    "allow_cli_read": store.allow_cli_read,
                    "sources": sources,
                })
                .to_string());
            }
            let mut out = String::new();
            for source in &store.sources {
                let _ = writeln!(out, "{}", source.name);
                for field in &source.fields {
                    let state = if field.is_set { "set" } else { "not set" };
                    let _ = writeln!(out, "  {} ({}): {}", field.label, field.env_var, state);
                }
            }
            let cli_state = if store.allow_cli_read { "on" } else { "off" };
            let _ = write!(out, "Command-line access (`sources env`): {cli_state}");
            Ok(out)
        }
        SourcesCommands::Env => {
            let vars = wreckordbox_sources::cli_env_vars(&path).map_err(|e| map_error(&e))?;
            if as_json {
                return Ok(json!({ "env": vars }).to_string());
            }
            Ok(wreckordbox_sources::shell_export_lines(&vars)
                .trim_end_matches('\n')
                .to_owned())
        }
    }
}
