//! Plain-word errors for outside lookup clients.
//!
//! Error messages never include secret credentials (tokens, API keys) or raw
//! request URLs that might carry them.

use thiserror::Error;

/// Errors produced when querying an outside lookup source.
#[derive(Debug, Error)]
pub enum LookupError {
    /// Required credentials or contact settings for this source are missing.
    #[error("{source_name} is not configured: {detail}")]
    NotConfigured {
        source_name: &'static str,
        detail: String,
    },

    /// The source answered cleanly, with no matching results.
    #[error("{source_name} had no matching results")]
    NotFound { source_name: &'static str },

    /// The source asked the client to slow down (HTTP 429 or MusicBrainz 503).
    #[error("{}", rate_limit_message(source_name, *retry_after_secs))]
    RateLimited {
        source_name: &'static str,
        retry_after_secs: Option<u64>,
    },

    /// The source could not be reached, timed out, or returned a server error.
    #[error("{source_name} could not be reached: {reason}")]
    Unreachable {
        source_name: &'static str,
        reason: String,
    },

    /// A local prerequisite (such as `fpcalc` or the track's audio file) is missing.
    #[error("{source_name} is unavailable: {reason}")]
    Unavailable {
        source_name: &'static str,
        reason: String,
    },

    /// The source answered with malformed or unexpected data.
    #[error("{source_name} returned an unreadable response: {reason}")]
    BadResponse {
        source_name: &'static str,
        reason: String,
    },

    /// The caller asked for an invalid source or an empty query.
    #[error("{0}")]
    InvalidRequest(String),
}

impl LookupError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotConfigured { .. } => "not_configured",
            Self::NotFound { .. } => "not_found",
            Self::RateLimited { .. } => "rate_limited",
            Self::Unreachable { .. } => "source_unreachable",
            Self::Unavailable { .. } => "source_unavailable",
            Self::BadResponse { .. } => "bad_response",
            Self::InvalidRequest(_) => "bad_request",
        }
    }
}

fn rate_limit_message(source_name: &'static str, retry_after_secs: Option<u64>) -> String {
    match retry_after_secs {
        Some(secs) => format!("{source_name} rate limited the request; retry after {secs} s"),
        None => format!("{source_name} rate limited the request; try again shortly"),
    }
}
