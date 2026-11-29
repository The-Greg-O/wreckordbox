//! Discogs database search client (`https://www.discogs.com/developers/`).
//!
//! Requires a personal access token (`Authorization: Discogs token=...`).
//! Rate limit: 60 requests/minute authenticated (enforced at 1 req/s).

use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::config::DEFAULT_DISCOGS_URL;
use crate::error::LookupError;
use crate::http::{endpoint_url, HttpLayer, SourceId};
use crate::{FetchedCandidate, TrackQuery};

const DISCOGS_WEB_BASE: &str = "https://www.discogs.com";
const PER_PAGE: &str = "5";

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    results: Vec<DiscogsResult>,
}

#[derive(Debug, Deserialize)]
struct DiscogsResult {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    year: Option<Value>,
    #[serde(default)]
    label: Vec<String>,
    #[serde(default)]
    catno: Option<String>,
    #[serde(default)]
    genre: Vec<String>,
    #[serde(default)]
    style: Vec<String>,
    #[serde(default)]
    uri: Option<String>,
    #[serde(default)]
    resource_url: Option<String>,
}

/// Searches Discogs releases using the DJ's personal access token.
pub fn search(
    http: &HttpLayer,
    base_url: Option<&str>,
    token: Option<&str>,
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
        match search_as_named(http, base_url, token, &loose, date) {
            Err(not_found @ LookupError::NotFound { .. }) => last = Some(not_found),
            other => return other,
        }
    }
    Err(last.unwrap_or(LookupError::NotFound {
        source_name: SourceId::Discogs.display_name(),
    }))
}

fn search_as_named(
    http: &HttpLayer,
    base_url: Option<&str>,
    token: Option<&str>,
    query: &TrackQuery,
    date: &str,
) -> Result<Vec<FetchedCandidate>, LookupError> {
    let token = token
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| LookupError::NotConfigured {
            source_name: SourceId::Discogs.display_name(),
            detail: "set WRECKORDBOX_DISCOGS_TOKEN or configure Discogs in Preferences > Sources"
                .to_owned(),
        })?;

    let artist = query.artist.trim();
    let title = query.title.trim();
    if artist.is_empty() && title.is_empty() {
        return Err(LookupError::InvalidRequest(
            "a track needs an artist or title to search Discogs".to_owned(),
        ));
    }

    let mut url = endpoint_url(SourceId::Discogs, base_url, "database/search")?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("type", "release");
        if !artist.is_empty() && !title.is_empty() {
            pairs.append_pair("artist", artist);
            pairs.append_pair("track", title);
        } else {
            let q = if title.is_empty() { artist } else { title };
            pairs.append_pair("q", q);
        }
        pairs.append_pair("per_page", PER_PAGE);
    }

    let auth = format!("Discogs token={token}");
    let response: SearchResponse = http.get_json(
        SourceId::Discogs,
        &url,
        &[("Authorization", auth.as_str())],
        false,
    )?;

    if response.results.is_empty() {
        return Err(LookupError::NotFound {
            source_name: SourceId::Discogs.display_name(),
        });
    }

    let web_base = match base_url.map(|s| s.trim().trim_end_matches('/')) {
        None | Some(DEFAULT_DISCOGS_URL) => DISCOGS_WEB_BASE.to_owned(),
        Some(custom) => custom.to_owned(),
    };

    let mut out = Vec::new();
    let mut detailed = 0_usize;
    for item in response.results {
        let (parsed_artist, parsed_title) = split_discogs_title(&item.title);
        if parsed_artist.is_empty() || parsed_title.is_empty() {
            continue;
        }
        let mut candidate = Map::new();
        candidate.insert("artist".to_owned(), json!(parsed_artist));
        candidate.insert("title".to_owned(), json!(parsed_title));
        candidate.insert("release".to_owned(), json!(parsed_title));

        if let Some(label) = item.label.iter().map(|s| s.trim()).find(|s| !s.is_empty()) {
            candidate.insert("label".to_owned(), json!(label));
        }

        if let Some(catno) = item
            .catno
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty() && !c.eq_ignore_ascii_case("none"))
        {
            candidate.insert("catalog_number".to_owned(), json!(catno));
        }

        if let Some(year) = parse_year(item.year.as_ref()) {
            candidate.insert("release_date".to_owned(), json!(year));
        }

        let genres = clean_list(&item.genre);
        if !genres.is_empty() {
            candidate.insert("genre".to_owned(), json!(genres));
        }

        let styles = clean_list(&item.style);
        if !styles.is_empty() {
            candidate.insert("styles".to_owned(), json!(styles));
        }

        // The search answer has no track lengths, and a release's title is
        // not always the track's. The release's own track list has both, so
        // the first few candidates are asked for theirs: without a duration
        // `lookup check` can only hold a candidate, never accept it.
        if detailed < DETAILED_RELEASES {
            if let Some(id) = item.id {
                detailed += 1;
                if let Some(track) = release_track(http, base_url, &auth, id, title) {
                    candidate.insert("title".to_owned(), json!(track.title));
                    if let Some(seconds) = track.seconds {
                        candidate.insert("duration".to_owned(), json!(seconds));
                    }
                    if let Some(position) = track.position {
                        candidate.insert("track_position".to_owned(), json!(position));
                    }
                }
            }
        }

        let address = release_address(&web_base, &item);
        out.push(FetchedCandidate {
            source: SourceId::Discogs.as_str().to_owned(),
            address,
            date: date.to_owned(),
            candidate,
        });
    }

    if out.is_empty() {
        return Err(LookupError::NotFound {
            source_name: SourceId::Discogs.display_name(),
        });
    }
    Ok(out)
}

