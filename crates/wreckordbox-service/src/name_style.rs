//! The Name style: the one way names are written in the Library, and every
//! departure from it.
//!
//! Pure: tracks' texts in ([`Track`]), findings and proposals out
//! ([`check`]). Nothing here reads the Library or the Sidecar; the command
//! over it is [`crate::names`].
//!
//! The style (`CONTEXT.md`, **Name style**):
//!
//! 1. Artist: every credited artist as that artist writes the name,
//!    separated by `, `. No other joiner between separate artists.
//! 2. Title: a mix name in round brackets with its generic words
//!    capitalised.
//! 3. Label: the label's name, one spelling.
//! 4. One spelling per name across the Library. Two spellings are the same
//!    name when they differ only in letter case, accents, spaces or
//!    punctuation, or by a country suffix such as ` (UK)` at the end.
//! 5. No stray spaces in title, artist, label or album.
//!
//! A finding reports a departure; a [`Proposal`] is the one value a track's
//! field would hold with every certain fix made, since two fixes to the
//! same field cannot wait in Review side by side.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

use serde::{Deserialize, Serialize};
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// The field of a track a finding is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Title,
    Artist,
    Label,
    Album,
}

impl Field {
    /// The field's name, which is also the name of its kind of Fact.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Artist => "artist",
            Self::Label => "label",
            Self::Album => "album",
        }
    }
}

/// What kind of departure a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// Leading, trailing, doubled or non-breaking spaces.
    StraySpaces,
    /// A bracketed mix name whose generic words are not capitalised.
    MixNameCase,
    /// A name written more than one way.
    TwoSpellings,
    /// Separate artists joined otherwise than by `, `.
    Joiner,
    /// A name ending in a bracketed country code.
    CountrySuffix,
    /// The same artists credited in different orders.
    SameArtistsOtherOrder,
    /// Labels that differ only by a trailing Records, Recordings or Music.
    MaybeSameLabel,
}

impl Code {
    /// Every code, in the order the counts are given.
    pub const ALL: [Self; 7] = [
        Self::StraySpaces,
        Self::MixNameCase,
        Self::TwoSpellings,
        Self::Joiner,
        Self::CountrySuffix,
        Self::SameArtistsOtherOrder,
        Self::MaybeSameLabel,
    ];

    /// The code as the answer names it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::StraySpaces => "stray_spaces",
            Self::MixNameCase => "mix_name_case",
            Self::TwoSpellings => "two_spellings",
            Self::Joiner => "joiner",
            Self::CountrySuffix => "country_suffix",
            Self::SameArtistsOtherOrder => "same_artists_other_order",
            Self::MaybeSameLabel => "maybe_same_label",
        }
    }

    /// How sure a fix of this kind is, as the confidence of its Fact.
    #[must_use]
    pub fn confidence(self) -> f64 {
        match self {
            Self::StraySpaces => 1.0,
            Self::MixNameCase => 0.95,
            _ => 0.8,
        }
    }
}

/// One track's names as the Library holds them, untouched.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    /// The Library's Label field or, when that is empty, the standing
    /// `label` Fact ([`Self::label_from_fact`]).
    pub label: String,
    pub album: String,
    /// The label is a Fact's, not the Library's field.
    pub label_from_fact: bool,
}

/// One way a name (or a credit) is written, and on which tracks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Written {
    pub value: String,
    /// On how many tracks.
    pub count: usize,
    /// Those tracks, in the Library's order.
    pub tracks: Vec<String>,
}

/// One departure from the Name style.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub code: Code,
    pub field: Field,
    /// The tracks that depart: the one track of a finding about one field,
    /// the tracks not written the proposed way of a finding about a name,
    /// or every track concerned when nothing is proposed.
    pub tracks: Vec<String>,
    /// A finding about one track's field: the field as the Library holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// A finding about a name: each way it is written, most tracks first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub written: Vec<Written>,
    /// The fix: the field's new text of a finding about one field, the one
    /// spelling of a finding about a name. Absent: reported only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed: Option<String>,
    /// The rule and the evidence, in words.
    pub why: String,
    /// How many tracks depart; `tracks` may be cut short of it in an answer.
    #[serde(default)]
    pub tracks_total: usize,
    /// The tracks a check of some tracks selects this finding by: those
    /// that depart, so a track already written the proposed way is not
    /// told of it. Not in the answer.
    #[serde(skip)]
    pub concerns: Vec<String>,
}

/// The one value a track's field would hold with every certain fix made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub track: String,
    pub field: Field,
    /// The field as the Library holds it (a Fact's, for a label from one).
    pub value: String,
    pub proposed: String,
    /// The codes of the fixes made, in the order they were made.
    pub codes: Vec<Code>,
    /// Each fix's rule and evidence, in words.
    pub why: String,
    /// The least sure of its fixes.
    pub confidence: f64,
}

/// What [`check`] answers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Checked {
    /// Most certain first.
    pub findings: Vec<Finding>,
    /// In the Library's track order, then title, artist, label, album.
    pub proposals: Vec<Proposal>,
}

impl Checked {
    /// Only what concerns `tracks`: each finding one of them departs in
    /// (still with the whole Library's evidence), and their proposals.
    #[must_use]
    pub fn about(mut self, tracks: &BTreeSet<String>) -> Self {
        self.findings
            .retain(|finding| finding.concerns.iter().any(|id| tracks.contains(id)));
        self.proposals
            .retain(|proposal| tracks.contains(&proposal.track));
        self
    }
}

// ---------------------------------------------------------------- texts

