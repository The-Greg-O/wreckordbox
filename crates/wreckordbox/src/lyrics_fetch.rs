//! `wreckordbox lyrics fetch`: fetches lyrics from LRCLIB in the CLI process
//! (ADR 0009), verifies artist, title and duration by the same comparison
//! `lookup check` uses, and records matched results through `lyrics.set` in a
//! Run.
//!
//! Output (both text and `--json`) NEVER contains any lyric text.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use wreckordbox_lookup::lrclib::{select_best, LrclibEntry, LrclibQuery, LrclibSelection};
use wreckordbox_lookup::{today_utc, LookupClient, LookupError, SyncedLine};
use wreckordbox_service::facts::{Run, SourceArg, SourceKind};
use wreckordbox_service::lookup_match::{self, Side, Verdict, DEFAULT_TOLERANCE_SECONDS};
use wreckordbox_service::lookups::{commands as lookup_commands, DescribeTrack, TrackDescription};
use wreckordbox_service::lyrics::{
    commands as lyrics_commands, LyricsRecorded, TrackLyrics, FILE_TAGS,
};
use wreckordbox_service::{Client, ServiceError};

use crate::facts::bad;
use crate::lyrics::Who;

/// Per-track outcome of `wreckordbox lyrics fetch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FetchStatus {
    Found,
    Instrumental,
    NotFound,
    Ambiguous,
    Skipped,
    Failed,
}

/// Metadata-only report for one track. Never holds lyric text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchedLyricsTrack {
    pub track: String,
    pub artist: String,
    pub title: String,
    pub status: FetchStatus,
    pub synced: bool,
    pub line_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Complete JSON output of `wreckordbox lyrics fetch`. Never holds lyric text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricsFetchReport {
    pub dry_run: bool,
    pub run: Option<Run>,
    pub found: usize,
    pub instrumental: usize,
    pub not_found: usize,
    pub ambiguous: usize,
    pub skipped: usize,
    pub failed: usize,
    pub tracks: Vec<FetchedLyricsTrack>,
    /// The tracks nothing was fetched or recorded for, and why: not in the
    /// Library, or the batch stopped before them. Ask for these again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_reached: Vec<NotReached>,
    /// Why the batch stopped before its end, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
}

/// A track of the batch that was not reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotReached {
    pub track: String,
    pub reason: String,
}

enum PendingRecord {
    Lyrics {
        track_idx: usize,
        track_id: String,
        address: String,
        date: String,
        synced: bool,
        lines: Vec<SyncedLine>,
        plain_text: String,
        language: Option<String>,
    },
    Instrumental {
        track_idx: usize,
        track_id: String,
        address: String,
        date: String,
    },
}

