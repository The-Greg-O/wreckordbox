//! The model behind a Sound profile, and the measuring done with it.
//!
//! [`wreckordbox_sound`] is everything about a Sound profile that needs no
//! model: the windows, the spectrogram, the stored shape, the similarity.
//! This crate is the rest, and it is used only by the `wreckordbox` CLI and
//! `wreckordbox-mcp`, never by the Library service (ADR 0010):
//!
//! - [`OnnxEmbedder`]: the exported CLAP audio encoder run through ONNX
//!   Runtime on the CPU;
//! - [`model`]: where the model file lives, where it is fetched from on
//!   first use, and how it is checked;
//! - [`measuring`]: what a client does to measure tracks: asks the service
//!   which need it, decodes and embeds each, and hands each profile back
//!   to be recorded.

pub mod measuring;
pub mod model;
mod onnx;

pub use onnx::{OnnxEmbedder, DIMENSIONS_KEY, MODEL_KEY};
