//! The engine end to end, on a sink with no device behind it.
//!
//! Every one of these drives the same audio callback the real device does, so
//! what they assert about position, seeking and silence is what a deck
//! actually produces.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rbl_deck::{Deck, DeckEvent, Engine, NullSink, Sink, TransportEdge, FADE_FRAMES};

const RATE: u32 = 44_100;

/// Frames in a deck's ring, which is what the engine's own `RING_BLOCKS`
/// times `BLOCK_FRAMES` comes to.
const RING: usize = 16 * 512;

/// A 16-bit PCM WAV, so no fixture file is needed.
fn write_wav(path: &Path, sample_rate: u32, channels: u16, samples: &[f32]) {
    let bits = 16_u16;
    let block_align = channels * bits / 8;
    let byte_rate = sample_rate * u32::from(block_align);
    let data_len = u32::try_from(samples.len() * 2).unwrap();
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}

/// A track whose sample at frame `n` says what `n` is, so a test can read the
/// output and say where in the file it came from.
fn ramp_at(path: &Path, rate: u32, frames: usize) {
    let mut samples = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        // 0.5 at frame 0 rising to 1.0 at the end, in both channels.
        let value = 0.5 + 0.5 * (frame as f32 / frames as f32);
        samples.push(value);
        samples.push(value);
    }
    write_wav(path, rate, 2, &samples);
}

fn ramp(path: &Path, frames: usize) {
    ramp_at(path, RATE, frames);
}

/// A track that is one steady loud value, so any step in the output came from
/// the transport rather than from the music.
///
/// 0.8 is most of full scale: it is what a kick drum is doing at the moment
/// somebody presses pause, and a cut from 0.8 to silence in one sample is the
/// click all of this exists to prevent.
const FLAT: f32 = 0.8;

fn flat(path: &Path, frames: usize) {
    write_wav(path, RATE, 2, &vec![FLAT; frames * 2]);
}

/// The largest jump between neighbouring output samples, on the left channel.
///
/// A click is a discontinuity and nothing else, so this is the whole of what
/// "does it click" means. A fade over `FADE_FRAMES` moves at most one
/// eighty-eighth of full scale a frame, so anything much above that is a step
/// somebody would hear.
fn worst_step(out: &[f32]) -> f32 {
    out.chunks_exact(2)
        .map(|frame| frame[0])
        .collect::<Vec<_>>()
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0_f32, f32::max)
}

/// How long the channel strip takes to go quiet after its input has.
///
/// Its crossovers are four-pole and one of them corners at 300 Hz, and no
/// filter stops faster than a few cycles of its own corner: measured at 186
/// frames, about four milliseconds, from the last audio in to −80 dB out. A
/// real mixer's EQ does the same thing — it is latency, not a defect.
///
/// Measured at 271 frames, about six milliseconds, from the end of a
/// two-millisecond fade to the last sample above −80 dB.
const STRIP_TAIL: usize = 320;

/// The master limiter's lookahead, which delays everything by this much
/// whether it is on or not: 1.5 ms at the harness's rate.
const LIMITER_TAIL: usize = 66;

/// Below this nothing is audible: −80 dB of full scale.
///
/// "Silent" is this rather than a hard zero because the channel strip's
/// filters ring on after the audio into them has stopped — an IIR's tail never
/// truly ends. It is 10,000 times below what the fade it follows started at.
const INAUDIBLE: f32 = 1e-4;

/// The most a fade is allowed to move in one frame, with room for the sample
/// rate conversion, the 16-bit quantisation of the fixture, and the channel
/// strip.
///
/// The strip is flat in level but not in phase, and its four-pole crossovers
/// overshoot the edges of a two-millisecond ramp: 0.0147 measured against the
/// ramp's own 0.0091 a frame. Twice the ramp's slope is the allowance, which
/// is still forty times below the step a real cut would make.
fn step_limit() -> f32 {
    FLAT / f32::from(FADE_FRAMES) * 2.0 + 0.005
}

struct Harness {
    engine: Engine,
    sink: Arc<NullSink>,
    events: Arc<Mutex<Vec<String>>>,
    loaded: Arc<AtomicU32>,
}

fn harness() -> Harness {
    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let loaded = Arc::new(AtomicU32::new(0));
    let seen = Arc::clone(&events);
    let counted = Arc::clone(&loaded);
    let sink_slot: Arc<Mutex<Option<Arc<NullSink>>>> = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&sink_slot);

    let sink_events: rbl_deck::EventSink = Arc::new(move |event: DeckEvent| {
        if matches!(event, DeckEvent::Loaded { .. }) {
            counted.fetch_add(1, Ordering::SeqCst);
        }
        seen.lock().unwrap().push(format!("{event:?}"));
    });
    let engine = Engine::with_sink(
        move |render| {
            let sink = Arc::new(NullSink::new(RATE, render));
            *slot.lock().unwrap() = Some(Arc::clone(&sink));
            Ok(sink as Arc<dyn Sink>)
        },
        &sink_events,
    )
    .expect("engine");
    // The tests measure the decks' own levels: the master's decibel of
    // headroom would put a factor on every figure, so it is opened for them.
    engine.master().set_gain(1.0);

    let sink = sink_slot.lock().unwrap().clone().expect("sink");
    // These tests measure the deck path, and the ramp fixtures run to full
    // scale — over the limiter's ceiling. Off, the limiter is a fixed delay
    // of `LIMITER_TAIL` frames and nothing else; `the_limiter_*` tests turn
    // it back on.
    engine.limiter().set_enabled(false);
    Harness {
        engine,
        sink,
        events,
        loaded,
    }
}

