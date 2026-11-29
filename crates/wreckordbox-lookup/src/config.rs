//! Configuration, credentials, base URLs and per-source rate limits.
//!
//! Secret fields are redacted in [`Debug`] output so they cannot leak into
//! logs or test failure messages.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// Default base URL for LRCLIB (`https://lrclib.net`).
pub const DEFAULT_LRCLIB_URL: &str = "https://lrclib.net";
/// Default base URL for MusicBrainz (`https://musicbrainz.org`).
pub const DEFAULT_MUSICBRAINZ_URL: &str = "https://musicbrainz.org";
/// Default base URL for Discogs API (`https://api.discogs.com`).
pub const DEFAULT_DISCOGS_URL: &str = "https://api.discogs.com";
/// Default base URL for AcoustID API (`https://api.acoustid.org`).
pub const DEFAULT_ACOUSTID_URL: &str = "https://api.acoustid.org";

/// Public project URL used in User-Agent strings when no contact string is required.
pub const PROJECT_URL: &str = "https://github.com/The-Greg-O/wreckordbox";

/// Test-mode environment flag shared with the rest of wreckordbox. When set
/// and non-empty, default internet base URLs are disabled so tests never reach
/// the real network accidentally.
pub const TEST_MODE_ENV: &str = "RBXPORT_TEST";

/// Base URL override environment variables (used by tests to point at local fake servers).
pub const LRCLIB_URL_ENV: &str = "WRECKORDBOX_LOOKUP_LRCLIB_URL";
pub const MUSICBRAINZ_URL_ENV: &str = "WRECKORDBOX_LOOKUP_MUSICBRAINZ_URL";
pub const DISCOGS_URL_ENV: &str = "WRECKORDBOX_LOOKUP_DISCOGS_URL";
pub const ACOUSTID_URL_ENV: &str = "WRECKORDBOX_LOOKUP_ACOUSTID_URL";
/// Optional override for the `fpcalc` binary path (used by tests).
pub const FPCALC_ENV: &str = "WRECKORDBOX_FPCALC";

/// Source credential environment variable names (matching `wreckordbox-sources`).
pub const MUSICBRAINZ_CONTACT_ENV: &str = "WRECKORDBOX_MUSICBRAINZ_CONTACT";
pub const ACOUSTID_KEY_ENV: &str = "WRECKORDBOX_ACOUSTID_KEY";
pub const ACOUSTID_USER_KEY_ENV: &str = "WRECKORDBOX_ACOUSTID_USER_KEY";
pub const DISCOGS_TOKEN_ENV: &str = "WRECKORDBOX_DISCOGS_TOKEN";

/// Default minimum intervals between requests to each source, honouring each
/// source's published rate-limiting documentation:
/// - MusicBrainz: 1 req/s (`https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting`)
/// - LRCLIB: 200–500 ms recommended delay between requests (`https://lrclib.net/docs`)
/// - Discogs: 60 req/min authenticated (`https://www.discogs.com/developers/`)
/// - AcoustID: 3 req/s (`https://acoustid.org/webservice`)
pub const DEFAULT_MUSICBRAINZ_INTERVAL: Duration = Duration::from_millis(1000);
pub const DEFAULT_LRCLIB_INTERVAL: Duration = Duration::from_millis(500);
pub const DEFAULT_DISCOGS_INTERVAL: Duration = Duration::from_millis(1000);
pub const DEFAULT_ACOUSTID_INTERVAL: Duration = Duration::from_millis(350);

/// Default network timeouts for blocking HTTP requests.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Per-source API credentials and contact settings.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SourceCredentials {
    /// MusicBrainz contact string (email address or project URL) for User-Agent.
    pub musicbrainz_contact: Option<String>,
    /// Discogs personal access token.
    pub discogs_token: Option<String>,
    /// AcoustID application key (`client`).
    pub acoustid_key: Option<String>,
    /// AcoustID user key (optional until 2027-01-01).
    pub acoustid_user_key: Option<String>,
}

impl fmt::Debug for SourceCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redact = |v: &Option<String>| {
            if v.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                "[REDACTED]"
            } else {
                "(unset)"
            }
        };
        f.debug_struct("SourceCredentials")
            .field("musicbrainz_contact", &redact(&self.musicbrainz_contact))
            .field("discogs_token", &redact(&self.discogs_token))
            .field("acoustid_key", &redact(&self.acoustid_key))
            .field("acoustid_user_key", &redact(&self.acoustid_user_key))
            .finish()
    }
}

/// Base URLs for each source. `None` disables a source in test mode when no
/// local fake server override was configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceUrls {
    pub lrclib: Option<String>,
    pub musicbrainz: Option<String>,
    pub discogs: Option<String>,
    pub acoustid: Option<String>,
}

