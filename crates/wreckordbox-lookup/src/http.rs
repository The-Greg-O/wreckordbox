//! Shared blocking HTTP client, User-Agent construction, timeouts, and
//! per-source rate limiting.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::blocking::{Client, Response};
use reqwest::header::{ACCEPT, USER_AGENT};
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use url::Url;

use crate::config::{LookupConfig, RateLimits, PROJECT_URL};
use crate::error::LookupError;

/// Identifies one of the four supported outside sources for rate limiting and
/// header construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceId {
    Lrclib,
    MusicBrainz,
    Discogs,
    AcoustId,
}

impl SourceId {
    /// Stable lowercase identifier used in CLI flags and JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lrclib => "lrclib",
            Self::MusicBrainz => "musicbrainz",
            Self::Discogs => "discogs",
            Self::AcoustId => "acoustid",
        }
    }

    /// Human-readable display name for plain-word error messages.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Lrclib => "LRCLIB",
            Self::MusicBrainz => "MusicBrainz",
            Self::Discogs => "Discogs",
            Self::AcoustId => "AcoustID",
        }
    }
}

/// How many more times a request is made after a source says it is being
/// asked too fast.
pub const RATE_LIMIT_RETRIES: u32 = 3;

/// The longest wait before asking again, whatever the source asks for.
pub const MAX_RETRY_WAIT: Duration = Duration::from_secs(20);

/// The first wait before asking again when the source names none; each
/// further wait is twice the last.
pub const DEFAULT_RETRY_WAIT: Duration = Duration::from_secs(2);

/// Shared HTTP client with per-source rate limiting and safe error mapping.
pub struct HttpLayer {
    client: Client,
    rate_limits: RateLimits,
    last_request: Mutex<HashMap<SourceId, Instant>>,
    app_version: String,
    musicbrainz_contact: Option<String>,
    /// How many more times a rate-limited request is made: none when no
    /// interval is configured (a local test server answers once).
    retries: u32,
}

impl HttpLayer {
    /// Builds the blocking HTTP client from `config`.
    pub fn new(config: &LookupConfig) -> Result<Self, LookupError> {
        let client = Client::builder()
            .connect_timeout(config.connect_timeout)
            .timeout(config.request_timeout)
            .build()
            .map_err(|e| LookupError::Unreachable {
                source_name: "HTTP client",
                reason: format!("could not initialise HTTP client: {e}"),
            })?;
        Ok(Self {
            client,
            rate_limits: config.rate_limits,
            last_request: Mutex::new(HashMap::new()),
            app_version: config.app_version.clone(),
            musicbrainz_contact: config.credentials.musicbrainz_contact.clone(),
            retries: if config.rate_limits == RateLimits::none() {
                0
            } else {
                RATE_LIMIT_RETRIES
            },
        })
    }

    /// Plain descriptive User-Agent header for `source`.
    ///
    /// MusicBrainz requires the DJ's contact string and returns
    /// [`LookupError::NotConfigured`] if it is absent.
    pub fn user_agent(&self, source: SourceId) -> Result<String, LookupError> {
        match source {
            SourceId::MusicBrainz => {
                let contact = self
                    .musicbrainz_contact
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| LookupError::NotConfigured {
                        source_name: source.display_name(),
                        detail: "set WRECKORDBOX_MUSICBRAINZ_CONTACT or configure MusicBrainz in Preferences > Sources".to_owned(),
                    })?;
                Ok(format!("wreckordbox/{} ({contact})", self.app_version))
            }
            SourceId::Lrclib => {
                if let Some(contact) = self
                    .musicbrainz_contact
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Ok(format!("wreckordbox/{} ({contact})", self.app_version))
                } else {
                    Ok(format!("wreckordbox/{} ({PROJECT_URL})", self.app_version))
                }
            }
            SourceId::Discogs => Ok(format!("wreckordbox/{} +{PROJECT_URL}", self.app_version)),
            SourceId::AcoustId => Ok(format!("wreckordbox/{} ({PROJECT_URL})", self.app_version)),
        }
    }

    /// Minimum spacing configured for `source`.
    #[must_use]
    pub const fn interval_for(&self, source: SourceId) -> Duration {
        match source {
            SourceId::Lrclib => self.rate_limits.lrclib,
            SourceId::MusicBrainz => self.rate_limits.musicbrainz,
            SourceId::Discogs => self.rate_limits.discogs,
            SourceId::AcoustId => self.rate_limits.acoustid,
        }
    }

    /// Waits until `source`'s per-source rate limit allows the next request.
    fn wait_turn(&self, source: SourceId) {
        let min_gap = self.interval_for(source);
        if min_gap.is_zero() {
            return;
        }
        let mut guard = self
            .last_request
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = Instant::now();
        if let Some(prev) = guard.get(&source).copied() {
            let elapsed = now.saturating_duration_since(prev);
            if let Some(remaining) = min_gap.checked_sub(elapsed) {
                std::thread::sleep(remaining);
            }
        }
        guard.insert(source, Instant::now());
    }

    /// Sends an HTTP GET and decodes a JSON response body.
    pub fn get_json<T: DeserializeOwned>(
        &self,
        source: SourceId,
        url: &Url,
        extra_headers: &[(&str, &str)],
        treat_503_as_rate_limit: bool,
    ) -> Result<T, LookupError> {
        let ua = self.user_agent(source)?;
        with_retries(self.retries, DEFAULT_RETRY_WAIT, || {
            self.wait_turn(source);
            let mut req = self
                .client
                .get(url.clone())
                .header(USER_AGENT, ua.as_str())
                .header(ACCEPT, "application/json");
            for &(name, value) in extra_headers {
                req = req.header(name, value);
            }
            let response = req
                .send()
                .map_err(|err| map_transport_error(source, &err))?;
            decode_json_response(source, response, treat_503_as_rate_limit)
        })
    }

    /// Sends an HTTP POST with `application/x-www-form-urlencoded` fields and
    /// decodes a JSON response body.
    pub fn post_form_json<T: DeserializeOwned>(
        &self,
        source: SourceId,
        url: &Url,
        form: &[(&str, String)],
        extra_headers: &[(&str, &str)],
    ) -> Result<T, LookupError> {
        let ua = self.user_agent(source)?;
        with_retries(self.retries, DEFAULT_RETRY_WAIT, || {
            self.wait_turn(source);
            let mut req = self
                .client
                .post(url.clone())
                .header(USER_AGENT, ua.as_str())
                .header(ACCEPT, "application/json")
                .form(form);
            for &(name, value) in extra_headers {
                req = req.header(name, value);
            }
            let response = req
                .send()
                .map_err(|err| map_transport_error(source, &err))?;
            decode_json_response(source, response, false)
        })
    }
}