impl Harness {
    /// Waits for the deck to report itself loaded, rather than sleeping a
    /// guessed amount: opening a file is real I/O on another thread.
    fn wait_for_load(&self, count: u32) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.loaded.load(Ordering::SeqCst) < count {
            assert!(
                Instant::now() < deadline,
                "the deck never loaded: {:?}",
                self.events()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Pulls until the deck's position has moved past `frames`, or gives up.
    ///
    /// Yields whenever a pull produced nothing new. A null sink drained in a
    /// tight loop takes the whole core, and the decode thread it is waiting on
    /// gets none of it — which on a loaded machine showed up as this returning
    /// short and the caller asserting against audio that had not arrived yet.
    /// One millisecond is nothing to the common case, where the ring is
    /// already full and the position moves every pull.
    fn play_until(&self, deck: Deck, frames: u64) -> Vec<f32> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut out = Vec::new();
        let mut last = self.position(deck);
        while self.position(deck) < frames {
            out.extend(self.sink.pull(512));
            let at = self.position(deck);
            if at == last {
                std::thread::sleep(Duration::from_millis(1));
            }
            last = at;
            if Instant::now() > deadline {
                break;
            }
        }
        out
    }

    /// `play_until`, pulled no faster than a device would: a debug build of
    /// the key-lock stretcher shifting a whole octave cannot outrun a loop
    /// that pulls as fast as it can, and an underrun is a fade, not a fault.
    fn play_until_paced(&self, deck: Deck, frames: u64) -> Vec<f32> {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut out = Vec::new();
        let mut next = Instant::now();
        while self.position(deck) < frames && Instant::now() < deadline {
            let now = Instant::now();
            if now < next {
                std::thread::sleep(next - now);
            }
            out.extend(self.sink.pull(512));
            next += Duration::from_micros(512 * 1_000_000 / u64::from(RATE));
        }
        out
    }

    fn position(&self, deck: Deck) -> u64 {
        match deck {
            Deck::A => self.engine.snapshot().a.position_frames,
            Deck::B => self.engine.snapshot().b.position_frames,
        }
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

#[test]
fn a_loaded_deck_reports_its_length_and_stays_silent_until_it_is_played() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);

    let snapshot = h.engine.snapshot();
    assert!(snapshot.a.loaded);
    assert_eq!(snapshot.a.total_frames, u64::from(RATE));
    assert!(!snapshot.a.playing);
    // Choosing a track must not make a sound, and a stopped device must not
    // even be pulled.
    assert!(!h.sink.running());
    assert!(h.sink.pull(256).iter().all(|s| *s == 0.0));
    assert_eq!(h.position(Deck::A), 0);
}

#[test]
fn rapid_loads_leave_only_the_newest_request_installed() {
    let dir = tempfile::tempdir().unwrap();
    let brief = dir.path().join("brief.wav");
    let long = dir.path().join("long.wav");
    ramp(&brief, RATE as usize);
    ramp(&long, RATE as usize * 3);

    let h = harness();
    // Browser selection can outrun disk opening by several tracks. Each new
    // request invalidates every older decoder result before it can replace
    // the deck, even when the same worker already started opening one.
    for request in 1..=25 {
        let path = if request % 2 == 0 { &brief } else { &long };
        h.engine.load_as(Deck::A, path, request);
    }

    let deadline = Instant::now() + Duration::from_secs(5);
    while h.engine.snapshot().a.load_id != 25 {
        assert!(
            Instant::now() < deadline,
            "the newest load never landed: {:?}",
            h.events()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let newest = h.engine.snapshot().a;
    assert!(newest.loaded);
    assert_eq!(newest.load_id, 25);
    assert_eq!(newest.total_frames, u64::from(RATE) * 3);

    // Give every queued command time to finish; none may overwrite request 25
    // after the interface has already begun acting on it.
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(h.engine.snapshot().a.load_id, 25);
    assert_eq!(h.engine.snapshot().a.total_frames, u64::from(RATE) * 3);
}

#[test]
fn playing_moves_the_clock_and_produces_the_files_own_audio() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);
    assert!(h.sink.running(), "playing must start the device");

    let audio = h.play_until(Deck::A, 4_096);
    assert!(h.position(Deck::A) >= 4_096, "the clock did not advance");
    // The ramp starts at 0.5; silence here would mean the ring never filled.
    let peak = audio.iter().fold(0.0_f32, |a, s| a.max(s.abs()));
    assert!(peak > 0.45, "peak was {peak}");
}

#[test]
fn a_start_held_for_the_beat_is_silent_for_exactly_that_long_and_then_sounds() {
    // Quantized play on a synced deck: the first sound lands the asked-for
    // number of output frames after the press, to the frame, and the clock
    // stands still until then.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    // Off the start of the file, so the first frame played is not itself 0.
    h.engine.seek_frames(Deck::A, 2_048);
    std::thread::sleep(Duration::from_millis(50));
    h.engine.play_after(Deck::A, 1_300);
    assert!(h.sink.running(), "a held start still needs the device");
    assert!(
        h.engine.snapshot().a.playing,
        "the transport is playing, on hold"
    );
    assert_eq!(h.engine.snapshot().a.start_in_frames, 1_300);

    // Three callbacks of 512: the first two and 276 frames of the third are
    // silence, and the clock has not moved.
    let mut out = Vec::new();
    for _ in 0..2 {
        out.extend(h.sink.pull(512));
    }
    assert!(
        out.iter().all(|s| *s == 0.0),
        "sound before the wait was over"
    );
    assert_eq!(
        h.position(Deck::A),
        2_048,
        "the clock moved during the wait"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut third = h.sink.pull(512);
    let mut retried = false;
    while third.iter().all(|s| *s == 0.0) && Instant::now() < deadline {
        // The ring may not have filled yet after the seek; the wait is over
        // either way, so what comes next is the first sound.
        retried = true;
        std::thread::sleep(Duration::from_millis(2));
        third = h.sink.pull(512);
    }
    assert_eq!(h.engine.snapshot().a.start_in_frames, 0);
    let first_sound = third.chunks_exact(2).position(|f| f[0] != 0.0);
    assert!(
        first_sound.is_some(),
        "no sound after the wait: {:?}",
        h.events()
    );
    // When the third pull was the one the wait ran out in, the source starts
    // 276 frames into it. The master limiter adds its fixed lookahead before
    // that first audible frame, with a couple of frames for the fade-in.
    if !retried {
        let at = first_sound.unwrap();
        let expected = 276 + LIMITER_TAIL;
        assert!(
            (expected..=expected + 2).contains(&at),
            "the first sound was {at} frames in, not {expected}"
        );
    }
    assert!(
        h.position(Deck::A) > 2_048,
        "the clock did not move once the wait was over"
    );

    // A pause clears a wait that has not run out.
    h.engine.play_after(Deck::A, 100_000);
    h.engine.pause(Deck::A);
    assert_eq!(h.engine.snapshot().a.start_in_frames, 0);
}

#[test]
fn pausing_stops_the_clock_and_the_device() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize * 2);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);
    h.play_until(Deck::A, 2_048);

    h.engine.pause(Deck::A);
    let at = h.position(Deck::A);
    assert!(!h.sink.running(), "pausing must stop the device");

    // The stream is pulled a moment longer so the deck can fade out — see
    // `LINGER` — and what comes out of it is the fade and then silence.
    let tail = h.sink.pull(2_048);
    let fade = usize::from(FADE_FRAMES);
    assert!(
        tail.get((fade + STRIP_TAIL + LIMITER_TAIL) * 2..)
            .is_some_and(|rest| rest.iter().all(|s| s.abs() < INAUDIBLE)),
        "the deck was still sounding after the fade",
    );
    // The playhead moved by the fade and no further.
    assert!(
        h.position(Deck::A) - at <= u64::from(FADE_FRAMES),
        "the playhead ran on to {} from {at}",
        h.position(Deck::A),
    );
    // And it stays down: the linger is a fade, not a reprieve.
    assert!(h.sink.pull(4_096).iter().all(|s| *s == 0.0));
}

#[test]
fn a_seek_lands_exactly_rather_than_playing_what_was_already_decoded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    // Four seconds, so a seek is far past anything the ring can hold.
    ramp(&path, RATE as usize * 4);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);
    h.play_until(Deck::A, 2_048);

    let target = u64::from(RATE) * 3;
    h.engine.seek_frames(Deck::A, target);
    // The clock says so at once, before a frame of the new position is played.
    assert_eq!(h.position(Deck::A), target);

    let audio = h.play_until(Deck::A, target + 2_048);
    assert!(
        h.position(Deck::A) >= target,
        "the deck went backwards after a seek"
    );

    // Three seconds into a four-second ramp is 0.875, not the 0.5 the ring was
    // holding from the start of the track. Stale blocks would show up here.
    let played: Vec<f32> = audio.into_iter().filter(|s| *s != 0.0).collect();
    let last = played
        .iter()
        .rev()
        .take(512)
        .fold(0.0_f32, |a, s| a.max(*s));
    assert!(last > 0.8, "after seeking to 3 s the audio was at {last}");
}

#[test]
fn every_jump_lands_on_the_frame_it_asked_for_wherever_it_came_from() {
    // The seek is coarse and then decoded forward, because the demuxer's
    // accurate mode reads the file from a point it knows — seconds, on a long
    // track. What that must not cost is exactness, in either direction: a
    // coarse seek that overshoots is stepped back from, and a format that
    // overshoots anyway pays for the accurate seek instead. The ramp says
    // where audio came from, so a landing that is out reads as a wrong value.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    let frames = RATE as usize * 20;
    ramp(&path, frames);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);
    h.play_until(Deck::A, 2_048);

    // Forwards to the far end, back to the start, and about the middle.
    for seconds in [19_u64, 1, 10, 2] {
        let target = u64::from(RATE) * seconds;
        h.engine.seek_frames(Deck::A, target);
        assert_eq!(
            h.position(Deck::A),
            target,
            "the clock did not take the seek"
        );

        // Pulled with the decode thread given room to refill, because a null
        // sink drained flat out outruns any decoder.
        let mut out = Vec::new();
        for _ in 0..40 {
            out.extend(h.sink.pull(512));
            std::thread::sleep(Duration::from_millis(2));
        }
        let left: Vec<f32> = out.chunks_exact(2).map(|frame| frame[0]).collect();

        // The end of what came back, against where the playhead says it came
        // from. Not the join — the channel strip's filters smear it, so there
        // is no silent frame to find the new audio by — and not the target
        // either, since the deck has played on since it landed there.
        let heard = left
            .get(left.len().saturating_sub(256)..)
            .expect("nothing was played after the seek")
            .iter()
            .fold(0.0_f32, |a, s| a.max(*s));
        let at = h.position(Deck::A);
        assert!(
            at >= target && at < target + u64::from(RATE),
            "seeking to {seconds} s left the playhead at {at}, not near {target}",
        );
        let want = 0.5 + 0.5 * (at as f32 / frames as f32);
        assert!(
            (heard - want).abs() < 0.01,
            "after seeking to {seconds} s the audio was {heard}, not {want}",
        );
    }
}

#[test]
fn a_seek_while_paused_moves_the_playhead_without_starting_the_device() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize * 2);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);

    h.engine.seek_ms(Deck::A, 1_000.0);
    assert_eq!(h.position(Deck::A), u64::from(RATE));
    assert!(!h.sink.running());
}

#[test]
fn a_track_that_ends_stops_the_deck_rather_than_running_on() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("short.wav");
    ramp(&path, 8_000);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);

    let deadline = Instant::now() + Duration::from_secs(5);
    while h.engine.snapshot().a.playing && Instant::now() < deadline {
        h.sink.pull(512);
    }
    assert!(
        !h.engine.snapshot().a.playing,
        "the deck never stopped at the end"
    );
    assert!(
        h.position(Deck::A) >= 7_500,
        "it stopped at {}",
        h.position(Deck::A)
    );
    // Told apart from a pause, so the interface can go on to the next track.
    assert!(h.engine.snapshot().a.played_out);
}

#[test]
fn a_pause_is_not_playing_out_and_a_restart_clears_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("short.wav");
    ramp(&path, 8_000);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);
    h.sink.pull(512);
    h.engine.pause(Deck::A);
    let paused = h.engine.snapshot().a;
    assert!(!paused.playing);
    assert!(!paused.played_out, "a pause read as the end of the track");

    h.engine.play(Deck::A);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !h.engine.snapshot().a.played_out && Instant::now() < deadline {
        h.sink.pull(512);
    }
    assert!(h.engine.snapshot().a.played_out);
    // PLAY at the end starts the track over: no longer stopped at its end.
    h.engine.play(Deck::A);
    assert!(!h.engine.snapshot().a.played_out);
}

