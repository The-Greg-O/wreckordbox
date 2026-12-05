//! What an agent is told about its own proposals
//! (`wreckordbox_service::fact_warnings`): `facts stale` lists the Facts
//! that can no longer be accepted as they stand, and `facts record` warns
//! when the DJ already rejected the value, with `--dry-run` before
//! anything is recorded.

use std::fmt::Write as _;

use serde_json::{json, Value};
use wreckordbox_service::fact_warnings::{Preview, StaleArgs, StaleList, PREVIEW, STALE};
use wreckordbox_service::facts::SourceArg;
use wreckordbox_service::{Client, ServiceError};

use crate::facts::source_text;

/// `facts stale`.
pub fn stale(
    client: &mut Client,
    as_json: bool,
    source: Option<&SourceArg>,
    tracks: &[String],
) -> Result<String, ServiceError> {
    let listed: StaleList = client.call(
        STALE,
        json!(StaleArgs {
            from: source.cloned(),
            tracks: tracks.to_vec(),
        }),
    )?;
    if as_json {
        return Ok(json!(listed).to_string());
    }
    if listed.stale.is_empty() {
        return Ok(crate::facts::with_kinds_warning(
            "No Fact is stale.".to_owned(),
            listed.kinds_warning.as_deref(),
        ));
    }
    let mut out = format!("{} stale Fact(s):\n", listed.count);
    for fact in &listed.stale {
        let _ = writeln!(
            out,
            "  Fact {}: {} {:?}  {}  {}  stale: {}{}",
            fact.fact,
            fact.track,
            fact.title,
            fact.field,
            fact.source
                .as_ref()
                .map_or_else(|| "-".to_owned(), source_text),
            fact.why,
            if fact.waiting {
                " (waiting in Review; accepting it would be refused)"
            } else {
                ""
            },
        );
        let _ = writeln!(out, "    {}", fact.remedy);
    }
    Ok(crate::facts::with_kinds_warning(
        out.trim_end().to_owned(),
        listed.kinds_warning.as_deref(),
    ))
}

/// `facts record --dry-run`: every check, and the warnings, with nothing
/// recorded.
pub fn preview(client: &mut Client, as_json: bool, args: Value) -> Result<String, ServiceError> {
    let preview: Preview = client.call(PREVIEW, args)?;
    if as_json {
        return Ok(json!(preview).to_string());
    }
    let mut out = format!(
        "Dry run: {} Fact(s) would be recorded; nothing was recorded.",
        preview.would_record
    );
    out.push_str(&warnings_text(&json!(preview.warnings)));
    Ok(out)
}

/// The warnings of a `facts.record` or `facts.preview` answer, one line
/// each after a line break; empty when there are none.
pub fn warnings_text(warnings: &Value) -> String {
    let mut out = String::new();
    for warning in warnings.as_array().into_iter().flatten() {
        let _ = write!(
            out,
            "\nWarning: track {} {} = {}: {}",
            warning["track"].as_str().unwrap_or_default(),
            warning["kind"].as_str().unwrap_or_default(),
            warning["value"],
            warning["message"].as_str().unwrap_or_default(),
        );
    }
    out
}
