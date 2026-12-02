//! The guides an outside agent reads (`docs/agents/guide.md` and
//! `docs/agents/set-planning.md`), built into the `wreckordbox` command and
//! the MCP server, and answered in pieces an agent's context can hold: a
//! table of contents, one section, the paragraphs matching a search, or the
//! sections that changed since a version. No service, no Library, no
//! writes.
//!
//! No answer is longer than [`BUDGET`] characters unless the caller asks
//! for more (`full`, or `offset` to go on from where an answer stopped).
//!
//! The agent guide carries a version and a "What changed" list at its top
//! ([`changes`]). `tests/version.rs` keeps the two in step with the guide's
//! content: a changed guide cannot ship without a new entry.

use serde_json::{json, Value};

mod changes;

pub use changes::{body_hash, changes, recorded_hash, version, Change, CHANGES_HEADING};

/// The most characters one answer carries unless more is asked for.
pub const BUDGET: usize = 20_000;

/// One guide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Document {
    /// `agent` or `set-planning`.
    pub name: &'static str,
    /// Where it is in the repository.
    pub source: &'static str,
    pub text: &'static str,
}

/// The agent guide: every command, what it reads or changes, recipes.
pub const AGENT: Document = Document {
    name: "agent",
    source: "docs/agents/guide.md",
    text: include_str!("../../../docs/agents/guide.md"),
};

/// The set planning guide: keys, tempo, energy, the Recipe and its scores.
pub const SET_PLANNING: Document = Document {
    name: "set-planning",
    source: "docs/agents/set-planning.md",
    text: include_str!("../../../docs/agents/set-planning.md"),
};

/// One heading of a guide and the text under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// What it is asked for by: the heading's words, lower case, joined by
    /// `-`, without a leading `wreckordbox` or section number.
    pub id: String,
    pub heading: String,
    /// 2 for `##`, 3 for `###`, ...
    pub level: usize,
    /// Where its heading line starts.
    start: usize,
    /// Where its own text ends: the next heading of any level.
    own_end: usize,
    /// Where it ends with its subsections: the next heading of its level
    /// or above.
    end: usize,
}

/// What is asked of a guide. Nothing set asks for the table of contents.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ask {
    pub section: Option<String>,
    pub search: Option<String>,
    /// The sections changed since this version of the guide.
    pub since: Option<u32>,
    /// Everything, whatever its length.
    pub full: bool,
    /// The most matching paragraphs of a search (10 when left out).
    pub limit: Option<usize>,
    /// Characters of a section, or paragraphs of a search, to skip.
    pub offset: usize,
}