/// `text` with every kind of space made a plain one, runs made one space
/// and none at either end.
#[must_use]
pub fn tidy(text: &str) -> String {
    text.split(char::is_whitespace)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Which stray spaces `text` has, in words; empty when it has none.
fn strays(text: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    if text.starts_with(char::is_whitespace) {
        found.push("at the start");
    }
    if text.ends_with(char::is_whitespace) {
        found.push("at the end");
    }
    let inside = text.trim();
    if inside.chars().any(|c| c.is_whitespace() && c != ' ') {
        found.push("non-breaking or other unusual spaces");
    }
    let plain: String = inside
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    if plain.contains("  ") {
        found.push("doubled");
    }
    found
}

/// What makes two spellings the same name: letters and digits only,
/// without case or accents. A name with no letter or digit is itself.
#[must_use]
pub fn key(name: &str) -> String {
    let mut key = String::new();
    for c in name.nfkd().filter(|c| !is_combining_mark(*c)) {
        match c {
            'ø' | 'Ø' => key.push('o'),
            'æ' | 'Æ' => key.push_str("ae"),
            'œ' | 'Œ' => key.push_str("oe"),
            'ß' => key.push_str("ss"),
            'đ' | 'Đ' | 'ð' | 'Ð' => key.push('d'),
            'ł' | 'Ł' => key.push('l'),
            c if c.is_alphanumeric() => key.extend(c.to_lowercase()),
            _ => {}
        }
    }
    if key.is_empty() {
        return tidy(name).to_lowercase();
    }
    key
}

/// Bracketed capitals at the end of a name that are not a country.
const NOT_COUNTRIES: [&str; 6] = ["VIP", "DJ", "MC", "EP", "LP", "AKA"];

/// A name and the bracketed two- or three-letter country code it ends in.
fn country(name: &str) -> (&str, Option<&str>) {
    let Some(open) = name.rfind(" (") else {
        return (name, None);
    };
    let Some(code) = name[open + 2..].strip_suffix(')') else {
        return (name, None);
    };
    let is_code = (2..=3).contains(&code.len())
        && code.bytes().all(|b| b.is_ascii_uppercase())
        && !NOT_COUNTRIES.contains(&code);
    let bare = name[..open].trim_end();
    if is_code && !bare.is_empty() {
        (bare, Some(code))
    } else {
        (name, None)
    }
}

/// The generic words of a mix name, as the style writes them.
const GENERIC: [&str; 11] = [
    "Mix",
    "Remix",
    "Edit",
    "Extended",
    "Original",
    "Radio",
    "Club",
    "Dub",
    "Version",
    "Instrumental",
    "VIP",
];

/// The generic words a mix name ends in.
const ENDINGS: [&str; 7] = [
    "mix",
    "remix",
    "edit",
    "dub",
    "version",
    "instrumental",
    "vip",
];

fn generic(word: &str) -> Option<&'static str> {
    GENERIC
        .iter()
        .copied()
        .find(|generic| generic.eq_ignore_ascii_case(word))
}

/// The runs of letters in `text`, as byte ranges.
fn words(text: &str) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices() {
        match (c.is_alphabetic(), start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                runs.push(from..at);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        runs.push(from..text.len());
    }
    runs
}

/// `title` with the generic words of each bracketed mix name capitalised,
/// when any is not. A bracket is a mix name when it ends in one of
/// [`ENDINGS`] or holds generic words only.
#[must_use]
pub fn mix_name_cased(title: &str) -> Option<String> {
    let mut fixed = String::with_capacity(title.len());
    let mut rest = title;
    let mut changed = false;
    while let Some(open) = rest.find('(') {
        let Some(len) = rest[open..].find(')') else {
            break;
        };
        let inside = &rest[open + 1..open + len];
        fixed.push_str(&rest[..=open]);
        let runs = words(inside);
        let is_mix_name = runs.last().is_some_and(|last| {
            ENDINGS
                .iter()
                .any(|ending| ending.eq_ignore_ascii_case(&inside[last.clone()]))
        }) || (!runs.is_empty()
            && runs
                .iter()
                .all(|run| generic(&inside[run.clone()]).is_some()));
        if is_mix_name {
            let mut at = 0;
            for run in runs {
                fixed.push_str(&inside[at..run.start]);
                let word = &inside[run.clone()];
                match generic(word) {
                    Some(styled) if styled != word => {
                        fixed.push_str(styled);
                        changed = true;
                    }
                    _ => fixed.push_str(word),
                }
                at = run.end;
            }
            fixed.push_str(&inside[at..]);
        } else {
            fixed.push_str(inside);
        }
        fixed.push(')');
        rest = &rest[open + len + 1..];
    }
    fixed.push_str(rest);
    changed.then_some(fixed)
}

/// The words that join separate artists otherwise than the style does,
/// each as it stands between two spaces, compared without case.
const JOINERS: [&str; 10] = [
    "&",
    "x",
    "feat.",
    "feat",
    "ft.",
    "ft",
    "featuring",
    "vs",
    "vs.",
    "+",
];

/// Where joiner words stand in `part`: the byte range of each, with the
/// spaces around it.
fn joiners(part: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    for word in part.split(' ') {
        let end = at + word.len();
        if at > 0
            && end < part.len()
            && JOINERS
                .iter()
                .any(|joiner| joiner.eq_ignore_ascii_case(word))
        {
            found.push(at - 1..end + 1);
        }
        at = end + 1;
    }
    found
}

/// More joiner words than this in one credit are not all tried.
const MOST_JOINERS: usize = 6;

/// `part` cut at the largest choice of its joiner words whose every piece
/// `known` says is a name credited by itself on another track.
fn cut_at_joiners(part: &str, known: &dyn Fn(&str) -> bool) -> Option<Vec<String>> {
    let found = joiners(part);
    if found.is_empty() || found.len() > MOST_JOINERS {
        return None;
    }
    let mut best: Option<Vec<String>> = None;
    for choice in 1_u32..(1 << found.len()) {
        let mut pieces = Vec::new();
        let mut from = 0;
        for (n, joiner) in found.iter().enumerate() {
            if choice & (1 << n) != 0 {
                pieces.push(part[from..joiner.start].trim().to_owned());
                from = joiner.end;
            }
        }
        pieces.push(part[from..].trim().to_owned());
        if pieces.iter().all(|piece| !piece.is_empty() && known(piece))
            && best.as_ref().is_none_or(|b| pieces.len() > b.len())
        {
            best = Some(pieces);
        }
    }
    best
}

// ---------------------------------------------------------------- names

/// One name of a credit, or a label.
#[derive(Debug, Clone)]
struct Name {
    /// Without its country suffix.
    bare: String,
    suffix: Option<String>,
    key: String,
}