/// Runs `request`, and when the source answers that it is being asked too
/// fast, waits and asks again: up to `retries` more times, each after the
/// source's own `Retry-After` (never longer than [`MAX_RETRY_WAIT`]) or,
/// when it gives none, a wait that starts at `first_wait` and doubles.
/// Only a rate limit is retried; every other answer is returned as is.
fn with_retries<T>(
    retries: u32,
    first_wait: Duration,
    mut request: impl FnMut() -> Result<T, LookupError>,
) -> Result<T, LookupError> {
    let mut attempt = 0;
    loop {
        match request() {
            Err(LookupError::RateLimited {
                retry_after_secs, ..
            }) if attempt < retries => {
                let wait = retry_after_secs
                    .map_or(first_wait * 2_u32.pow(attempt), Duration::from_secs)
                    .min(MAX_RETRY_WAIT);
                std::thread::sleep(wait);
                attempt += 1;
            }
            other => return other,
        }
    }
}

fn map_transport_error(source: SourceId, err: &reqwest::Error) -> LookupError {
    // Never include `err.to_string()` because reqwest includes the full URL.
    let reason = if err.is_timeout() {
        "request timed out".to_owned()
    } else if err.is_connect() {
        "could not connect to host".to_owned()
    } else {
        "network request failed".to_owned()
    };
    LookupError::Unreachable {
        source_name: source.display_name(),
        reason,
    }
}

fn decode_json_response<T: DeserializeOwned>(
    source: SourceId,
    response: Response,
    treat_503_as_rate_limit: bool,
) -> Result<T, LookupError> {
    let status = response.status();
    if status == StatusCode::TOO_MANY_REQUESTS
        || (treat_503_as_rate_limit && status == StatusCode::SERVICE_UNAVAILABLE)
    {
        let retry_after_secs = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        return Err(LookupError::RateLimited {
            source_name: source.display_name(),
            retry_after_secs,
        });
    }
    if status == StatusCode::NOT_FOUND {
        return Err(LookupError::NotFound {
            source_name: source.display_name(),
        });
    }
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return Err(LookupError::Unreachable {
            source_name: source.display_name(),
            reason: format!(
                "source rejected the configured credentials (HTTP {})",
                status.as_u16()
            ),
        });
    }
    if !status.is_success() {
        return Err(LookupError::Unreachable {
            source_name: source.display_name(),
            reason: format!("HTTP {}", status.as_u16()),
        });
    }
    response
        .json::<T>()
        .map_err(|err| LookupError::BadResponse {
            source_name: source.display_name(),
            reason: format!("invalid JSON: {err}"),
        })
}

/// Joins `base` and `path` into a [`Url`], reporting a plain unreachable error
/// when `base` is absent (for example in test mode without a local server URL).
pub fn endpoint_url(source: SourceId, base: Option<&str>, path: &str) -> Result<Url, LookupError> {
    let raw = base.map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
        LookupError::Unreachable {
            source_name: source.display_name(),
            reason: "no base URL configured (network access is disabled in test mode without a local test server)".to_owned(),
        }
    })?;
    let trimmed = raw.trim_end_matches('/');
    let suffix = path.trim_start_matches('/');
    Url::parse(&format!("{trimmed}/{suffix}")).map_err(|e| LookupError::Unreachable {
        source_name: source.display_name(),
        reason: format!("invalid base URL: {e}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limited(retry_after_secs: Option<u64>) -> LookupError {
        LookupError::RateLimited {
            source_name: "MusicBrainz",
            retry_after_secs,
        }
    }

    #[test]
    fn a_rate_limited_request_is_asked_again_until_it_answers() {
        let mut asked = 0;
        let answer = with_retries(3, Duration::from_millis(1), || {
            asked += 1;
            if asked < 3 {
                Err(limited(None))
            } else {
                Ok(asked)
            }
        });
        assert!(matches!(answer, Ok(3)), "asked {asked} times");
    }

    #[test]
    fn it_gives_up_after_the_allowed_retries_and_retries_nothing_else() {
        let mut asked = 0;
        let answer: Result<(), _> = with_retries(2, Duration::from_millis(1), || {
            asked += 1;
            Err(limited(None))
        });
        assert!(matches!(answer, Err(LookupError::RateLimited { .. })));
        assert_eq!(asked, 3);

        let mut asked = 0;
        let answer: Result<(), _> = with_retries(2, Duration::from_millis(1), || {
            asked += 1;
            Err(LookupError::NotFound {
                source_name: "MusicBrainz",
            })
        });
        assert!(matches!(answer, Err(LookupError::NotFound { .. })));
        assert_eq!(asked, 1);
    }
}