impl Document {
    /// The title: the `# ` heading.
    #[must_use]
    pub fn title(&self) -> &'static str {
        self.text
            .lines()
            .find_map(|line| line.strip_prefix("# "))
            .unwrap_or_default()
            .trim()
    }

    /// Every `##` and deeper heading, in order.
    #[must_use]
    pub fn sections(&self) -> Vec<Section> {
        let mut found: Vec<Section> = Vec::new();
        let mut fenced = false;
        let mut at = 0;
        let mut seen = std::collections::HashMap::<String, usize>::new();
        for line in self.text.split_inclusive('\n') {
            let start = at;
            at += line.len();
            if line.starts_with("```") {
                fenced = !fenced;
            }
            if fenced {
                continue;
            }
            let bare = line.trim_end();
            let level = bare.bytes().take_while(|b| *b == b'#').count();
            if level < 2 || !bare[level..].starts_with(' ') {
                continue;
            }
            let heading = bare[level..].trim().to_owned();
            let mut id = slug(&heading);
            let count = seen.entry(id.clone()).or_insert(0);
            *count += 1;
            if *count > 1 {
                id = format!("{id}-{count}");
            }
            found.push(Section {
                id,
                heading,
                level,
                start,
                own_end: self.text.len(),
                end: self.text.len(),
            });
        }
        for index in 0..found.len() {
            if let Some(next) = found.get(index + 1) {
                found[index].own_end = next.start;
            }
            let level = found[index].level;
            if let Some(next) = found[index + 1..].iter().find(|s| s.level <= level) {
                found[index].end = next.start;
            }
        }
        found
    }

    /// The text before the first section.
    #[must_use]
    pub fn introduction(&self) -> &'static str {
        let end = self
            .sections()
            .first()
            .map_or(self.text.len(), |section| section.start);
        &self.text[..end]
    }

    /// The section's own text, from its heading to the next heading.
    #[must_use]
    pub fn own_text(&self, section: &Section) -> &'static str {
        &self.text[section.start..section.own_end]
    }

    /// The section with its subsections.
    #[must_use]
    pub fn whole_text(&self, section: &Section) -> &'static str {
        &self.text[section.start..section.end]
    }

    /// The section asked for as `wanted`: its id, its heading, or the
    /// command it documents (`tracks rate`, `wreckordbox tracks rate`).
    ///
    /// # Errors
    /// No section, or more than one, matches: the nearest ids.
    pub fn find(&self, wanted: &str) -> Result<Section, Vec<String>> {
        let sections = self.sections();
        let asked = slug(wanted);
        if let Some(exact) = sections.iter().find(|s| s.id == asked) {
            return Ok(exact.clone());
        }
        let near: Vec<&Section> = sections
            .iter()
            .filter(|s| !asked.is_empty() && s.id.contains(&asked))
            .collect();
        match near.as_slice() {
            [one] => Ok((*one).clone()),
            [] => {
                let words: Vec<&str> = asked.split('-').filter(|w| w.len() > 2).collect();
                Err(sections
                    .iter()
                    .filter(|s| words.iter().any(|word| s.id.contains(word)))
                    .take(12)
                    .map(|s| s.id.clone())
                    .collect())
            }
            many => Err(many.iter().take(12).map(|s| s.id.clone()).collect()),
        }
    }

    /// The table of contents: one line a section, indented by its level,
    /// `id: heading`.
    #[must_use]
    pub fn contents(&self) -> Vec<String> {
        self.sections()
            .iter()
            .map(|section| {
                let heading: String = section.heading.chars().take(200).collect();
                let indent = "  ".repeat(section.level.saturating_sub(2));
                if slug(&heading) == section.id && heading.starts_with('`') {
                    format!("{indent}{}", section.id)
                } else {
                    format!("{indent}{}: {heading}", section.id)
                }
            })
            .collect()
    }

    /// The paragraphs in which every word of `text` appears, in any case,
    /// each with the section it is in.
    #[must_use]
    pub fn search(&self, text: &str) -> Vec<(Section, &'static str)> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for section in self.sections() {
            for paragraph in paragraphs(self.own_text(&section)) {
                let lower = paragraph.to_lowercase();
                if words.iter().all(|word| lower.contains(word)) {
                    found.push((section.clone(), paragraph));
                }
            }
        }
        found
    }

    /// The answer to `ask`, as the MCP server gives it and the command
    /// with `--json`.
    ///
    /// # Errors
    /// The section asked for is not in the guide (with the nearest ones),
    /// or the guide has no versions to answer `since` from.
    pub fn answer(&self, ask: &Ask) -> Result<Value, String> {
        if let Some(since) = ask.since {
            return self.since(since, ask.full);
        }
        if let Some(text) = &ask.search {
            return Ok(self.search_answer(text, ask));
        }
        if let Some(wanted) = &ask.section {
            return self.section_answer(wanted, ask);
        }
        if ask.full {
            return Ok(json!({
                "guide": self.name,
                "title": self.title(),
                "source": self.source,
                "markdown": self.text,
            }));
        }
        let mut answer = json!({
            "guide": self.name,
            "title": self.title(),
            "source": self.source,
            "contents": self.contents(),
            "how": "Each line is `id: heading`, indented under its parent. Ask for one section by its id \
                    (or a command's name, as `tracks rate`); `search` answers the matching paragraphs; \
                    `full` answers the whole guide, which is long.",
        });
        if *self == AGENT {
            answer["version"] = json!(version());
            answer["what_changed"] = json!(changes()
                .iter()
                .take(3)
                .map(Change::as_json)
                .collect::<Vec<_>>());
            answer["how"] = json!(format!(
                "{} `since` a version answers only the sections changed after it.",
                answer["how"].as_str().unwrap_or_default()
            ));
        }
        Ok(answer)
    }

    fn section_answer(&self, wanted: &str, ask: &Ask) -> Result<Value, String> {
        let section = self.find(wanted).map_err(|near| {
            if near.is_empty() {
                format!(
                    "the {} guide has no section {wanted:?}; ask with nothing for its table of contents, \
                     or search for a word",
                    self.name
                )
            } else {
                format!(
                    "the {} guide has no one section {wanted:?}; did you mean: {}",
                    self.name,
                    near.join(", ")
                )
            }
        })?;
        let whole = self.whole_text(&section);
        let children: Vec<String> = self
            .sections()
            .iter()
            .filter(|s| s.start > section.start && s.start < section.end)
            .map(|s| format!("{}: {}", s.id, s.heading))
            .collect();
        // With its subsections when that fits; else its own text and the
        // subsections' names.
        let (text, listed) = if ask.full || whole.len() <= BUDGET {
            (whole, Vec::new())
        } else {
            (self.own_text(&section), children)
        };
        let (shown, next) = if ask.full {
            (text, None)
        } else {
            window(text, ask.offset, BUDGET)
        };
        let mut answer = json!({
            "guide": self.name,
            "id": section.id,
            "heading": section.heading,
            "markdown": shown,
        });
        if !listed.is_empty() {
            answer["subsections"] = json!(listed);
            answer["note"] = json!(
                "This section with its subsections is longer than one answer: ask for a subsection by its id."
            );
        }
        if let Some(next) = next {
            answer["next_offset"] = json!(next);
            answer["note"] = json!(format!(
                "Cut at {BUDGET} characters: ask again with offset {next} for the rest, or with full."
            ));
        }
        Ok(answer)
    }

    fn search_answer(&self, text: &str, ask: &Ask) -> Value {
        let found = self.search(text);
        let limit = ask.limit.unwrap_or(10).max(1);
        let mut shown = Vec::new();
        let mut spent = 0;
        for (section, paragraph) in found.iter().skip(ask.offset).take(limit) {
            if !ask.full && spent + paragraph.len() > BUDGET && !shown.is_empty() {
                break;
            }
            spent += paragraph.len();
            let (cut, _) = if ask.full {
                (*paragraph, None)
            } else {
                window(paragraph, 0, BUDGET)
            };
            shown.push(json!({"section": section.id, "heading": section.heading, "text": cut}));
        }
        let next = ask.offset + shown.len();
        json!({
            "guide": self.name,
            "search": text,
            "total": found.len(),
            "offset": ask.offset,
            "next_offset": if next < found.len() { json!(next) } else { Value::Null },
            "matches": shown,
        })
    }

    fn since(&self, since: u32, full: bool) -> Result<Value, String> {
        if *self != AGENT {
            return Err(format!(
                "the {} guide has no versions; `since` is for the agent guide",
                self.name
            ));
        }
        let newer: Vec<Change> = changes()
            .into_iter()
            .filter(|change| change.version > since)
            .collect();
        let mut ids: Vec<String> = Vec::new();
        for change in &newer {
            for id in &change.sections {
                if !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
        }
        let mut sections = Vec::new();
        let mut not_shown = Vec::new();
        let mut spent = 0;
        for id in &ids {
            // A section named by an old entry may have gone since.
            let Ok(section) = self.find(id) else { continue };
            let text = self.own_text(&section);
            if !full && spent + text.len() > BUDGET && !sections.is_empty() {
                not_shown.push(section.id);
                continue;
            }
            spent += text.len();
            let (shown, _) = if full {
                (text, None)
            } else {
                window(text, 0, BUDGET)
            };
            sections.push(json!({"id": section.id, "heading": section.heading, "markdown": shown}));
        }
        let mut answer = json!({
            "guide": self.name,
            "version": version(),
            "since": since,
            "changes": newer.iter().map(Change::as_json).collect::<Vec<_>>(),
            "sections": sections,
        });
        if !not_shown.is_empty() {
            answer["not_shown"] = json!(not_shown);
            answer["note"] =
                json!("More changed than one answer holds: ask for each section in `not_shown` by its id.");
        }
        Ok(answer)
    }
}

