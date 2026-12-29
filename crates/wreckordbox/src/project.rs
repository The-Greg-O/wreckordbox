//! `wreckordbox project`: Projection of Energy and Prep colour (wbx-26).
use std::fmt::Write as _;

use clap::Args;
use serde_json::{json, Value};
use wreckordbox_service::projection::{commands, Report, Wanted};
use wreckordbox_service::{Client, ServiceError};

use crate::facts::source_text;

/// What `wreckordbox project` takes.
#[derive(Args, Debug, Clone)]
pub struct ProjectArgs {
    /// List every track and field that would change, with before and
    /// after, and what would be held or kept. Writes nothing.
    #[arg(long, conflicts_with = "expect")]
    dry_run: bool,
    /// The plan a dry run printed: apply only if exactly those changes
    /// would be made, else refuse and write nothing.
    #[arg(long, value_name = "PLAN")]
    expect: Option<String>,
    /// Only this track; repeat for more. Every track with Facts when left
    /// out.
    #[arg(long = "track", value_name = "TRACK_ID")]
    tracks: Vec<String>,
    /// Project the Tag schema's deck view to the native tags instead
    /// (wbx-29): each track's tags from the standing Facts of the
    /// dimensions on the deck, under the policy's `[mytags]` section.
    #[arg(long)]
    mytags: bool,
}

impl ProjectArgs {
    pub fn dry_run(&self) -> bool {
        self.dry_run
    }
}

pub fn run(client: &mut Client, as_json: bool, args: &ProjectArgs) -> Result<String, ServiceError> {
    if args.mytags {
        return crate::project_mytags::run(
            client,
            as_json,
            args.dry_run,
            &Wanted {
                tracks: args.tracks.clone(),
                expect: args.expect.clone(),
                policy_hash: None,
            },
        );
    }
    let command = if args.dry_run {
        commands::PROJECTION_PLAN
    } else {
        commands::PROJECTION_APPLY
    };
    let report: Report = client.call(
        command,
        json!(Wanted {
            tracks: args.tracks.clone(),
            expect: args.expect.clone(),
            policy_hash: None,
        }),
    )?;
    if as_json {
        return Ok(json!(report).to_string());
    }
    Ok(text(&report))
}

pub(crate) fn shown(value: &Value) -> String {
    match value {
        Value::Null => "none".to_owned(),
        Value::Object(object) => match (object.get("label"), object.get("colour")) {
            (Some(label), Some(name)) if label == name => name.as_str().unwrap_or("").to_owned(),
            (Some(label), Some(name)) => format!(
                "{} ({})",
                label.as_str().unwrap_or(""),
                name.as_str().unwrap_or("")
            ),
            (Some(label), None) => {
                let text = label.as_str().unwrap_or("");
                if text.is_empty() {
                    "none".to_owned()
                } else if let Some(dim) = object.get("dimension_label").and_then(Value::as_str) {
                    format!("{dim}: {text}")
                } else {
                    text.to_owned()
                }
            }
            _ => {
                if let (Some(ms), Some(beat), Some(bar)) = (
                    object.get("time_ms").and_then(Value::as_u64),
                    object.get("grid_beat").and_then(Value::as_u64),
                    object.get("grid_bar").and_then(Value::as_u64),
                ) {
                    format!("beat {beat} of bar {bar} at {}", format_ms(ms))
                } else if let (Some(ms), Some(shift)) = (
                    object.get("time_ms").and_then(Value::as_u64),
                    object.get("shift_beats").and_then(Value::as_u64),
                ) {
                    let cue = if object.get("adds_memory_cue").and_then(Value::as_bool) == Some(false) {
                        ""
                    } else {
                        " + memory cue"
                    };
                    format!(
                        "bar 1{cue} at {} (shift {shift} {})",
                        format_ms(ms),
                        if shift == 1 { "beat" } else { "beats" }
                    )
                } else {
                    value.to_string()
                }
            }
        },
        other => other.to_string(),
    }
}

fn format_ms(ms: u64) -> String {
    let mins = ms / 60_000;
    #[allow(clippy::cast_precision_loss, reason = "rem_ms is under 60_000")]
    let secs = (ms % 60_000) as f64 / 1000.0;
    format!("{mins}:{secs:05.2}")
}

fn text(report: &Report) -> String {
    let field = |f| {
        serde_json::to_value(f)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    };
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} {} {} (plan {}).",
        if report.dry_run {
            "Would change"
        } else {
            "Changed"
        },
        report.changes.len(),
        if report.changes.len() == 1 {
            "field"
        } else {
            "fields"
        },
        report.plan
    );
    for c in &report.changes {
        let _ = writeln!(
            out,
            "  {} {:?} {}: {} -> {} (Fact {}, {}, confidence {})",
            c.track,
            c.title,
            field(c.field),
            shown(&c.before),
            shown(&c.after),
            c.fact,
            source_text(&c.source),
            c.confidence
        );
    }
    if !report.held.is_empty() {
        let _ = writeln!(out, "Held for review: {}.", report.held.len());
        for h in &report.held {
            let _ = writeln!(
                out,
                "  {} {:?} {}: {} -> {} ({}; Fact {}, {}, confidence {})",
                h.track,
                h.title,
                field(h.field),
                shown(&h.before),
                shown(&h.after),
                h.reason,
                h.fact,
                source_text(&h.source),
                h.confidence
            );
        }
    }
    if !report.kept.is_empty() {
        let _ = writeln!(out, "The DJ's values kept: {}.", report.kept.len());
        for k in &report.kept {
            let _ = writeln!(
                out,
                "  {} {:?} {}: kept {}; Fact {} ({}) says {}",
                k.track,
                k.title,
                field(k.field),
                shown(&k.value),
                k.fact,
                source_text(&k.source),
                shown(&k.fact_value)
            );
        }
    }
    for (name, list) in [
        ("Not usable", &report.invalid),
        ("Stale, never projected", &report.stale),
    ] {
        if !list.is_empty() {
            let _ = writeln!(out, "{name}: {}.", list.len());
            for u in list {
                let _ = writeln!(
                    out,
                    "  {} {:?} {}: Fact {}: {}",
                    u.track,
                    u.title,
                    field(u.field),
                    u.fact,
                    u.why
                );
            }
        }
    }
    let _ = writeln!(out, "Already in the Library: {}.", report.unchanged);
    if report.library_protected {
        let _ = writeln!(out, "Library Protection is on: applying would be refused.");
    }
    let _ = write!(
        out,
        "Policy: {} (hash {})",
        report.policy_file.display(),
        report.policy_hash
    );
    out
}
