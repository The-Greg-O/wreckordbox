//! Where the sound model's file lives, where it comes from and how it is
//! checked.
//!
//! The model is never part of the repository or the app. On first use the
//! process that measures (the `wreckordbox` CLI, or `wreckordbox-mcp`)
//! fetches it from one configured address into wreckordbox's data folder,
//! checks its SHA-256, and says plainly what it is fetching and how big it
//! is. The Library service never does any of this (ADR 0010).
//!
//! What is configured, each from the environment first and then from
//! [`CONFIG_FILE`] in wreckordbox's configuration folder:
//!
//! | what | environment | file |
//! |---|---|---|
//! | a model file to use as it is; nothing is fetched or checked | [`MODEL_ENV`] | `path` |
//! | where to fetch the model from: an `https://` address, or a file on this machine | [`URL_ENV`] | `url` |
//! | the SHA-256 the fetched file must have; left out, [`EXPORT_SHA256`] | [`SHA256_ENV`] | `sha256` |

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// The model's file name in the data folder's [`FOLDER`].
pub const FILE_NAME: &str = "clap-music-speech-audio.onnx";
/// The folder of wreckordbox's data folder that models are kept in.
pub const FOLDER: &str = "models";
/// A model file to use as it is.
pub const MODEL_ENV: &str = "WRECKORDBOX_SOUND_MODEL";
/// Where to fetch the model from.
pub const URL_ENV: &str = "WRECKORDBOX_SOUND_MODEL_URL";
/// The SHA-256 the fetched file must have.
pub const SHA256_ENV: &str = "WRECKORDBOX_SOUND_MODEL_SHA256";
/// The configuration folder, as the Sources file takes it.
pub const CONFIG_DIR_ENV: &str = "WRECKORDBOX_CONFIG_DIR";
/// The file of wreckordbox's configuration folder that says the same.
pub const CONFIG_FILE: &str = "sound-model.json";
/// What the model is, for a person.
pub const DESCRIPTION: &str =
    "the audio encoder of LAION-CLAP, music-and-speech checkpoint (code Apache-2.0, weights CC0)";
/// The SHA-256 of the file `scripts/sound/export_clap_onnx.py` made for
/// the trial the model was chosen on: what a fetched file must match
/// unless another is configured.
pub const EXPORT_SHA256: &str = include_str!("export.sha256");
/// About how big that file is, in bytes: said before a fetch whose server
/// does not say.
pub const EXPORT_BYTES: u64 = 279_978_513;

/// Why there is no model to measure with.
#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("the sound model {0} is not a file")]
    NotAFile(PathBuf),
    #[error("{0} cannot be read as sound model settings: {1}")]
    Settings(PathBuf, String),
    #[error(
        "the sound model is not on this machine and there is nowhere to keep it: set WRECKORDBOX_DATA_DIR to wreckordbox's data folder, or {MODEL_ENV} to a copy of the model file"
    )]
    NoDataFolder,
    #[error(
        "the sound model is not on this machine ({0}) and no address to fetch it from is configured. Set {URL_ENV} (or \"url\" in {CONFIG_FILE} in wreckordbox's configuration folder) to where {FILE_NAME} is hosted, or {MODEL_ENV} to a copy of the file. It is {DESCRIPTION}, about 280 MB; scripts/sound/export_clap_onnx.py makes one."
    )]
    NotConfigured(PathBuf),
    #[error("the sound model cannot be fetched from {0}: only an https:// address or a file on this machine is used")]
    Address(String),
    #[error("fetching the sound model from {0} failed: {1}")]
    Fetch(String, String),
    #[error(
        "the file fetched from {address} is not the sound model expected: its SHA-256 is {got}, not {expected}. Nothing was kept."
    )]
    Mismatch {
        address: String,
        expected: String,
        got: String,
    },
    #[error("the sound model could not be kept at {0}: {1}")]
    Io(PathBuf, String),
}