/// [`Document::answer`] as text, for a terminal: Markdown as it is in the
/// guide.
#[must_use]
pub fn as_text(answer: &Value) -> String {
    let mut out = String::new();
    let line = |out: &mut String, text: &str| {
        out.push_str(text);
        out.push('\n');
    };
    if let Some(text) = answer["markdown"].as_str() {
        if answer["id"].is_null() {
            return text.trim_end().to_owned();
        }
        line(&mut out, text.trim_end());
        if let Some(subsections) = answer["subsections"].as_array() {
            line(&mut out, "\nSubsections:");
            for sub in subsections {
                line(&mut out, &format!("  {}", sub.as_str().unwrap_or_default()));
            }
        }
        if let Some(note) = answer["note"].as_str() {
            line(&mut out, &format!("\n({note})"));
        }
        return out.trim_end().to_owned();
    }
    if let Some(matches) = answer["matches"].as_array() {
        let total = answer["total"].as_u64().unwrap_or(0);
        if matches.is_empty() {
            return format!(
                "No paragraph of the {} guide has every word of {}.",
                answer["guide"].as_str().unwrap_or_default(),
                answer["search"]
            );
        }
        for found in matches {
            line(
                &mut out,
                &format!("[{}]", found["section"].as_str().unwrap_or_default()),
            );
            line(
                &mut out,
                found["text"].as_str().unwrap_or_default().trim_end(),
            );
            out.push('\n');
        }
        let next = &answer["next_offset"];
        if next.is_null() {
            line(&mut out, &format!("{total} matching paragraph(s)."));
        } else {
            line(
                &mut out,
                &format!(
                    "Showing {} of {total} matching paragraphs; --offset {next} for the next.",
                    matches.len()
                ),
            );
        }
        return out.trim_end().to_owned();
    }
    if let Some(changed) = answer["changes"].as_array() {
        line(
            &mut out,
            &format!(
                "Guide version {}; changes since version {}:",
                answer["version"], answer["since"]
            ),
        );
        if changed.is_empty() {
            line(&mut out, "  none: you have read the newest.");
        }
        for change in changed {
            line(&mut out, &change_line(change));
        }
        for section in answer["sections"].as_array().into_iter().flatten() {
            out.push('\n');
            line(
                &mut out,
                section["markdown"].as_str().unwrap_or_default().trim_end(),
            );
        }
        if let Some(note) = answer["note"].as_str() {
            line(
                &mut out,
                &format!(
                    "\n({note} {})",
                    answer["not_shown"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            );
        }
        return out.trim_end().to_owned();
    }
    line(
        &mut out,
        &format!(
            "{} ({})",
            answer["title"].as_str().unwrap_or_default(),
            answer["source"].as_str().unwrap_or_default()
        ),
    );
    if let Some(version) = answer["version"].as_u64() {
        line(&mut out, &format!("Guide version {version}. What changed:"));
        for change in answer["what_changed"].as_array().into_iter().flatten() {
            line(&mut out, &change_line(change));
        }
    }
    line(
        &mut out,
        "\nSections (`wreckordbox guide SECTION` prints one):",
    );
    for entry in answer["contents"].as_array().into_iter().flatten() {
        line(
            &mut out,
            &format!("  {}", entry.as_str().unwrap_or_default()),
        );
    }
    out.trim_end().to_owned()
}

fn change_line(change: &Value) -> String {
    format!(
        "  {} ({}): {} Sections: {}",
        change["version"],
        change["date"].as_str().unwrap_or_default(),
        change["summary"].as_str().unwrap_or_default(),
        change["sections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// `text` from `offset` characters in, at most `budget` characters, cut at
/// the end of a line when it must be cut; and the offset to go on from.
fn window(text: &'static str, offset: usize, budget: usize) -> (&'static str, Option<usize>) {
    let start = floor(text, offset.min(text.len()));
    let rest = &text[start..];
    if rest.len() <= budget {
        return (rest, None);
    }
    let hard = floor(rest, budget);
    let cut = rest[..hard].rfind('\n').map_or(hard, |at| at + 1);
    (&rest[..cut], Some(start + cut))
}

/// The nearest character boundary at or before `at`.
fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The blocks of `text` that blank lines separate, a fenced block kept
/// whole.
fn paragraphs(text: &'static str) -> Vec<&'static str> {
    let mut found = Vec::new();
    let mut start: Option<usize> = None;
    let mut fenced = false;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let here = at;
        at += line.len();
        if line.starts_with("```") {
            fenced = !fenced;
        }
        if line.trim().is_empty() && !fenced {
            if let Some(from) = start.take() {
                found.push(text[from..here].trim_end());
            }
        } else if start.is_none() {
            start = Some(here);
        }
    }
    if let Some(from) = start {
        found.push(text[from..].trim_end());
    }
    found
}

/// A heading's id: its words, lower case, joined by `-`, without a
/// leading `wreckordbox` or a section number. `` `wreckordbox tracks
/// rate` `` is `tracks-rate`; `1. Keys` is `keys`.
#[must_use]
pub fn slug(heading: &str) -> String {
    let mut words: Vec<String> = heading
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words
        .first()
        .is_some_and(|w| w.bytes().all(|b| b.is_ascii_digit()))
        && words.len() > 1
    {
        words.remove(0);
    }
    if words.first().is_some_and(|w| w == "wreckordbox") && words.len() > 1 {
        words.remove(0);
    }
    words.join("-")
}
