# wreckordbox-intensity

[Crate index](../README.md) · [Sidecar](../wreckordbox-sidecar/README.md) · [Service](../wreckordbox-service/README.md)

Intensity: a Measurement of how hard a track hits and how that changes over its length. A summary (the track at its hardest, 0 to 1), a curve with one point a second and, for a track with a beat grid, a curve with one point a bar.

It stands beside the tempo, key and waveform analysis (`rbl-analysis`) and changes none of it. It reads audio through the same decoder (`rbl_audio::MonoStream`), so a time here is a time on the beat grid's timeline. It knows nothing of the Library, the Sidecar or the service: audio in, a value out. The Library service records the value as a Fact of the built-in kind `intensity` (`crates/wreckordbox-service/src/intensity.rs`).

## Start here

[`src/lib.rs`](src/lib.rs) holds the value's shape, the weights and scales, and `combine`, the one place the terms become Intensity. [`src/loudness.rs`](src/loudness.rs) is the K-weighting filter and gated loudness. [`src/analyser.rs`](src/analyser.rs) is the two passes over the audio and the curves.

## The method (version 3)

Five terms. Four are measured from the audio for every point of a curve; the fifth comes from the beat grid:

| term | what it is | unit | centre | spread | weight |
|---|---|---|---|---|---|
| `loudness` | K-weighted loudness after ITU-R BS.1770 / EBU R128, the two channels summed: short-term, over the point's three seconds | LUFS | -7 | 2.5 | 0.30 |
| `kick` | flux from 20 to 150 Hz, summed per second | flux per second | 20.2 | 3.9 | 0.15 |
| `attack` | flux from 150 to 2500 Hz | flux per second | 22.6 | 2.4 | 0.30 |
| `bright` | flux from 2500 to 11000 Hz | flux per second | 19.5 | 3.5 | 0.15 |
| `tempo` | the grid's tempo (four beats to its median bar), doubled under 90 | BPM | 128 | 12 | 0.10 |

**Flux** is how much the spectrum rises. Hann frames of 2048 samples at 44.1 kHz begin every 10 ms; a frame's flux in a band is the mean over the band's bins of `max(0, ln(1 + 1000 g m) - ln(1 + 1000 g m_before))`, where `m` is the bin's magnitude (1 for a full-scale sine) in the mix `(left + right) / sqrt 2`, and `g = 10^((-8 - I) / 20)` brings a track of integrated loudness `I` to -8 LUFS. So the master's level is taken out of the flux and enters through `loudness` alone: a decibel of master level moves a mid-scale value about 0.04.

Each term is `(value - centre) / spread`, held within -4 and 2 (the tempo term within -2 and 2, and 0 with no grid). The weighted sum `raw` becomes `1 / (1 + exp(-(raw + 0.3) / 0.55))`. The constants are in `src/lib.rs` and nowhere else, and are stored in every value (`method`) beside each feature's curve, so the combination can be redone with other weights without reading the audio again. They are fixed: nothing is fitted per Library, so the scale is absolute. A house and techno Library spreads over about 0.25 to 0.85.

The **time curve** has a point a second, each measured over the three seconds centred on it. The **per-bar curve** measures each bar over its own span.

The **summary** (`summary.intensity`) is the time curve's 90th percentile: the track at its hardest, which an intro or a breakdown does not pull down. Beside it: `mean` (the curve's mean), `low` (its 10th percentile), the integrated loudness (gated as BS.1770 says), the loudest three seconds, and `tempo_bpm` (the grid's tempo as the grid has it; `null` with no grid).

Every curve is made from **cells**, the audio every 0.2 s (its loudness and the flux summed in each band), which are stored in the value (`cells`). A point or bar takes each cell by how much of it it covers. So the value for another beat grid (its bars, and its tempo term, which moves the time curve and the summary) comes from the stored value without the audio (`Intensity::with_bars`); `grid` names the grid the value was made with (`grid_of`, a hash of the bar starts).

## Contracts

- **Deterministic.** The same audio gives the same value, byte for byte as JSON, however the audio is cut into pieces on the way in. No randomness, no clock, no threads inside a measurement; stored numbers are rounded.
- **Two passes.** The flux needs the track's integrated loudness, so the audio is passed twice: `Analyser::weigh`, then `Analyser::spectra`. `measure_file` decodes the file twice; `measure_mono` takes a signal held in memory. A second pass of another length is refused (`Invalid::Changed`).
- **Any sample rate, nothing resampled.** The windows are scaled, so the constants hold: the frame is as long in seconds at every rate (to the nearest length the transform is quick at) and begins every 10 ms, and the bands are the same hertz. The same band-limited audio measures the same at 22.05, 32, 44.1, 48, 88.2 and 96 kHz (`tests/robustness.rs`).
- **Mono and stereo only.** A file of more channels is refused (`MeasureError::Channels`). A mono file is heard from both speakers: it measures as the same audio in both channels of a stereo file; audio in one channel only is 3 dB quieter.
- **Short files and silence.** A last loudness block shorter than 100 ms counts; a clip shorter than a spectral frame has a loudness and no flux. Silence measures next to nothing (0.0025); a track that is silence throughout has its flux taken with no gain.
- **Valid or nothing.** A sample that is not a number fails the measurement (`Invalid::NonFinite`); `Intensity::check` is what a value must pass to be recorded or reused.
- **Cost.** 0.26 s for five minutes of 44.1 kHz stereo WAV on one core of an Apple M5, release build, both decodings included (the `timing` example). Compressed formats add their decoding, twice.
- **Bounded memory.** One packet of audio and a few spectral frames are held at a time. What is kept per track is one number per 100 ms and four per cell.
- **`METHOD_VERSION`** changes whenever the same audio would measure differently. A value of another version does not read as this version's (its features differ), and the service measures again when a stored value is of another version. Version 2 summed five features on straight lines and summarised by the mean; its values sat between about 0.63 and 0.87 and are not comparable with version 3's.
- **Bars and tempo** come from the bar starts the caller passes (the service reads them from the track's analysis file). No grid: `bars` is `null` and the tempo term is 0.
- **Synthetic audio only in tests.** `tests/common/mod.rs` generates soft, dark and hard, bright signals whose answer is known by construction. No test reads a real track.

## Run focused checks

```sh
cargo test -p wreckordbox-intensity
cargo run --release -p wreckordbox-intensity --example timing     # seconds of work per minute of generated audio
```