#[test]
fn moving_the_master_level_does_not_step() {
    // The level is read once a callback and used for the whole of it, so a
    // hand on the fader arrives as a staircase eleven milliseconds wide —
    // audible on anything loud, and a click on a fast move. Smoothed per
    // frame, the largest step is a fraction of what an ear picks out.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flat.wav");
    flat(&path, RATE as usize * 2);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);
    // Past the fade in, so what is left is the fader and nothing else.
    h.play_until(Deck::A, RING as u64 + 4_096);

    let mut out = Vec::new();
    // Slammed from full to silence and back, a buffer apart: the worst a hand
    // can do, and further than a hand can actually move.
    for level in [0.0_f32, 1.0, 0.2, 1.0] {
        h.engine.master().set_gain(level);
        out.extend(h.sink.pull(512));
    }
    let worst = worst_step(&out);
    assert!(worst < step_limit(), "the level stepped by {worst}");
}

#[test]
fn the_two_decks_are_independent_and_sum() {
    let dir = tempfile::tempdir().unwrap();
    let one = dir.path().join("one.wav");
    let two = dir.path().join("two.wav");
    write_wav(&one, RATE, 2, &vec![0.4_f32; 44_100 * 2]);
    write_wav(&two, RATE, 2, &vec![0.4_f32; 44_100 * 2]);

    let h = harness();
    h.engine.load(Deck::A, &one);
    h.engine.load(Deck::B, &two);
    h.wait_for_load(2);

    h.engine.play(Deck::A);
    let only_a = h.play_until(Deck::A, 4_096);
    // Past the start, where the strip's crossovers overshoot the immediate
    // step from silence: this is about the level, not the onset.
    let a_peak = only_a
        .iter()
        .skip_while(|s| s.abs() < INAUDIBLE)
        .skip(STRIP_TAIL * 2)
        .fold(0.0_f32, |acc, s| acc.max(s.abs()));
    assert!((a_peak - 0.4).abs() < 0.02, "one deck peaked at {a_peak}");

    h.engine.play(Deck::B);
    let both = h.play_until(Deck::B, 4_096);
    let sum_peak = both.iter().fold(0.0_f32, |acc, s| acc.max(s.abs()));
    assert!(sum_peak > 0.7, "two decks summed to {sum_peak}");
    // And B's clock ran on its own rather than following A's.
    assert!(h.position(Deck::B) > 0);
    assert!(h.position(Deck::A) > h.position(Deck::B));
}

#[test]
fn the_device_stops_when_the_last_deck_pauses() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.engine.load(Deck::B, &path);
    h.wait_for_load(2);

    h.engine.play(Deck::A);
    h.engine.play(Deck::B);
    assert!(h.sink.running());
    h.engine.pause(Deck::A);
    // One deck still playing: the device stays up.
    assert!(h.sink.running());
    h.engine.pause(Deck::B);
    assert!(
        !h.sink.running(),
        "an idle app must not keep the device running"
    );
}

#[test]
fn a_file_that_cannot_be_decoded_reports_an_error_and_leaves_the_deck_empty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.txt");
    std::fs::write(&path, b"not audio").unwrap();

    let h = harness();
    h.engine.load(Deck::A, &path);

    let deadline = Instant::now() + Duration::from_secs(5);
    while h.events().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    let events = h.events();
    assert!(events.iter().any(|e| e.contains("Error")), "{events:?}");
    assert!(!h.engine.snapshot().a.loaded);
    // And play on an empty deck does nothing at all.
    h.engine.play(Deck::A);
    assert!(!h.engine.snapshot().a.playing);
    assert!(!h.sink.running());
}

/// The budget for a track to be audible after it is asked for, in
/// milliseconds. From the plan's M7-P6 list.
const LOAD_TO_AUDIO_MS: u128 = 200;

#[test]
#[ignore = "environment-sensitive: a real 200ms load-to-audio budget, dependent on real disk/decode speed"]
fn a_track_is_audible_within_the_load_budget() {
    // Load to sound, on the same path the interface uses: `load` returns
    // immediately and the decode thread opens the file, so what is measured is
    // the whole of it — the open, the first blocks, and the fade in.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize * 30);

    let h = harness();
    let asked = Instant::now();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut heard = None;
    while heard.is_none() && Instant::now() < deadline {
        if h.sink.pull(512).iter().any(|s| s.abs() > 0.01) {
            heard = Some(asked.elapsed());
        }
    }
    let took = heard.expect("the deck never made a sound").as_millis();
    assert!(took <= LOAD_TO_AUDIO_MS, "load to audio took {took} ms");
}

#[test]
#[ignore = "environment-sensitive: the decode thread must keep a real-time ring ahead of the pulls; on a saturated runner the playhead measured 1.33 for 1.5"]
fn a_deck_played_fast_covers_more_of_the_track_in_the_same_time() {
    // What a tempo control is for. The playhead is in track time, so at +50%
    // the same number of output frames has to cover half as much again of the
    // file — and at −25%, three quarters of it.
    for (tempo, expected) in [(1.5_f32, 1.5_f64), (0.75, 0.75)] {
        for master_tempo in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("ramp.wav");
            ramp(&path, RATE as usize * 20);

            let h = harness();
            h.engine.load(Deck::A, &path);
            h.wait_for_load(1);
            h.engine.set_master_tempo(Deck::A, master_tempo);
            h.engine.set_tempo(Deck::A, tempo);
            h.engine.play(Deck::A);

            // A fixed number of output frames, and where the playhead
            // reached. Pulled at a third of a device's rate: drained faster
            // than the decode thread can stretch, the ring empties and the
            // playhead measures how fast the test ran rather than the deck.
            // At the device's own rate that happened about one run in three
            // with the rest of this suite running alongside; the ratio does
            // not depend on the pull rate, only on the ring never running dry.
            let pulls = 60;
            for _ in 0..pulls {
                h.sink.pull(512);
                std::thread::sleep(Duration::from_millis(36));
            }
            let covered = h.position(Deck::A) as f64;
            let out = f64::from(pulls * 512);
            let ratio = covered / out;
            assert!(
                (ratio - expected).abs() < 0.15,
                "at {tempo}x with master tempo {master_tempo} the playhead \
                 covered {ratio:.2} of the track per frame played, not {expected}",
            );
        }
    }
}

#[test]
fn master_tempo_holds_the_pitch_and_without_it_the_pitch_moves() {
    // The difference between the two, measured on the audio rather than
    // asserted: a tone through the deck at +50%, counted by its zero
    // crossings. With the key lock it is the same tone; without it, it is a
    // record played fast.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tone.wav");
    tone(&path, RATE as usize * 10);

    let mut heard = Vec::new();
    for master_tempo in [true, false] {
        let h = harness();
        h.engine.load(Deck::A, &path);
        h.wait_for_load(1);
        h.engine.set_master_tempo(Deck::A, master_tempo);
        h.engine.set_tempo(Deck::A, 1.5);
        h.engine.play(Deck::A);

        // Pulled at about the rate a device would: drained faster than the
        // decode thread can fill the stretcher, most of it would be silence
        // and there would be too little tone to measure.
        let mut out = Vec::new();
        for _ in 0..80 {
            out.extend(h.sink.pull(512));
            std::thread::sleep(Duration::from_millis(12));
        }
        // Past the fade in, and the left channel only.
        let left: Vec<f32> = out.chunks_exact(2).skip(4_096).map(|f| f[0]).collect();
        let sounding = left.iter().filter(|s| s.abs() > 0.05).count();
        assert!(
            sounding * 4 > left.len(),
            "the deck was mostly silent: {sounding} of {} samples",
            left.len(),
        );
        heard.push(tone_hz(&left, RATE));
    }

    let (locked, free) = (heard[0], heard[1]);
    // The fixture's tone is 220 Hz. Locked it stays there; free it goes up by
    // half, which is what a record does.
    assert!(
        (locked - 220.0).abs() < 12.0,
        "with master tempo the tone was {locked} Hz"
    );
    assert!(
        (free - 330.0).abs() < 18.0,
        "without it the tone was {free} Hz"
    );
}

#[test]
fn one_deck_going_wrong_leaves_the_other_playing() {
    // The case that matters in front of an audience: a file that will not
    // decode, or one that simply ends, must not take the other deck with it.
    // A stopped device or a frozen playhead on deck B because deck A hit a bad
    // file is the difference between a mistake and a silence.
    let dir = tempfile::tempdir().unwrap();
    let broken = dir.path().join("notes.txt");
    std::fs::write(&broken, b"not audio").unwrap();
    let good = dir.path().join("ramp.wav");
    ramp(&good, RATE as usize * 4);

    let h = harness();
    h.engine.load(Deck::B, &good);
    h.wait_for_load(1);
    h.engine.play(Deck::B);
    h.play_until(Deck::B, 4_096);
    let before = h.position(Deck::B);

    // Deck A is handed something that cannot be decoded, and asked to play it.
    h.engine.load(Deck::A, &broken);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !h.events().iter().any(|e| e.contains("Error")) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        h.events().iter().any(|e| e.contains("Error")),
        "{:?}",
        h.events()
    );
    h.engine.play(Deck::A);

    // Deck B carries on: the device is still running, the playhead is still
    // moving, and there is still audio coming out of it.
    let audio = h.play_until(Deck::B, before + 4_096);
    assert!(
        h.sink.running(),
        "the device stopped when the other deck failed"
    );
    assert!(h.position(Deck::B) > before, "deck B's playhead stopped");
    let peak = audio.iter().fold(0.0_f32, |a, s| a.max(s.abs()));
    assert!(peak > 0.4, "deck B went quiet: {peak}");
}

