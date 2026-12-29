//! LRC timed-lyrics parser shared by LRCLIB and CLI/MCP callers.

use serde::{Deserialize, Serialize};

/// One timed line of synced lyrics, matching `wreckordbox_sidecar::lyrics::SyncedLine`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncedLine {
    /// Milliseconds from the start of the track.
    pub at_ms: u32,
    /// The line's text, trimmed.
    pub text: String,
}

/// Parses LRC text (`[mm:ss]`, `[mm:ss.xx]`, or `[mm:ss.xxx]` before each line)
/// into sorted timed lines. Metadata tag lines (`[ar:...]`) and blank lines are
/// skipped.
#[must_use]
pub fn parse_lrc(text: &str) -> Vec<SyncedLine> {
    let mut lines: Vec<SyncedLine> = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some(after) = rest.strip_prefix('[') {
            let Some((stamp, tail)) = after.split_once(']') else {
                break;
            };
            match parse_stamp(stamp) {
                Some(at) => stamps.push(at),
                None => break,
            }
            rest = tail.trim_start();
        }
        let words = rest.trim();
        if stamps.is_empty() || words.is_empty() {
            continue;
        }
        for at_ms in stamps {
            lines.push(SyncedLine {
                at_ms,
                text: words.to_owned(),
            });
        }
    }
    lines.sort_by_key(|line| line.at_ms);
    lines
}

fn parse_stamp(stamp: &str) -> Option<u32> {
    let (minutes, seconds) = stamp.split_once(':')?;
    let minutes: u32 = minutes.parse().ok()?;
    let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    let whole: u32 = whole.parse().ok()?;
    if whole >= 60 || fraction.len() > 3 || !fraction.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let millis = if fraction.is_empty() {
        0
    } else {
        format!("{fraction:0<3}").parse::<u32>().ok()?
    };
    minutes
        .checked_mul(60_000)?
        .checked_add(whole.checked_mul(1_000)?)?
        .checked_add(millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sorted_timed_lines_and_skips_tags() {
        let lrc = "[ti:Signal]\n[00:12.50]Second line\n[00:01]First line\n[00:20.5][01:02.125]Repeat\n[00:30.00]\n";
        let lines = parse_lrc(lrc);
        assert_eq!(
            lines,
            vec![
                SyncedLine {
                    at_ms: 1_000,
                    text: "First line".to_owned(),
                },
                SyncedLine {
                    at_ms: 12_500,
                    text: "Second line".to_owned(),
                },
                SyncedLine {
                    at_ms: 20_500,
                    text: "Repeat".to_owned(),
                },
                SyncedLine {
                    at_ms: 62_125,
                    text: "Repeat".to_owned(),
                },
            ]
        );
        assert_eq!(parse_lrc("plain text without stamps"), Vec::new());
    }
}