impl Name {
    fn of(written: &str) -> Self {
        let (bare, suffix) = country(written);
        Self {
            bare: bare.to_owned(),
            suffix: suffix.map(str::to_owned),
            key: key(bare),
        }
    }

    fn written(&self) -> String {
        match &self.suffix {
            Some(code) => format!("{} ({code})", self.bare),
            None => self.bare.clone(),
        }
    }
}

/// Every way the names of one field are written across the Library.
#[derive(Default)]
struct Spellings {
    /// Key to spelling (without suffix) to the rows of the tracks so written.
    by_key: BTreeMap<String, BTreeMap<String, BTreeSet<usize>>>,
    /// Keys written somewhere without a country suffix.
    bare: BTreeSet<String>,
}

impl Spellings {
    fn add(&mut self, name: &Name, row: usize) {
        self.by_key
            .entry(name.key.clone())
            .or_default()
            .entry(name.bare.clone())
            .or_default()
            .insert(row);
        if name.suffix.is_none() {
            self.bare.insert(name.key.clone());
        }
    }

    /// The spelling on the most tracks, when the name is written more than
    /// one way and one way leads.
    fn preferred(&self, key: &str) -> Option<&str> {
        let ways = self.by_key.get(key)?;
        if ways.len() < 2 {
            return None;
        }
        let most = ways.values().map(BTreeSet::len).max()?;
        let mut leading = ways.iter().filter(|(_, rows)| rows.len() == most);
        let (spelling, _) = leading.next()?;
        leading.next().is_none().then_some(spelling.as_str())
    }

    /// `name` as the style writes it, and what was fixed.
    fn styled(&self, name: &Name, row: usize) -> (String, Vec<(Code, String)>) {
        let mut why = Vec::new();
        let mut bare = name.bare.clone();
        if let Some(preferred) = self.preferred(&name.key) {
            if preferred != name.bare {
                let others = self.by_key[&name.key][preferred]
                    .iter()
                    .filter(|other| **other != row)
                    .count();
                why.push((
                    Code::TwoSpellings,
                    format!(
                        "written {preferred} on {others} other {}, {} here",
                        plural(others, "track"),
                        name.bare
                    ),
                ));
                preferred.clone_into(&mut bare);
            }
        }
        match &name.suffix {
            Some(code) if self.bare.contains(&name.key) => {
                why.push((
                    Code::CountrySuffix,
                    format!("{bare} is written without ({code}) on other tracks"),
                ));
                (bare, why)
            }
            Some(code) => (format!("{bare} ({code})"), why),
            None => (bare, why),
        }
    }
}

fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        word.to_owned()
    } else {
        format!("{word}s")
    }
}

/// A track's artist credit, taken apart.
struct Credit {
    /// The field, tidied.
    tidied: String,
    /// The comma-separated parts, each where it stands in `tidied`.
    parts: Vec<Range<usize>>,
    /// The artists, once joiners between known names are cut.
    names: Vec<Name>,
    /// The credit is to be written again as its names joined by `, `.
    rejoin: bool,
}

fn comma_parts(tidied: &str) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let mut at = 0;
    for piece in tidied.split(',') {
        let trimmed = piece.trim();
        if !trimmed.is_empty() {
            let start = at + (piece.len() - piece.trim_start().len());
            parts.push(start..start + trimmed.len());
        }
        at += piece.len() + 1;
    }
    parts
}

struct Rows<'a> {
    tracks: &'a [Track],
}

impl Rows<'_> {
    fn ids(&self, rows: &BTreeSet<usize>) -> Vec<String> {
        rows.iter()
            .map(|row| self.tracks[*row].id.clone())
            .collect()
    }

    fn written(&self, ways: &BTreeMap<String, BTreeSet<usize>>) -> Vec<Written> {
        let mut written: Vec<(usize, Written)> = ways
            .iter()
            .map(|(value, rows)| {
                (
                    rows.iter().next().copied().unwrap_or(0),
                    Written {
                        value: value.clone(),
                        count: rows.len(),
                        tracks: self.ids(rows),
                    },
                )
            })
            .collect();
        written
            .sort_by(|(a_first, a), (b_first, b)| b.count.cmp(&a.count).then(a_first.cmp(b_first)));
        written.into_iter().map(|(_, written)| written).collect()
    }
}

