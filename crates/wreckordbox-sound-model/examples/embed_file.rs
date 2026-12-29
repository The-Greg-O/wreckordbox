//! Measures audio files with the real model and writes each one's window
//! vectors as raw little-endian floats: for checking the Rust route against
//! another implementation, and for timing.
//!
//! `cargo run --release -p wreckordbox-sound-model --example embed_file -- MODEL.onnx OUT_DIR NAME=FILE...`
//!
//! Writes `OUT_DIR/NAME.f32` (the windows' vectors, one after another) and
//! prints, per file, the seconds of audio, the windows, the seconds
//! taken and the seconds of that spent inside the model. Run it by hand;
//! nothing in the test suite uses it.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use std::path::Path;
use std::time::Instant;

use wreckordbox_sound::{measure_file, EmbedError, Embedder};
use wreckordbox_sound_model::OnnxEmbedder;

/// The model, with the time spent inside it counted.
struct Timed {
    inner: OnnxEmbedder,
    seconds: f64,
}

impl Embedder for Timed {
    fn model(&self) -> &str {
        self.inner.model()
    }
    fn dimensions(&self) -> usize {
        self.inner.dimensions()
    }
    fn embed(&mut self, spectrograms: &[f32], count: usize) -> Result<Vec<Vec<f32>>, EmbedError> {
        let started = Instant::now();
        let vectors = self.inner.embed(spectrograms, count);
        self.seconds += started.elapsed().as_secs_f64();
        vectors
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let model = args.next().expect("MODEL.onnx");
    let out = args.next().expect("OUT_DIR");
    let threads = std::env::var("SOUND_THREADS")
        .ok()
        .and_then(|text| text.parse().ok());
    let started = Instant::now();
    let inner = OnnxEmbedder::open(Path::new(&model), threads).expect("the model loads");
    let mut embedder = Timed {
        inner,
        seconds: 0.0,
    };
    println!("model loaded in {:.2} s", started.elapsed().as_secs_f64());
    std::fs::create_dir_all(&out).unwrap();
    for arg in args {
        let (name, file) = arg.split_once('=').expect("NAME=FILE");
        let started = Instant::now();
        embedder.seconds = 0.0;
        match measure_file(Path::new(file), &mut embedder, &|| false) {
            Ok(Some(sound)) => {
                let mut bytes = Vec::new();
                for window in &sound.windows {
                    for value in &window.vector {
                        bytes.extend_from_slice(&value.to_le_bytes());
                    }
                }
                std::fs::write(Path::new(&out).join(format!("{name}.f32")), bytes).unwrap();
                println!(
                    "{name}\t{:.1}\t{}\t{:.3}\t{:.3}",
                    sound.seconds,
                    sound.windows.len(),
                    started.elapsed().as_secs_f64(),
                    embedder.seconds
                );
            }
            Ok(None) => println!("{name}\tstopped"),
            Err(error) => println!("{name}\terror: {error}"),
        }
    }
}
