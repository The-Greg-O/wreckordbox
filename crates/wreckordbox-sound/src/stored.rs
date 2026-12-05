//! A Sound profile as the Sidecar keeps it: a JSON object whose vectors
//! are text, 32-bit floats, little-endian, in base64 ([`ENCODING`]).
//!
//! A vector of 512 numbers is 2,048 bytes and 2,732 characters, about a
//! fifth of the same numbers written out as a JSON array. A track of four
//! and a half minutes (28 windows and the mean) comes to about 80 KB.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::{Invalid, SoundProfile, Window, METHOD_NAME};

/// How every vector of a [`Stored`] is written.
pub const ENCODING: &str = "f32le-base64";

/// What made a value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Method {
    pub name: String,
    pub version: u32,
}

/// Every window of a [`Stored`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredWindows {
    /// Where each window starts, in seconds into the track.
    pub start_seconds: Vec<f64>,
    /// Every window's vector, one after another, in [`ENCODING`].
    pub vectors: String,
}

/// A [`SoundProfile`] as JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    pub method: Method,
    /// The model that heard the track.
    pub model: String,
    pub window_seconds: f64,
    /// Seconds of audio measured.
    pub seconds: f64,
    /// Numbers in each vector.
    pub dimensions: usize,
    /// Always [`ENCODING`].
    pub encoding: String,
    /// The track as a whole: the mean of the windows' vectors.
    pub mean: String,
    pub windows: StoredWindows,
}

impl From<SoundProfile> for Stored {
    fn from(profile: SoundProfile) -> Self {
        Self {
            method: Method {
                name: METHOD_NAME.to_owned(),
                version: profile.method_version,
            },
            window_seconds: profile.window_seconds,
            seconds: profile.seconds,
            dimensions: profile.mean.len(),
            encoding: ENCODING.to_owned(),
            mean: encode_vectors([profile.mean.as_slice()]),
            windows: StoredWindows {
                start_seconds: profile
                    .windows
                    .iter()
                    .map(|window| window.start_seconds)
                    .collect(),
                vectors: encode_vectors(
                    profile
                        .windows
                        .iter()
                        .map(|window| window.vector.as_slice()),
                ),
            },
            model: profile.model,
        }
    }
}

impl TryFrom<Stored> for SoundProfile {
    type Error = Invalid;

    fn try_from(stored: Stored) -> Result<Self, Invalid> {
        let bad = |part: &str| Invalid::Result(part.to_owned());
        if stored.encoding != ENCODING {
            return Err(bad("the encoding"));
        }
        let mean = decode_vectors(&stored.mean, stored.dimensions)
            .filter(|vectors| vectors.len() == 1)
            .and_then(|mut vectors| vectors.pop())
            .ok_or_else(|| bad("the mean"))?;
        let vectors = decode_vectors(&stored.windows.vectors, stored.dimensions)
            .filter(|vectors| vectors.len() == stored.windows.start_seconds.len())
            .ok_or_else(|| bad("the windows"))?;
        let profile = SoundProfile {
            model: stored.model,
            method_version: stored.method.version,
            window_seconds: stored.window_seconds,
            seconds: stored.seconds,
            mean,
            windows: stored
                .windows
                .start_seconds
                .into_iter()
                .zip(vectors)
                .map(|(start_seconds, vector)| Window {
                    start_seconds,
                    vector,
                })
                .collect(),
        };
        profile.validate()?;
        Ok(profile)
    }
}

/// `vectors`, one after another, as base64 text.
#[must_use]
pub fn encode_vectors<'a>(vectors: impl IntoIterator<Item = &'a [f32]>) -> String {
    let mut bytes = Vec::new();
    for vector in vectors {
        for value in vector {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    STANDARD.encode(bytes)
}

/// The vectors of `dimensions` numbers each that `text` holds. `None` when
/// it is not base64, or not a whole number of such vectors.
#[must_use]
pub fn decode_vectors(text: &str, dimensions: usize) -> Option<Vec<Vec<f32>>> {
    let bytes = STANDARD.decode(text).ok()?;
    let width = dimensions.checked_mul(4)?;
    if width == 0 || bytes.len() % width != 0 {
        return None;
    }
    Some(
        bytes
            .chunks_exact(width)
            .map(|vector| {
                vector
                    .chunks_exact(4)
                    .map(|four| f32::from_le_bytes([four[0], four[1], four[2], four[3]]))
                    .collect()
            })
            .collect(),
    )
}