#[test]
fn a_track_ending_on_one_deck_leaves_the_other_playing() {
    // The same property, for the ordinary way a deck runs out: a track that
    // ends is not an error, and the deck beside it must not notice.
    let dir = tempfile::tempdir().unwrap();
    let brief = dir.path().join("brief.wav");
    ramp(&brief, RATE as usize / 4);
    let long = dir.path().join("long.wav");
    ramp(&long, RATE as usize * 4);

    let h = harness();
    h.engine.load(Deck::A, &brief);
    h.wait_for_load(1);
    h.engine.load(Deck::B, &long);
    h.wait_for_load(2);
    h.engine.play(Deck::A);
    h.engine.play(Deck::B);

    // Past the end of the short one.
    h.play_until(Deck::B, u64::from(RATE) / 2);
    assert!(h.engine.snapshot().a.position_frames >= u64::from(RATE) / 4 - 4_096);

    let before = h.position(Deck::B);
    let audio = h.play_until(Deck::B, before + 8_192);
    assert!(
        h.sink.running(),
        "the device stopped when the short track ended"
    );
    assert!(h.position(Deck::B) > before, "deck B's playhead stopped");
    let peak = audio.iter().fold(0.0_f32, |a, s| a.max(s.abs()));
    assert!(peak > 0.4, "deck B went quiet: {peak}");
}

#[test]
fn the_metronome_clicks_on_the_grid_and_only_while_playing() {
    // Two seconds of silence, so anything heard is the click.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("silence.wav");
    write_wav(&path, RATE, 2, &vec![0.0_f32; RATE as usize * 2 * 2]);
    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    // Beats every half second, the first a downbeat.
    h.engine.set_metronome_grid(
        Deck::A,
        &[(0, true), (500, false), (1000, false), (1500, false)],
    );

    // Off: silence stays silence.
    h.engine.play(Deck::A);
    let quiet = h.play_until(Deck::A, u64::from(RATE) / 4);
    assert!(
        quiet.iter().all(|s| s.abs() < 1e-6),
        "no click with the metronome off"
    );

    // On: the beat at 0.5 s is heard, and the silence between beats is silent.
    h.engine.set_metronome(Deck::A, true);
    assert!(h.engine.metronome_on(Deck::A));
    let out = h.play_until(Deck::A, u64::from(RATE) * 3 / 4);
    let loudest = out.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(loudest > 0.05, "the click is heard: {loudest}");
    // The window began at 0.25 s: the first frames, before the beat, are silent.
    assert!(
        out[..1000].iter().all(|s| s.abs() < 1e-6),
        "nothing before the beat"
    );

    // Paused: no clicks, however many beats the grid holds.
    h.engine.pause(Deck::A);
    std::thread::sleep(Duration::from_millis(50));
    let mut paused = Vec::new();
    for _ in 0..40 {
        paused.extend(h.sink.pull(512));
    }
    // The pause's own fade and the click's tail are over well within 40 pulls.
    let tail = &paused[paused.len() / 2..];
    assert!(
        tail.iter().all(|s| s.abs() < 1e-4),
        "a paused deck does not click"
    );
}

#[test]
fn the_metronome_clicks_alike_on_all_four_beats_of_a_bar() {
    // #344: only the downbeat was heard. rekordbox plays one sound on every
    // beat (`rbxfrm::MetronomeUnit::processBlock` @0x1028f1e6c), so each of
    // the bar's four clicks out of the engine is the same click.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("silence-344.wav");
    write_wav(&path, RATE, 2, &vec![0.0_f32; RATE as usize * 2 * 2]);
    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.set_metronome_grid(
        Deck::A,
        &[(250, true), (750, false), (1250, false), (1750, false)],
    );
    h.engine.set_metronome(Deck::A, true);
    h.engine.play(Deck::A);
    let mut out = h.play_until(Deck::A, u64::from(RATE) * 19 / 10);
    // The last click's tail, whatever the deck does after it.
    for _ in 0..20 {
        out.extend(h.sink.pull(512));
    }
    let left: Vec<f32> = out.iter().step_by(2).copied().collect();
    // Each click starts after a stretch of silence.
    let mut onsets = Vec::new();
    let mut quiet = usize::MAX;
    for (i, s) in left.iter().enumerate() {
        if s.abs() > 1e-4 {
            if quiet > 2_000 {
                onsets.push(i);
            }
            quiet = 0;
        } else {
            quiet = quiet.saturating_add(1);
        }
    }
    assert_eq!(onsets.len(), 4, "four clicks for four beats, at {onsets:?}");
    let clicks: Vec<&[f32]> = onsets.iter().map(|&i| &left[i..i + 1_500]).collect();
    let loudest = clicks[0].iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(loudest > 0.2, "the click is heard: {loudest}");
    for (n, click) in clicks.iter().enumerate().skip(1) {
        let worst = click
            .iter()
            .zip(clicks[0])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(
            worst < 1e-3,
            "beat {} is not the downbeat's click: off by {worst}",
            n + 1
        );
    }
}

/// Frequency of a tone from the median spacing of its rising zero crossings.
///
/// The median rather than a count over the window, because these tests pull
/// the null sink from a thread that can be descheduled on a busy machine. Each
/// underrun leaves a run of silence and a broken cycle either side of it, and
/// a count over the window measures those as well as the tone. The cycles the
/// deck did play are still the right length, and they are most of them.
fn tone_hz(left: &[f32], rate: u32) -> f32 {
    let rising: Vec<usize> = left
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0)
        .map(|(i, _)| i)
        .collect();
    let mut periods: Vec<usize> = rising.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(
        periods.len() >= 8,
        "too few cycles to measure: {}",
        periods.len()
    );
    periods.sort_unstable();
    rate as f32 / periods[periods.len() / 2] as f32
}

/// Frames of the deck's own audio in the output, for timing what it played.
///
/// An underrun on a busy machine leaves output that is not the deck playing
/// slower, and none of it moves the playhead. Running dry, the mixer fades
/// the last frame down over the transport edge (none by default, since wbx-45.16),
/// and the silence after that is not exact zeros but the decaying
/// tail of the output stage, around 1e-5. Counting every frame that was not
/// exactly 0.0 took both for the deck: a busy Linux runner read 2.58 seconds
/// for two seconds of track, and pulling as fast as possible here reads half
/// as much again. So only frames loud enough to be the tone count, less one
/// fade for every gap the deck ran dry into.
fn deck_frames(out: &[f32]) -> usize {
    let fade = usize::from(TransportEdge::default().frames(RATE));
    let audible: Vec<bool> = out
        .chunks_exact(2)
        .map(|f| f[0].abs() > 1e-3 || f[1].abs() > 1e-3)
        .collect();
    let frames = audible.iter().filter(|&&on| on).count();
    // Two quiet frames in a row is a gap. The tone itself is never below the
    // threshold for more than one: at 440 Hz it moves by about 0.05 a frame.
    let gaps = audible
        .chunk_by(|a, b| a == b)
        .skip_while(|run| !run[0])
        .filter(|run| !run[0] && run.len() >= 2)
        .count();
    frames.saturating_sub(gaps * fade)
}

/// Frequency over the settled middle of a tone, left channel.
fn hz_of(out: &[f32], rate: u32) -> f32 {
    let left: Vec<f32> = out.chunks_exact(2).map(|f| f[0]).collect();
    tone_hz(&left[left.len() / 4..left.len() * 3 / 4], rate)
}

#[test]
#[cfg_attr(
    not(feature = "rubberband"),
    ignore = "only the Rubber Band backend shifts a key"
)]
fn a_key_shift_of_an_octave_doubles_the_pitch_and_keeps_the_tempo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tone.wav");
    tone(&path, RATE as usize * 4);
    let h = harness();
    h.engine.limiter().set_enabled(false);
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    assert!(rbl_deck::Engine::shifts_key());

    // Master Tempo off, an octave up: the pitch doubles and the speed does not.
    h.engine.set_key_shift(Deck::A, 12);
    // The deck's own thread takes the shift; the snapshot says when it has.
    let deadline = Instant::now() + Duration::from_secs(2);
    while h.engine.snapshot().a.key_shift != 12 {
        assert!(
            Instant::now() < deadline,
            "the key shift never reached the deck"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    h.engine.play(Deck::A);
    let out = h.play_until_paced(Deck::A, u64::from(RATE) * 2);
    // The last part only: what the ring held before the shift reached the
    // deck plays first, at the track's own pitch.
    let hz = hz_of(&out[out.len() * 3 / 4..], RATE);
    assert!(
        (hz - 440.0).abs() < 8.0,
        "an octave up from 220 Hz reads {hz} Hz"
    );
    // Two seconds of track took about two seconds of output: the tempo held.
    let frames_out = deck_frames(&out);
    assert!(
        (frames_out as f32 / RATE as f32 - 2.0).abs() < 0.25,
        "{frames_out} output frames for two seconds of track"
    );

    // Back to the track's own key, still at its own speed.
    h.engine.set_key_shift(Deck::A, 0);
    let out = h.play_until_paced(Deck::A, u64::from(RATE) * 3);
    let hz = hz_of(&out[out.len() * 3 / 4..], RATE);
    assert!(
        (hz - 220.0).abs() < 8.0,
        "the track's own 220 Hz reads {hz} Hz"
    );
}

#[test]
fn unloading_clears_the_deck() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);
    h.play_until(Deck::A, 1_024);

    h.engine.unload(Deck::A);
    let deadline = Instant::now() + Duration::from_secs(5);
    while {
        let deck = h.engine.snapshot().a;
        (deck.loaded || deck.position_frames != 0) && Instant::now() < deadline
    } {
        std::thread::sleep(Duration::from_millis(2));
    }
    let snapshot = h.engine.snapshot();
    assert!(!snapshot.a.loaded);
    assert!(!snapshot.a.playing);
    assert_eq!(snapshot.a.position_frames, 0);
}

