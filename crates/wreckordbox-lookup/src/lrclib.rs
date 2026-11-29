//! LRCLIB lyrics client (`https://lrclib.net/docs`).
//!
//! No API key is needed. Queries `GET /api/get` when artist, title, album and
//! duration are all known, and falls back to `GET /api/search` otherwise or on
//! 404. Returns raw candidates so the caller can apply the exact same
//! artist/title/duration matching rules as `lookup check`.

use serde::Deserialize;

use crate::error::LookupError;
use crate::http::{endpoint_url, HttpLayer, SourceId};
use crate::lrc::{parse_lrc, SyncedLine};

/// Query parameters for LRCLIB.
#[derive(Debug, Clone, Default)]
pub struct LrclibQuery {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub duration_seconds: Option<f64>,
}

/// One record returned by LRCLIB `/api/get` or `/api/search`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LrclibEntry {
    pub id: u64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub track_name: Option<String>,
    #[serde(default)]
    pub artist_name: String,
    #[serde(default)]
    pub album_name: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub instrumental: bool,
    #[serde(default)]
    pub plain_lyrics: Option<String>,
    #[serde(default)]
    pub synced_lyrics: Option<String>,
}

impl LrclibEntry {
    /// Effective track title (`trackName`, falling back to `name`).
    #[must_use]
    pub fn title(&self) -> &str {
        self.track_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.name.as_deref().filter(|s| !s.trim().is_empty()))
            .unwrap_or("")
    }

    /// Canonical address a person can open for this record.
    #[must_use]
    pub fn address(&self, base_url: &str) -> String {
        format!("{}/api/get/{}", base_url.trim_end_matches('/'), self.id)
    }

    /// Parsed timed lines if `syncedLyrics` contains valid LRC stamps.
    #[must_use]
    pub fn parsed_synced_lines(&self) -> Vec<SyncedLine> {
        self.synced_lyrics
            .as_deref()
            .map(parse_lrc)
            .unwrap_or_default()
    }

    /// Non-empty plain text (from `plainLyrics`, or derived from `syncedLyrics`).
    #[must_use]
    pub fn effective_plain_text(&self) -> Option<String> {
        if let Some(plain) = self
            .plain_lyrics
            .as_deref()
            .map(|t| t.replace("\r\n", "\n").trim().to_owned())
            .filter(|t| !t.is_empty())
        {
            return Some(plain);
        }
        let lines = self.parsed_synced_lines();
        if lines.is_empty() {
            None
        } else {
            Some(
                lines
                    .iter()
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        }
    }
}

/// Outcome of evaluating LRCLIB candidates against a track's metadata.
#[derive(Debug, Clone, PartialEq)]
pub enum LrclibSelection {
    /// A single unambiguous lyrics match (synced or plain).
    Found {
        address: String,
        synced: bool,
        lines: Vec<SyncedLine>,
        plain_text: String,
        line_count: usize,
        language: Option<String>,
    },
    /// The matched record explicitly marks the track as instrumental.
    Instrumental { address: String },
    /// No candidate matched artist, title and duration.
    NotFound,
    /// Multiple distinct candidates matched and disagreed, or duration could
    /// not be verified.
    Ambiguous { reason: String },
}

/// Fetches candidate records from LRCLIB for `query`.
pub fn fetch_candidates(
    http: &HttpLayer,
    base_url: Option<&str>,
    query: &LrclibQuery,
) -> Result<(String, Vec<LrclibEntry>), LookupError> {
    let artist = query.artist.trim();
    let title = query.title.trim();
    if artist.is_empty() || title.is_empty() {
        return Err(LookupError::InvalidRequest(
            "a track needs both an artist and a title to fetch lyrics".to_owned(),
        ));
    }

    let resolved_base = endpoint_url(SourceId::Lrclib, base_url, "")?
        .as_str()
        .trim_end_matches('/')
        .to_owned();

    // Try exact `/api/get` first when album and duration are both present.
    let album = query.album.trim();
    if !album.is_empty() {
        if let Some(duration) = query.duration_seconds.filter(|d| *d > 0.0) {
            let mut url = endpoint_url(SourceId::Lrclib, base_url, "api/get")?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs.append_pair("track_name", title);
                pairs.append_pair("artist_name", artist);
                pairs.append_pair("album_name", album);
                pairs.append_pair("duration", &duration.round().to_string());
            }
            match http.get_json::<LrclibEntry>(SourceId::Lrclib, &url, &[], false) {
                Ok(entry) => return Ok((resolved_base, vec![entry])),
                Err(LookupError::NotFound { .. }) => {
                    // Fall through to `/api/search` below.
                }
                Err(err) => return Err(err),
            }
        }
    }

    // As written first, then by first artist and bare title: a Library's
    // "A, B" / "Title (Original Mix)" is mostly filed as "A" / "Title".
    for (index, (artist, title)) in crate::search_terms(artist, title).iter().enumerate() {
        let mut search_url = endpoint_url(SourceId::Lrclib, base_url, "api/search")?;
        {
            let mut pairs = search_url.query_pairs_mut();
            pairs.append_pair("track_name", title);
            pairs.append_pair("artist_name", artist);
            if index == 0 && !album.is_empty() {
                pairs.append_pair("album_name", album);
            }
        }
        match http.get_json::<Vec<LrclibEntry>>(SourceId::Lrclib, &search_url, &[], false) {
            Ok(entries) if entries.is_empty() => {}
            Ok(entries) => return Ok((resolved_base, entries)),
            Err(LookupError::NotFound { .. }) => {}
            Err(err) => return Err(err),
        }
    }
    Ok((resolved_base, Vec::new()))
}

