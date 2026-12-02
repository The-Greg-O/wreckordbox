//! The agent guide's version and its "What changed" list.
//!
//! The list is the guide's first section. Each entry is one list item:
//!
//! ```text
//! - **3** (2026-12-01): What changed, in a sentence or two. Sections:
//!   `tracks-rate`, `guide`.
//! ```
//!
//! newest first; the guide's version is the newest entry's. After the
//! entries a comment records the hash of everything outside that section
//! (`<!-- guide-content: 0123456789abcdef -->`). A test recomputes it, so
//! whoever changes the guide must add an entry and record the new hash.

use serde_json::{json, Value};

use crate::AGENT;

/// The heading of the list.
pub const CHANGES_HEADING: &str = "What changed";

const HASH_MARK: &str = "<!-- guide-content: ";

/// One entry of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub version: u32,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub summary: String,
    /// The ids of the sections it touches.
    pub sections: Vec<String>,
}

impl Change {
    #[must_use]
    pub fn as_json(&self) -> Value {
        json!({
            "version": self.version,
            "date": self.date,
            "summary": self.summary,
            "sections": self.sections,
        })
    }
}

/// The "What changed" section: where it starts and ends in the guide.
fn span() -> Option<(usize, usize)> {
    let section = AGENT
        .sections()
        .into_iter()
        .find(|section| section.level == 2 && section.heading == CHANGES_HEADING)?;
    Some((section.start, section.end))
}

/// The entries, newest first.
#[must_use]
pub fn changes() -> Vec<Change> {
    let Some((start, end)) = span() else {
        return Vec::new();
    };
    let mut entries: Vec<String> = Vec::new();
    for line in AGENT.text[start..end].lines().skip(1) {
        if line.starts_with("- **") {
            entries.push(line.to_owned());
        } else if line.starts_with("  ") && !line.trim().is_empty() {
            if let Some(entry) = entries.last_mut() {
                entry.push(' ');
                entry.push_str(line.trim());
            }
        }
    }
    entries.iter().filter_map(|entry| parse(entry)).collect()
}

fn parse(entry: &str) -> Option<Change> {
    let rest = entry.strip_prefix("- **")?;
    let (version, rest) = rest.split_once("**")?;
    let rest = rest.trim_start().strip_prefix('(')?;
    let (date, rest) = rest.split_once(')')?;
    let rest = rest.trim_start().strip_prefix(':')?.trim();
    let (summary, named) = rest.rsplit_once("Sections:").unwrap_or((rest, ""));
    Some(Change {
        version: version.trim().parse().ok()?,
        date: date.trim().to_owned(),
        summary: summary.trim().to_owned(),
        sections: named
            .split('`')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect(),
    })
}

/// The guide's version: the newest entry's; 0 for a guide with no list.
#[must_use]
pub fn version() -> u32 {
    changes().first().map_or(0, |change| change.version)
}

/// The content hash the list records.
#[must_use]
pub fn recorded_hash() -> Option<String> {
    let (start, end) = span()?;
    let section = &AGENT.text[start..end];
    let rest = &section[section.find(HASH_MARK)? + HASH_MARK.len()..];
    Some(rest.split_whitespace().next()?.to_owned())
}

/// The hash of the guide's content: everything outside the "What changed"
/// section (FNV-1a, 64 bits, as 16 hex digits).
#[must_use]
pub fn body_hash() -> String {
    let (start, end) = span().unwrap_or((0, 0));
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in AGENT.text[..start].bytes().chain(AGENT.text[end..].bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}
