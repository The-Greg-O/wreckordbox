//! CLI subcommands for bulk Intensity reads: `intensity list` and
//! `intensity calibration`.

use std::fmt::Write as _;

use clap::Args;
use serde_json::json;
use wreckordbox_service::intensity_reads::{
    commands, Calibration, CalibrationArgs as ServiceCalibrationArgs, IntensityList,
    ListArgs as ServiceListArgs,
};
use wreckordbox_service::{Client, ServiceError};

#[derive(Args)]
pub struct ListArgs {
    /// Only tracks that have an Energy rating (1 to 5).
    #[arg(long)]
    rated: bool,
    /// Only these track IDs (repeat or pass several).
    #[arg(long = "track", value_name = "ID", num_args = 1..)]
    tracks: Vec<String>,
    /// Maximum number of rows to print.
    #[arg(long, value_name = "N")]
    limit: Option<usize>,
}

#[derive(Args)]
pub struct CalibrationArgs {
    /// Method version to calibrate over (defaults to the current build's
    /// version). Never mixes versions.
    #[arg(long, value_name = "VERSION")]
    method_version: Option<u32>,
}

pub fn list(client: &mut Client, as_json: bool, args: &ListArgs) -> Result<String, ServiceError> {
    let found: IntensityList = client.call(
        commands::INTENSITY_LIST,
        json!(ServiceListArgs {
            rated: args.rated,
            tracks: args.tracks.clone(),
            limit: args.limit,
        }),
    )?;
    if as_json {
        return Ok(json!(found).to_string());
    }
    Ok(list_text(&found))
}

pub fn calibration(
    client: &mut Client,
    as_json: bool,
    args: &CalibrationArgs,
) -> Result<String, ServiceError> {
    let found: Calibration = client.call(
        commands::INTENSITY_CALIBRATION,
        json!(ServiceCalibrationArgs {
            method_version: args.method_version,
        }),
    )?;
    if as_json {
        return Ok(json!(found).to_string());
    }
    Ok(calibration_text(&found))
}

fn list_text(found: &IntensityList) -> String {
    if found.tracks.is_empty() {
        return if found.unmeasured > 0 {
            format!(
                "No stored Intensity ({} matching {} unmeasured).",
                found.unmeasured,
                if found.unmeasured == 1 {
                    "track"
                } else {
                    "tracks"
                }
            )
        } else {
            "No tracks.".to_owned()
        };
    }
    let mut rows = vec![[
        "ID".to_owned(),
        "TITLE".to_owned(),
        "ENERGY".to_owned(),
        "INTENSITY".to_owned(),
        "VERSION".to_owned(),
    ]];
    rows.extend(found.tracks.iter().map(|t| {
        [
            t.id.clone(),
            if t.title.is_empty() {
                "-".to_owned()
            } else {
                t.title.clone()
            },
            t.energy.map_or_else(|| "-".to_owned(), |e| e.to_string()),
            t.intensity
                .map_or_else(|| "-".to_owned(), |v| format!("{v:.3}")),
            t.method_version
                .map_or_else(|| "-".to_owned(), |v| format!("v{v}")),
        ]
    }));
    let mut text = table(&rows);
    if found.waiting_remeasure > 0 {
        let _ = write!(
            text,
            "\n{} of {} {} waiting to be measured again: {} Intensity is of an older method version than version {}, on another scale (see VERSION). `wreckordbox intensity measure` on a selection measures them again.",
            found.waiting_remeasure,
            found.total,
            if found.waiting_remeasure == 1 { "is" } else { "are" },
            if found.waiting_remeasure == 1 { "its" } else { "their" },
            found.method_version
        );
    }
    if found.tracks.len() < found.total {
        let _ = write!(
            text,
            "\nShowing {} of {} tracks; raise --limit to see more.",
            found.tracks.len(),
            found.total
        );
    }
    text
}

fn calibration_text(found: &Calibration) -> String {
    let mut out = format!(
        "Intensity calibration (method v{}, {} rated {}):\n",
        found.method_version,
        found.total,
        if found.total == 1 { "track" } else { "tracks" }
    );
    let mut rows = vec![[
        "ENERGY".to_owned(),
        "COUNT".to_owned(),
        "Q1".to_owned(),
        "MEDIAN".to_owned(),
        "Q3".to_owned(),
    ]];
    let opt = |v: Option<f64>| v.map_or_else(|| "-".to_owned(), |n| format!("{n:.3}"));
    for level in &found.levels {
        rows.push([
            level.energy.to_string(),
            level.count.to_string(),
            opt(level.q1),
            opt(level.median),
            opt(level.q3),
        ]);
    }
    out.push_str(&table(&rows));
    if found.skipped_other_versions > 0 {
        let versions: Vec<String> = found
            .other_versions
            .iter()
            .map(|v| format!("v{v}"))
            .collect();
        let _ = write!(
            out,
            "\nSkipped {} rated {} measured with other method versions ({}), never mixed with this one; `wreckordbox intensity measure` measures them again, or pass --method-version to inspect them.",
            found.skipped_other_versions,
            if found.skipped_other_versions == 1 {
                "track"
            } else {
                "tracks"
            },
            versions.join(", ")
        );
    }
    out
}

fn table<const N: usize>(rows: &[[String; N]]) -> String {
    let widths: [usize; N] = std::array::from_fn(|column| {
        rows.iter()
            .map(|row| row[column].chars().count())
            .max()
            .unwrap_or(0)
    });
    rows.iter()
        .map(|row| {
            let line: Vec<String> = row
                .iter()
                .zip(widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect();
            line.join("  ").trim_end().to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
