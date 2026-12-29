//! Whole databases from the crate's own writer, damaged at random: the reader
//! may refuse them or read less, but must not panic. Debug builds check
//! overflow, so arithmetic that would only wrap in a release fails here too.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use rbl_pdb::build::{device_sql_string, FileBuilder};
use rbl_pdb::Pdb;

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
        // Half the damage uses the values the format gives a meaning to.
        *[0x00, 0x1f, 0x40, 0x90, 0xff, any, any, any, any, any]
            .get(self.below(10))
            .unwrap()
    }
}

fn database(noise: &mut Noise, page_size: usize) -> Vec<u8> {
    let mut file = FileBuilder::new(page_size);
    for table in [0, 2, 7, 8, 11, 12, 19] {
        let rows: Vec<Vec<u8>> = (0..noise.below(40))
            .map(|_| {
                let mut row: Vec<u8> = (0..4 + noise.below(40)).map(|_| noise.byte()).collect();
                row.extend(device_sql_string("Alx"));
                row
            })
            .collect();
        file.add_table(table, &rows);
    }
    file.finish()
}

fn read_everything(bytes: &[u8]) -> bool {
    let Ok(pdb) = Pdb::parse(bytes) else {
        return false;
    };
    let _ = (
        pdb.census(),
        pdb.property(),
        pdb.played_histories(),
        pdb.played_history_entries(),
    );
    for table in &pdb.tables {
        for row in pdb.rows(table).into_iter().take(50) {
            assert!(row.offset < bytes.len());
            let _ = (
                pdb.string_at(row.offset),
                pdb.string_ref(row, 8),
                pdb.playlist_row_bytes(row),
            );
        }
        let _ = (pdb.named_rows(table), pdb.track_rows(table));
        let _ = (pdb.playlist_nodes(table), pdb.playlist_entries(table));
    }
    true
}

#[test]
fn a_damaged_database_never_panics_the_reader() {
    const FILES: usize = 1_500;
    let mut opened = 0;
    for number in 0..FILES {
        let mut noise = Noise(0x9e37_79b9_7f4a_7c15 ^ (number as u64 + 1));
        let page_size = 512 << noise.below(4);
        let mut bytes = database(&mut noise, page_size);
        for _ in 0..noise.below(24) {
            let page = noise.below(bytes.len() / page_size) * page_size;
            let at = match noise.below(3) {
                0 => noise.below(28 + 16 * 7), // the file header and table list
                1 => page + noise.below(0x28), // a page header
                _ => page + noise.below(page_size),
            };
            bytes[at] = noise.byte();
        }
        if noise.below(4) == 0 {
            bytes.truncate(noise.below(bytes.len()));
        }
        let read = std::panic::catch_unwind(|| read_everything(&bytes));
        opened += usize::from(read.unwrap_or_else(|_| panic!("file {number} panicked the reader")));
    }
    // Damage that stops every file at the door would test nothing behind it.
    assert!(opened > FILES / 2, "only {opened} of {FILES} files opened");
}
