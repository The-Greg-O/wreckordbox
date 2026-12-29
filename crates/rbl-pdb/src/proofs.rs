//! Kani proofs over the reader, compiled only by `cargo kani -p rbl-pdb`.
//!
//! Each holds for every input inside the bounds it states, and says nothing
//! beyond them; `tests/damaged_files.rs` covers whole files by random damage.
//! See "Parser proofs" in `docs/development/testing.md`.

use super::*;
use crate::build::{long_ascii, long_utf16le, short_ascii};

fn pdb(bytes: &[u8], page_size: u32) -> Pdb<'_> {
    Pdb {
        bytes,
        page_size,
        tables: Vec::new(),
    }
}

/// Any file up to 64 bytes, any offset: a length is never zero and never runs
/// past the end of the file.
#[kani::proof]
fn a_string_length_stays_inside_the_file() {
    let buf: [u8; 64] = kani::any();
    let n: usize = kani::any();
    kani::assume(n <= buf.len());
    let offset: usize = kani::any();
    let got = pdb(&buf[..n], 4096).string_len_at(offset);
    if let Some(len) = got {
        assert!(len > 0 && offset < n && len <= n - offset);
    }
    kani::cover!(
        got.is_some() && buf[offset] == 0x40,
        "a long string is measured"
    );
    kani::cover!(
        got.is_some() && buf[offset] == 0x03,
        "a short string is measured"
    );
    kani::cover!(got.is_none() && offset < n, "a string is refused");
}

/// Every length the 16-bit header can state, in files up to 65,600 bytes.
#[kani::proof]
fn every_stated_string_length_is_checked_against_the_file() {
    let mut buf = [0_u8; 65_600];
    buf[0] = kani::any();
    buf[1] = kani::any();
    buf[2] = kani::any();
    let n: usize = kani::any();
    kani::assume(n >= 1 && n <= buf.len());
    let got = pdb(&buf[..n], 4096).string_len_at(0);
    if let Some(len) = got {
        assert!(len > 0 && len <= n);
    }
    kani::cover!(got == Some(65_535), "the longest string is accepted");
}

fn ascii(buf: &[u8; 3]) -> &str {
    let n: usize = kani::any();
    kani::assume(n <= buf.len());
    kani::assume(buf.iter().all(u8::is_ascii));
    std::str::from_utf8(&buf[..n]).unwrap()
}

/// What the writer writes, the reader measures exactly: ASCII up to 3 bytes.
#[kani::proof]
#[kani::unwind(6)]
fn a_written_short_string_measures_its_own_length() {
    let text: [u8; 3] = kani::any();
    let written = short_ascii(ascii(&text));
    assert_eq!(pdb(&written, 4096).string_len_at(0), Some(written.len()));
}

#[kani::proof]
#[kani::unwind(6)]
fn a_written_long_string_measures_its_own_length() {
    let text: [u8; 3] = kani::any();
    let written = long_ascii(ascii(&text));
    assert_eq!(pdb(&written, 4096).string_len_at(0), Some(written.len()));
}

#[kani::proof]
#[kani::unwind(6)]
fn a_written_utf16_string_measures_its_own_length() {
    let text: [u8; 3] = kani::any();
    let written = long_utf16le(ascii(&text));
    assert_eq!(pdb(&written, 4096).string_len_at(0), Some(written.len()));
}

/// Opening any file of up to 60 bytes, room for two table pointers.
#[kani::proof]
#[kani::unwind(5)]
fn opening_a_file_never_panics() {
    let buf: [u8; 60] = kani::any();
    let n: usize = kani::any();
    kani::assume(n <= buf.len());
    let opened = Pdb::parse(&buf[..n]);
    kani::cover!(
        matches!(&opened, Ok(p) if p.tables.len() == 2),
        "two tables are read"
    );
}

/// The smallest real page, any contents and truncation, whose header states
/// more rows than the page can index: it yields nothing.
#[kani::proof]
#[kani::unwind(2)]
fn a_row_count_too_big_for_the_page_yields_nothing() {
    let buf: [u8; 512] = kani::any();
    let n: usize = kani::any();
    kani::assume(n <= buf.len());
    // 13 footer groups of 16 rows fit between the page header and its end.
    kani::assume(row_index_len(&buf[..n]) > 13 * 16);
    let table = TableRef {
        page_type: PageType::Tracks,
        first_page: 0,
        last_page: 0,
    };
    assert!(pdb(&buf[..n], 512).rows(&table).is_empty());
    kani::cover!(
        n == 512 && buf[0x1b] & 0x40 == 0,
        "a whole data page is refused"
    );
}

/// The same page stating a single row: it lies inside the file or is dropped.
#[kani::proof]
#[kani::unwind(3)]
fn a_single_damaged_row_stays_inside_the_file() {
    let buf: [u8; 512] = kani::any();
    let n: usize = kani::any();
    kani::assume(n <= buf.len());
    kani::assume(row_index_len(&buf[..n]) == 1);
    let table = TableRef {
        page_type: PageType::Tracks,
        first_page: 0,
        last_page: 0,
    };
    let rows = pdb(&buf[..n], 512).rows(&table);
    assert!(rows.len() <= 1);
    if let Some(row) = rows.first() {
        assert!(row.page_offset == 0 && row.offset >= PAGE_HEADER_LEN && row.offset < n);
    }
    kani::cover!(rows.len() == 1, "the row is read");
}