/// Executes `wreckordbox lyrics fetch`.
#[allow(clippy::too_many_lines)]
pub fn run(
    client: &mut Client,
    as_json: bool,
    ids: &[String],
    dry_run: bool,
    replace: bool,
    tolerance: Option<f64>,
    who: &Who,
) -> Result<String, ServiceError> {
    let tolerance = tolerance.unwrap_or(DEFAULT_TOLERANCE_SECONDS);
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err(bad(format!(
            "a tolerance is a number of seconds, 0 or more, not {tolerance}"
        )));
    }
    if ids.is_empty() {
        return Err(bad("give at least one track identifier".to_owned()));
    }

    // Validate caller before doing any network work, matching `lyrics import-embedded`.
    if !dry_run {
        validate_caller(client, who)?;
    }

    // Deduplicate track IDs in order and load descriptions + existing lyrics.
    let mut unique_ids: Vec<String> = Vec::with_capacity(ids.len());
    for id in ids {
        if !unique_ids.contains(id) {
            unique_ids.push(id.clone());
        }
    }

    let mut targets: Vec<(TrackDescription, TrackLyrics)> = Vec::with_capacity(unique_ids.len());
    // A batch says what became of every track: one that is not in the
    // Library, or that the service was lost before, is named as not
    // reached instead of failing the whole batch with nothing said.
    let mut not_reached: Vec<NotReached> = Vec::new();
    let mut stopped: Option<String> = None;
    for (at, id) in unique_ids.iter().enumerate() {
        let read = client
            .call::<TrackDescription>(
                lookup_commands::LOOKUP_DESCRIBE,
                json!(DescribeTrack { id: id.clone() }),
            )
            .and_then(|described| {
                let existing: TrackLyrics =
                    client.call(lyrics_commands::LYRICS_SHOW, json!({ "id": id }))?;
                Ok((described, existing))
            });
        match read {
            Ok(target) => targets.push(target),
            Err(error) if wreckordbox_service::retry::lost(&error) => {
                for id in &unique_ids[at..] {
                    not_reached.push(NotReached {
                        track: id.clone(),
                        reason: "the Library service was lost before this track was read"
                            .to_owned(),
                    });
                }
                stopped = Some(error.message);
                break;
            }
            Err(error) if error.code == wreckordbox_service::codes::TRACK_NOT_FOUND => {
                not_reached.push(NotReached {
                    track: id.clone(),
                    reason: error.message,
                });
            }
            Err(error) => return Err(error),
        }
    }

    let lookup_client =
        LookupClient::from_env().map_err(|e| ServiceError::new(e.code(), e.to_string()))?;
    let date = today_utc();

    let mut rows: Vec<FetchedLyricsTrack> = Vec::with_capacity(targets.len());
    let mut pending: Vec<PendingRecord> = Vec::new();

    for (described, existing) in &targets {
        if !replace {
            if let Some(reason) = protected_existing_reason(existing) {
                rows.push(FetchedLyricsTrack {
                    track: described.track.clone(),
                    artist: described.artist.clone(),
                    title: described.title.clone(),
                    status: FetchStatus::Skipped,
                    synced: false,
                    line_count: 0,
                    language: None,
                    address: None,
                    date: None,
                    fact: None,
                    reason: Some(reason.to_owned()),
                });
                continue;
            }
        }

        let query = lrclib_query_for(described);
        match lookup_client.fetch_lrclib(&query) {
            Err(LookupError::NotFound { .. }) => {
                rows.push(FetchedLyricsTrack {
                    track: described.track.clone(),
                    artist: described.artist.clone(),
                    title: described.title.clone(),
                    status: FetchStatus::NotFound,
                    synced: false,
                    line_count: 0,
                    language: None,
                    address: None,
                    date: None,
                    fact: None,
                    reason: None,
                });
            }
            Err(err) => {
                rows.push(FetchedLyricsTrack {
                    track: described.track.clone(),
                    artist: described.artist.clone(),
                    title: described.title.clone(),
                    status: FetchStatus::Failed,
                    synced: false,
                    line_count: 0,
                    language: None,
                    address: None,
                    date: None,
                    fact: None,
                    reason: Some(err.to_string()),
                });
            }
            Ok((base_url, entries)) => {
                let track_side = track_side_for(described);
                let selection = select_best(
                    &base_url,
                    &entries,
                    track_side.duration_seconds,
                    |entry| artist_and_title_match(&track_side, entry, tolerance),
                    |entry| {
                        duration_matches(track_side.duration_seconds, entry.duration, tolerance)
                    },
                );
                let track_idx = rows.len();
                match selection {
                    LrclibSelection::Found {
                        address,
                        synced,
                        lines,
                        plain_text,
                        line_count,
                        language,
                    } => {
                        rows.push(FetchedLyricsTrack {
                            track: described.track.clone(),
                            artist: described.artist.clone(),
                            title: described.title.clone(),
                            status: FetchStatus::Found,
                            synced,
                            line_count,
                            language: language.clone(),
                            address: Some(address.clone()),
                            date: Some(date.clone()),
                            fact: None,
                            reason: None,
                        });
                        pending.push(PendingRecord::Lyrics {
                            track_idx,
                            track_id: described.track.clone(),
                            address,
                            date: date.clone(),
                            synced,
                            lines,
                            plain_text,
                            language,
                        });
                    }
                    LrclibSelection::Instrumental { address } => {
                        rows.push(FetchedLyricsTrack {
                            track: described.track.clone(),
                            artist: described.artist.clone(),
                            title: described.title.clone(),
                            status: FetchStatus::Instrumental,
                            synced: false,
                            line_count: 0,
                            language: None,
                            address: Some(address.clone()),
                            date: Some(date.clone()),
                            fact: None,
                            reason: None,
                        });
                        pending.push(PendingRecord::Instrumental {
                            track_idx,
                            track_id: described.track.clone(),
                            address,
                            date: date.clone(),
                        });
                    }
                    LrclibSelection::NotFound => {
                        rows.push(FetchedLyricsTrack {
                            track: described.track.clone(),
                            artist: described.artist.clone(),
                            title: described.title.clone(),
                            status: FetchStatus::NotFound,
                            synced: false,
                            line_count: 0,
                            language: None,
                            address: None,
                            date: None,
                            fact: None,
                            reason: None,
                        });
                    }
                    LrclibSelection::Ambiguous { reason } => {
                        rows.push(FetchedLyricsTrack {
                            track: described.track.clone(),
                            artist: described.artist.clone(),
                            title: described.title.clone(),
                            status: FetchStatus::Ambiguous,
                            synced: false,
                            line_count: 0,
                            language: None,
                            address: None,
                            date: None,
                            fact: None,
                            reason: Some(reason),
                        });
                    }
                }
            }
        }
    }

    let mut run_record: Option<Run> = None;
    if !dry_run && !pending.is_empty() {
        let (run_id, created_run) = if let Some(id) = who.run {
            (id, false)
        } else {
            let source = who.source.as_ref().ok_or_else(|| {
                ServiceError::new(
                    wreckordbox_service::facts::codes::INVALID_SOURCE,
                    "say who is recording: a source (dj, agent, tool or web, with a name), or a Run to record in",
                )
            })?;
            let description = who.description.clone().unwrap_or_else(|| {
                format!(
                    "Fetch lyrics from LRCLIB for {} {}",
                    pending.len(),
                    if pending.len() == 1 {
                        "track"
                    } else {
                        "tracks"
                    }
                )
            });
            let started: Run = client.call(
                "runs.start",
                json!({
                    "source": source,
                    "description": description,
                }),
            )?;
            (started.id.0, true)
        };

        let mut recorded_count = 0usize;
        let mut left = pending.into_iter();
        while let Some(item) = left.next() {
            let (track_idx, set_args) = build_set_args(item, run_id, who.source.as_ref());
            match client
                .call::<LyricsRecorded>(lyrics_commands::LYRICS_SET, Value::Object(set_args))
            {
                Ok(recorded) => {
                    rows[track_idx].fact = Some(recorded.fact.id);
                    run_record = Some(recorded.run);
                    recorded_count += 1;
                }
                Err(error) => {
                    // What was recorded stays; this track and those after
                    // it are named as found and not recorded.
                    let mut unrecorded = vec![track_idx];
                    unrecorded.extend(
                        left.by_ref()
                            .map(|item| build_set_args(item, run_id, who.source.as_ref()).0),
                    );
                    for at in unrecorded {
                        not_reached.push(NotReached {
                            track: rows[at].track.clone(),
                            reason: "found, and not recorded: recording stopped before this track"
                                .to_owned(),
                        });
                    }
                    stopped = Some(error.to_string());
                    break;
                }
            }
        }

        if created_run {
            let outcome = format!(
                "Recorded lyrics for {recorded_count} {}",
                if recorded_count == 1 {
                    "track"
                } else {
                    "tracks"
                }
            );
            match client.call::<Run>("runs.finish", json!({ "id": run_id, "outcome": outcome })) {
                Ok(finished) => run_record = Some(finished),
                // A batch that stopped part-way still reports; its Run is
                // left for `runs finish`.
                Err(_) if stopped.is_some() => {}
                Err(error) => return Err(error),
            }
        }
    }

    let count = |st: FetchStatus| rows.iter().filter(|r| r.status == st).count();
    let report = LyricsFetchReport {
        dry_run,
        run: run_record,
        found: count(FetchStatus::Found),
        instrumental: count(FetchStatus::Instrumental),
        not_found: count(FetchStatus::NotFound),
        ambiguous: count(FetchStatus::Ambiguous),
        skipped: count(FetchStatus::Skipped),
        failed: count(FetchStatus::Failed),
        tracks: rows,
        not_reached,
        stopped,
    };

    Ok(if as_json {
        json!(report).to_string()
    } else {
        format_text(&report)
    })
}

