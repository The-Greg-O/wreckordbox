//! Kani proofs over the reader, compiled only by `cargo kani -p rbl-anlz`.
//!
//! Each holds for every input inside the bounds it states, and says nothing
//! beyond them; `tests/damaged_files.rs` covers whole files by random damage.
//! See "Parser proofs" in `docs/development/testing.md`.

use super::*;

fn section<const H: usize, const P: usize>(tag: &[u8; 4]) -> Section {
    let header: [u8; H] = kani::any();
    let payload: [u8; P] = kani::any();
    let h: usize = kani::any();
    let p: usize = kani::any();
    kani::assume(h <= H && p <= P);
    Section::new(tag, header[..h].to_vec(), payload[..p].to_vec())
}

/// A grid of 2 beats, any values, reads back as written.
#[kani::proof]
#[kani::unwind(9)]
fn a_written_beat_grid_reads_back() {
    let beat = || Beat {
        beat_number: kani::any(),
        tempo_x100: kani::any(),
        time_ms: kani::any(),
    };
    let beats = [beat(), beat()];
    let read = write::beat_grid_section(&beats).as_beat_grid().unwrap();
    assert!(read.len() == 2 && read[0] == beats[0] && read[1] == beats[1]);
}

/// A damaged beat grid never yields more beats than its payload holds.
#[kani::proof]
#[kani::unwind(20)]
fn a_damaged_beat_grid_is_bounded_by_its_payload() {
    let grid = section::<12, 17>(b"PQTZ");
    let beats = grid.as_beat_grid().unwrap();
    assert!(beats.len() <= grid.payload.len() / 8);
    kani::cover!(beats.len() == 2, "two beats are read");
}

/// One cue entry of up to 52 bytes, any contents.
#[kani::proof]
#[kani::unwind(10)]
fn a_damaged_cue_entry_never_panics() {
    let buf: [u8; 52] = kani::any();
    let n: usize = kani::any();
    kani::assume(n >= CUE_ENTRY_MIN && n <= buf.len());
    // Comment text is decoded by the standard library; leave it out.
    kani::assume(be32(&buf[..n], CUE_ENTRY_MIN) == 0 || be32(&buf[..n], CUE_ENTRY_MIN) > 8);
    let cue = cue_entry(&buf[..n], n);
    kani::cover!(cue.rgb.is_some(), "a colour is read");
}

/// The legacy list, header and payload of any size up to one entry and a bit.
#[kani::proof]
#[kani::unwind(5)]
fn a_damaged_legacy_cue_list_never_panics() {
    let cues = section::<8, 60>(b"PCOB").as_legacy_cue_entries().unwrap();
    assert!(cues.len() <= 1);
    kani::cover!(cues.len() == 1, "an entry is read");
}

/// The vocal strip is the whole payload or nothing.
#[kani::proof]
#[kani::unwind(5)]
fn vocals_are_the_whole_payload_or_nothing() {
    let strip = section::<12, 16>(b"PVDI");
    let got = strip.as_vocals();
    assert!(got.is_none_or(|v| v.len() == strip.payload.len()));
    kani::cover!(got.is_some_and(|v| v.len() == 16), "a full strip is read");
}