/// What is configured about the model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// A model file to use as it is.
    pub path: Option<PathBuf>,
    /// Where to fetch the model from.
    pub url: Option<String>,
    /// The SHA-256 the fetched file must have, in hexadecimal.
    pub sha256: Option<String>,
}

impl Settings {
    /// The settings of this process: [`CONFIG_FILE`], then the environment
    /// over it.
    ///
    /// # Errors
    ///
    /// When the file is there and is not what it should be.
    pub fn load() -> Result<Self, ModelError> {
        let env = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        let mut settings = match config_file() {
            Some(file) if file.is_file() => {
                let text = std::fs::read_to_string(&file)
                    .map_err(|error| ModelError::Settings(file.clone(), error.to_string()))?;
                serde_json::from_str::<Self>(&text)
                    .map_err(|error| ModelError::Settings(file, error.to_string()))?
            }
            _ => Self::default(),
        };
        if let Some(path) = env(MODEL_ENV) {
            settings.path = Some(PathBuf::from(path));
        }
        if let Some(url) = env(URL_ENV) {
            settings.url = Some(url.to_string_lossy().into_owned());
        }
        if let Some(sha256) = env(SHA256_ENV) {
            settings.sha256 = Some(sha256.to_string_lossy().into_owned());
        }
        Ok(settings)
    }

    /// The SHA-256 a fetched file must have.
    #[must_use]
    pub fn expected_sha256(&self) -> String {
        self.sha256
            .as_deref()
            .unwrap_or(EXPORT_SHA256)
            .trim()
            .to_ascii_lowercase()
    }
}

/// [`CONFIG_FILE`] in wreckordbox's configuration folder: [`CONFIG_DIR_ENV`]
/// when set; none under test mode otherwise, so a test never reads the
/// installed app's; else the platform's configuration folder's
/// `wreckordbox`.
#[must_use]
pub fn config_file() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(CONFIG_DIR_ENV).filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir).join(CONFIG_FILE));
    }
    if std::env::var_os("RBXPORT_TEST").is_some_and(|value| !value.is_empty()) {
        return None;
    }
    dirs::config_dir().map(|dir| dir.join("wreckordbox").join(CONFIG_FILE))
}

/// The folder models are kept in: [`FOLDER`] of wreckordbox's data folder.
/// `None` when there is no data folder (test mode without
/// `WRECKORDBOX_DATA_DIR`).
#[must_use]
pub fn models_dir() -> Option<PathBuf> {
    rbl_db::library_copy::data_dir().map(|dir| dir.join(FOLDER))
}

fn megabytes(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{bytes} bytes")
    } else {
        format!("{} MB", (bytes + 500_000) / 1_000_000)
    }
}