fn validate_caller(client: &mut Client, who: &Who) -> Result<(), ServiceError> {
    if let Some(run_id) = who.run {
        let shown: Value = client.call("runs.show", json!({ "id": run_id, "limit": 1 }))?;
        if !shown["run"]["finished_at"].is_null() {
            return Err(ServiceError::new(
                wreckordbox_service::facts::codes::RUN_FINISHED,
                format!("Run {run_id} is already finished"),
            ));
        }
        return Ok(());
    }
    if who.source.is_none() {
        return Err(ServiceError::new(
            wreckordbox_service::facts::codes::INVALID_SOURCE,
            "say who is recording: a source (dj, agent, tool or web, with a name), or a Run to record in",
        ));
    }
    Ok(())
}

/// Returns a plain reason when an existing lyrics record must not be
/// overwritten without `--replace`.
fn protected_existing_reason(existing: &TrackLyrics) -> Option<&'static str> {
    if existing
        .records
        .iter()
        .any(|f| f.source.kind == SourceKind::Dj)
    {
        return Some("already has DJ-supplied lyrics; pass --replace to fetch anyway");
    }
    if existing.records.iter().any(|f| {
        f.value.get("origin").and_then(Value::as_str) == Some("embedded")
            || (f.source.kind == SourceKind::Tool && f.source.name == FILE_TAGS)
    }) {
        return Some("already has embedded lyrics; pass --replace to fetch anyway");
    }
    None
}

