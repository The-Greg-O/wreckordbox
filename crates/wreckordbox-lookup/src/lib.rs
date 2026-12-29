//! Pure HTTP lookup clients for outside metadata and lyrics sources (ADR 0009).
//!
//! This crate has NO Library or Sidecar access and must never be depended on by
//! `wreckordbox-service`. It is used only by the `wreckordbox` CLI and
//! `wreckordbox-mcp` when an agent or the DJ explicitly runs `lookup fetch` or
//! `lyrics fetch`.
#![allow(
    clippy::doc_markdown,
    reason = "MusicBrainz and AcoustID are proper names, not code identifiers"
)]

pub mod acoustid;
pub mod config;
pub mod discogs;
pub mod error;
pub mod http;
pub mod lrc;
pub mod lrclib;
pub mod musicbrainz;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use config::{LookupConfig, RateLimits, SourceCredentials, SourceUrls};
pub use error::LookupError;
pub use http::{HttpLayer, SourceId};
pub use lrc::{parse_lrc, SyncedLine};
pub use lrclib::{LrclibEntry, LrclibQuery, LrclibSelection};

/// Metadata sources queried by `lookup fetch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataSource {
    Musicbrainz,
    Discogs,
    Acoustid,
}

impl MetadataSource {
    /// Default source order when `--source` is omitted.
    pub const ALL: [Self; 3] = [Self::Musicbrainz, Self::Discogs, Self::Acoustid];

    /// Parses a source name given on the CLI or MCP.
    pub fn parse(name: &str) -> Result<Self, LookupError> {
        match name.trim().to_ascii_lowercase().as_str() {
            "musicbrainz" => Ok(Self::Musicbrainz),
            "discogs" => Ok(Self::Discogs),
            "acoustid" => Ok(Self::Acoustid),
            "lrclib" => Err(LookupError::InvalidRequest(
                "lrclib is a lyrics source; use `wreckordbox lyrics fetch` instead of `lookup fetch`"
                    .to_owned(),
            )),
            other => Err(LookupError::InvalidRequest(format!(
                "unknown lookup source {other:?}; valid sources are: musicbrainz, discogs, acoustid"
            ))),
        }
    }

    /// Stable lowercase identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Musicbrainz => "musicbrainz",
            Self::Discogs => "discogs",
            Self::Acoustid => "acoustid",
        }
    }
}

/// Information describing the track being looked up.
#[derive(Debug, Clone, Default)]
pub struct TrackQuery {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub duration_seconds: Option<u32>,
    pub audio_path: Option<PathBuf>,
}

/// One candidate returned by a metadata source, in the exact shape
/// `wreckordbox lookup check --candidate` expects alongside `source`, `address`
/// and `date`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FetchedCandidate {
    /// Which source returned this candidate (`musicbrainz`, `discogs`, `acoustid`).
    pub source: String,
    /// Human-openable web or API address for provenance (`--address`).
    pub address: String,
    /// Date fetched in `YYYY-MM-DD` UTC (`--date`).
    pub date: String,
    /// Candidate fields ready for `lookup check --candidate`.
    pub candidate: Map<String, Value>,
}

/// Per-source outcome reported alongside fetched candidates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceOutcome {
    pub source: String,
    /// One of `ok`, `not_configured`, `not_found`, `rate_limited`,
    /// `source_unreachable`, `source_unavailable`, `bad_response`, `bad_request`.
    pub status: String,
    pub candidates: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Aggregated result of querying one or more metadata sources.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetadataFetchResult {
    pub sources: Vec<SourceOutcome>,
    pub candidates: Vec<FetchedCandidate>,
}

/// Blocking client for all four outside lookup sources.
pub struct LookupClient {
    config: LookupConfig,
    http: HttpLayer,
}

impl LookupClient {
    /// Creates a new lookup client from `config`.
    pub fn new(config: LookupConfig) -> Result<Self, LookupError> {
        let http = HttpLayer::new(&config)?;
        Ok(Self { config, http })
    }

    /// Creates a new lookup client using environment variables and the DJ's
    /// configured `sources.json` (respecting `RBXPORT_TEST`).
    pub fn from_env() -> Result<Self, LookupError> {
        Self::new(LookupConfig::from_env())
    }

    /// Queries one metadata source and returns its candidates.
    pub fn fetch_source(
        &self,
        source: MetadataSource,
        query: &TrackQuery,
        date: &str,
    ) -> Result<Vec<FetchedCandidate>, LookupError> {
        match source {
            MetadataSource::Musicbrainz => musicbrainz::search(
                &self.http,
                self.config.urls.musicbrainz.as_deref(),
                query,
                date,
            ),
            MetadataSource::Discogs => discogs::search(
                &self.http,
                self.config.urls.discogs.as_deref(),
                self.config.credentials.discogs_token.as_deref(),
                query,
                date,
            ),
            MetadataSource::Acoustid => acoustid::lookup(
                &self.http,
                self.config.urls.acoustid.as_deref(),
                self.config.credentials.acoustid_key.as_deref(),
                self.config.credentials.acoustid_user_key.as_deref(),
                &self.config.fpcalc,
                query.audio_path.as_deref(),
                date,
            ),
        }
    }

