//! Analysis files from the crate's own writer, damaged at random: the reader
//! may refuse them or read less, but must not panic, and a file it does open
//! is written back byte for byte. Debug builds check overflow, so arithmetic
//! that would only wrap in a release fails here too.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use rbl_anlz::{parse, AnlzBuilder, Beat, PhraseEdit, Section, SECTION_FRAME};

/// Repeatable, so a failure can be run again from the file number it names.
struct Noise(u64);

impl Noise {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 33).unwrap() % limit
    }

    fn byte(&mut self) -> u8 {
        let any = u8::try_from(self.below(256)).unwrap();
        *[0x00, 0x01, 0x7f, 0x80, 0xff, any, any, any, any, any]
            .get(self.below(10))
            .unwrap()
    }

    fn bytes(&mut self, limit: usize) -> Vec<u8> {
        (0..self.below(limit)).map(|_| self.byte()).collect()
    }
}

/// One extended cue entry, its length field true and its comment length not.
fn cue(noise: &mut Noise) -> Vec<u8> {
    let mut entry = b"PCP2".to_vec();
    entry.resize(44 + noise.below(40), 0);
    for byte in &mut entry[12..] {
        *byte = noise.byte();
    }
    let len = u32::try_from(entry.len()).unwrap();
    entry[8..12].copy_from_slice(&len.to_be_bytes());
    entry[40..44].copy_from_slice(&u32::try_from(noise.below(48)).unwrap().to_be_bytes());
    entry
}

/// A song structure of 24-byte entries under a stated count that may be wrong.
fn phrases(noise: &mut Noise) -> Section {
    let mut header = 24_u32.to_be_bytes().to_vec();
    header.extend_from_slice(&u16::try_from(noise.below(8)).unwrap().to_be_bytes());
    header.extend_from_slice(&u16::try_from(noise.below(4)).unwrap().to_be_bytes());
    header.resize(20, 0);
    Section::new(b"PSSI", header, noise.bytes(160))
}

fn analysis(noise: &mut Noise) -> Vec<u8> {
    let beats: Vec<Beat> = (0..noise.below(20))
        .map(|i| Beat {
            beat_number: u16::try_from(i % 4 + 1).unwrap(),
            tempo_x100: 12_800,
            time_ms: u32::try_from(i * 469).unwrap(),
        })
        .collect();
    let cues = (0..noise.below(4)).flat_map(|_| cue(noise)).collect();
    let mut file = AnlzBuilder::new();
    file.path("/Contents/a.mp3")
        .beat_grid(&beats)
        .extended_grid_empty();
    file.waveform_scroll(b"PWV5", 2, &noise.bytes(64));
    file.copy_section(&Section::new(b"PCO2", noise.bytes(12), cues));
    file.copy_section(&Section::new(
        b"PCOB",
        vec![0, 0, 0, 1, 0, 0, 0, 2],
        noise.bytes(130),
    ));
    file.copy_section(&phrases(noise));
    file.copy_section(&Section::new(b"PVDI", noise.bytes(16), noise.bytes(32)));
    file.finish()
}

fn read_everything(bytes: &[u8]) -> bool {
    let Ok(file) = parse(bytes) else { return false };
    assert!(file.to_bytes() == bytes, "written back differently");
    let beats = file.beat_grid().unwrap_or_default();
    let _ = (
        file.path(),
        file.cue_entries(),
        file.legacy_cue_entries(),
        file.vocals(),
    );
    let _ = (file.phrases(), file.grid_offset(), file.waveform(b"PWV5"));
    let _ = (
        file.with_phrase_edit(PhraseEdit::Cut { beat: 9 }),
        file.with_extended_grid_cleared(),
    );
    let _ = (
        file.with_phrase_edit(PhraseEdit::Clear { beat: 9 }),
        file.with_grid_offset(-3),
    );
    let _ = file.with_extended_grid_edit(&beats, &beats, 0);
    for section in &file.sections {
        let _ = section.with_export_phrase_mask();
    }
    true
}

#[test]
fn a_damaged_analysis_file_never_panics_the_reader() {
    const FILES: usize = 20_000;
    let mut opened = 0;
    for number in 0..FILES {
        let mut noise = Noise(0x9e37_79b9_7f4a_7c15 ^ (number as u64 + 1));
        let mut bytes = analysis(&mut noise);
        for _ in 0..noise.below(6) {
            let at = SECTION_FRAME + noise.below(bytes.len() - SECTION_FRAME);
            bytes[at] = noise.byte();
        }
        if noise.below(8) == 0 {
            bytes.truncate(noise.below(bytes.len()));
        }
        let read = std::panic::catch_unwind(|| read_everything(&bytes));
        opened += usize::from(read.unwrap_or_else(|_| panic!("file {number} panicked the reader")));
    }
    // Damage that stops every file at the door would test nothing behind it.
    assert!(opened > FILES / 4, "only {opened} of {FILES} files opened");
}