fn hex(digest: &[u8]) -> String {
    use std::fmt::Write as _;
    digest.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn sha256_of(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut block = vec![0_u8; 1 << 20];
    loop {
        let read = file.read(&mut block)?;
        if read == 0 {
            break;
        }
        hasher.update(&block[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

/// The file beside a kept model that says which SHA-256 it was checked to
/// have, so it is not read whole again on every use.
fn marker(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".sha256");
    PathBuf::from(name)
}

/// The model file to measure with, fetched first if it is not here yet.
/// `dir` is where a fetched model is kept ([`models_dir`]); `say` is told,
/// in sentences for a person, what is being fetched, how big it is and
/// from where.
///
/// # Errors
///
/// When there is no model here and none can be fetched, or what was
/// fetched is not the file expected.
pub fn ensure(
    settings: &Settings,
    dir: Option<&Path>,
    say: &mut dyn FnMut(&str),
) -> Result<PathBuf, ModelError> {
    if let Some(path) = &settings.path {
        return if path.is_file() {
            Ok(path.clone())
        } else {
            Err(ModelError::NotAFile(path.clone()))
        };
    }
    let dir = dir.ok_or(ModelError::NoDataFolder)?;
    let file = dir.join(FILE_NAME);
    let expected = settings.expected_sha256();
    let io = |error: std::io::Error| ModelError::Io(file.clone(), error.to_string());
    if file.is_file() {
        let checked = std::fs::read_to_string(marker(&file)).ok();
        if checked.as_deref().map(str::trim) == Some(expected.as_str()) {
            return Ok(file);
        }
        // Put there by hand, or checked against another SHA-256.
        if sha256_of(&file).map_err(io)? == expected {
            std::fs::write(marker(&file), &expected).map_err(io)?;
            return Ok(file);
        }
    }
    let Some(address) = settings
        .url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
    else {
        return Err(ModelError::NotConfigured(file));
    };
    std::fs::create_dir_all(dir).map_err(io)?;
    let part = dir.join(format!("{FILE_NAME}.part"));
    let got = fetch(address, &part, &file, say).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })?;
    if got != expected {
        let _ = std::fs::remove_file(&part);
        return Err(ModelError::Mismatch {
            address: address.to_owned(),
            expected,
            got,
        });
    }
    std::fs::rename(&part, &file).map_err(io)?;
    std::fs::write(marker(&file), &expected).map_err(io)?;
    say(&format!(
        "Fetched the sound model and checked it (SHA-256 {expected})."
    ));
    Ok(file)
}

/// Copies what is at `address` to `part`, and answers its SHA-256.
fn fetch(
    address: &str,
    part: &Path,
    file: &Path,
    say: &mut dyn FnMut(&str),
) -> Result<String, ModelError> {
    let failed = |why: String| ModelError::Fetch(address.to_owned(), why);
    let announce = |say: &mut dyn FnMut(&str), bytes: Option<u64>| {
        say(&format!(
            "Fetching the sound model: {DESCRIPTION}, {} from {address} into {}. This happens once.",
            bytes.map_or_else(|| format!("about {}", megabytes(EXPORT_BYTES)), megabytes),
            file.display()
        ));
    };
    let (mut source, bytes): (Box<dyn Read>, Option<u64>) = if address.starts_with("https://") {
        let client = reqwest::blocking::Client::builder()
            .user_agent(concat!("wreckordbox/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(std::time::Duration::from_secs(30))
            // The file is large: no limit on the whole transfer.
            .timeout(None)
            .build()
            .map_err(|error| failed(error.to_string()))?;
        let response = client
            .get(address)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|error| failed(error.without_url().to_string()))?;
        let bytes = response.content_length();
        (Box::new(response), bytes)
    } else if address.contains("://") && !address.starts_with("file://") {
        return Err(ModelError::Address(address.to_owned()));
    } else {
        let path = Path::new(address.strip_prefix("file://").unwrap_or(address));
        let source = std::fs::File::open(path).map_err(|error| failed(error.to_string()))?;
        let bytes = source.metadata().ok().map(|metadata| metadata.len());
        (Box::new(source), bytes)
    };
    announce(say, bytes);
    let io = |error: std::io::Error| ModelError::Io(part.to_path_buf(), error.to_string());
    let mut out = std::io::BufWriter::new(std::fs::File::create(part).map_err(io)?);
    let mut hasher = Sha256::new();
    let mut block = vec![0_u8; 1 << 20];
    let (mut done, mut said) = (0_u64, 0_u64);
    loop {
        let read = source
            .read(&mut block)
            .map_err(|error| failed(error.to_string()))?;
        if read == 0 {
            break;
        }
        hasher.update(&block[..read]);
        out.write_all(&block[..read]).map_err(io)?;
        done += read as u64;
        // A line every 50 MB, so a slow fetch is seen to move.
        if done / 50_000_000 > said {
            said = done / 50_000_000;
            say(&match bytes {
                Some(bytes) => format!("  {} of {}", megabytes(done), megabytes(bytes)),
                None => format!("  {}", megabytes(done)),
            });
        }
    }
    out.flush().map_err(io)?;
    Ok(hex(&hasher.finalize()))
}
