//! MusicBrainz WS/2 recording search client
//! (`https://musicbrainz.org/doc/MusicBrainz_API`).
//!
//! Requires a contact string in the `User-Agent` header (`1 req/s` rate limit;
//! HTTP `503` indicates rate limiting).

use serde::Deserialize;
use serde_json::{json, Map};

use crate::error::LookupError;
use crate::http::{endpoint_url, HttpLayer, SourceId};
use crate::{FetchedCandidate, TrackQuery};

const SEARCH_LIMIT: &str = "5";

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    recordings: Vec<MbRecording>,
}

#[derive(Debug, Deserialize)]
struct MbRecording {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    length: Option<u64>,
    #[serde(default, rename = "artist-credit")]
    artist_credit: Vec<MbArtistCredit>,
    #[serde(default)]
    releases: Vec<MbRelease>,
    #[serde(default)]
    isrcs: Vec<String>,
    #[serde(default)]
    genres: Vec<MbTag>,
    #[serde(default)]
    tags: Vec<MbTag>,
}

#[derive(Debug, Deserialize)]
struct MbArtistCredit {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    artist: Option<MbArtist>,
    #[serde(default)]
    joinphrase: String,
}

#[derive(Debug, Deserialize)]
struct MbArtist {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct MbRelease {
    #[serde(default)]
    title: String,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    date: Option<String>,
    #[serde(default, rename = "label-info")]
    label_info: Vec<MbLabelInfo>,
}

#[derive(Debug, Deserialize)]
struct MbLabelInfo {
    #[serde(default, rename = "catalog-number")]
    catalog_number: Option<String>,
    #[serde(default)]
    label: Option<MbLabel>,
}

#[derive(Debug, Deserialize)]
struct MbLabel {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct MbTag {
    #[serde(default)]
    name: String,
    #[serde(default)]
    count: i64,
}

/// Searches MusicBrainz recordings by artist, title, and (as a preference)
/// duration.
pub fn search(
    http: &HttpLayer,
    base_url: Option<&str>,
    query: &TrackQuery,
    date: &str,
) -> Result<Vec<FetchedCandidate>, LookupError> {
    // As written first, then by first artist and bare title (see `search_terms`).
    let mut last = None;
    for (artist, title) in crate::search_terms(&query.artist, &query.title) {
        let loose = TrackQuery {
            artist,
            title,
            ..query.clone()
        };
        match search_as_named(http, base_url, &loose, date) {
            Err(not_found @ LookupError::NotFound { .. }) => last = Some(not_found),
            other => return other,
        }
    }
    Err(last.unwrap_or(LookupError::NotFound {
        source_name: SourceId::MusicBrainz.display_name(),
    }))
}

fn search_as_named(
    http: &HttpLayer,
    base_url: Option<&str>,
    query: &TrackQuery,
    date: &str,
) -> Result<Vec<FetchedCandidate>, LookupError> {
    // Validate MusicBrainz contact before doing anything else.
    let _ = http.user_agent(SourceId::MusicBrainz)?;

    let title = query.title.trim();
    let artist = query.artist.trim();
    if title.is_empty() && artist.is_empty() {
        return Err(LookupError::InvalidRequest(
            "a track needs an artist or title to search MusicBrainz".to_owned(),
        ));
    }

    let lucene = build_query(artist, title, query.duration_seconds);
    let mut url = endpoint_url(SourceId::MusicBrainz, base_url, "ws/2/recording")?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("query", &lucene);
        pairs.append_pair("fmt", "json");
        pairs.append_pair("limit", SEARCH_LIMIT);
    }

    let public_base = base_url.map_or_else(
        || crate::config::DEFAULT_MUSICBRAINZ_URL.to_owned(),
        |s| s.trim().trim_end_matches('/').to_owned(),
    );

    let response: SearchResponse = http.get_json(SourceId::MusicBrainz, &url, &[], true)?;
    if response.recordings.is_empty() {
        return Err(LookupError::NotFound {
            source_name: SourceId::MusicBrainz.display_name(),
        });
    }