#[test]
fn a_seek_is_honoured_at_once_even_while_the_decoder_runs_flat_out() {
    // A minute, so the far end is far past anything already decoded, and a
    // deck that decoded its way there would take a very long time about it.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.wav");
    // At 48 kHz against a 44.1 kHz device, so the resampler runs: that is what
    // most of the library will do on a real machine, and a deck that decodes
    // faster than anything can drain it never starves its own commands.
    ramp_at(&path, 48_000, 48_000 * 60);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    // Straight into playing and seeking, with nothing waited for in between:
    // the decode thread is filling from the start of the track at the moment
    // the seek arrives, which is when it used to ignore it.
    h.engine.play(Deck::A);

    // Fifty seconds into a sixty-second ramp is 0.917; the start is 0.5.
    let target = u64::from(RATE) * 50;
    h.engine.seek_frames(Deck::A, target);

    // Frames of audio from the *old* position that get played before the new
    // position arrives. Silence is not counted: an underrun while the decode
    // thread refills is a different thing from playing the wrong music, and
    // counting pulls rather than audio would just measure how busy the machine
    // is.
    let mut stale = 0_u64;
    let mut arrived = false;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !arrived && Instant::now() < deadline {
        // A whole ring at a time, which is what makes this a test of the
        // starvation: a consumer that takes less than the decode thread
        // produces lets the ring fill, and a full ring is what used to be the
        // only thing that sent the thread back to its channel.
        let audio = h.sink.pull(RING);
        arrived = audio.iter().any(|sample| *sample > 0.9);
        stale += audio
            .iter()
            .filter(|sample| **sample > 0.4 && **sample < 0.9)
            .count() as u64
            / 2;
    }
    assert!(arrived, "audio from the new position never arrived");
    // A ring is 8,192 frames, and the decode thread checks its channel once a
    // ring, so two is the most that can already be in flight. Anything near a
    // second means the deck decoded its way to the seek point instead of
    // jumping — which is what happened while the decode loop could starve its
    // own command channel.
    assert!(
        stale < u64::from(RATE) / 2,
        "played {stale} frames from the old position"
    );
}

// Play, pause, cue, a seek and a beat jump are immediate by default: the DJ's
// decision of 2026-11-12 (wbx-45.16), "I want an immediate start and stop".
// Until then each was faded over two milliseconds; that fade is now a choice
// (`TransportEdge`, Preferences › Audio), and at the default these tests hold
// the transport to the sample. The
// harness's output stage still delays everything by the limiter's lookahead
// (`LIMITER_TAIL`) and its crossovers still ring (`STRIP_TAIL`): both are a
// fixed latency of the mixer, the same with or without any transport move.

/// Pulls in callbacks of 512 until the deck has been heard, and returns all
/// of it with the index of the first audible frame.
fn pull_until_heard(h: &Harness) -> (Vec<f32>, usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut out = Vec::new();
    loop {
        out.extend(h.sink.pull(512));
        // Two callbacks past the first sound, so the frames after it are here too.
        if let Some(first) = out.chunks_exact(2).position(|f| f[0].abs() > INAUDIBLE) {
            if out.len() / 2 >= first + 1_024 {
                return (out, first);
            }
        }
        assert!(Instant::now() < deadline, "the deck was never heard");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn play_is_sample_immediate_and_emits_nothing_before_the_track() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flat.wav");
    flat(&path, RATE as usize);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    assert!(
        h.sink.pull(64).iter().all(|s| *s == 0.0),
        "a stopped deck must be silent"
    );

    h.engine.play(Deck::A);
    let (out, first) = pull_until_heard(&h);
    // Nothing at all before the track: no left-over buffer, no offset.
    assert!(
        out[..first * 2].iter().all(|s| *s == 0.0),
        "samples before the track's own"
    );
    // The track enters on the first frame of a callback, delayed only by the
    // output stage's fixed lookahead: no frame of added latency.
    assert_eq!(
        first % 512,
        LIMITER_TAIL,
        "the first sound was {first} frames into the output"
    );
    // And at the track's level on that very frame, as far as the strip lets
    // it: its crossovers answer a step from silence with 0.34 of it on the
    // first frame (measured), where a two-millisecond fade opens at
    // 0.8 / 88 = 0.009.
    let opened = out[first * 2].abs();
    assert!(
        opened > 0.2,
        "the first frame of the track came out at {opened}, faded in"
    );
}

#[test]
fn pause_is_sample_immediate_and_plays_nothing_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flat.wav");
    flat(&path, RATE as usize * 2);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);
    h.play_until(Deck::A, 8_192);

    h.engine.pause(Deck::A);
    let at = h.position(Deck::A);
    let tail = h.sink.pull(2_048);
    // Not one frame of the track was played after the press.
    assert_eq!(
        h.position(Deck::A),
        at,
        "the playhead ran on after the pause"
    );
    // The last frame before the press is at full level, and the first after it
    // is the start of the silence: no fade down between them.
    let before = tail[(LIMITER_TAIL - 1) * 2].abs();
    let after = tail[LIMITER_TAIL * 2].abs();
    assert!(
        before > FLAT - 0.05,
        "the frame before the pause was {before}, faded down"
    );
    // The strip rings on the step (0.46 measured on the first frame), but the
    // level falls at once: a fade would take it down by 0.009 a frame.
    assert!(
        before - after > 0.2,
        "the first frame after the pause was {after}, still sounding"
    );
    assert!(
        tail[(LIMITER_TAIL + STRIP_TAIL) * 2..]
            .iter()
            .all(|s| s.abs() < INAUDIBLE),
        "the deck was still sounding after the pause"
    );
}

/// The bound a transport edge of `frames` is held to: twice its own slope on
/// full-level audio, with the same room for the strip `step_limit` gives the
/// drag's fade.
fn edge_limit(frames: u16) -> f32 {
    FLAT / f32::from(frames) * 2.0 + 0.005
}

/// Play then pause on a full-level track at `edge`, and the worst step of all
/// of it: the start, the music, the stop and the silence after.
fn edges_at(edge: TransportEdge) -> f32 {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flat.wav");
    flat(&path, RATE as usize * 2);
    let h = harness();
    h.engine.set_transport_edge(edge);
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    let mut audio = h.sink.pull(64);
    h.engine.play(Deck::A);
    audio.extend(h.play_until(Deck::A, 8_192));
    h.engine.pause(Deck::A);
    audio.extend(h.sink.pull(2_048));
    assert_eq!(
        audio.last().copied(),
        Some(0.0),
        "the stream must end at silence"
    );
    worst_step(&audio)
}

#[test]
fn a_new_engine_starts_and_stops_immediately() {
    // The DJ's stated decision is the default.
    assert_eq!(TransportEdge::default(), TransportEdge::Immediate);
    assert_eq!(harness().engine.transport_edge(), TransportEdge::Immediate);
}

#[test]
fn a_one_or_two_millisecond_edge_keeps_start_and_stop_under_its_bound() {
    for (edge, frames) in [(TransportEdge::OneMs, 44_u16), (TransportEdge::TwoMs, 88)] {
        assert_eq!(edge.frames(RATE), frames);
        let worst = edges_at(edge);
        eprintln!("transport edge {edge:?}: worst step {worst:.4}");
        assert!(
            worst <= edge_limit(frames),
            "{edge:?} stepped by {worst}, over {}",
            edge_limit(frames)
        );
    }
    // And immediate is a real step, for the DJ's table: the cut itself.
    let worst = edges_at(TransportEdge::Immediate);
    eprintln!("transport edge Immediate: worst step {worst:.4}");
    assert!(
        worst > edge_limit(44),
        "an immediate edge stepped by only {worst}"
    );
}

#[test]
fn the_edge_changes_while_a_deck_is_playing() {
    // Set live, without stopping anything: the next stop uses it.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flat.wav");
    flat(&path, RATE as usize * 2);
    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);
    h.play_until(Deck::A, 8_192);

    h.engine.set_transport_edge(TransportEdge::TwoMs);
    assert_eq!(h.engine.transport_edge(), TransportEdge::TwoMs);
    let mut audio = h.sink.pull(512);
    assert!(
        h.engine.snapshot().a.playing,
        "changing the edge must not stop the deck"
    );
    h.engine.pause(Deck::A);
    audio.extend(h.sink.pull(2_048));
    let worst = worst_step(&audio);
    assert!(
        worst <= edge_limit(88),
        "the stop after the change stepped by {worst}"
    );

    // And back to immediate, live: the next start is sample-immediate again.
    h.engine.set_transport_edge(TransportEdge::Immediate);
    h.engine.play(Deck::A);
    let (out, first) = pull_until_heard(&h);
    assert_eq!(first % 512, LIMITER_TAIL);
    assert!(
        out[first * 2].abs() > 0.2,
        "faded in after going back to immediate"
    );
}