fn lrclib_query_for(described: &TrackDescription) -> LrclibQuery {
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
        Some(f64::from(described.duration_seconds))
    } else {
        tags.map(|t| t.duration_seconds)
            .filter(|d| *d > 0)
            .map(f64::from)
    };
    LrclibQuery {
        artist: pick(&described.artist, tags.map(|t| t.artist.as_str())),
        title: pick(&described.title, tags.map(|t| t.title.as_str())),
        album: pick(&described.album, tags.map(|t| t.album.as_str())),
        duration_seconds,
    }
}

fn track_side_for(described: &TrackDescription) -> Side {
    let tags = described.file.tags.as_ref();
    let duration_seconds = if described.duration_seconds > 0 {
        Some(f64::from(described.duration_seconds))
    } else {
        tags.map(|t| t.duration_seconds)
            .filter(|d| *d > 0)
            .map(f64::from)
    };
    Side {
        artist: if described.artist.trim().is_empty() {
            tags.map_or_else(String::new, |t| t.artist.clone())
        } else {
            described.artist.clone()
        },
        title: if described.title.trim().is_empty() {
            tags.map_or_else(String::new, |t| t.title.clone())
        } else {
            described.title.clone()
        },
        mix_name: described.mix_name.clone(),
        duration_seconds,
        year: None,
        label: String::new(),
    }
}

fn artist_and_title_match(track: &Side, entry: &LrclibEntry, tolerance: f64) -> bool {
    let cand_title = entry.title();
    let cand = Side {
        artist: entry.artist_name.clone(),
        title: cand_title.to_owned(),
        mix_name: String::new(),
        duration_seconds: entry.duration,
        year: None,
        label: String::new(),
    };
    let checked = lookup_match::check(track, &cand, tolerance);
    let verdict_of = |field: &str| {
        checked
            .findings
            .iter()
            .find(|f| f.field == field)
            .map(|f| f.verdict)
    };
    if verdict_of("title") != Some(Verdict::Accepted)
        || verdict_of("artist") != Some(Verdict::Accepted)
    {
        return false;
    }
    // If the LRCLIB entry names a specific mix suffix of its own, require that
    // mix name to agree with the track's mix name too.
    if lookup_match::split_title(cand_title).1.is_some()
        && verdict_of("mix_name") != Some(Verdict::Accepted)
    {
        return false;
    }
    true
}

