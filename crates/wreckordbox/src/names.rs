//! `names check`: every departure from the Name style in the Library, and
//! with `--propose` the certain fixes recorded as Facts for Review.

use std::fmt::Write as _;

use clap::Subcommand;
use serde_json::json;
use wreckordbox_service::facts::SourceArg;
use wreckordbox_service::name_style::Finding;
use wreckordbox_service::names::{commands, CheckNames, NamesChecked, NamesProposed, ProposeNames};
use wreckordbox_service::{Client, ServiceError};

use crate::facts::parse_source;

#[derive(Subcommand)]
pub enum NamesCommands {
    /// Find every departure from the Name style: a name written two ways,
    /// artists joined otherwise than by a comma and a space, stray spaces,
    /// a mix name not capitalised, a country suffix, the same artists in
    /// another order, labels that may be one. Writes nothing.
    ///
    /// With track identifiers it answers only what concerns those tracks,
    /// still checked against the whole Library. With `--propose` each
    /// certain fix is recorded as a `title` or `artist` Fact (a `label`
    /// Fact where that kind is declared), which waits in Review for the
    /// DJ: the Library is not changed, and Library Protection does not
    /// refuse it. Proposing again proposes nothing that already waits or
    /// that the DJ rejected.
    Check {
        /// Only what concerns these tracks. Without any: the whole Library.
        #[arg(value_name = "TRACK_ID")]
        ids: Vec<String>,
        /// Record the certain fixes as Facts, to wait in Review.
        #[arg(long)]
        propose: bool,
        /// With `--propose`: say what would be recorded and record nothing.
        #[arg(long, requires = "propose")]
        dry_run: bool,
        /// With `--propose`: the open Run to record in, from `runs start`.
        /// Without it the command is a Run of its own.
        #[arg(long, value_name = "RUN_ID", requires = "propose")]
        run: Option<i64>,
        /// With `--propose`: who proposes (`agent:NAME`, `tool:NAME`).
        /// Without it: the Run's source, or `tool:names`.
        #[arg(long, value_name = "SOURCE", value_parser = parse_source, requires = "propose")]
        source: Option<SourceArg>,
        /// With `--propose`: what the Run made for it is called.
        #[arg(
            long,
            value_name = "TEXT",
            requires = "propose",
            conflicts_with = "run"
        )]
        description: Option<String>,
        /// The most findings to answer (100 without it, at most 500).
        #[arg(long, value_name = "FINDINGS", conflicts_with = "propose")]
        limit: Option<usize>,
        /// How many findings to pass over first.
        #[arg(long, value_name = "FINDINGS", conflicts_with = "propose")]
        offset: Option<usize>,
    },
}

impl NamesCommands {
    /// Whether the command only reads.
    pub fn reads_only(&self) -> bool {
        match self {
            Self::Check { propose, .. } => !propose,
        }
    }
}

/// Runs one `names` command and answers what to print.
pub fn run(
    client: &mut Client,
    as_json: bool,
    command: &NamesCommands,
) -> Result<String, ServiceError> {
    let NamesCommands::Check {
        ids,
        propose,
        dry_run,
        run,
        source,
        description,
        limit,
        offset,
    } = command;
    if *propose {
        let proposed: NamesProposed = client.call(
            commands::NAMES_PROPOSE,
            json!(ProposeNames {
                ids: ids.clone(),
                run: *run,
                source: source.clone(),
                description: description.clone(),
                dry_run: *dry_run,
            }),
        )?;
        if as_json {
            return Ok(json!(proposed).to_string());
        }
        return Ok(proposed_text(&proposed));
    }
    let checked: NamesChecked = client.call(
        commands::NAMES_CHECK,
        json!(CheckNames {
            ids: ids.clone(),
            limit: *limit,
            offset: *offset,
        }),
    )?;
    if as_json {
        return Ok(json!(checked).to_string());
    }
    Ok(checked_text(&checked))
}

fn tracks_text(tracks: &[String], total: usize) -> String {
    let mut text = tracks.join(", ");
    if total > tracks.len() {
        let _ = write!(text, " and {} more", total - tracks.len());
    }
    text
}

fn finding_text(text: &mut String, finding: &Finding) {
    let _ = write!(
        text,
        "{} [{}] track{} {}",
        finding.code.name(),
        finding.field.name(),
        if finding.tracks_total == 1 { "" } else { "s" },
        tracks_text(&finding.tracks, finding.tracks_total)
    );
    if let Some(value) = &finding.value {
        let _ = write!(text, ": {value:?}");
    }
    match &finding.proposed {
        Some(proposed) => {
            let _ = writeln!(text, " -> {proposed:?}");
        }
        None => {
            let _ = writeln!(text, " (reported, nothing proposed)");
        }
    }
    let _ = writeln!(text, "  {}", finding.why);
}

fn checked_text(checked: &NamesChecked) -> String {
    let mut text = String::new();
    if checked.total == 0 {
        let _ = write!(
            text,
            "No departure from the Name style ({} tracks in the Library).",
            checked.library_tracks
        );
        return text;
    }
    let counts: Vec<String> = checked
        .counts
        .iter()
        .filter(|(_, count)| **count > 0)
        .map(|(code, count)| format!("{code} {count}"))
        .collect();
    let _ = writeln!(
        text,
        "{} {} ({}), checked against {} tracks.",
        checked.total,
        if checked.total == 1 {
            "finding"
        } else {
            "findings"
        },
        counts.join(", "),
        checked.library_tracks
    );
    for finding in &checked.findings {
        finding_text(&mut text, finding);
    }
    if let Some(next) = checked.next_offset {
        let _ = writeln!(text, "More findings: --offset {next}");
    }
    let _ = write!(
        text,
        "{} {} can be proposed for Review: `names check --propose`.",
        checked.proposals_total,
        if checked.proposals_total == 1 {
            "fix"
        } else {
            "fixes"
        }
    );
    text
}

fn proposed_text(proposed: &NamesProposed) -> String {
    let mut text = String::new();
    let count = proposed.proposed.len();
    let fixes = if count == 1 { "fix" } else { "fixes" };
    match (&proposed.run, proposed.dry_run) {
        (_, true) => {
            let _ = writeln!(
                text,
                "Dry run: {count} {fixes} would be proposed; nothing was recorded."
            );
        }
        (Some(run), false) => {
            let _ = writeln!(
                text,
                "Proposed {count} {fixes} in Run {}; they wait in Review (`review waiting`). The Library is unchanged.",
                run.id.0
            );
        }
        (None, false) => {
            let _ = writeln!(text, "Nothing new to propose; nothing was recorded.");
        }
    }
    for one in &proposed.proposed {
        let _ = writeln!(
            text,
            "track {} {}: {:?} -> {:?}{}",
            one.track,
            one.field.name(),
            one.value,
            one.proposed,
            one.fact
                .map_or_else(String::new, |fact| format!(" (Fact {fact})"))
        );
        let _ = writeln!(text, "  {}", one.reason);
    }
    for one in &proposed.skipped {
        let _ = writeln!(
            text,
            "not proposed, {}: track {} {} -> {:?}",
            one.because,
            one.track,
            one.field.name(),
            one.proposed
        );
    }
    if proposed.remaining > 0 {
        let _ = writeln!(
            text,
            "{} more left for the next `names check --propose`.",
            proposed.remaining
        );
    }
    if let Some(note) = &proposed.note {
        let _ = writeln!(text, "{note}.");
    }
    text.trim_end().to_owned()
}