    let mut out = Vec::new();
    for rec in response.recordings {
        let rec_artist = join_artist_credit(&rec.artist_credit);
        if rec_artist.is_empty() || rec.title.trim().is_empty() {
            continue;
        }
        let mut candidate = Map::new();
        candidate.insert("artist".to_owned(), json!(rec_artist));
        candidate.insert("title".to_owned(), json!(rec.title.trim()));

        if let Some(ms) = rec.length {
            #[allow(clippy::cast_precision_loss)]
            let secs = (ms as f64 / 1000.0).round();
            candidate.insert("duration".to_owned(), json!(secs));
        }

        if let Some(release) = best_release(&rec.releases) {
            if !release.title.trim().is_empty() {
                candidate.insert("release".to_owned(), json!(release.title.trim()));
            }
            if let Some(rel_date) = release
                .date
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty())
            {
                candidate.insert("release_date".to_owned(), json!(rel_date));
            }
            if let Some(label_info) = release.label_info.iter().find(|li| {
                li.label.as_ref().is_some_and(|l| !l.name.trim().is_empty())
                    || li
                        .catalog_number
                        .as_deref()
                        .is_some_and(|c| !c.trim().is_empty())
            }) {
                if let Some(label) = label_info
                    .label
                    .as_ref()
                    .map(|l| l.name.trim())
                    .filter(|n| !n.is_empty())
                {
                    candidate.insert("label".to_owned(), json!(label));
                }
                if let Some(catno) = label_info
                    .catalog_number
                    .as_deref()
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                {
                    candidate.insert("catalog_number".to_owned(), json!(catno));
                }
            }
        }

        if let Some(isrc) = rec.isrcs.iter().map(|s| s.trim()).find(|s| !s.is_empty()) {
            candidate.insert("isrc".to_owned(), json!(isrc));
        }

        let genres = collect_tags(&rec.genres, &rec.tags);
        if !genres.is_empty() {
            candidate.insert("genre".to_owned(), json!(genres));
        }

        out.push(FetchedCandidate {
            source: SourceId::MusicBrainz.as_str().to_owned(),
            address: format!("{public_base}/recording/{}", rec.id),
            date: date.to_owned(),
            candidate,
        });
    }

    if out.is_empty() {
        return Err(LookupError::NotFound {
            source_name: SourceId::MusicBrainz.display_name(),
        });
    }
    Ok(out)
}

fn build_query(artist: &str, title: &str, duration_seconds: Option<u32>) -> String {
    let mut parts = Vec::new();
    if !title.is_empty() {
        parts.push(format!("+recording:\"{}\"", escape_lucene(title)));
    }
    if !artist.is_empty() {
        parts.push(format!("+artist:\"{}\"", escape_lucene(artist)));
    }
    // Prefer recordings near the track's duration without excluding entries
    // whose length is absent in MusicBrainz.
    if let Some(secs) = duration_seconds.filter(|s| *s > 0) {
        let ms = u64::from(secs) * 1000;
        let low = ms.saturating_sub(5_000);
        let high = ms.saturating_add(5_000);
        parts.push(format!("dur:[{low} TO {high}]"));
    }
    parts.join(" ")
}

fn escape_lucene(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(
            ch,
            '+' | '-'
                | '&'
                | '|'
                | '!'
                | '('
                | ')'
                | '{'
                | '}'
                | '['
                | ']'
                | '^'
                | '"'
                | '~'
                | '*'
                | '?'
                | ':'
                | '\\'
                | '/'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn join_artist_credit(credits: &[MbArtistCredit]) -> String {
    let mut out = String::new();
    for credit in credits {
        let name = credit
            .name
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| credit.artist.as_ref().map(|a| a.name.as_str()))
            .unwrap_or("");
        out.push_str(name);
        out.push_str(&credit.joinphrase);
    }
    out.trim().to_owned()
}

fn best_release(releases: &[MbRelease]) -> Option<&MbRelease> {
    releases.iter().min_by(|a, b| {
        let official_a = a.status.as_deref() == Some("Official");
        let official_b = b.status.as_deref() == Some("Official");
        let has_label_a = a.label_info.iter().any(|l| l.label.is_some());
        let has_label_b = b.label_info.iter().any(|l| l.label.is_some());
        let date_a = a
            .date
            .as_deref()
            .filter(|d| !d.is_empty())
            .unwrap_or("9999");
        let date_b = b
            .date
            .as_deref()
            .filter(|d| !d.is_empty())
            .unwrap_or("9999");

        official_b
            .cmp(&official_a)
            .then_with(|| has_label_b.cmp(&has_label_a))
            .then_with(|| date_a.cmp(date_b))
    })
}

fn collect_tags(genres: &[MbTag], tags: &[MbTag]) -> Vec<String> {
    let mut combined: Vec<&MbTag> = genres.iter().chain(tags.iter()).collect();
    combined.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    let mut out = Vec::new();
    for item in combined {
        let name = item.name.trim();
        if name.is_empty() {
            continue;
        }
        if !out
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(name))
        {
            out.push(name.to_owned());
        }
    }
    out
}
