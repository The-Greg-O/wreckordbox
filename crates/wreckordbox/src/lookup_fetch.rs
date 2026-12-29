//! `wreckordbox lookup fetch`: queries named metadata sources (MusicBrainz,
//! Discogs, AcoustID) from the CLI process only (ADR 0009), returning
//! candidates in the exact shape `lookup check --candidate` accepts. Records
//! nothing.
#![allow(
    clippy::doc_markdown,
    reason = "MusicBrainz and AcoustID are proper names, not code identifiers"
)]

use std::fmt::Write as _;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use wreckordbox_lookup::{
    today_utc, FetchedCandidate, LookupClient, MetadataSource, SourceOutcome, TrackQuery,
};
use wreckordbox_service::lookup_match::Verdict;
use wreckordbox_service::lookups::{
    commands, CandidateChecked, CheckCandidate, DescribeTrack, TrackDescription,
};
use wreckordbox_service::{Client, ServiceError};

use crate::facts::bad;

/// One fetched candidate, optionally paired with its dry-run `lookup check`
/// verdict when `--check` is requested.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FetchedCandidateRow {
    pub source: String,
    pub address: String,
    pub date: String,
    pub candidate: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<CandidateChecked>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_error: Option<String>,
}

/// Summary of the query sent to the metadata sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchQuerySummary {
    pub artist: String,
    pub title: String,
    pub mix_name: String,
    pub duration_seconds: u32,
    pub search: String,
}

/// Complete JSON output of `wreckordbox lookup fetch`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookupFetchReport {
    pub track: String,
    pub query: FetchQuerySummary,
    pub sources: Vec<SourceOutcome>,
    pub candidates: Vec<FetchedCandidateRow>,
}

/// Executes `wreckordbox lookup fetch`.
pub fn run(
    client: &mut Client,
    as_json: bool,
    id: &str,
    source_names: &[String],
    run_check: bool,
    tolerance: Option<f64>,
) -> Result<String, ServiceError> {
    let sources = parse_sources(source_names)?;
    if let Some(tol) = tolerance {
        if !tol.is_finite() || tol < 0.0 {
            return Err(bad(format!(
                "a tolerance is a number of seconds, 0 or more, not {tol}"
            )));
        }
    }

    let described: TrackDescription = client.call(
        commands::LOOKUP_DESCRIBE,
        json!(DescribeTrack { id: id.to_owned() }),
    )?;

    let query = query_from_description(&described);
    let lookup_client =
        LookupClient::from_env().map_err(|e| ServiceError::new(e.code(), e.to_string()))?;
    let date = today_utc();
    let fetched = lookup_client.fetch_metadata(&sources, &query, &date);

    let mut rows = Vec::with_capacity(fetched.candidates.len());
    for item in fetched.candidates {
        let (check, check_error) = if run_check {
            dry_check(client, &described.track, &item, tolerance)
        } else {
            (None, None)
        };
        rows.push(FetchedCandidateRow {
            source: item.source,
            address: item.address,
            date: item.date,
            candidate: item.candidate,
            check,
            check_error,
        });
    }

    let report = LookupFetchReport {
        track: described.track,
        query: FetchQuerySummary {
            artist: described.artist,
            title: described.title,
            mix_name: described.mix_name,
            duration_seconds: described.duration_seconds,
            search: described.search,
        },
        sources: fetched.sources,
        candidates: rows,
    };

    Ok(if as_json {
        json!(report).to_string()
    } else {
        format_text(&report)
    })
}

fn parse_sources(names: &[String]) -> Result<Vec<MetadataSource>, ServiceError> {
    if names.is_empty() {
        return Ok(MetadataSource::ALL.to_vec());
    }
    let mut out = Vec::with_capacity(names.len());
    for raw in names {
        let parsed =
            MetadataSource::parse(raw).map_err(|e| ServiceError::new(e.code(), e.to_string()))?;
        if !out.contains(&parsed) {
            out.push(parsed);
        }
    }
    Ok(out)
}