#[test]
fn resuming_plays_only_the_new_position_and_nothing_left_from_before() {
    // Play, pause, cue somewhere else, play: whatever was in hand before the
    // pause must not be heard at the restart.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize * 4);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);
    h.play_until(Deck::A, 8_192);
    h.engine.pause(Deck::A);
    let _ = h.sink.pull(4_096);

    // Three seconds into a four-second ramp is 0.875; where it paused, 0.52.
    h.engine.seek_frames(Deck::A, u64::from(RATE) * 3);
    std::thread::sleep(Duration::from_millis(50));
    h.engine.play(Deck::A);
    let (out, first) = pull_until_heard(&h);
    assert!(
        out[..first * 2].iter().all(|s| *s == 0.0),
        "samples before the restart"
    );
    assert_eq!(
        first % 512,
        LIMITER_TAIL,
        "the restart was {first} frames into the output"
    );
    // Once the strip has settled every frame is from the new position.
    let stale = out
        .chunks_exact(2)
        .skip(first + STRIP_TAIL)
        .filter(|f| f[0] < 0.85)
        .count();
    assert_eq!(
        stale, 0,
        "{stale} frames that were not from the new position"
    );
}

#[test]
fn a_seek_while_playing_lands_and_plays_on() {
    // Cueing, jumping a beat and dropping the overview are all this seek, and
    // all immediate now. What must still hold: the deck lands and plays on.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flat.wav");
    flat(&path, RATE as usize * 8);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.play(Deck::A);
    h.play_until(Deck::A, 4_096);

    for beat in 1..=6_u64 {
        h.engine.seek_frames(Deck::A, u64::from(RATE) * beat / 2);
        let _ = h.sink.pull(256);
    }
    let audio = h.play_until(Deck::A, u64::from(RATE) * 3 + 8_192);
    let peak = audio
        .chunks_exact(2)
        .map(|f| f[0].abs())
        .fold(0.0_f32, f32::max);
    assert!(
        peak > FLAT - 0.05,
        "nothing was heard after the seeks: {peak}"
    );
    assert!(h.position(Deck::A) >= u64::from(RATE) * 3 + 8_192);
}

/// A 220 Hz sine, which steps between neighbouring samples all by itself.
fn tone(path: &Path, frames: usize) {
    let mut samples = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let t = frame as f32 / RATE as f32;
        let value = 0.8 * (t * 220.0 * std::f32::consts::TAU).sin();
        samples.push(value);
        samples.push(value);
    }
    write_wav(path, RATE, 2, &samples);
}

/// How far a step has to stand out from its neighbours to be a click.
///
/// An absolute threshold says nothing about music: a loud high note steps by
/// most of full scale between samples all by itself. A click is a step that
/// does not belong to what is around it. The same measure `scrubcheck` uses.
const CLICK_RATIO: f32 = 12.0;

/// Samples either side a step is compared against: about two milliseconds.
const NEIGHBOURHOOD: usize = 96;

/// Steps that stand out from the music around them.
fn clicks(out: &[f32]) -> usize {
    let frames: Vec<f32> = out.chunks_exact(2).map(|frame| frame[0]).collect();
    let steps: Vec<f32> = frames
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .collect();
    let mut found = 0;
    for i in NEIGHBOURHOOD..steps.len().saturating_sub(NEIGHBOURHOOD) {
        let around: f32 = steps[i - NEIGHBOURHOOD..i]
            .iter()
            .chain(&steps[i + 1..i + 1 + NEIGHBOURHOOD])
            .sum::<f32>()
            / (NEIGHBOURHOOD * 2) as f32;
        // A silent neighbourhood has nothing to stand out from.
        if around > 1e-4 && steps[i] > around * CLICK_RATIO {
            found += 1;
        }
    }
    found
}

#[test]
fn a_release_onto_the_cue_lands_on_it_or_after_it_but_never_before() {
    // Letting go of CUE: the deck is previewing, and the release seeks back to
    // the cue point and pauses in the same breath. The playhead must not end up
    // *before* the cue — the report was "sometimes when I release the C key it
    // rewinds too far", measured landing 36 ms in front of it, which is outside
    // `CUE_TOLERANCE` and so moved the cue point there on the next press.
    //
    // **This does not reproduce the intermittent case.** That needs the control
    // thread to move the clock while the audio callback is mid-block on the
    // ring it just invalidated, and the window is too narrow to open on demand
    // from a test that owns the callback. It was measured in the app instead:
    // worst error 36 ms before the fixes, 4.8 ms after, and the cue point stops
    // drifting. What is left here is the invariant, which a gross regression
    // would still break.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize * 4);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);

    let cue = u64::from(RATE) * 2;
    for attempt in 0..20 {
        h.engine.seek_frames(Deck::A, cue);
        h.engine.play(Deck::A);
        h.play_until(Deck::A, cue + 1_024);

        h.engine.seek_frames(Deck::A, cue);
        h.engine.pause(Deck::A);
        for _ in 0..8 {
            let _ = h.sink.pull(512);
        }
        let landed = h.position(Deck::A);
        assert!(
            landed >= cue,
            "attempt {attempt}: released onto {landed}, {} frames before the cue at {cue}",
            cue.saturating_sub(landed),
        );
    }
}

/// Drags the head from `from` to `to` over `steps` pointer moves a frame's
/// worth apart, pulling the sink as a device would, and returns what came out.
fn drag(h: &Harness, deck: Deck, from: u64, to: u64, steps: u64) -> Vec<f32> {
    let ms = |frames: u64| frames as f64 * 1000.0 / f64::from(RATE);
    h.engine.scrub_begin(deck);
    let mut out = Vec::new();
    for step in 0..=steps {
        let at = from + (to - from) * step / steps;
        h.engine.scrub_to_ms(deck, ms(at));
        // A pointer move every ~12 ms, the way a trackpad delivers them, and
        // the callback draining between them.
        let until = Instant::now() + Duration::from_millis(12);
        while Instant::now() < until {
            out.extend(h.sink.pull(512));
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    h.engine.scrub_end(deck);
    out
}

#[test]
fn a_drag_sounds_on_a_deck_that_has_only_been_loaded_never_played() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tone.wav");
    tone(&path, RATE as usize * 4);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    assert!(!h.sink.running());

    // Straight from the load: no play, no pause, a hand on the overview.
    let audio = drag(&h, Deck::A, u64::from(RATE), u64::from(RATE) * 2, 40);
    assert!(
        h.sink.running() || !audio.is_empty(),
        "the drag never started the device"
    );
    let peak = audio.iter().fold(0.0_f32, |a, s| a.max(s.abs()));
    assert!(
        peak > 0.1,
        "a drag on a loaded deck made no sound: peak {peak}"
    );
    let landed = h.position(Deck::A);
    let target = u64::from(RATE) * 2;
    assert!(
        landed.abs_diff(target) < u64::from(RATE) / 10,
        "the drag left the head at {landed}, not near {target}"
    );
    // Letting go leaves the transport as it was found: stopped, and the
    // device released.
    assert!(!h.engine.snapshot().a.playing);
}

/// The tone at full scale, so two of them sum to twice what the device takes.
fn loud_tone(path: &Path, frames: usize) {
    let mut samples = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let t = frame as f32 / RATE as f32;
        let value = 0.99 * (t * 220.0 * std::f32::consts::TAU).sin();
        samples.push(value);
        samples.push(value);
    }
    write_wav(path, RATE, 2, &samples);
}

/// Both decks playing the same full-scale tone, pulled for a moment.
fn two_decks_summed(h: &Harness) -> Vec<f32> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("loud.wav");
    loud_tone(&path, RATE as usize * 4);
    h.engine.load(Deck::A, &path);
    h.engine.load(Deck::B, &path);
    h.wait_for_load(2);
    h.engine.play(Deck::A);
    h.engine.play(Deck::B);
    // Past the fade in, input smoothing, and the 250 ms limiter release.
    h.play_until(Deck::A, u64::from(RATE));
    // Measure the overlap, excluding the initial input-gain smoothing ramp.
    h.engine.master().reduction_db();
    let mut out = Vec::new();
    for _ in 0..40 {
        out.extend(h.sink.pull(512));
        std::thread::sleep(Duration::from_millis(2));
    }
    out
}