/// Evaluates candidate LRCLIB entries using caller-supplied predicates so
/// artist, title and duration matching stays identical to `lookup check`.
///
/// - `artist_title_matches`: true when artist and title (and any explicit mix
///   name on the LRCLIB entry) match the track.
/// - `duration_within_tolerance`: `Some(true)` when within tolerance,
///   `Some(false)` when outside tolerance, `None` when duration is missing on
///   either side and cannot be verified.
#[must_use]
pub fn select_best(
    base_url: &str,
    entries: &[LrclibEntry],
    track_duration: Option<f64>,
    artist_title_matches: impl Fn(&LrclibEntry) -> bool,
    duration_within_tolerance: impl Fn(&LrclibEntry) -> Option<bool>,
) -> LrclibSelection {
    let mut matched: Vec<&LrclibEntry> = Vec::new();
    let mut unverifiable_duration = false;

    for entry in entries {
        if !artist_title_matches(entry) {
            continue;
        }
        match duration_within_tolerance(entry) {
            Some(true) => matched.push(entry),
            Some(false) => {}
            None => unverifiable_duration = true,
        }
    }

    if matched.is_empty() {
        if unverifiable_duration {
            return LrclibSelection::Ambiguous {
                reason: "artist and title matched on LRCLIB, but duration is missing so the recording cannot be verified".to_owned(),
            };
        }
        return LrclibSelection::NotFound;
    }

    // Drop empty non-instrumental stubs (neither instrumental nor any lyric text).
    let usable: Vec<&LrclibEntry> = matched
        .into_iter()
        .filter(|e| e.instrumental || e.effective_plain_text().is_some())
        .collect();
    if usable.is_empty() {
        return LrclibSelection::NotFound;
    }

    let any_instrumental = usable.iter().any(|e| e.instrumental);
    let any_lyrics = usable.iter().any(|e| !e.instrumental);
    if any_instrumental && any_lyrics {
        return LrclibSelection::Ambiguous {
            reason:
                "LRCLIB returned both instrumental and vocal matches within the duration tolerance"
                    .to_owned(),
        };
    }

    if any_instrumental {
        let best = pick_closest(&usable, track_duration);
        return LrclibSelection::Instrumental {
            address: best.address(base_url),
        };
    }

    // All usable matches have lyrics. Check whether they agree on the words.
    let first_norm = usable[0]
        .effective_plain_text()
        .map(|t| normalise_words(&t))
        .unwrap_or_default();
    let all_same_words = usable.iter().skip(1).all(|entry| {
        entry
            .effective_plain_text()
            .map(|t| normalise_words(&t))
            .unwrap_or_default()
            == first_norm
    });
    if !all_same_words {
        return LrclibSelection::Ambiguous {
            reason: format!(
                "LRCLIB returned {} matching entries with different lyrics",
                usable.len()
            ),
        };
    }

    // Prefer synced lyrics when identical copies exist, then closest duration.
    let synced_entries: Vec<&LrclibEntry> = usable
        .iter()
        .copied()
        .filter(|e| !e.parsed_synced_lines().is_empty())
        .collect();
    let chosen = if synced_entries.is_empty() {
        pick_closest(&usable, track_duration)
    } else {
        pick_closest(&synced_entries, track_duration)
    };

    let lines = chosen.parsed_synced_lines();
    let synced = !lines.is_empty();
    let plain_text = chosen.effective_plain_text().unwrap_or_default();
    let line_count = if synced {
        lines.len()
    } else {
        plain_text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count()
    };

    LrclibSelection::Found {
        address: chosen.address(base_url),
        synced,
        lines,
        plain_text,
        line_count,
        language: None,
    }
}

fn pick_closest<'a>(entries: &[&'a LrclibEntry], track_duration: Option<f64>) -> &'a LrclibEntry {
    entries
        .iter()
        .copied()
        .min_by(|a, b| {
            let da = duration_diff(a.duration, track_duration);
            let db = duration_diff(b.duration, track_duration);
            da.total_cmp(&db).then_with(|| a.id.cmp(&b.id))
        })
        .unwrap_or(entries[0])
}

fn duration_diff(cand: Option<f64>, track: Option<f64>) -> f64 {
    match (cand, track) {
        (Some(c), Some(t)) => (c - t).abs(),
        _ => f64::INFINITY,
    }
}

fn normalise_words(text: &str) -> String {
    text.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}