fn query_from_description(described: &TrackDescription) -> TrackQuery {
    let tags = described.file.tags.as_ref();
    let pick = |primary: &str, fallback: Option<&str>| -> String {
        let trimmed = primary.trim();
        if trimmed.is_empty() {
            fallback.map_or_else(String::new, |s| s.trim().to_owned())
        } else {
            trimmed.to_owned()
        }
    };
    let duration_seconds = if described.duration_seconds > 0 {
        Some(described.duration_seconds)
    } else {
        tags.map(|t| t.duration_seconds).filter(|d| *d > 0)
    };
    let audio_path =
        (!described.file.path.trim().is_empty()).then(|| PathBuf::from(described.file.path.trim()));
    TrackQuery {
        artist: pick(&described.artist, tags.map(|t| t.artist.as_str())),
        title: pick(&described.title, tags.map(|t| t.title.as_str())),
        album: pick(&described.album, tags.map(|t| t.album.as_str())),
        duration_seconds,
        audio_path,
    }
}

fn dry_check(
    client: &mut Client,
    track_id: &str,
    item: &FetchedCandidate,
    tolerance: Option<f64>,
) -> (Option<CandidateChecked>, Option<String>) {
    let args = CheckCandidate {
        id: track_id.to_owned(),
        candidate: item.candidate.clone(),
        address: item.address.clone(),
        date: item.date.clone(),
        tolerance_seconds: tolerance,
        run: None,
        dry_run: true,
        propose_held: false,
        fields: None,
    };
    match client.call::<CandidateChecked>(commands::LOOKUP_CHECK, json!(args)) {
        Ok(checked) => (Some(checked), None),
        Err(err) => (None, Some(err.message)),
    }
}

fn format_text(report: &LookupFetchReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Track {} ({})",
        report.track,
        if report.query.search.is_empty() {
            "(untitled)"
        } else {
            &report.query.search
        }
    );
    for src in &report.sources {
        match src.status.as_str() {
            "ok" => {
                let _ = writeln!(
                    out,
                    "  {}: {} {}",
                    src.source,
                    src.candidates,
                    if src.candidates == 1 {
                        "candidate"
                    } else {
                        "candidates"
                    }
                );
            }
            _ => {
                let _ = writeln!(
                    out,
                    "  {}: {} ({})",
                    src.source,
                    src.status,
                    src.message.as_deref().unwrap_or("")
                );
            }
        }
    }
    if report.candidates.is_empty() {
        let _ = writeln!(out, "No candidates found.");
    } else {
        for (idx, row) in report.candidates.iter().enumerate() {
            let artist = row
                .candidate
                .get("artist")
                .and_then(Value::as_str)
                .unwrap_or("(unknown)");
            let title = row
                .candidate
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("(unknown)");
            let _ = writeln!(
                out,
                "\n{}. [{}] {} - {}",
                idx + 1,
                row.source,
                artist,
                title
            );
            let _ = writeln!(out, "   Address: {} (date {})", row.address, row.date);
            if let Some(label) = row.candidate.get("label").and_then(Value::as_str) {
                let _ = writeln!(out, "   Label:   {label}");
            }
            if let Some(rel) = row.candidate.get("release").and_then(Value::as_str) {
                let _ = writeln!(out, "   Release: {rel}");
            }
            if let Some(date) = row.candidate.get("release_date").and_then(Value::as_str) {
                let _ = writeln!(out, "   Date:    {date}");
            }
            if let Some(checked) = &row.check {
                let verdict = match checked.verdict {
                    Verdict::Accepted => "accepted",
                    Verdict::Held => "held",
                    Verdict::Rejected => "rejected",
                };
                let _ = writeln!(out, "   Check:   {verdict} ({})", checked.reason);
            } else if let Some(err) = &row.check_error {
                let _ = writeln!(out, "   Check:   error ({err})");
            }
        }
    }
    out.trim_end().to_owned()
}
