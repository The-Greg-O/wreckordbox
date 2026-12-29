//! Test signals and a WAV writer. No audio file is kept in the
//! repository: every test makes its own.
#![allow(
    dead_code,
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::io::Write;
use std::path::Path;

/// A steady tone of `hertz` at `rate`, `seconds` long, at a tenth of full scale.
pub fn tone(hertz: f64, rate: u32, seconds: f64) -> Vec<f32> {
    let count = (seconds * f64::from(rate)).round() as usize;
    (0..count)
        .map(|n| (0.1 * (std::f64::consts::TAU * hertz * n as f64 / f64::from(rate)).sin()) as f32)
        .collect()
}

/// Noise that is the same every time, at a tenth of full scale.
pub fn hiss(rate: u32, seconds: f64) -> Vec<f32> {
    let count = (seconds * f64::from(rate)).round() as usize;
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ((state >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 0.2
        })
        .collect()
}

/// Writes 16-bit PCM: `channels` copies of `mono` side by side.
pub fn write_wav(path: &Path, rate: u32, channels: u16, mono: &[f32]) {
    let data_len = u32::try_from(mono.len() * usize::from(channels) * 2).unwrap();
    let mut out = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    out.write_all(b"RIFF").unwrap();
    out.write_all(&(36 + data_len).to_le_bytes()).unwrap();
    out.write_all(b"WAVEfmt ").unwrap();
    out.write_all(&16_u32.to_le_bytes()).unwrap();
    out.write_all(&1_u16.to_le_bytes()).unwrap();
    out.write_all(&channels.to_le_bytes()).unwrap();
    out.write_all(&rate.to_le_bytes()).unwrap();
    out.write_all(&(rate * u32::from(channels) * 2).to_le_bytes())
        .unwrap();
    out.write_all(&(channels * 2).to_le_bytes()).unwrap();
    out.write_all(&16_u16.to_le_bytes()).unwrap();
    out.write_all(b"data").unwrap();
    out.write_all(&data_len.to_le_bytes()).unwrap();
    for sample in mono {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        for _ in 0..channels {
            out.write_all(&value.to_le_bytes()).unwrap();
        }
    }
    out.flush().unwrap();
}