fn duration_matches(
    track_secs: Option<f64>,
    cand_secs: Option<f64>,
    tolerance: f64,
) -> Option<bool> {
    let ours = track_secs.filter(|s| s.is_finite() && *s > 0.0)?;
    let theirs = cand_secs.filter(|s| s.is_finite() && *s > 0.0)?;
    Some((ours - theirs).abs() <= tolerance)
}

fn build_set_args(
    item: PendingRecord,
    run_id: i64,
    source: Option<&SourceArg>,
) -> (usize, Map<String, Value>) {
    let mut args = Map::new();
    args.insert("run".to_owned(), json!(run_id));
    if let Some(src) = source {
        args.insert("source".to_owned(), json!(src));
    }
    match item {
        PendingRecord::Lyrics {
            track_idx,
            track_id,
            address,
            date,
            synced,
            lines,
            plain_text,
            language,
        } => {
            args.insert("id".to_owned(), json!(track_id));
            args.insert("address".to_owned(), json!(address));
            args.insert("date".to_owned(), json!(date));
            if synced {
                args.insert("lines".to_owned(), json!(lines));
            } else {
                args.insert("text".to_owned(), json!(plain_text));
            }
            if let Some(lang) = language {
                args.insert("language".to_owned(), json!(lang));
            }
            (track_idx, args)
        }
        PendingRecord::Instrumental {
            track_idx,
            track_id,
            address,
            date,
        } => {
            args.insert("id".to_owned(), json!(track_id));
            args.insert("instrumental".to_owned(), json!(true));
            args.insert("address".to_owned(), json!(address));
            args.insert("date".to_owned(), json!(date));
            (track_idx, args)
        }
    }
}

fn format_text(report: &LyricsFetchReport) -> String {
    let mut out = String::new();
    for track in &report.tracks {
        let detail = match track.status {
            FetchStatus::Found => {
                let kind = if track.synced { "synced" } else { "plain" };
                let lang = track
                    .language
                    .as_deref()
                    .map_or_else(String::new, |l| format!(", {l}"));
                let addr = track.address.as_deref().unwrap_or("");
                format!(
                    "found ({kind}, {} {}{lang}; {addr})",
                    track.line_count,
                    if track.line_count == 1 {
                        "line"
                    } else {
                        "lines"
                    }
                )
            }
            FetchStatus::Instrumental => {
                let addr = track.address.as_deref().unwrap_or("");
                format!("instrumental ({addr})")
            }
            FetchStatus::NotFound => "not found".to_owned(),
            FetchStatus::Ambiguous => format!(
                "ambiguous: {}",
                track.reason.as_deref().unwrap_or("multiple matches")
            ),
            FetchStatus::Skipped => format!(
                "skipped: {}",
                track.reason.as_deref().unwrap_or("existing record kept")
            ),
            FetchStatus::Failed => format!(
                "failed: {}",
                track.reason.as_deref().unwrap_or("unknown error")
            ),
        };
        let _ = writeln!(out, "{} \"{}\": {detail}", track.track, track.title);
    }
    for missed in &report.not_reached {
        let _ = writeln!(out, "{}: not reached: {}", missed.track, missed.reason);
    }
    let suffix = match (&report.run, report.dry_run) {
        (_, true) => "; dry run, nothing recorded".to_owned(),
        (Some(run), false) => format!("; recorded in Run {}", run.id.0),
        (None, false) => "; nothing recorded".to_owned(),
    };
    let _ = writeln!(
        out,
        "{} found, {} instrumental, {} not found, {} ambiguous, {} skipped, {} failed{suffix}",
        report.found,
        report.instrumental,
        report.not_found,
        report.ambiguous,
        report.skipped,
        report.failed
    );
    if let Some(why) = &report.stopped {
        let _ = writeln!(out, "Stopped before the end: {why}");
    }
    if !report.not_reached.is_empty() {
        let ids: Vec<&str> = report
            .not_reached
            .iter()
            .map(|missed| missed.track.as_str())
            .collect();
        let _ = writeln!(
            out,
            "{} not reached: {}. Ask for these again.",
            ids.len(),
            ids.join(" ")
        );
    }
    out.trim_end().to_owned()
}