    /// Queries all requested metadata sources, collecting candidates from
    /// sources that succeed and recording plain-word statuses for sources that
    /// are not configured, rate limited, unavailable, not found or unreachable.
    #[must_use]
    pub fn fetch_metadata(
        &self,
        sources: &[MetadataSource],
        query: &TrackQuery,
        date: &str,
    ) -> MetadataFetchResult {
        let mut outcomes = Vec::with_capacity(sources.len());
        let mut candidates = Vec::new();
        for &source in sources {
            match self.fetch_source(source, query, date) {
                Ok(found) => {
                    let count = found.len();
                    candidates.extend(found);
                    outcomes.push(SourceOutcome {
                        source: source.as_str().to_owned(),
                        status: "ok".to_owned(),
                        candidates: count,
                        message: None,
                    });
                }
                Err(err) => {
                    outcomes.push(SourceOutcome {
                        source: source.as_str().to_owned(),
                        status: err.code().to_owned(),
                        candidates: 0,
                        message: Some(err.to_string()),
                    });
                }
            }
        }
        MetadataFetchResult {
            sources: outcomes,
            candidates,
        }
    }

    /// Queries LRCLIB for candidate lyrics records.
    pub fn fetch_lrclib(
        &self,
        query: &LrclibQuery,
    ) -> Result<(String, Vec<LrclibEntry>), LookupError> {
        lrclib::fetch_candidates(&self.http, self.config.urls.lrclib.as_deref(), query)
    }
}

/// Today's UTC date formatted as `YYYY-MM-DD`.
#[must_use]
pub fn today_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01 UTC).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "month is 1..=12 and day is 1..=31"
    )]
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_date_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        let today = today_utc();
        assert_eq!(today.len(), 10);
        assert_eq!(&today[4..5], "-");
        assert_eq!(&today[7..8], "-");
    }
}

/// The artist and title to ask a source for, strictest first.
///
/// A Library names a track the way a DJ shop does: every artist in one field
/// and the mix in the title ("First Artist, Second Artist" / "Title (Original
/// Mix)"). Sources mostly file the same recording under its first artist and
/// its bare title, so a search that finds nothing as written is asked again
/// that way. Only wording that names the plain version is dropped; a remix
/// keeps its name, because it is another recording.
#[must_use]
pub fn search_terms(artist: &str, title: &str) -> Vec<(String, String)> {
    let written = (artist.trim().to_owned(), title.trim().to_owned());
    let loose = (primary_artist(&written.0), bare_title(&written.1));
    if loose == written || loose.1.is_empty() {
        vec![written]
    } else {
        vec![written, loose]
    }
}

fn primary_artist(artist: &str) -> String {
    let lower = artist.to_lowercase();
    let cut = [
        ",",
        " & ",
        " feat. ",
        " feat ",
        " ft. ",
        " featuring ",
        " x ",
    ]
    .iter()
    .filter_map(|sep| lower.find(sep))
    .min();
    // `to_lowercase` can change byte lengths outside ASCII; only cut where the
    // two strings still line up.
    match cut {
        Some(at) if artist.is_char_boundary(at) && lower.len() == artist.len() => {
            artist[..at].trim().to_owned()
        }
        _ => artist.trim().to_owned(),
    }
}

pub(crate) fn bare_title(title: &str) -> String {
    const PLAIN: [&str; 6] = [
        "original mix",
        "extended mix",
        "extended",
        "original",
        "radio edit",
        "extended version",
    ];
    let mut out = title.trim().to_owned();
    loop {
        let trimmed = out.trim_end();
        let Some(open) = trimmed.rfind(['(', '[']) else {
            break;
        };
        if !trimmed.ends_with([')', ']']) {
            break;
        }
        let inner = trimmed[open + 1..trimmed.len() - 1].trim().to_lowercase();
        if !PLAIN.contains(&inner.as_str()) {
            break;
        }
        out = trimmed[..open].trim_end().to_owned();
    }
    out
}

#[cfg(test)]
mod search_terms_tests {
    use super::search_terms;

    #[test]
    fn a_shop_style_name_is_asked_again_by_first_artist_and_bare_title() {
        assert_eq!(
            search_terms("Ada Vale, Bram Holt", "Night Signal (Original Mix)"),
            vec![
                (
                    "Ada Vale, Bram Holt".to_owned(),
                    "Night Signal (Original Mix)".to_owned()
                ),
                ("Ada Vale".to_owned(), "Night Signal".to_owned()),
            ]
        );
    }

    #[test]
    fn a_remix_keeps_its_name_and_a_plain_name_is_asked_once() {
        assert_eq!(
            search_terms("Ada Vale", "Night Signal (Bram Holt Remix)"),
            vec![(
                "Ada Vale".to_owned(),
                "Night Signal (Bram Holt Remix)".to_owned()
            )]
        );
        assert_eq!(
            search_terms(
                "Ada Vale & Bram Holt",
                "Night Signal (Bram Holt Remix) [Extended Mix]"
            ),
            vec![
                (
                    "Ada Vale & Bram Holt".to_owned(),
                    "Night Signal (Bram Holt Remix) [Extended Mix]".to_owned()
                ),
                (
                    "Ada Vale".to_owned(),
                    "Night Signal (Bram Holt Remix)".to_owned()
                ),
            ]
        );
    }
}
