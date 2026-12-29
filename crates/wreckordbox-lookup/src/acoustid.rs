//! AcoustID audio fingerprint lookup client (`https://acoustid.org/webservice`).
//!
//! Uses an external Chromaprint `fpcalc` binary on `PATH` (never vendors or
//! builds Chromaprint). Reports plainly when `fpcalc` is unavailable or when
//! the audio file is missing.
//!
//! Sends the API key and fingerprint in a `POST` form body (recommended by
//! AcoustID for long fingerprints and keeps the key out of request URLs).
//! Rate limit: 3 requests/second (enforced at 350 ms).

use std::path::Path;
use std::process::Command;

use serde::Deserialize;
use serde_json::{json, Map};

use crate::error::LookupError;
use crate::http::{endpoint_url, HttpLayer, SourceId};
use crate::FetchedCandidate;

const MUSICBRAINZ_WEB_BASE: &str = "https://musicbrainz.org";
const ACOUSTID_WEB_BASE: &str = "https://acoustid.org";

#[derive(Debug, Deserialize)]
struct FpcalcJson {
    duration: f64,
    fingerprint: String,
}

#[derive(Debug, Deserialize)]
struct LookupResponse {
    status: String,
    #[serde(default)]
    error: Option<AcoustIdApiError>,
    #[serde(default)]
    results: Vec<AcoustIdResult>,
}

#[derive(Debug, Deserialize)]
struct AcoustIdApiError {
    #[serde(default)]
    code: Option<u32>,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Deserialize)]
struct AcoustIdResult {
    id: String,
    #[serde(default)]
    score: f64,
    #[serde(default)]
    recordings: Vec<AcoustIdRecording>,
}

#[derive(Debug, Deserialize)]
struct AcoustIdRecording {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    artists: Vec<AcoustIdArtist>,
    #[serde(default)]
    releases: Vec<AcoustIdRelease>,
}

#[derive(Debug, Deserialize)]
struct AcoustIdArtist {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct AcoustIdRelease {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    date: Option<AcoustIdDate>,
}

#[derive(Debug, Deserialize)]
struct AcoustIdDate {
    year: Option<u16>,
    month: Option<u8>,
    day: Option<u8>,
}

/// Looks up `audio_path` via Chromaprint `fpcalc` and the AcoustID web service.
pub fn lookup(
    http: &HttpLayer,
    base_url: Option<&str>,
    app_key: Option<&str>,
    user_key: Option<&str>,
    fpcalc_program: &Path,
    audio_path: Option<&Path>,
    date: &str,
) -> Result<Vec<FetchedCandidate>, LookupError> {
    let app_key = app_key
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| LookupError::NotConfigured {
            source_name: SourceId::AcoustId.display_name(),
            detail: "set WRECKORDBOX_ACOUSTID_KEY or configure AcoustID in Preferences > Sources"
                .to_owned(),
        })?;

    let audio_path = audio_path
        .filter(|p| !p.as_os_str().is_empty() && p.is_file())
        .ok_or_else(|| LookupError::Unavailable {
            source_name: SourceId::AcoustId.display_name(),
            reason: "the track's audio file is not available for fingerprinting".to_owned(),
        })?;

