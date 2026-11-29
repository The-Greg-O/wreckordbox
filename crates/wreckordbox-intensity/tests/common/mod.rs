//! Generated audio whose quiet and loud, sparse and busy stretches are
//! known by construction.
#![allow(dead_code)]

pub const RATE: u32 = 44_100;

fn frames(seconds: f64) -> usize {
    (seconds * f64::from(RATE)) as usize
}

fn sine(out: &mut [f32], hz: f64, amplitude: f32) {
    for (i, sample) in out.iter_mut().enumerate() {
        *sample +=
            (i as f64 * 2.0 * std::f64::consts::PI * hz / f64::from(RATE)).sin() as f32 * amplitude;
    }
}

/// A burst at `at` seconds that dies away over `length` seconds: a sine at
/// `hz`, or noise when `hz` is zero.
fn hit(out: &mut [f32], at: f64, length: f64, hz: f64, amplitude: f32) {
    let start = frames(at);
    let n = frames(length);
    let mut noise: u32 = 0x1234_5678;
    for i in 0..n {
        let Some(sample) = out.get_mut(start + i) else {
            break;
        };
        let decay = 1.0 - i as f32 / n as f32;
        let wave = if hz > 0.0 {
            (i as f64 * 2.0 * std::f64::consts::PI * hz / f64::from(RATE)).sin() as f32
        } else {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (noise >> 8) as f32 / 8_388_608.0 - 1.0
        };
        *sample += wave * decay * decay * amplitude;
    }
}

/// A faint held note with a soft tick every two seconds.
pub fn quiet_sparse(seconds: f64) -> Vec<f32> {
    let mut out = vec![0.0; frames(seconds)];
    sine(&mut out, 220.0, 0.02);
    let mut at = 0.5;
    while at < seconds {
        hit(&mut out, at, 0.02, 1_000.0, 0.04);
        at += 2.0;
    }
    out
}

/// A kick on every beat at `bpm`, a noise hat on every sixteenth and a
/// held bass note, `gain` times as loud as the full-strength pattern.
pub fn loud_busy_at(seconds: f64, bpm: f64, gain: f32) -> Vec<f32> {
    let mut out = vec![0.0; frames(seconds)];
    sine(&mut out, 55.0, 0.2 * gain);
    let beat = 60.0 / bpm;
    let mut at = 0.0;
    let mut sixteenth = 0;
    while at < seconds {
        if sixteenth % 4 == 0 {
            hit(&mut out, at, 0.15, 60.0, 0.6 * gain);
        }
        hit(&mut out, at, 0.03, 0.0, 0.2 * gain);
        sixteenth += 1;
        at = f64::from(sixteenth) * beat / 4.0;
    }
    out
}

pub fn loud_busy(seconds: f64) -> Vec<f32> {
    loud_busy_at(seconds, 128.0, 1.0)
}

pub fn joined(parts: &[Vec<f32>]) -> Vec<f32> {
    parts.concat()
}

/// Writes interleaved samples as a WAV file of `channels` channels at
/// `rate`: 16-bit integer, or 32-bit float when `float`.
pub fn write_wav(
    path: &std::path::Path,
    rate: u32,
    channels: u16,
    interleaved: &[f32],
    float: bool,
) {
    let width: u16 = if float { 4 } else { 2 };
    let data_len = u32::try_from(interleaved.len() * usize::from(width)).unwrap();
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&(if float { 3_u16 } else { 1_u16 }).to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(channels * width)).to_le_bytes());
    out.extend_from_slice(&(channels * width).to_le_bytes());
    out.extend_from_slice(&(width * 8).to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in interleaved {
        if float {
            out.extend_from_slice(&sample.to_le_bytes());
        } else {
            let value = (sample.clamp(-1.0, 1.0) * 32_767.0) as i16;
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    std::fs::write(path, out).unwrap();
}

/// A burst of a rich note at `at`: every harmonic of `hz` up to 9 kHz,
/// falling off slowly, struck at once and dying over `length` seconds.
fn stab(out: &mut [f32], at: f64, length: f64, hz: f64, amplitude: f32) {
    let start = frames(at);
    let n = frames(length);
    let harmonics = (9_000.0 / hz) as usize;
    for i in 0..n {
        let Some(sample) = out.get_mut(start + i) else {
            break;
        };
        let decay = 1.0 - i as f32 / n as f32;
        let t = i as f64 / f64::from(RATE);
        let mut wave = 0.0_f64;
        for harmonic in 1..=harmonics {
            let h = harmonic as f64;
            wave += (2.0 * std::f64::consts::PI * hz * h * t).sin() / h.sqrt();
        }
        *sample += wave as f32 * decay * decay * amplitude;
    }
}

/// A hard, bright loop at `bpm`, mastered about as loud as a club track:
/// a kick that sweeps down on every beat, a noise hat on every sixteenth,
/// a noise clap on the off-beats, a rich stab on every eighth and a held
/// bass note, clipped, times `gain`.
pub fn hard_bright(seconds: f64, bpm: f64, gain: f32) -> Vec<f32> {
    let mut out = vec![0.0; frames(seconds)];
    sine(&mut out, 55.0, 0.2);
    let beat = 60.0 / bpm;
    let mut sixteenth = 0;
    loop {
        let at = f64::from(sixteenth) * beat / 4.0;
        if at >= seconds {
            break;
        }
        if sixteenth % 4 == 0 {
            for (hz, amplitude) in [(50.0, 1.2), (75.0, 0.9), (100.0, 0.7), (130.0, 0.5)] {
                hit(&mut out, at, 0.18, hz, amplitude);
            }
            hit(&mut out, at, 0.02, 0.0, 0.6);
        }
        if sixteenth % 8 == 4 {
            hit(&mut out, at, 0.12, 0.0, 0.8);
        }
        if sixteenth % 2 == 0 {
            stab(&mut out, at, 0.1, 220.0, 0.12);
        }
        hit(&mut out, at, 0.05, 0.0, 0.45);
        sixteenth += 1;
    }
    for sample in &mut out {
        *sample = sample.clamp(-0.95, 0.95) * gain;
    }
    out
}

/// A soft, dark loop at `bpm`: a low note that swells in on every beat and
/// a quiet held chord, nothing above a few hundred hertz and nothing that
/// strikes.
pub fn soft_dark(seconds: f64, bpm: f64) -> Vec<f32> {
    let mut out = vec![0.0; frames(seconds)];
    sine(&mut out, 110.0, 0.05);
    sine(&mut out, 165.0, 0.04);
    let beat = 60.0 / bpm;
    let n = frames(beat);
    let mut at = 0.0;
    while at < seconds {
        let start = frames(at);
        for i in 0..n {
            let Some(sample) = out.get_mut(start + i) else {
                break;
            };
            // Swells over a third of the beat and dies over the rest.
            let x = i as f32 / n as f32;
            let swell = (x * 3.0).min(1.0) * (1.0 - x);
            *sample += (i as f64 * 2.0 * std::f64::consts::PI * 70.0 / f64::from(RATE)).sin()
                as f32
                * swell
                * 0.15;
        }
        at += beat;
    }
    out
}

/// Where the bars of a grid at `bpm` begin, for `seconds` of audio.
pub fn bars_at(bpm: f64, seconds: f64) -> Vec<f64> {
    let bar = 240.0 / bpm;
    (0..)
        .map(|i| f64::from(i) * bar)
        .take_while(|start| *start < seconds)
        .collect()
}
