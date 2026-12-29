//! A track's date added (`djmdContent.StockDate`, "Date Added"): read from
//! whatever another library wrote it as, and set on tracks already in the
//! collection as edits to undo.
//!
//! [`Writer::import_file`] stamps the day of the import, which is right for
//! a new file and wrong for a track that comes from another library: there
//! the date the DJ first added it is the one to keep.

use rusqlite::types::Value;

use super::{Changed, TrackEdit, Writer};
use crate::{DbError, Result};

const COLUMN: &str = "StockDate";

/// The day a stored date names, as `StockDate` holds it (`YYYY-MM-DD`): the
/// date alone, or a date followed by a time (`2023-08-06 10:00:00`,
/// `2023-08-06T10:00:00Z`), whose time is dropped. `None` for anything that
/// is not a day of the calendar.
#[must_use]
pub fn day(text: &str) -> Option<String> {
    let text = text.trim();
    let date = text.get(..10)?;
    if !matches!(text.as_bytes().get(10), None | Some(b' ' | b'T')) {
        return None;
    }
    let shaped = date.bytes().enumerate().all(|(at, byte)| match at {
        4 | 7 => byte == b'-',
        _ => byte.is_ascii_digit(),
    });
    if !shaped {
        return None;
    }
    let year: u32 = date.get(..4)?.parse().ok()?;
    let month: u32 = date.get(5..7)?.parse().ok()?;
    let of_month: u32 = date.get(8..)?.parse().ok()?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (year > 0 && (1..=days).contains(&of_month)).then(|| date.to_owned())
}

impl Writer {
    /// Sets the date added of each `(track, date)`, all in one transaction
    /// or none, and answers the edits to undo. A track already on that day
    /// is left as it is and has no edit. A date [`day`] cannot read, or a
    /// track that is not in the collection, refuses the whole of it.
    pub fn set_dates_added_with_undo(
        &mut self,
        dates: &[(String, String)],
    ) -> Result<(Changed, Vec<TrackEdit>)> {
        let mut edits = Vec::new();
        for (track, date) in dates {
            let wanted = day(date).ok_or_else(|| {
                DbError::WriteRefused(format!("{date:?} is not a date (YYYY-MM-DD)"))
            })?;
            if !self.has_track(track)? {
                return Err(DbError::WriteRefused(format!(
                    "there is no track {track} in the collection"
                )));
            }
            let before = self.track_value(track, COLUMN)?;
            let already =
                matches!(&before, Value::Text(held) if day(held).as_ref() == Some(&wanted));
            if !already {
                edits.push(TrackEdit {
                    content: track.clone(),
                    column: COLUMN,
                    before,
                    after: Value::Text(wanted),
                });
            }
        }
        if edits.is_empty() {
            return Ok((Changed::default(), edits));
        }
        // Redo of edits not yet made: each checked, then written, at once.
        let changed = self.step_track_edits_at_once(&edits, false)?;
        Ok((changed, edits))
    }
}

#[cfg(test)]
mod tests {
    use super::day;

    #[test]
    fn a_day_is_read_from_a_date_with_or_without_a_time() {
        for text in [
            "2023-08-06",
            " 2023-08-06 ",
            "2023-08-06 10:00:00.000 +00:00",
            "2023-08-06T23:59:59Z",
        ] {
            assert_eq!(day(text).as_deref(), Some("2023-08-06"), "{text}");
        }
        assert_eq!(day("2024-02-29").as_deref(), Some("2024-02-29"));
        for text in [
            "",
            "2023",
            "2023-02-29",
            "2023-13-01",
            "2023-00-10",
            "0000-00-00",
            "06/08/2023",
            "2023-08-061",
            "2023-08-0é",
        ] {
            assert_eq!(day(text), None, "{text}");
        }
    }
}