/// How many search results are asked for their track list (one request each).
const DETAILED_RELEASES: usize = 3;

#[derive(Debug, Deserialize)]
struct ReleaseDetail {
    #[serde(default)]
    tracklist: Vec<ReleaseTrack>,
}

#[derive(Debug, Deserialize)]
struct ReleaseTrack {
    #[serde(default)]
    title: String,
    #[serde(default)]
    duration: String,
    #[serde(default)]
    position: String,
}

struct MatchedTrack {
    title: String,
    seconds: Option<u32>,
    position: Option<String>,
}

/// The track of release `id` that is the one asked for: the one whose title is
/// the same once case, punctuation and plain-version wording are set aside, or
/// the only track of a single. `None` when the release cannot be read or holds
/// no such track; the candidate then stays as the search gave it.
fn release_track(
    http: &HttpLayer,
    base_url: Option<&str>,
    auth: &str,
    id: u64,
    wanted_title: &str,
) -> Option<MatchedTrack> {
    let url = endpoint_url(SourceId::Discogs, base_url, &format!("releases/{id}")).ok()?;
    let detail: ReleaseDetail = http
        .get_json(SourceId::Discogs, &url, &[("Authorization", auth)], false)
        .ok()?;
    let tracks: Vec<&ReleaseTrack> = detail
        .tracklist
        .iter()
        .filter(|t| !t.title.trim().is_empty())
        .collect();
    let wanted = comparable_title(wanted_title);
    let found = tracks
        .iter()
        .find(|t| comparable_title(&t.title) == wanted)
        .or_else(|| (tracks.len() == 1).then(|| &tracks[0]))?;
    Some(MatchedTrack {
        title: found.title.trim().to_owned(),
        seconds: clock_seconds(&found.duration),
        position: Some(found.position.trim().to_owned()).filter(|p| !p.is_empty()),
    })
}

fn comparable_title(title: &str) -> String {
    crate::bare_title(title)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// `m:ss` or `h:mm:ss` as seconds; `None` for an empty or odd duration.
fn clock_seconds(text: &str) -> Option<u32> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let mut total = 0_u32;
    for part in parts {
        total = total
            .checked_mul(60)?
            .checked_add(part.trim().parse::<u32>().ok()?)?;
    }
    (total > 0).then_some(total)
}

fn split_discogs_title(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    if let Some((artist, title)) = trimmed.split_once(" - ") {
        (plain_artist_names(artist), title.trim().to_owned())
    } else {
        (String::new(), trimmed.to_owned())
    }
}

/// Discogs tells artists of the same name apart with a number after the name
/// ("Ada Vale (2), Bram Holt"). That number is Discogs' own bookkeeping, not
/// part of the name, so it is dropped from each artist before the candidate is
/// compared with a track.
fn plain_artist_names(raw: &str) -> String {
    raw.split(',')
        .map(|name| {
            let name = name.trim();
            match name.rsplit_once(" (") {
                Some((plain, number))
                    if number.len() > 1
                        && number.ends_with(')')
                        && number[..number.len() - 1]
                            .chars()
                            .all(|c| c.is_ascii_digit()) =>
                {
                    plain.trim_end()
                }
                _ => name,
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod artist_name_tests {
    use super::plain_artist_names;

    #[test]
    fn the_disambiguation_number_is_dropped_and_nothing_else() {
        assert_eq!(
            plain_artist_names("Ada Vale (2), Bram Holt"),
            "Ada Vale, Bram Holt"
        );
        assert_eq!(plain_artist_names("Ada Vale (12)"), "Ada Vale");
        assert_eq!(plain_artist_names("Ada Vale (Live)"), "Ada Vale (Live)");
        assert_eq!(plain_artist_names("Ada Vale"), "Ada Vale");
    }
}

fn parse_year(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) => {
            let trimmed = s.trim();
            (trimmed.len() >= 4 && trimmed[..4].chars().all(|c| c.is_ascii_digit()))
                .then(|| trimmed.to_owned())
        }
        Value::Number(n) => n
            .as_u64()
            .filter(|y| *y >= 1000 && *y <= 9999)
            .map(|y| y.to_string()),
        _ => None,
    }
}

fn clean_list(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let trimmed = item.trim();
        if !trimmed.is_empty()
            && !out
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
        {
            out.push(trimmed.to_owned());
        }
    }
    out
}

fn release_address(web_base: &str, item: &DiscogsResult) -> String {
    if let Some(uri) = item.uri.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if uri.starts_with("http://") || uri.starts_with("https://") {
            return uri.to_owned();
        }
        if uri.starts_with('/') {
            return format!("{web_base}{uri}");
        }
        return format!("{web_base}/{uri}");
    }
    if let Some(id) = item.id {
        return format!("{web_base}/release/{id}");
    }
    item.resource_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| web_base.to_owned(), str::to_owned)
}