impl Default for SourceUrls {
    fn default() -> Self {
        Self {
            lrclib: Some(DEFAULT_LRCLIB_URL.to_owned()),
            musicbrainz: Some(DEFAULT_MUSICBRAINZ_URL.to_owned()),
            discogs: Some(DEFAULT_DISCOGS_URL.to_owned()),
            acoustid: Some(DEFAULT_ACOUSTID_URL.to_owned()),
        }
    }
}

/// Minimum spacing between consecutive HTTP requests to each source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimits {
    pub lrclib: Duration,
    pub musicbrainz: Duration,
    pub discogs: Duration,
    pub acoustid: Duration,
}

impl Default for RateLimits {
    fn default() -> Self {
        Self {
            lrclib: DEFAULT_LRCLIB_INTERVAL,
            musicbrainz: DEFAULT_MUSICBRAINZ_INTERVAL,
            discogs: DEFAULT_DISCOGS_INTERVAL,
            acoustid: DEFAULT_ACOUSTID_INTERVAL,
        }
    }
}

impl RateLimits {
    /// Zero intervals for unit tests that target a local fake server.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            lrclib: Duration::ZERO,
            musicbrainz: Duration::ZERO,
            discogs: Duration::ZERO,
            acoustid: Duration::ZERO,
        }
    }
}

/// Complete configuration for a [`crate::LookupClient`].
#[derive(Debug, Clone)]
pub struct LookupConfig {
    pub credentials: SourceCredentials,
    pub urls: SourceUrls,
    pub rate_limits: RateLimits,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
    /// Program name or path for Chromaprint `fpcalc`.
    pub fpcalc: PathBuf,
    /// Application version used in `User-Agent: wreckordbox/<version>`.
    pub app_version: String,
}

impl Default for LookupConfig {
    fn default() -> Self {
        Self {
            credentials: SourceCredentials::default(),
            urls: SourceUrls::default(),
            rate_limits: RateLimits::default(),
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            fpcalc: PathBuf::from("fpcalc"),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }
}

impl LookupConfig {
    /// Loads configuration from environment variables and, for any credential
    /// not set in the environment, from the DJ's per-user `sources.json` file
    /// (`wreckordbox-sources`).
    ///
    /// When `RBXPORT_TEST` is set and non-empty:
    /// - `wreckordbox_sources::sources_file()` will not read the user's real
    ///   configuration directory unless `WRECKORDBOX_SOURCES_FILE` or
    ///   `WRECKORDBOX_CONFIG_DIR` is explicitly set.
    /// - Default public internet URLs are NOT used; only sources with an
    ///   explicit `WRECKORDBOX_LOOKUP_*_URL` override are reachable, and rate
    ///   limits default to zero so tests run quickly against local fake servers.
    #[must_use]
    pub fn from_env() -> Self {
        let stored = wreckordbox_sources::sources_file()
            .and_then(|path| wreckordbox_sources::env_vars(&path).ok())
            .unwrap_or_default();
        Self::from_env_and_stored(|name| std::env::var_os(name), &stored)
    }

    /// Pure version of [`Self::from_env`] for unit tests.
    #[must_use]
    pub fn from_env_and_stored(
        env: impl Fn(&str) -> Option<OsString>,
        stored: &BTreeMap<String, String>,
    ) -> Self {
        let non_empty_env = |name: &str| -> Option<String> {
            env(name)
                .and_then(|v| v.into_string().ok())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let cred = |name: &str| -> Option<String> {
            non_empty_env(name).or_else(|| {
                stored
                    .get(name)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            })
        };
        let test_mode = non_empty_env(TEST_MODE_ENV).is_some();
        let resolve_url = |env_name: &str, default: &str| -> Option<String> {
            if let Some(custom) = non_empty_env(env_name) {
                Some(custom)
            } else if test_mode {
                None
            } else {
                Some(default.to_owned())
            }
        };
        let fpcalc =
            non_empty_env(FPCALC_ENV).map_or_else(|| PathBuf::from("fpcalc"), PathBuf::from);

        Self {
            credentials: SourceCredentials {
                musicbrainz_contact: cred(MUSICBRAINZ_CONTACT_ENV),
                discogs_token: cred(DISCOGS_TOKEN_ENV),
                acoustid_key: cred(ACOUSTID_KEY_ENV),
                acoustid_user_key: cred(ACOUSTID_USER_KEY_ENV),
            },
            urls: SourceUrls {
                lrclib: resolve_url(LRCLIB_URL_ENV, DEFAULT_LRCLIB_URL),
                musicbrainz: resolve_url(MUSICBRAINZ_URL_ENV, DEFAULT_MUSICBRAINZ_URL),
                discogs: resolve_url(DISCOGS_URL_ENV, DEFAULT_DISCOGS_URL),
                acoustid: resolve_url(ACOUSTID_URL_ENV, DEFAULT_ACOUSTID_URL),
            },
            rate_limits: if test_mode {
                RateLimits::none()
            } else {
                RateLimits::default()
            },
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            fpcalc,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }
}