fn counted(written: &[Written]) -> String {
    written
        .iter()
        .map(|way| {
            format!(
                "{} on {} {}",
                way.value,
                way.count,
                plural(way.count, "track")
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A finding with where it sorts: its certainty, then the Library's order.
type Ranked = ((u8, usize), Finding);

/// The findings about how one field's names are spelled: two spellings and
/// country suffixes.
fn spelling_findings(rows: &Rows<'_>, field: Field, spellings: &Spellings, out: &mut Vec<Ranked>) {
    for (key, ways) in &spellings.by_key {
        if ways.len() < 2 {
            continue;
        }
        let written = rows.written(ways);
        let all: BTreeSet<usize> = ways.values().flatten().copied().collect();
        let preferred = spellings.preferred(key);
        let departing: BTreeSet<usize> = match preferred {
            Some(preferred) => ways
                .iter()
                .filter(|(spelling, _)| spelling.as_str() != preferred)
                .flat_map(|(_, rows)| rows.iter().copied())
                .collect(),
            None => all.clone(),
        };
        let why = match preferred {
            Some(_) => format!("one name, written {}", counted(&written)),
            None => format!(
                "one name, written {}: a tie, so no spelling is proposed",
                counted(&written)
            ),
        };
        out.push((
            (
                if preferred.is_some() { 2 } else { 5 },
                all.iter().next().copied().unwrap_or(0),
            ),
            Finding {
                code: Code::TwoSpellings,
                field,
                tracks: rows.ids(&departing),
                value: None,
                written,
                proposed: preferred.map(str::to_owned),
                why,
                concerns: rows.ids(&departing),
                tracks_total: 0,
            },
        ));
    }
}

/// The artists of every track, taken apart: commas first, then the joiner
/// words between names each credited by itself on another track.
fn credits(tracks: &[Track]) -> Vec<Credit> {
    let tidied: Vec<String> = tracks.iter().map(|track| tidy(&track.artist)).collect();
    let parts: Vec<Vec<Range<usize>>> = tidied.iter().map(|text| comma_parts(text)).collect();
    // Which tracks credit each name by itself: as a whole comma part.
    let mut alone: HashMap<String, BTreeSet<usize>> = HashMap::new();
    for (row, (text, parts)) in tidied.iter().zip(&parts).enumerate() {
        for part in parts {
            alone
                .entry(Name::of(&text[part.clone()]).key)
                .or_default()
                .insert(row);
        }
    }
    tidied
        .into_iter()
        .zip(parts)
        .enumerate()
        .map(|(row, (tidied, parts))| {
            let known = |name: &str| {
                alone
                    .get(&Name::of(name).key)
                    .is_some_and(|rows| rows.iter().any(|other| *other != row))
            };
            let mut names = Vec::new();
            let mut cut = false;
            for part in &parts {
                let text = &tidied[part.clone()];
                match cut_at_joiners(text, &known) {
                    Some(pieces) => {
                        cut = true;
                        names.extend(pieces.iter().map(|piece| Name::of(piece)));
                    }
                    None => names.push(Name::of(text)),
                }
            }
            let styled = parts
                .iter()
                .map(|part| &tidied[part.clone()])
                .collect::<Vec<_>>()
                .join(", ");
            // Commas spaced another way are a joiner too, on the same proof.
            let commas = styled != tidied
                && parts.len() > 1
                && parts.iter().all(|part| known(&tidied[part.clone()]));
            Credit {
                rejoin: cut || commas,
                tidied,
                parts,
                names,
            }
        })
        .collect()
}

/// Every departure from the Name style in `tracks`, which are the whole
/// Library in its own order, and each field's proposal.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn check(tracks: &[Track]) -> Checked {
    let rows = Rows { tracks };
    let mut ranked: Vec<Ranked> = Vec::new();
    let credits = credits(tracks);

    // Spellings across the Library.
    let mut artists = Spellings::default();
    let mut labels = Spellings::default();
    let label_names: Vec<Option<Name>> = tracks
        .iter()
        .map(|track| {
            let tidied = tidy(&track.label);
            (!tidied.is_empty()).then(|| Name::of(&tidied))
        })
        .collect();
    for (row, credit) in credits.iter().enumerate() {
        for name in &credit.names {
            artists.add(name, row);
        }
        if let Some(label) = &label_names[row] {
            labels.add(label, row);
        }
    }

    let mut proposals = Vec::new();
    for (row, track) in tracks.iter().enumerate() {
        let one = |code: Code, field: Field, value: &str, proposed: Option<String>, why: String| {
            Finding {
                code,
                field,
                tracks: vec![track.id.clone()],
                value: Some(value.to_owned()),
                written: Vec::new(),
                proposed,
                why,
                concerns: vec![track.id.clone()],
                tracks_total: 0,
            }
        };
        let credit = &credits[row];
        for (field, value) in [
            (Field::Title, &track.title),
            (Field::Artist, &track.artist),
            (Field::Label, &track.label),
            (Field::Album, &track.album),
        ] {
            let mut fixes: Vec<(Code, String)> = Vec::new();
            let mut proposed = tidy(value);
            if proposed.is_empty() {
                continue;
            }
            let stray = strays(value);
            if !stray.is_empty() {
                let why = format!("stray spaces: {}", stray.join(", "));
                ranked.push((
                    (0, row),
                    one(
                        Code::StraySpaces,
                        field,
                        value,
                        Some(proposed.clone()),
                        why.clone(),
                    ),
                ));
                fixes.push((Code::StraySpaces, why));
            }
            match field {
                Field::Title => {
                    if let Some(cased) = mix_name_cased(&proposed) {
                        let why = "the generic words of a mix name are capitalised".to_owned();
                        ranked.push((
                            (1, row),
                            one(
                                Code::MixNameCase,
                                field,
                                value,
                                Some(cased.clone()),
                                why.clone(),
                            ),
                        ));
                        fixes.push((Code::MixNameCase, why));
                        proposed = cased;
                    }
                }
                Field::Artist => {
                    if credit.rejoin {
                        let joined = credit
                            .names
                            .iter()
                            .map(Name::written)
                            .collect::<Vec<_>>()
                            .join(", ");
                        let why = format!(
                            "{} are each credited by themselves on other tracks; separate artists are joined by a comma and a space",
                            credit
                                .names
                                .iter()
                                .map(|name| name.bare.as_str())
                                .collect::<Vec<_>>()
                                .join(" and ")
                        );
                        ranked.push((
                            (3, row),
                            one(Code::Joiner, field, value, Some(joined), why.clone()),
                        ));
                        fixes.push((Code::Joiner, why));
                    }
                    let styled: Vec<String> = credit
                        .names
                        .iter()
                        .map(|name| {
                            let (styled, why) = artists.styled(name, row);
                            fixes.extend(why);
                            styled
                        })
                        .collect();
                    if credit.rejoin {
                        proposed = styled.join(", ");
                    } else {
                        // The separators stay as they are written.
                        let mut spliced = String::new();
                        let mut at = 0;
                        for (part, name) in credit.parts.iter().zip(&styled) {
                            spliced.push_str(&credit.tidied[at..part.start]);
                            spliced.push_str(name);
                            at = part.end;
                        }
                        spliced.push_str(&credit.tidied[at..]);
                        proposed = spliced;
                    }
                }
                Field::Label => {
                    if let Some(name) = &label_names[row] {
                        let (styled, why) = labels.styled(name, row);
                        fixes.extend(why);
                        proposed = styled;
                    }
                }
                Field::Album => {}
            }
            if proposed != *value && !fixes.is_empty() {
                let mut codes: Vec<Code> = Vec::new();
                for (code, _) in &fixes {
                    if !codes.contains(code) {
                        codes.push(*code);
                    }
                }
                proposals.push(Proposal {
                    track: track.id.clone(),
                    field,
                    value: value.clone(),
                    proposed,
                    confidence: codes
                        .iter()
                        .map(|code| code.confidence())
                        .fold(1.0, f64::min),
                    codes,
                    why: fixes
                        .into_iter()
                        .map(|(_, why)| why)
                        .collect::<Vec<_>>()
                        .join("; "),
                });
            }
        }
    }

    spelling_findings(&rows, Field::Artist, &artists, &mut ranked);
    spelling_findings(&rows, Field::Label, &labels, &mut ranked);
    suffix_findings(
        &rows,
        Field::Artist,
        &artists,
        credits
            .iter()
            .enumerate()
            .flat_map(|(row, credit)| credit.names.iter().map(move |name| (row, name))),
        &mut ranked,
    );
    suffix_findings(
        &rows,
        Field::Label,
        &labels,
        label_names
            .iter()
            .enumerate()
            .filter_map(|(row, name)| name.as_ref().map(|name| (row, name))),
        &mut ranked,
    );
    order_findings(&rows, &credits, &mut ranked);
    label_stem_findings(&rows, &labels, &mut ranked);

    ranked.sort_by_key(|(rank, _)| *rank);
    Checked {
        findings: ranked
            .into_iter()
            .map(|(_, mut finding)| {
                finding.tracks_total = finding.tracks.len();
                finding
            })
            .collect(),
        proposals,
    }
}

/// Names ending in a country code: reported, and proposed without it only
/// where the bare name is also written.
fn suffix_findings<'a>(
    rows: &Rows<'_>,
    field: Field,
    spellings: &Spellings,
    names: impl Iterator<Item = (usize, &'a Name)>,
    out: &mut Vec<Ranked>,
) {
    let mut suffixed: BTreeMap<(String, String), (String, BTreeSet<usize>)> = BTreeMap::new();
    for (row, name) in names {
        if let Some(code) = &name.suffix {
            suffixed
                .entry((name.key.clone(), code.clone()))
                .or_insert_with(|| (name.written(), BTreeSet::new()))
                .1
                .insert(row);
        }
    }
    for ((key, code), (written, on)) in suffixed {
        let bare_rows: BTreeSet<usize> = spellings
            .by_key
            .get(&key)
            .into_iter()
            .flat_map(BTreeMap::values)
            .flatten()
            .copied()
            .filter(|row| !on.contains(row))
            .collect();
        let proposed = spellings.bare.contains(&key).then(|| {
            spellings
                .preferred(&key)
                .or_else(|| spellings.by_key[&key].keys().next().map(String::as_str))
                .unwrap_or_default()
                .to_owned()
        });
        let why = match &proposed {
            Some(bare) => format!(
                "{written} ends in a country code, and {bare} is written without it on {} other {}",
                bare_rows.len(),
                plural(bare_rows.len(), "track")
            ),
            None => format!(
                "{written} ends in a country code ({code}); the name is not written without it anywhere, so nothing is proposed"
            ),
        };
        out.push((
            (
                if proposed.is_some() { 4 } else { 6 },
                on.iter().next().copied().unwrap_or(0),
            ),
            Finding {
                code: Code::CountrySuffix,
                field,
                tracks: rows.ids(&on),
                value: None,
                written: vec![Written {
                    value: written,
                    count: on.len(),
                    tracks: rows.ids(&on),
                }],
                proposed,
                why,
                concerns: rows.ids(&on),
                tracks_total: 0,
            },
        ));
    }
}

/// The same artists credited in different orders: reported only, since the
/// order of a credit is the release's.
fn order_findings(rows: &Rows<'_>, credits: &[Credit], out: &mut Vec<Ranked>) {
    // The set of artists, to each order, to how it is written and where.
    type Orders = BTreeMap<Vec<String>, (String, BTreeSet<usize>)>;
    let mut sets: BTreeMap<Vec<String>, Orders> = BTreeMap::new();
    for (row, credit) in credits.iter().enumerate() {
        if credit.names.len() < 2 {
            continue;
        }
        let order: Vec<String> = credit.names.iter().map(|name| name.key.clone()).collect();
        let mut set = order.clone();
        set.sort();
        set.dedup();
        if set.len() < 2 {
            continue;
        }
        let written = credit
            .names
            .iter()
            .map(Name::written)
            .collect::<Vec<_>>()
            .join(", ");
        sets.entry(set)
            .or_default()
            .entry(order)
            .or_insert_with(|| (written, BTreeSet::new()))
            .1
            .insert(row);
    }
    for orders in sets.into_values() {
        if orders.len() < 2 {
            continue;
        }
        let ways: BTreeMap<String, BTreeSet<usize>> = orders.into_values().collect();
        let all: BTreeSet<usize> = ways.values().flatten().copied().collect();
        let written = rows.written(&ways);
        out.push((
            (7, all.iter().next().copied().unwrap_or(0)),
            Finding {
                code: Code::SameArtistsOtherOrder,
                field: Field::Artist,
                tracks: rows.ids(&all),
                value: None,
                why: format!(
                    "the same artists in another order: {}; the order of a credit is the release's, so nothing is proposed",
                    counted(&written)
                ),
                written,
                proposed: None,
                concerns: rows.ids(&all),
                tracks_total: 0,
            },
        ));
    }
}

/// The words a label may or may not end in.
const LABEL_ENDINGS: [&str; 3] = ["records", "recordings", "music"];

/// Labels that differ only by a trailing Records, Recordings or Music:
/// reported only, since they may be two labels.
fn label_stem_findings(rows: &Rows<'_>, labels: &Spellings, out: &mut Vec<Ranked>) {
    let mut stems: BTreeMap<String, BTreeSet<&String>> = BTreeMap::new();
    for (label_key, ways) in &labels.by_key {
        let Some(spelling) = ways.keys().next() else {
            continue;
        };
        let stem = spelling
            .rsplit_once(' ')
            .filter(|(_, last)| {
                LABEL_ENDINGS
                    .iter()
                    .any(|ending| ending.eq_ignore_ascii_case(last))
            })
            .map_or_else(|| label_key.clone(), |(stem, _)| key(stem));
        stems.entry(stem).or_default().insert(label_key);
    }
    for keys in stems.into_values() {
        if keys.len() < 2 {
            continue;
        }
        let mut ways: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for label_key in keys {
            for (spelling, on) in &labels.by_key[label_key] {
                ways.entry(spelling.clone()).or_default().extend(on);
            }
        }
        let all: BTreeSet<usize> = ways.values().flatten().copied().collect();
        let written = rows.written(&ways);
        out.push((
            (8, all.iter().next().copied().unwrap_or(0)),
            Finding {
                code: Code::MaybeSameLabel,
                field: Field::Label,
                tracks: rows.ids(&all),
                value: None,
                why: format!(
                    "labels that differ only by a trailing Records, Recordings or Music: {}; they may be two labels, so nothing is proposed",
                    counted(&written)
                ),
                written,
                proposed: None,
                concerns: rows.ids(&all),
                tracks_total: 0,
            },
        ));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::too_many_lines)]
mod tests {
    use super::*;

    fn track(id: &str, title: &str, artist: &str, label: &str) -> Track {
        Track {
            id: id.to_owned(),
            title: title.to_owned(),
            artist: artist.to_owned(),
            label: label.to_owned(),
            ..Track::default()
        }
    }

    fn library(rows: &[(&str, &str, &str)]) -> Vec<Track> {
        rows.iter()
            .enumerate()
            .map(|(n, (title, artist, label))| track(&(n + 1).to_string(), title, artist, label))
            .collect()
    }

    fn of_code(checked: &Checked, code: Code) -> Vec<&Finding> {
        checked.findings.iter().filter(|f| f.code == code).collect()
    }

    fn proposal<'a>(checked: &'a Checked, track: &str, field: Field) -> Option<&'a Proposal> {
        checked
            .proposals
            .iter()
            .find(|p| p.track == track && p.field == field)
    }

    #[test]
    fn tidy_and_strays() {
        for (text, tidied, found) in [
            ("Plain Name", "Plain Name", vec![]),
            ("Trailing ", "Trailing", vec!["at the end"]),
            (" Leading", "Leading", vec!["at the start"]),
            ("Two  Spaces", "Two Spaces", vec!["doubled"]),
            ("End\u{a0}", "End", vec!["at the end"]),
            (
                "Hard\u{a0}Space",
                "Hard Space",
                vec!["non-breaking or other unusual spaces"],
            ),
            (
                " Every\u{a0} Kind ",
                "Every Kind",
                vec![
                    "at the start",
                    "at the end",
                    "non-breaking or other unusual spaces",
                    "doubled",
                ],
            ),
        ] {
            assert_eq!(tidy(text), tidied, "{text:?}");
            assert_eq!(strays(text), found, "{text:?}");
        }
    }

    #[test]
    fn the_same_name_is_the_same_key() {
        for (a, b, same) in [
            ("Aria Vex", "ARIA VEX", true),
            ("Jorg Muller", "Jörg Müller", true),
            ("Mr. Finch", "Mr Finch", true),
            ("Day-Glo", "Dayglo", true),
            ("Soren", "Søren", true),
            ("Aria Vex", "Aria Vexx", false),
            ("Above & Beyond", "Above and Beyond", false),
            ("!!!", "???", false),
        ] {
            assert_eq!(key(a) == key(b), same, "{a:?} and {b:?}");
        }
    }

    #[test]
    fn country_suffixes() {
        for (name, bare, code) in [
            ("Bo Lark (UK)", "Bo Lark", Some("UK")),
            ("Bo Lark (USA)", "Bo Lark", Some("USA")),
            ("Bo Lark", "Bo Lark", None),
            ("Bo Lark (Live)", "Bo Lark (Live)", None),
            ("Bo Lark (uk)", "Bo Lark (uk)", None),
            ("Bo Lark (VIP)", "Bo Lark (VIP)", None),
            ("Bo Lark(UK)", "Bo Lark(UK)", None),
            ("(UK)", "(UK)", None),
        ] {
            assert_eq!(country(name), (bare, code), "{name:?}");
        }
    }

    #[test]
    fn mix_names() {
        for (title, fixed) in [
            ("Glass Hours (Extended Mix)", None),
            (
                "Glass Hours (extended mix)",
                Some("Glass Hours (Extended Mix)"),
            ),
            (
                "Glass Hours (EXTENDED MIX)",
                Some("Glass Hours (Extended Mix)"),
            ),
            ("Glass Hours (original)", Some("Glass Hours (Original)")),
            (
                "Glass Hours (Ada Wren remix)",
                Some("Glass Hours (Ada Wren Remix)"),
            ),
            // The remixer is left as the remixer writes it.
            ("Glass Hours (ada wren Remix)", None),
            ("Glass Hours (vip)", Some("Glass Hours (VIP)")),
            ("Glass Hours (Vip Mix)", Some("Glass Hours (VIP Mix)")),
            (
                "Glass Hours (radio edit) (live)",
                Some("Glass Hours (Radio Edit) (live)"),
            ),
            // Not a mix name: it does not end in one of the words.
            ("Glass Hours (in the club)", None),
            ("Glass Hours (remixed by nobody)", None),
            ("Glass Hours (Unclosed mix", None),
            ("Original Mix", None),
        ] {
            assert_eq!(mix_name_cased(title).as_deref(), fixed, "{title:?}");
        }
    }

    #[test]
    fn joiner_words_are_found_between_spaces_only() {
        for (part, count) in [
            ("Ada Wren & Bo Lark", 1),
            ("Ada Wren x Bo Lark", 1),
            ("Ada Wren X Bo Lark", 1),
            ("Ada Wren feat. Bo Lark", 1),
            ("Ada Wren Ft Bo Lark", 1),
            ("Ada Wren vs Bo Lark & Cy Moth", 2),
            ("Max Fox", 0),
            ("x Ada Wren", 0),
            ("Ada Wren &", 0),
            ("Ada&Bo", 0),
        ] {
            assert_eq!(joiners(part).len(), count, "{part:?}");
        }
    }

    #[test]
    fn two_spellings_propose_the_one_on_the_most_tracks() {
        let checked = check(&library(&[
            ("One", "ARIA VEX", ""),
            ("Two", "ARIA VEX", ""),
            ("Three", "Aria Vex", ""),
            ("Four", "Cy Moth, aria vex", ""),
            ("Five", "ARIA VEX, Cy Moth", ""),
        ]));
        let found = of_code(&checked, Code::TwoSpellings);
        assert_eq!(found.len(), 1, "{found:?}");
        let finding = found[0];
        assert_eq!(finding.field, Field::Artist);
        assert_eq!(finding.proposed.as_deref(), Some("ARIA VEX"));
        assert_eq!(finding.tracks, ["3", "4"]);
        assert_eq!(finding.written[0].value, "ARIA VEX");
        assert_eq!(finding.written[0].count, 3);
        assert_eq!(finding.concerns, ["3", "4"]);
        let three = proposal(&checked, "3", Field::Artist).unwrap();
        assert_eq!(three.proposed, "ARIA VEX");
        assert_eq!(
            three.why,
            "written ARIA VEX on 3 other tracks, Aria Vex here"
        );
        assert_eq!(
            proposal(&checked, "4", Field::Artist).unwrap().proposed,
            "Cy Moth, ARIA VEX"
        );
        assert!(proposal(&checked, "1", Field::Artist).is_none());
    }

    #[test]
    fn a_tie_between_spellings_proposes_nothing_and_says_so() {
        let checked = check(&library(&[
            ("One", "Jorg Muller", ""),
            ("Two", "Jörg Müller", ""),
        ]));
        let found = of_code(&checked, Code::TwoSpellings);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].proposed, None);
        assert_eq!(found[0].tracks, ["1", "2"]);
        assert!(found[0].why.contains("a tie"), "{}", found[0].why);
        assert!(checked.proposals.is_empty(), "{:?}", checked.proposals);
    }

    #[test]
    fn one_spelling_is_no_finding() {
        let checked = check(&library(&[
            ("One", "Aria Vex", "Tin Owl"),
            ("Two", "Aria Vex, Cy Moth", "Tin Owl"),
            ("Three", "Cy Moth", "Tin Owl"),
        ]));
        assert!(checked.findings.is_empty(), "{:?}", checked.findings);
        assert!(checked.proposals.is_empty(), "{:?}", checked.proposals);
    }

    #[test]
    fn labels_have_one_spelling_too() {
        let checked = check(&library(&[
            ("One", "Aria Vex", "Tin Owl"),
            ("Two", "Aria Vex", "Tin Owl"),
            ("Three", "Aria Vex", "TIN OWL"),
        ]));
        let found = of_code(&checked, Code::TwoSpellings);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].field, Field::Label);
        assert_eq!(found[0].proposed.as_deref(), Some("Tin Owl"));
        assert_eq!(
            proposal(&checked, "3", Field::Label).unwrap().proposed,
            "Tin Owl"
        );
    }

    #[test]
    fn a_joiner_between_names_each_credited_alone_elsewhere_is_found() {
        let checked = check(&library(&[
            ("One", "Ada Wren & Bo Lark", ""),
            ("Two", "Ada Wren", ""),
            ("Three", "Bo Lark, Cy Moth", ""),
            // An act's own name: its halves are credited nowhere.
            ("Four", "Above & Beyond", ""),
            // One half known is no proof.
            ("Five", "Ada Wren & Nobody Else", ""),
            ("Six", "Above & Beyond feat. Cy Moth", ""),
        ]));
        let found = of_code(&checked, Code::Joiner);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].tracks, ["1"]);
        assert_eq!(found[0].value.as_deref(), Some("Ada Wren & Bo Lark"));
        assert_eq!(found[0].proposed.as_deref(), Some("Ada Wren, Bo Lark"));
        assert_eq!(found[1].tracks, ["6"]);
        assert_eq!(
            found[1].proposed.as_deref(),
            Some("Above & Beyond, Cy Moth")
        );
        assert_eq!(
            proposal(&checked, "1", Field::Artist).unwrap().proposed,
            "Ada Wren, Bo Lark"
        );
        assert!(proposal(&checked, "4", Field::Artist).is_none());
        assert!(proposal(&checked, "5", Field::Artist).is_none());
    }

    #[test]
    fn the_same_joined_credit_on_two_tracks_proves_nothing_by_itself() {
        let checked = check(&library(&[
            ("One", "Ada Wren & Bo Lark", ""),
            ("Two", "Ada Wren & Bo Lark", ""),
        ]));
        assert!(checked.findings.is_empty(), "{:?}", checked.findings);
    }

    #[test]
    fn a_comma_spaced_another_way_is_a_joiner_on_the_same_proof() {
        let checked = check(&library(&[
            ("One", "Ada Wren,Bo Lark", ""),
            ("Two", "Ada Wren", ""),
            ("Three", "Bo Lark", ""),
            ("Four", "Dee Quill,Nobody Else", ""),
        ]));
        let found = of_code(&checked, Code::Joiner);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].proposed.as_deref(), Some("Ada Wren, Bo Lark"));
    }

    #[test]
    fn a_joined_credit_takes_the_one_spelling_of_each_name_too() {
        let checked = check(&library(&[
            ("One", "ada wren & Bo Lark ", ""),
            ("Two", "Ada Wren", ""),
            ("Three", "Ada Wren", ""),
            ("Four", "Bo Lark", ""),
        ]));
        let one = proposal(&checked, "1", Field::Artist).unwrap();
        assert_eq!(one.proposed, "Ada Wren, Bo Lark");
        assert_eq!(
            one.codes,
            [Code::StraySpaces, Code::Joiner, Code::TwoSpellings]
        );
        assert!((one.confidence - 0.8).abs() < f64::EPSILON);
    }

    #[test]
    fn stray_spaces_are_found_in_every_field_and_tidied() {
        let mut tracks = library(&[("Glass Hours ", " Aria Vex", "Tin  Owl")]);
        tracks[0].album = "Night\u{a0}Bus".to_owned();
        let checked = check(&tracks);
        let found = of_code(&checked, Code::StraySpaces);
        let fields: Vec<Field> = found.iter().map(|f| f.field).collect();
        assert_eq!(
            fields,
            [Field::Title, Field::Artist, Field::Label, Field::Album]
        );
        assert_eq!(found[0].value.as_deref(), Some("Glass Hours "));
        assert_eq!(found[0].proposed.as_deref(), Some("Glass Hours"));
        assert_eq!(found[3].proposed.as_deref(), Some("Night Bus"));
        assert_eq!(checked.proposals.len(), 4);
        assert!(
            (proposal(&checked, "1", Field::Title).unwrap().confidence - 1.0).abs() < f64::EPSILON
        );
        // Spaces alone are not a second spelling.
        assert!(
            of_code(&checked, Code::TwoSpellings).is_empty(),
            "{:?}",
            of_code(&checked, Code::TwoSpellings)
        );
    }

    #[test]
    fn a_mix_name_is_cased_on_the_tidied_title() {
        let checked = check(&library(&[("Glass Hours  (extended mix)", "Aria Vex", "")]));
        assert_eq!(of_code(&checked, Code::MixNameCase).len(), 1);
        let title = proposal(&checked, "1", Field::Title).unwrap();
        assert_eq!(title.proposed, "Glass Hours (Extended Mix)");
        assert_eq!(title.codes, [Code::StraySpaces, Code::MixNameCase]);
    }

    #[test]
    fn a_country_suffix_is_proposed_away_only_where_the_bare_name_is_written() {
        let checked = check(&library(&[
            ("One", "Bo Lark (UK)", "Tin Owl (US)"),
            ("Two", "Bo Lark", "Tin Owl (US)"),
            ("Three", "Dee Quill (UK)", ""),
        ]));
        let found = of_code(&checked, Code::CountrySuffix);
        assert_eq!(found.len(), 3, "{found:?}");
        let bo = found
            .iter()
            .find(|f| f.written[0].value == "Bo Lark (UK)")
            .unwrap();
        assert_eq!(bo.proposed.as_deref(), Some("Bo Lark"));
        assert_eq!(bo.tracks, ["1"]);
        assert_eq!(bo.concerns, ["1"]);
        let dee = found
            .iter()
            .find(|f| f.written[0].value == "Dee Quill (UK)")
            .unwrap();
        assert_eq!(dee.proposed, None);
        let label = found.iter().find(|f| f.field == Field::Label).unwrap();
        assert_eq!(label.proposed, None);
        assert_eq!(
            proposal(&checked, "1", Field::Artist).unwrap().proposed,
            "Bo Lark"
        );
        assert!(proposal(&checked, "3", Field::Artist).is_none());
        assert!(proposal(&checked, "1", Field::Label).is_none());
        // With and without the suffix is not two spellings.
        assert!(
            of_code(&checked, Code::TwoSpellings).is_empty(),
            "{:?}",
            of_code(&checked, Code::TwoSpellings)
        );
        // Proposed findings come before reported ones.
        assert_eq!(checked.findings[0].proposed.as_deref(), Some("Bo Lark"));
    }

    #[test]
    fn the_same_artists_in_another_order_are_reported_without_a_proposal() {
        let checked = check(&library(&[
            ("One", "Ada Wren, Bo Lark", ""),
            ("Two", "Bo Lark, Ada Wren", ""),
            ("Three", "Ada Wren, Bo Lark", ""),
            ("Four", "Ada Wren, Cy Moth", ""),
        ]));
        let found = of_code(&checked, Code::SameArtistsOtherOrder);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].proposed, None);
        assert_eq!(found[0].tracks, ["1", "2", "3"]);
        assert_eq!(found[0].written[0].value, "Ada Wren, Bo Lark");
        assert_eq!(found[0].written[0].count, 2);
        assert!(checked.proposals.is_empty(), "{:?}", checked.proposals);
    }

    #[test]
    fn labels_differing_by_a_trailing_word_are_reported_without_a_proposal() {
        let checked = check(&library(&[
            ("One", "Aria Vex", "Tin Owl"),
            ("Two", "Aria Vex", "Tin Owl Records"),
            ("Three", "Aria Vex", "Other House Music"),
            ("Four", "Aria Vex", "Other House Recordings"),
            ("Five", "Aria Vex", "Lone Label"),
        ]));
        let found = of_code(&checked, Code::MaybeSameLabel);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|f| f.proposed.is_none()));
        assert_eq!(found[0].tracks, ["1", "2"]);
        assert_eq!(found[1].tracks, ["3", "4"]);
        assert!(checked.proposals.is_empty(), "{:?}", checked.proposals);
        assert!(
            of_code(&checked, Code::TwoSpellings).is_empty(),
            "{:?}",
            of_code(&checked, Code::TwoSpellings)
        );
    }

    #[test]
    fn a_check_of_some_tracks_keeps_the_whole_librarys_evidence() {
        let checked = check(&library(&[
            ("One", "ARIA VEX", ""),
            ("Two", "ARIA VEX", ""),
            ("Three", "Aria Vex", ""),
            ("Four", "Cy Moth ", ""),
        ]));
        let three = checked.clone().about(&BTreeSet::from(["3".to_owned()]));
        assert_eq!(three.findings.len(), 1);
        assert_eq!(three.findings[0].written[0].count, 2);
        assert_eq!(three.proposals.len(), 1);
        // A track written the proposed way has nothing to answer for.
        let one = checked.clone().about(&BTreeSet::from(["1".to_owned()]));
        assert!(one.findings.is_empty(), "{:?}", one.findings);
        assert!(one.proposals.is_empty(), "{:?}", one.proposals);
        let four = checked.about(&BTreeSet::from(["4".to_owned()]));
        assert_eq!(four.findings[0].code, Code::StraySpaces);
        assert_eq!(four.proposals.len(), 1);
    }

    #[test]
    fn findings_are_ordered_most_certain_first() {
        let checked = check(&library(&[
            ("One", "Bo Lark, Ada Wren", "Tin Owl"),
            ("Two", "Ada Wren, Bo Lark", "Tin Owl Records"),
            ("Three", "ADA WREN", ""),
            ("Four", "Ada Wren & Bo Lark", ""),
            ("Five (extended mix)", "Bo Lark ", ""),
        ]));
        let codes: Vec<Code> = checked.findings.iter().map(|f| f.code).collect();
        assert_eq!(
            codes,
            [
                Code::StraySpaces,
                Code::MixNameCase,
                Code::TwoSpellings,
                Code::Joiner,
                Code::SameArtistsOtherOrder,
                Code::MaybeSameLabel,
            ]
        );
    }
}
