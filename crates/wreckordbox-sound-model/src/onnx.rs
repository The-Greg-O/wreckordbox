//! A sound model run through ONNX Runtime on the CPU.

use std::path::Path;
use std::sync::Mutex;

use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use wreckordbox_sound::mel::{BANDS, FRAMES};
use wreckordbox_sound::{EmbedError, Embedder, SPECTROGRAM_LEN};

/// The metadata entry of a model file that names the model: what is
/// recorded as the model a Sound profile was made with.
pub const MODEL_KEY: &str = "wreckordbox.sound.model";
/// The metadata entry that says how many numbers are in each vector.
pub const DIMENSIONS_KEY: &str = "wreckordbox.sound.dimensions";

/// A model file made by `scripts/sound/export_clap_onnx.py` (or the tiny
/// one tests use, `scripts/sound/make_test_model.py`): it takes
/// `input_features`, a batch of spectrograms `[n, 1, 1001, 64]`, and
/// answers `embedding`, `[n, dimensions]`, each vector of length 1. Its
/// metadata says which model it is ([`MODEL_KEY`], [`DIMENSIONS_KEY`]).
pub struct OnnxEmbedder {
    session: Session,
    model: String,
    dimensions: usize,
}

fn load<T>(error: &ort::Error<T>) -> EmbedError {
    EmbedError::Load(error.to_string())
}

fn run<T>(error: &ort::Error<T>) -> EmbedError {
    EmbedError::Run(error.to_string())
}

/// The runtime's environment: one for the life of the process, which is
/// all the runtime allows, so a second model (or the same one again, as a
/// long-lived MCP server loads it) shares the first's.
fn environment() -> Result<ort::environment::Environment, EmbedError> {
    static ENVIRONMENT: Mutex<Option<ort::environment::Environment>> = Mutex::new(None);
    let mut kept = ENVIRONMENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(environment) = kept.as_ref() {
        return Ok(environment.clone());
    }
    let environment = ort::init()
        .with_name("wreckordbox-sound")
        .with_telemetry(false)
        .build()
        .map_err(|error| load(&error))?;
    *kept = Some(environment.clone());
    Ok(environment)
}

impl OnnxEmbedder {
    /// Loads the model file at `path`. `threads` bounds the CPU threads a
    /// run uses; `None` leaves it to the runtime (every core).
    ///
    /// # Errors
    ///
    /// When the file is not a model the runtime can load, or does not say
    /// which model it is.
    pub fn open(path: &Path, threads: Option<usize>) -> Result<Self, EmbedError> {
        let environment = environment()?;
        // The CPU provider, whatever else the runtime was built with: the
        // same numbers on every machine.
        let mut builder = Session::builder(&environment)
            .map_err(|error| load(&error))?
            .with_optimization_level(GraphOptimizationLevel::All)
            .map_err(|error| load(&error))?;
        if let Some(threads) = threads {
            builder = builder
                .with_intra_threads(threads.max(1))
                .map_err(|error| load(&error))?;
        }
        let session = builder
            .commit_from_file(path)
            .map_err(|error| load(&error))?;
        let (model, dimensions) = {
            let metadata = session.metadata().map_err(|error| load(&error))?;
            (metadata.custom(MODEL_KEY), metadata.custom(DIMENSIONS_KEY))
        };
        let not_ours = || {
            EmbedError::Load(format!(
                "{} is not a wreckordbox sound model: it does not say which model it is ({MODEL_KEY}, {DIMENSIONS_KEY})",
                path.display()
            ))
        };
        let model = model
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(not_ours)?;
        let dimensions = dimensions
            .and_then(|text| text.trim().parse::<usize>().ok())
            .filter(|dimensions| *dimensions > 0)
            .ok_or_else(not_ours)?;
        Ok(Self {
            session,
            model,
            dimensions,
        })
    }
}

impl Embedder for OnnxEmbedder {
    fn model(&self) -> &str {
        &self.model
    }

    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn embed(&mut self, spectrograms: &[f32], count: usize) -> Result<Vec<Vec<f32>>, EmbedError> {
        if spectrograms.len() != count * SPECTROGRAM_LEN {
            return Err(EmbedError::Shape {
                expected: format!("{count} spectrograms"),
                got: format!("{} numbers", spectrograms.len()),
            });
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        let input = Tensor::from_array(([count, 1, FRAMES, BANDS], spectrograms.to_vec()))
            .map_err(|error| run(&error))?;
        let outputs = self
            .session
            .run(ort::inputs!["input_features" => input])
            .map_err(|error| run(&error))?;
        let output = outputs.get("embedding").ok_or_else(|| EmbedError::Shape {
            expected: "an output named embedding".into(),
            got: "none".into(),
        })?;
        let (shape, values) = output
            .try_extract_tensor::<f32>()
            .map_err(|error| run(&error))?;
        if values.len() != count * self.dimensions {
            return Err(EmbedError::Shape {
                expected: format!("{count} vectors of {}", self.dimensions),
                got: format!("{shape:?}"),
            });
        }
        Ok(values
            .chunks_exact(self.dimensions)
            .map(<[f32]>::to_vec)
            .collect())
    }
}