    let (duration_secs, fingerprint) = run_fpcalc(fpcalc_program, audio_path)?;
    let url = endpoint_url(SourceId::AcoustId, base_url, "v2/lookup")?;

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "track duration is a positive number of seconds"
    )]
    let whole_secs = duration_secs.round().max(0.0) as u64;
    let mut form: Vec<(&str, String)> = vec![
        ("client", app_key.to_owned()),
        ("duration", whole_secs.to_string()),
        ("fingerprint", fingerprint),
        ("meta", "recordings releases".to_owned()),
        ("format", "json".to_owned()),
    ];
    if let Some(user) = user_key.map(str::trim).filter(|s| !s.is_empty()) {
        form.push(("user", user.to_owned()));
    }

    let response: LookupResponse = http.post_form_json(SourceId::AcoustId, &url, &form, &[])?;
    if response.status != "ok" {
        if let Some(api_err) = response.error {
            // AcoustID error code 4 = invalid API key, code 6 = rate limit exceeded.
            if api_err.code == Some(6) || api_err.message.to_lowercase().contains("rate") {
                return Err(LookupError::RateLimited {
                    source_name: SourceId::AcoustId.display_name(),
                    retry_after_secs: None,
                });
            }
            return Err(LookupError::Unreachable {
                source_name: SourceId::AcoustId.display_name(),
                reason: if api_err.message.trim().is_empty() {
                    "AcoustID returned an error".to_owned()
                } else {
                    api_err.message.trim().to_owned()
                },
            });
        }
        return Err(LookupError::BadResponse {
            source_name: SourceId::AcoustId.display_name(),
            reason: format!("unexpected status {:?}", response.status),
        });
    }

    let mut out = Vec::new();
    for result in response.results {
        for rec in result.recordings {
            let title = rec
                .title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let artists: Vec<&str> = rec
                .artists
                .iter()
                .map(|a| a.name.trim())
                .filter(|s| !s.is_empty())
                .collect();
            let (Some(title), false) = (title, artists.is_empty()) else {
                continue;
            };
            let artist = artists.join(", ");

            let mut candidate = Map::new();
            candidate.insert("artist".to_owned(), json!(artist));
            candidate.insert("title".to_owned(), json!(title));
            if let Some(dur) = rec.duration.filter(|d| d.is_finite() && *d > 0.0) {
                candidate.insert("duration".to_owned(), json!(dur.round()));
            }
            if let Some(release) = rec.releases.first() {
                if let Some(rel_title) = release
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    candidate.insert("release".to_owned(), json!(rel_title));
                }
                if let Some(rel_date) = release.date.as_ref().and_then(format_date) {
                    candidate.insert("release_date".to_owned(), json!(rel_date));
                }
            }
            if !rec.id.trim().is_empty() {
                candidate.insert("recording_id".to_owned(), json!(rec.id.trim()));
            }
            candidate.insert("acoustid".to_owned(), json!(result.id));
            candidate.insert("score".to_owned(), json!(result.score));

            let address = if rec.id.trim().is_empty() {
                format!("{ACOUSTID_WEB_BASE}/track/{}", result.id.trim())
            } else {
                format!("{MUSICBRAINZ_WEB_BASE}/recording/{}", rec.id.trim())
            };

            out.push(FetchedCandidate {
                source: SourceId::AcoustId.as_str().to_owned(),
                address,
                date: date.to_owned(),
                candidate,
            });
        }
    }

    if out.is_empty() {
        return Err(LookupError::NotFound {
            source_name: SourceId::AcoustId.display_name(),
        });
    }
    Ok(out)
}

fn run_fpcalc(program: &Path, audio_path: &Path) -> Result<(f64, String), LookupError> {
    let output = Command::new(program)
        .arg("-json")
        .arg(audio_path)
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                LookupError::Unavailable {
                    source_name: SourceId::AcoustId.display_name(),
                    reason: "fingerprinting is unavailable: `fpcalc` was not found on PATH"
                        .to_owned(),
                }
            } else {
                LookupError::Unavailable {
                    source_name: SourceId::AcoustId.display_name(),
                    reason: format!("fingerprinting is unavailable: could not run `fpcalc`: {err}"),
                }
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        let reason = if detail.is_empty() {
            format!(
                "fingerprinting failed: `fpcalc` exited with status {}",
                output.status
            )
        } else {
            format!("fingerprinting failed: `fpcalc` said: {detail}")
        };
        return Err(LookupError::Unavailable {
            source_name: SourceId::AcoustId.display_name(),
            reason,
        });
    }

    let stdout = String::from_utf8(output.stdout).map_err(|_| LookupError::Unavailable {
        source_name: SourceId::AcoustId.display_name(),
        reason: "fingerprinting failed: `fpcalc` output was not UTF-8".to_owned(),
    })?;

    if let Ok(parsed) = serde_json::from_str::<FpcalcJson>(&stdout) {
        if parsed.duration.is_finite()
            && parsed.duration > 0.0
            && !parsed.fingerprint.trim().is_empty()
        {
            return Ok((parsed.duration, parsed.fingerprint.trim().to_owned()));
        }
    }

    // Fallback for plain `KEY=VALUE` output if `-json` is ignored by a wrapper.
    let mut duration: Option<f64> = None;
    let mut fingerprint: Option<String> = None;
    for line in stdout.lines() {
        if let Some(val) = line.strip_prefix("DURATION=") {
            duration = val.trim().parse::<f64>().ok();
        } else if let Some(val) = line.strip_prefix("FINGERPRINT=") {
            let fp = val.trim();
            if !fp.is_empty() {
                fingerprint = Some(fp.to_owned());
            }
        }
    }
    match (duration.filter(|d| d.is_finite() && *d > 0.0), fingerprint) {
        (Some(dur), Some(fp)) => Ok((dur, fp)),
        _ => Err(LookupError::Unavailable {
            source_name: SourceId::AcoustId.display_name(),
            reason: "fingerprinting failed: could not parse `fpcalc` output".to_owned(),
        }),
    }
}

fn format_date(date: &AcoustIdDate) -> Option<String> {
    let year = date.year.filter(|y| *y > 0)?;
    match (date.month.filter(|m| *m > 0), date.day.filter(|d| *d > 0)) {
        (Some(m), Some(d)) => Some(format!("{year:04}-{m:02}-{d:02}")),
        (Some(m), None) => Some(format!("{year:04}-{m:02}")),
        _ => Some(format!("{year:04}")),
    }
}