#[test]
#[ignore = "environment-sensitive: two decks must decode in real time; fails when the CPU is saturated"]
fn the_limiter_keeps_two_full_decks_under_its_ceiling() {
    let h = harness();
    h.engine.limiter().set_enabled(true);
    let out = two_decks_summed(&h);
    let ceiling = 10.0_f32.powf(rbl_deck::DEFAULT_CEILING_DB / 20.0);
    let loudest = out.iter().fold(0.0_f32, |a, s| a.max(s.abs()));
    assert!(
        loudest <= ceiling + 1e-5,
        "{loudest} reached the device, over {ceiling}"
    );
    assert!(
        loudest > ceiling * 0.9,
        "{loudest}: the sum was turned down, not limited"
    );
    // Four dB of input headroom leaves about two dB to catch with both decks.
    let reduction = h.engine.master().reduction_db();
    assert!(
        (1.2..2.5).contains(&reduction),
        "the meter read {reduction} dB of reduction"
    );
    // And no flat tops: the sum is a sine, and a sine's steps are smooth.
    assert_eq!(clicks(&out), 0);
}

#[test]
fn the_limiter_off_leaves_the_clamp_to_flat_top_the_sum() {
    let h = harness();
    // Independent decoder threads need not start on the same callback. Two
    // sine waves can therefore cancel instead of overloading the master.
    // A steady positive signal makes the sum independent of their phase.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flat.wav");
    flat(&path, RATE as usize * 4);
    h.engine.load(Deck::A, &path);
    h.engine.load(Deck::B, &path);
    h.wait_for_load(2);
    h.engine.play(Deck::A);
    h.engine.play(Deck::B);
    // Pull at device speed so this tests clipping, not decoder starvation.
    h.play_until_paced(Deck::A, u64::from(RATE));
    let out = h.play_until_paced(Deck::A, u64::from(RATE) * 2);
    let flat = out.iter().filter(|s| s.abs() >= 1.0).count();
    assert!(
        flat > 100,
        "only {flat} samples hit the rail: the sum was not clipped"
    );
    assert!(
        out.iter().all(|s| s.abs() <= 1.0),
        "the clamp let an overload through"
    );
    assert!(
        h.engine.master().reduction_db() < 1e-6,
        "off, the limiter reported work"
    );
}

#[test]
fn a_loop_rounds_at_its_out_point_with_no_gap_and_exit_plays_on() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    // Four seconds of a ramp, so the audio says where in the file it is.
    ramp(&path, RATE as usize * 4);

    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    // A loop from 1 s to 1.5 s, set before play so the first pass is exact.
    let from = u64::from(RATE);
    let to = u64::from(RATE) + u64::from(RATE) / 2;
    h.engine.set_loop_frames(Deck::A, from, to);
    assert_eq!(
        h.position(Deck::A),
        from,
        "setting a loop behind the head sends it to the in point"
    );
    let snap = h.engine.snapshot().a;
    assert_eq!(
        (snap.loop_in_frames, snap.loop_out_frames, snap.looping),
        (from, to, true)
    );

    h.engine.play(Deck::A);
    // Three passes' worth of audio: the head must never reach the out point.
    let audio = h.play_until_paced(Deck::A, from + 100);
    let mut out = audio;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut highest = 0;
    let mut pulled = 0_usize;
    while pulled < RATE as usize * 3 / 2 && Instant::now() < deadline {
        let chunk = h.sink.pull(512);
        pulled += chunk.len() / 2;
        out.extend(chunk);
        highest = highest.max(h.position(Deck::A));
        std::thread::sleep(Duration::from_micros(512 * 1_000_000 / u64::from(RATE)));
    }
    assert!(
        highest < to + 600,
        "the head ran past the out point to {highest} (out is {to})"
    );
    assert!(highest >= from, "the head never reached the loop");
    // Past the fade-in, the audio stayed at the ramp's 0.625..0.6875 band:
    // nothing from outside the loop was heard. The seam is the ramp's own
    // step from 0.6875 back to 0.625, which the output smoother rings on for
    // a hundred frames, and never a silence.
    let played: Vec<f32> = out.into_iter().skip(4096).filter(|s| *s != 0.0).collect();
    assert!(
        played.len() > RATE as usize,
        "not enough audio to judge: {}",
        played.len()
    );
    let (lo, hi) = played
        .iter()
        .fold((1.0_f32, 0.0_f32), |(lo, hi), &s| (lo.min(s), hi.max(s)));
    assert!(
        lo > 0.58 && hi < 0.74,
        "the loop played audio from {lo} to {hi} of the ramp"
    );
    let silent = played.windows(64).any(|w| w.iter().all(|s| s.abs() < 1e-3));
    assert!(!silent, "a loop seam went silent");

    // EXIT: the head carries on past the out point.
    h.engine.set_looping(Deck::A, false);
    h.play_until_paced(Deck::A, to + 4_096);
    assert!(
        h.position(Deck::A) > to,
        "after EXIT the head stayed inside the loop"
    );
    assert!(!h.engine.snapshot().a.looping);
    // RELOOP: back to the in point, looping again.
    h.engine.set_looping(Deck::A, true);
    assert_eq!(h.position(Deck::A), from);
    assert!(h.engine.snapshot().a.looping);
    h.engine.clear_loop(Deck::A);
    assert_eq!(h.engine.snapshot().a.loop_out_frames, 0);
}

#[test]
fn moving_a_loop_keeps_the_engine_head_and_audio_in_the_new_range() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize * 6);
    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.set_loop_ms(Deck::A, 1_000.0, 2_000.0);
    h.engine.seek_ms(Deck::A, 1_375.0);
    h.engine
        .move_loop_ms(Deck::A, 3_000.0, 4_000.0, 2_000.0, &[], 0.0);
    let snap = h.engine.snapshot().a;
    assert_eq!(snap.loop_in_frames, u64::from(RATE) * 3);
    assert_eq!(snap.loop_out_frames, u64::from(RATE) * 4);
    assert!(snap.looping);
    assert_eq!(snap.position_frames, u64::from(RATE) * 27 / 8);
    h.engine.play(Deck::A);
    let out = h.play_until_paced(Deck::A, snap.position_frames + 4_096);
    assert!(!out.is_empty(), "the moved loop did not produce audio");
    let heard: Vec<f32> = out.into_iter().skip(4_096).filter(|s| *s > 0.0).collect();
    assert!(!heard.is_empty(), "the moved head stayed silent");
    assert!(
        heard.iter().any(|s| *s > 0.73 && *s < 0.87),
        "audio never reached the moved 3–4 second loop"
    );
    assert!(h.position(Deck::A) >= snap.loop_in_frames);
    assert!(h.position(Deck::A) < snap.loop_out_frames);
}

#[test]
fn moving_a_loop_maps_the_engine_head_across_a_tempo_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize * 20);
    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    let grid: Vec<f64> = (0..45)
        .map(|i| {
            if i <= 24 {
                f64::from(i) * 500.0
            } else {
                12_000.0 + f64::from(i - 24) * 400.0
            }
        })
        .collect();
    h.engine.set_loop_ms(Deck::A, 10_000.0, 12_000.0);
    h.engine.seek_ms(Deck::A, 10_750.0);
    // The supplied time offset comes from an earlier UI reading. The engine
    // must use its own current head and the grid, not that stale offset.
    h.engine
        .move_loop_ms(Deck::A, 12_000.0, 13_600.0, 1_800.0, &grid, 4.0);
    let snap = h.engine.snapshot().a;
    assert_eq!(snap.loop_in_frames, u64::from(RATE) * 12);
    assert_eq!(snap.loop_out_frames, u64::from(RATE) * 68 / 5);
    assert_eq!(snap.position_frames, u64::from(RATE) * 63 / 5);
    h.engine
        .move_loop_ms(Deck::A, 10_000.0, 12_000.0, -1_800.0, &grid, -4.0);
    assert_eq!(
        h.engine.snapshot().a.position_frames,
        u64::from(RATE) * 43 / 4
    );
}

#[test]
fn rejected_loop_moves_preserve_bounds_active_state_and_head() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize * 6);
    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.set_loop_ms(Deck::A, 2_000.0, 3_000.0);
    h.engine.seek_ms(Deck::A, 2_375.0);
    let before = h.engine.snapshot().a;
    h.engine
        .move_loop_ms(Deck::A, -1_000.0, 0.0, -3_000.0, &[], -6.0);
    let after_start = h.engine.snapshot().a;
    assert_eq!(after_start.loop_in_frames, before.loop_in_frames);
    assert_eq!(after_start.loop_out_frames, before.loop_out_frames);
    assert_eq!(after_start.looping, before.looping);
    assert_eq!(after_start.position_frames, before.position_frames);
    h.engine
        .move_loop_ms(Deck::A, 5_500.0, 6_500.0, 3_500.0, &[], 7.0);
    let after_end = h.engine.snapshot().a;
    assert_eq!(after_end.loop_in_frames, before.loop_in_frames);
    assert_eq!(after_end.loop_out_frames, before.loop_out_frames);
    assert_eq!(after_end.looping, before.looping);
    assert_eq!(after_end.position_frames, before.position_frames);
}

#[test]
fn grid_move_uses_the_engine_head_across_a_tempo_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    ramp(&path, RATE as usize * 20);
    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    let grid: Vec<f64> = (0..45)
        .map(|i| {
            if i <= 24 {
                f64::from(i) * 500.0
            } else {
                12_000.0 + f64::from(i - 24) * 400.0
            }
        })
        .collect();
    // The UI sampled 10.75 s, but audio advanced before its command arrived.
    h.engine.seek_ms(Deck::A, 11_750.0);
    h.engine.move_grid_beats(Deck::A, &grid, 4.0);
    assert_eq!(h.position(Deck::A), u64::from(RATE) * 67 / 5);
    assert!(!h.engine.snapshot().a.looping);
}

