//! Client-side fetch tools for `wreckordbox-mcp`: `read_lookup_fetch` and
//! `change_lyrics_fetch` (ADR 0009).
//!
//! These execute HTTP lookups in the MCP server process (never in the Library
//! service). `change_lyrics_fetch` records matched lyrics through `lyrics.set`
//! in a Run and NEVER includes lyric text in its response.
#![allow(
    clippy::doc_markdown,
    reason = "MusicBrainz and AcoustID are proper names, not code identifiers"
)]

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use wreckordbox_lookup::lrclib::{select_best, LrclibEntry, LrclibQuery, LrclibSelection};
use wreckordbox_lookup::{
    today_utc, FetchedCandidate, LookupClient, LookupError, MetadataSource, SourceOutcome,
    SyncedLine, TrackQuery,
};
use wreckordbox_service::facts::{Run, SourceKind};
use wreckordbox_service::lookup_match::{self, Side, Verdict, DEFAULT_TOLERANCE_SECONDS};
use wreckordbox_service::lookups::{
    commands as lookup_commands, CandidateChecked, CheckCandidate, DescribeTrack, TrackDescription,
};
use wreckordbox_service::lyrics::{
    commands as lyrics_commands, LyricsRecorded, TrackLyrics, FILE_TAGS,
};
use wreckordbox_service::{Client, ServiceError};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct FetchedCandidateRow {
    source: String,
    address: String,
    date: String,
    candidate: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    check: Option<CandidateChecked>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    check_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FetchQuerySummary {
    artist: String,
    title: String,
    mix_name: String,
    duration_seconds: u32,
    search: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct LookupFetchReport {
    track: String,
    query: FetchQuerySummary,
    sources: Vec<SourceOutcome>,
    candidates: Vec<FetchedCandidateRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FetchStatus {
    Found,
    Instrumental,
    NotFound,
    Ambiguous,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FetchedLyricsTrack {
    track: String,
    artist: String,
    title: String,
    status: FetchStatus,
    synced: bool,
    line_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fact: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct LyricsFetchReport {
    dry_run: bool,
    run: Option<Run>,
    found: usize,
    instrumental: usize,
    not_found: usize,
    ambiguous: usize,
    skipped: usize,
    failed: usize,
    tracks: Vec<FetchedLyricsTrack>,
    /// The tracks nothing was fetched or recorded for, and why: not in the
    /// Library, or the batch stopped before them. Ask for these again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    not_reached: Vec<NotReached>,
    /// Why the batch stopped before its end, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stopped: Option<String>,
}

/// A track of the batch that was not reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct NotReached {
    track: String,
    reason: String,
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

/// Executes `read_lookup_fetch`.
pub fn lookup_fetch(client: &mut Client, args: &Map<String, Value>) -> Result<Value, ServiceError> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| bad_request("id is required"))?;
    let run_check = args.get("check").and_then(Value::as_bool).unwrap_or(false);
    let tolerance = args.get("tolerance_seconds").and_then(Value::as_f64);
    if let Some(tol) = tolerance {
        if !tol.is_finite() || tol < 0.0 {
            return Err(bad_request(format!(
                "tolerance_seconds must be a finite number >= 0, not {tol}"
            )));
        }
    }
    let sources = match args.get("sources").and_then(Value::as_array) {
        Some(list) if !list.is_empty() => {
            let mut out = Vec::with_capacity(list.len());
            for item in list {
                let raw = item
                    .as_str()
                    .ok_or_else(|| bad_request("sources entries must be strings"))?;
                let parsed = MetadataSource::parse(raw)
                    .map_err(|e| ServiceError::new(e.code(), e.to_string()))?;
                if !out.contains(&parsed) {
                    out.push(parsed);
                }
            }
            out
        }
        _ => MetadataSource::ALL.to_vec(),
    };

    let described: TrackDescription = client.call(
        lookup_commands::LOOKUP_DESCRIBE,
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
    serde_json::to_value(report).map_err(|e| ServiceError::new("service_failed", e.to_string()))
}

/// Executes `change_lyrics_fetch`. Output NEVER contains lyric text.
#[allow(clippy::too_many_lines)]
pub fn lyrics_fetch(
    client: &mut Client,
    args: &Map<String, Value>,
    run: Option<i64>,
    source: Option<&Value>,
    description: Option<&str>,
) -> Result<Value, ServiceError> {
    let raw_tracks = args
        .get("tracks")
        .and_then(Value::as_array)
        .ok_or_else(|| bad_request("tracks must be a non-empty array of track identifiers"))?;
    let mut unique_ids: Vec<String> = Vec::with_capacity(raw_tracks.len());
    for item in raw_tracks {
        let id = item
            .as_str()
            .ok_or_else(|| bad_request("each track identifier must be a string"))?
            .to_owned();
        if !unique_ids.contains(&id) {
            unique_ids.push(id);
        }
    }
    if unique_ids.is_empty() {
        return Err(bad_request("give at least one track identifier"));
    }

    let dry_run = args
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let replace = args
        .get("replace")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let tolerance = args
        .get("tolerance_seconds")
        .and_then(Value::as_f64)
        .unwrap_or(DEFAULT_TOLERANCE_SECONDS);
    if !tolerance.is_finite() || tolerance < 0.0 {
        return Err(bad_request(format!(
            "tolerance_seconds must be a finite number >= 0, not {tolerance}"
        )));
    }

    if !dry_run {
        if let Some(run_id) = run {
            let shown: Value = client.call("runs.show", json!({ "id": run_id, "limit": 1 }))?;
            if !shown["run"]["finished_at"].is_null() {
                return Err(ServiceError::new(
                    wreckordbox_service::facts::codes::RUN_FINISHED,
                    format!("Run {run_id} is already finished"),
                ));
            }
        } else if source.is_none() {
            return Err(ServiceError::new(
                wreckordbox_service::facts::codes::INVALID_SOURCE,
                "say who is recording: a source or an open Run",
            ));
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
        let (run_id, created_run) = if let Some(id) = run {
            (id, false)
        } else {
            let src = source.ok_or_else(|| {
                ServiceError::new(
                    wreckordbox_service::facts::codes::INVALID_SOURCE,
                    "say who is recording: a source or an open Run",
                )
            })?;
            let desc = description.map_or_else(
                || {
                    format!(
                        "Fetch lyrics from LRCLIB for {} {}",
                        pending.len(),
                        if pending.len() == 1 {
                            "track"
                        } else {
                            "tracks"
                        }
                    )
                },
                str::to_owned,
            );
            let started: Run =
                client.call("runs.start", json!({ "source": src, "description": desc }))?;
            (started.id.0, true)
        };

        let mut recorded_count = 0usize;
        let mut left = pending.into_iter();
        while let Some(item) = left.next() {
            let (track_idx, set_args) = build_set_args(item, run_id, source);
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
                            .map(|item| build_set_args(item, run_id, source).0),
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
    serde_json::to_value(report).map_err(|e| ServiceError::new("service_failed", e.to_string()))
}

fn bad_request(message: impl Into<String>) -> ServiceError {
    ServiceError::new(wreckordbox_service::codes::BAD_REQUEST, message)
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
    match client.call::<CandidateChecked>(lookup_commands::LOOKUP_CHECK, json!(args)) {
        Ok(checked) => (Some(checked), None),
        Err(err) => (None, Some(err.message)),
    }
}

fn protected_existing_reason(existing: &TrackLyrics) -> Option<&'static str> {
    if existing
        .records
        .iter()
        .any(|f| f.source.kind == SourceKind::Dj)
    {
        return Some("already has DJ-supplied lyrics; set replace=true to fetch anyway");
    }
    if existing.records.iter().any(|f| {
        f.value.get("origin").and_then(Value::as_str) == Some("embedded")
            || (f.source.kind == SourceKind::Tool && f.source.name == FILE_TAGS)
    }) {
        return Some("already has embedded lyrics; set replace=true to fetch anyway");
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
    source: Option<&Value>,
) -> (usize, Map<String, Value>) {
    let mut args = Map::new();
    args.insert("run".to_owned(), json!(run_id));
    if let Some(src) = source {
        args.insert("source".to_owned(), src.clone());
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