#[test]
fn the_metronome_keeps_its_volume_when_the_master_is_turned_down() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("silence.wav");
    write_wav(&path, RATE, 2, &vec![0.0_f32; RATE as usize * 2 * 2]);
    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    h.engine.set_metronome_grid(
        Deck::A,
        &[(0, true), (500, false), (1000, false), (1500, false)],
    );
    h.engine.set_metronome(Deck::A, true);
    h.engine.play(Deck::A);
    let loud = h.play_until(Deck::A, u64::from(RATE) * 3 / 4);
    let at_full = loud.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);

    // The master down to a tenth: the click at 1.0 s is as loud as the one
    // at 0.5 s was, because the click joins after the master level.
    h.engine.master().set_gain(0.1);
    let quiet = h.play_until(Deck::A, u64::from(RATE) * 5 / 4);
    let at_tenth = quiet.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(at_full > 0.05, "the click is heard at full: {at_full}");
    assert!(
        (at_tenth - at_full).abs() < 0.02,
        "the click changed with the master: {at_full} then {at_tenth}"
    );
}

#[test]
fn seeks_scrubs_and_jumps_before_zero_land_at_zero() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thirty-seconds.wav");
    ramp(&path, RATE as usize * 30);
    for playing in [false, true] {
        for action in 0..4 {
            let h = harness();
            h.engine.load(Deck::A, &path);
            h.wait_for_load(1);
            h.engine.seek_ms(Deck::A, 1_000.0);
            if playing {
                h.engine.play(Deck::A);
            }
            match action {
                0 => h.engine.seek_ms(Deck::A, -9_000.0),
                1 => h.engine.move_ms(Deck::A, -9_000.0),
                2 => h
                    .engine
                    .move_grid_beats(Deck::A, &[0.0, 500.0, 1000.0], -32.0),
                _ => {
                    h.engine.scrub_begin(Deck::A);
                    h.engine.scrub_to_ms(Deck::A, -9_000.0);
                    h.engine.scrub_end(Deck::A);
                }
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while h.position(Deck::A) != 0 {
                assert!(
                    Instant::now() < deadline,
                    "negative action {action} did not reach zero"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            // Let the queued scrub/seek finish before asking the callback
            // for audio; the public position is optimistic while paused.
            std::thread::sleep(Duration::from_millis(30));
            assert_eq!(h.position(Deck::A), 0);
            assert_eq!(h.engine.snapshot().a.pre_roll_frames, 0);
            assert_eq!(h.engine.snapshot().a.playing, playing);
            h.engine.play(Deck::A);
            let audio = h.play_until(Deck::A, 2048);
            assert!(audio.iter().any(|sample| sample.abs() > 0.1));
            assert!(
                h.events().iter().all(|e| !e.contains("Error")),
                "{:?}",
                h.events()
            );
        }
    }
}

/// F8/F31: exercise the real decoder and callback, never a real audio device.
#[test]
fn boundary_seeks_and_jumps_leave_a_stopped_retryable_deck() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("thirty-seconds.wav");
    ramp(&wav, RATE as usize * 30);
    let short = dir.path().join("short.wav");
    ramp(&short, RATE as usize / 4);
    let mp3 = dir.path().join("noise.mp3");
    std::fs::write(&mp3, include_bytes!("fixtures/seek-noise.mp3")).unwrap();
    for path in [&wav, &short, &mp3] {
        for playing in [false, true] {
            for action in 0..4 {
                let h = harness();
                h.engine.load(Deck::A, path);
                h.wait_for_load(1);
                let total = h.engine.snapshot().a.total_frames;
                if playing {
                    h.engine.play(Deck::A);
                    h.play_until(Deck::A, 1024);
                }
                match action {
                    0 => h.engine.seek_frames(Deck::A, total),
                    1 => h.engine.seek_frames(Deck::A, total + u64::from(RATE) * 30),
                    2 => h
                        .engine
                        .move_grid_beats(Deck::A, &[0.0, 500.0, 1000.0], 128.0),
                    _ => {
                        h.engine.scrub_begin(Deck::A);
                        h.engine.scrub_to_ms(Deck::A, 90_000.0);
                        h.engine.scrub_end(Deck::A);
                    }
                }
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    h.sink.pull(512);
                    let state = h.engine.snapshot().a;
                    if state.position_frames == total && !state.playing {
                        break;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "action {action}, playing {playing}: {state:?}; {:?}",
                        h.events()
                    );
                    std::thread::sleep(Duration::from_millis(2));
                }
                assert!(
                    h.events().iter().all(|e| !e.contains("Error")),
                    "{:?}",
                    h.events()
                );
                assert!(
                    !h.engine.snapshot().a.played_out,
                    "a deliberate end seek must not auto-advance: action {action}, playing {playing}"
                );
                h.engine.play(Deck::A);
                let deadline = Instant::now() + Duration::from_secs(5);
                while h.position(Deck::A) >= total || h.position(Deck::A) < 1024 {
                    h.sink.pull(512);
                    assert!(Instant::now() < deadline, "action {action}, playing {playing}: Play at the end did not restart: {:?}; {:?}", h.engine.snapshot().a, h.events());
                    std::thread::sleep(Duration::from_millis(2));
                }
                assert!(h.engine.snapshot().a.playing);
            }
        }
    }
}

/// PLAY straight after a jump to the end, before the decode thread has made
/// the jump: the jump stops the deck as it lands, and must neither leave the
/// device asleep nor the deck stopped. Repeated, because it is a race.
#[test]
fn play_pressed_straight_after_a_jump_to_the_end_starts_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("short.wav");
    ramp(&path, RATE as usize);
    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    let total = h.engine.snapshot().a.total_frames;
    for round in 0..300 {
        h.engine.seek_frames(Deck::A, total);
        h.engine.play(Deck::A);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !(1024..total).contains(&h.position(Deck::A)) {
            h.sink.pull(256);
            assert!(Instant::now() < deadline, "round {round}: {:?}", h.engine.snapshot().a);
            std::thread::sleep(Duration::from_micros(200));
        }
        assert!(h.engine.snapshot().a.playing, "round {round}");
        h.engine.pause(Deck::A);
        h.sink.pull(1024);
    }
}

/// A seek back in the last moments of a track, with everything decoded and
/// the end announced: the deck plays on from there. Taken for the end of the
/// track, it would stop and the window would go on to the next one.
#[test]
fn a_seek_back_as_the_track_runs_out_plays_on() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("short.wav");
    ramp(&path, RATE as usize);
    let h = harness();
    h.engine.load(Deck::A, &path);
    h.wait_for_load(1);
    let total = h.engine.snapshot().a.total_frames;
    for round in 0..100 {
        h.engine.seek_frames(Deck::A, total - 2048);
        h.engine.play(Deck::A);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !(total - 1024..total).contains(&h.position(Deck::A)) {
            h.sink.pull(64);
            assert!(Instant::now() < deadline, "round {round}: {:?}", h.engine.snapshot().a);
            std::thread::sleep(Duration::from_micros(200));
        }
        h.engine.seek_frames(Deck::A, 0);
        for _ in 0..20 {
            h.sink.pull(256);
        }
        let state = h.engine.snapshot().a;
        assert!(state.playing && !state.played_out, "round {round}: {state:?}");
    }
}

/// A drag released at the very end and PLAY pressed at once, without waiting
/// for the decode thread to finish the drag: the deck starts over from zero
/// and keeps playing, as it does after a track plays out. Repeated, because
/// whether PLAY overtakes the drag's end is a race between two threads.
///
/// The end is reached three ways: past it, and at the window's duration in
/// milliseconds both as it sends a move (unrounded) and as it sends a release
/// (rounded to a whole millisecond). For this length the last two convert
/// back to one and eleven frames short of the end, which is still the end to
/// anybody holding a mouse.
#[test]
fn play_pressed_straight_after_a_drag_to_the_end_starts_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thirty-seconds.wav");
    ramp(&path, RATE as usize * 30 + 143);
    for attempt in 0..30 {
        let h = harness();
        h.engine.load(Deck::A, &path);
        h.wait_for_load(1);
        let total = h.engine.snapshot().a.total_frames;
        let duration_ms = total as f64 / f64::from(RATE) * 1000.0;
        let end_ms = [90_000.0, duration_ms, duration_ms.round()][attempt % 3];
        h.engine.scrub_begin(Deck::A);
        h.engine.scrub_to_ms(Deck::A, end_ms);
        h.engine.scrub_end(Deck::A);
        h.engine.play(Deck::A);
        let deadline = Instant::now() + Duration::from_secs(5);
        while h.position(Deck::A) >= total - 64 || h.position(Deck::A) < 4096 {
            h.sink.pull(512);
            assert!(
                Instant::now() < deadline,
                "attempt {attempt}, released at {end_ms} ms: PLAY after a drag to the end did not start over: {:?}; {:?}",
                h.engine.snapshot().a,
                h.events()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        let state = h.engine.snapshot().a;
        assert!(state.playing, "attempt {attempt}: {state:?}");
        assert!(!state.played_out, "attempt {attempt}: {state:?}");
    }
}
