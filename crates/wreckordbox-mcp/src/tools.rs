//! The tools: each one service command, with a typed input schema whose
//! properties are the command's own arguments.
//!
//! A read tool's name starts `read_` and its description `Read only.`; a
//! changing tool's name starts `change_` and its description says what it
//! changes. The arguments a tool takes are passed to the service as they
//! are, with the fixed ones of [`Tool::fixed`] added, so it is the service
//! that checks them and says what is wrong.

mod analyze;
mod apply;
mod backups;
pub(crate) mod intensity;
pub(crate) mod set_plan;
pub(crate) mod sound;

use serde_json::{json, Map, Value};

/// What a tool's command can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Nothing: a read.
    Read,
    /// The Library, through the service's edit path.
    Library,
    /// The Sidecar beside the Library (Facts, Runs, Decisions, Mutants).
    Sidecar,
    /// The Library Protection switch.
    Protection,
    /// The backup folder: a new backup in it.
    Backups,
}

/// How a tool says whose work a change is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// It takes no Run and no source.
    Nobody,
    /// A Library edit: `run`, `source` and `description` are sent with the
    /// request as its Run, as the CLI's `--run`, `--source` and
    /// `--description` are.
    Request,
    /// A Library edit with its own Run: source and description, never a joined Run.
    OwnRun,
    /// A Sidecar write whose arguments carry `run`, `source` and
    /// `description` themselves.
    InArgs,
    /// `decisions.answer`: the source is the Decider.
    Decider,
    /// `decisions.create`: a Run and the asker's source, no description.
    RunAndSource,
    /// `runs.start`: the source is the Run's.
    Starts,
    /// `lookup.check`: an open Run to record in, and nothing else; the
    /// check's own Decider and the Facts' web source are the service's.
    Run,
}

/// One tool.
#[derive(Debug, Clone)]
pub struct Tool {
    pub name: &'static str,
    /// The service command it sends.
    pub command: &'static str,
    pub effect: Effect,
    pub who: Who,
    pub description: String,
    /// The command's own arguments: JSON-schema properties.
    pub properties: Map<String, Value>,
    pub required: Vec<&'static str>,
    /// Arguments always sent, whatever the tool was given.
    pub fixed: Map<String, Value>,
    /// A read with no `full` of its own: it takes the answer budget's
    /// `full` and `skip` (`crate::budget`).
    pub cut_to_budget: bool,
}

impl Tool {
    /// Whether the tool changes anything.
    #[must_use]
    pub fn changes(&self) -> bool {
        self.effect != Effect::Read
    }

    /// The input schema: the command's arguments, and the Run arguments
    /// its kind of attribution takes. Nothing else is accepted.
    #[must_use]
    pub fn input_schema(&self) -> Value {
        let mut properties = self.properties.clone();
        for (name, schema) in run_properties(self.who) {
            properties.insert(name.to_owned(), schema);
        }
        json!({
            "type": "object",
            "properties": properties,
            "required": self.required,
            "additionalProperties": false,
        })
    }

    /// Whether the change is one a person should confirm: it removes a
    /// safeguard (Library Protection off) or rewrites much of the Library at
    /// once (a rebuild from a Stick). A host that runs a tool marked not
    /// destructive without asking must ask for these (review 1.2).
    #[must_use]
    pub fn consequential(&self) -> bool {
        matches!(
            self.name,
            "change_protection_off" | "change_rebuild_from_stick"
        )
    }

    /// The tool as `tools/list` lists it.
    #[must_use]
    pub fn listed(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.input_schema(),
            "annotations": {
                "readOnlyHint": !self.changes(),
                "destructiveHint": self.consequential(),
                "idempotentHint": !self.changes(),
                "openWorldHint": matches!(self.command, LOOKUP_FETCH | LYRICS_FETCH),
            },
        })
    }
}

/// The source argument: never the DJ.
fn source_property() -> Value {
    json!({
        "type": "string",
        "pattern": "^(agent|tool|web):.+$",
        "description": "Who the work is by: `agent:NAME`, `tool:NAME` or `web:ADDRESS`. Never the DJ. \
                        Left out (and with no `run`): this agent, as `agent:<the MCP client's name>`."
    })
}

fn run_properties(who: Who) -> Vec<(&'static str, Value)> {
    let run = json!({"type": "integer", "description": "The open Run this belongs to, from `change_run_start`. Left out: a Run of its own."});
    let description = json!({"type": "string", "description": "What the work is, for whoever reviews the Run later (only without `run`)."});
    match who {
        Who::Nobody => vec![],
        Who::Request | Who::InArgs | Who::Decider => vec![
            ("run", run),
            ("source", source_property()),
            ("description", description),
        ],
        Who::OwnRun => vec![("source", source_property()), ("description", description)],
        Who::RunAndSource => vec![("run", run), ("source", source_property())],
        Who::Starts => vec![("source", source_property())],
        Who::Run => vec![("run", run)],
    }
}

fn text(description: &str) -> Value {
    json!({"type": "string", "description": description})
}

fn integer(description: &str) -> Value {
    json!({"type": "integer", "minimum": 0, "description": description})
}

fn number(description: &str) -> Value {
    json!({"type": "number", "description": description})
}

fn boolean(description: &str) -> Value {
    json!({"type": "boolean", "description": description})
}

fn texts(description: &str) -> Value {
    json!({"type": "array", "items": {"type": "string"}, "description": description})
}

const TRACK_ID: &str = "The track's identifier: `id` in `read_tracks` or `read_tracks_query`.";
const LIMIT: &str = "The most rows to answer.";
const WAIT_MS: &str = "How long to wait, in milliseconds, for the comparison with the audio file when it \
     takes a read of the file (default 30000). Past it the answer says `audio: \"unchecked\"` and the \
     read goes on in the background: ask again for the result.";
/// Not a service command: the set planning guide, answered by this server
/// from the document built into it, with no service and no Library.
pub const SET_PLANNING_GUIDE: &str = "(the set planning guide, built in)";
/// Not a service command: the agent guide, answered by this server from
/// the document built into it.
pub const GUIDE: &str = "(the agent guide, built in)";

/// The arguments of the guide tools.
fn guide_properties(with_since: bool) -> Vec<(&'static str, Value)> {
    let mut properties = vec![
        (
            "section",
            text("One section, by its id from the table of contents (or a command's name, as `tracks rate`). Left out: the table of contents."),
        ),
        (
            "search",
            text("Answer the paragraphs in which every word of this appears, each with its section."),
        ),
        (
            "full",
            boolean("Everything asked for, however long: the whole guide without `section`, a section with all its subsections."),
        ),
        ("limit", integer("The most matching paragraphs of a search (default 10).")),
        (
            "offset",
            integer("Paragraphs of a search to skip, or characters of a long section (`next_offset`)."),
        ),
    ];
    if with_since {
        properties.push((
            "since",
            integer("Answer only what changed after this guide version, with the sections those changes touch."),
        ));
    }
    properties
}
/// Client-side metadata fetch (ADR 0009): queries MusicBrainz, Discogs and
/// AcoustID from the MCP server process without touching the Library service.
#[allow(
    clippy::doc_markdown,
    reason = "MusicBrainz and AcoustID are proper names, not code identifiers"
)]
pub const LOOKUP_FETCH: &str = "(lookup.fetch, client-side)";
/// Client-side lyrics fetch (ADR 0009): queries LRCLIB from the MCP server
/// process and records matched lyrics through `lyrics.set`.
pub const LYRICS_FETCH: &str = "(lyrics.fetch, client-side)";
const OFFSET: &str = "How many rows to skip; each page's `next_offset` fetches the next.";
const LIBRARY_EDIT: &str =
    "Changes the Library through its single edit path: one step of the window's Undo, \
     recorded in the Ledger in a Run, seen at once by the window and every client, and refused \
     (`library_protected`) while Library Protection is on.";
const SIDECAR_WRITE: &str = "Changes the Sidecar, never the Library.";

struct Builder {
    tools: Vec<Tool>,
}

impl Builder {
    #[allow(clippy::too_many_arguments, reason = "one row of the catalogue")]
    fn add(
        &mut self,
        name: &'static str,
        command: &'static str,
        effect: Effect,
        who: Who,
        description: &str,
        properties: Vec<(&str, Value)>,
        required: Vec<&'static str>,
        fixed: Value,
    ) {
        let lead = match effect {
            Effect::Read => "Read only. Changes nothing.",
            Effect::Library => LIBRARY_EDIT,
            Effect::Sidecar => SIDECAR_WRITE,
            Effect::Protection => "Changes Library Protection, not the Library.",
            Effect::Backups => "Changes the backup folder only, by one new file; not the Library or the Sidecar.",
        };
        self.tools.push(Tool {
            name,
            command,
            effect,
            who,
            description: format!("{lead} {description}"),
            properties: properties
                .into_iter()
                .map(|(name, schema)| (name.to_owned(), schema))
                .collect(),
            required,
            fixed: match fixed {
                Value::Object(fixed) => fixed,
                _ => Map::new(),
            },
            cut_to_budget: false,
        });
    }

    fn read(
        &mut self,
        name: &'static str,
        command: &'static str,
        description: &str,
        properties: Vec<(&str, Value)>,
        required: Vec<&'static str>,
    ) {
        self.add(
            name,
            command,
            Effect::Read,
            Who::Nobody,
            description,
            properties,
            required,
            json!({}),
        );
    }
}

/// The arguments of `lookup.check`, for both of its tools.
fn lookup_check_properties() -> Vec<(&'static str, Value)> {
    vec![
        ("id", text(TRACK_ID)),
        (
            "candidate",
            json!({
                "type": "object",
                "description": "The candidate's fields as found: `artist` and `title` (required), and \
                                `mix_name` (or `version`, the same field), `duration` (seconds or \"m:ss\"), \
                                `label`, `release_date`, any declared kind of Fact (`genre`, ...)."
            }),
        ),
        (
            "address",
            text("Where the candidate was found: one address, no spaces."),
        ),
        ("date", text("When it was found: YYYY-MM-DD.")),
        (
            "tolerance_seconds",
            json!({"type": "number", "minimum": 0, "description": "How far apart the durations may be (3 when left out)."}),
        ),
        (
            "propose_held",
            boolean("When the candidate is held, record its fields all the same as Facts for the DJ's Review, at confidence 0.4 and with the reason it was held (`--propose-held`). The verdict stays `held`."),
        ),
        (
            "fields",
            texts("Record only these fields of the candidate as Facts, by their names in `candidate` (`--fields`); every field is still compared. Left out: every field with a declared kind."),
        ),
    ]
}

/// Every tool, in the order `tools/list` gives them.
#[allow(clippy::too_many_lines, reason = "the catalogue: one entry per tool")]
#[must_use]
pub fn catalogue() -> Vec<Tool> {
    let mut b = Builder { tools: Vec::new() };

    b.read("read_run_unwind", "runs.unwind.plan",
        "Preview Unwind of a finished Run: values to reverse, changed-since conflicts kept, and kinds that cannot be reversed (`wreckordbox runs unwind --dry-run`).",
        vec![("id", integer("The original Run's identifier.")), ("force", json!({"type":"boolean","description":"Preview explicit conflict replacement."}))], vec!["id"]);
    b.add("change_run_unwind", "runs.unwind", Effect::Library, Who::OwnRun,
        "Unwind a finished Run through the edit path, in a new Run and one Undo step. Keep conflicts unless force is explicitly requested (`wreckordbox runs unwind`).",
        vec![("id", integer("The original Run's identifier.")), ("force", json!({"type":"boolean","description":"Replace conflicting values only when the DJ explicitly requested it."}))], vec!["id"], json!({}));
    // Reads.
    b.read(
        "read_status",
        "status",
        "Where you are working: read it first in every session. `summary` says which Library is open (by \
         the window's name for it, with its path, and whether it is a practice copy), this build's \
         version and date, whether a window hosts the service (the DJ is looking at this Library), \
         Library Protection, the guide's version, and a warning when a newer build is installed beside \
         this one or the service is another build (`wreckordbox status`). Say in your first answer which \
         Library and build you are on.",
        vec![],
        vec![],
    );
    b.read(
        "read_tracks",
        "tracks.list",
        "Tracks in the window's order, six fields each, matching the window's search box (`wreckordbox tracks list`).",
        vec![
            ("filter", text("Every word must appear in the track's details, in any case.")),
            ("limit", integer(LIMIT)),
        ],
        vec![],
    );
    b.read(
        "read_track",
        "tracks.get",
        "Everything the Library holds about one track (`wreckordbox tracks show`).",
        vec![("id", text(TRACK_ID))],
        vec!["id"],
    );
    b.read(
        "read_tracks_file_tags",
        "tracks.file_tags",
        "Read metadata tags directly from one or more tracks' audio files (1 to 50 tracks per call; \
         reads the offline copy when present, otherwise probes the original with a timeout; \
         `wreckordbox tracks file-tags`). Returns an interpreted summary with frame provenance by \
         default; set `raw: true` to include every raw tag frame/field as found.",
        vec![
            (
                "ids",
                json!({
                    "type": "array",
                    "items": {"type": "string"},
                    "minItems": 1,
                    "maxItems": 50,
                    "description": "Track identifiers to inspect (1 to 50 per call)."
                }),
            ),
            (
                "raw",
                boolean("Include every raw tag frame/field as found in the file (default false, summary only)."),
            ),
        ],
        vec!["ids"],
    );
    b.read(
        "read_names_check",
        "names.check",
        "Every departure from the Name style (`wreckordbox names check`; the style is in the agent \
         guide, `read_guide` section `name-style`): `two_spellings` (one artist or label written more \
         than one way), `joiner` (separate artists joined otherwise than by `, `), `stray_spaces`, \
         `mix_name_case`, `country_suffix`, `same_artists_other_order`, `maybe_same_label`. With `ids` \
         only what those tracks depart in, still checked against the whole Library: use it on a newly \
         imported track. `findings` are most certain first, each with its `why` and, where the fix is \
         certain, `proposed`; `counts` is per code; `proposals` is the one value each track's field \
         would be given, which `change_names_propose` records for Review.",
        vec![
            (
                "ids",
                texts("Only what concerns these tracks. Left out: the whole Library."),
            ),
            ("limit", integer("The most findings to answer (default 100, at most 500).")),
            ("offset", integer("Findings to pass over first: `next_offset` of the answer before.")),
        ],
        vec![],
    );
    b.read(
        "read_tracks_query",
        "tracks.query",
        "Tracks by any field, MyTag or playlist, a page at a time; every argument given must hold \
         (`wreckordbox tracks query`). A number or date is one value (`2021`) or an inclusive range \
         (`2019..2021`, `2019..`, `..2021`).",
        vec![
            ("search", text("As the window's search box.")),
            ("title", text("Title contains this, any case.")),
            ("artist", text("Artist contains this.")),
            ("album", text("Album contains this.")),
            ("genre", text("Genre contains this.")),
            ("label", text("Label contains this.")),
            ("comment", text("Comment contains this.")),
            ("location", text("The audio file's path contains this.")),
            ("year", text("A year or a range of years.")),
            ("bpm", text("`128` (as the Track Filter lists 128), `128.03` exactly, or `124..128.5`.")),
            ("bpm_ranges", texts("Tempo ranges to the hundredth (`123.50..128.49`): any of them.")),
            ("keys", texts("Keys as the Library spells them (`8A`): any of them.")),
            ("energies", texts("Energy (the star rating) 1 to 5 or a range, `0` for none: any of them.")),
            ("prep_colours", texts("Prep colours (colour labels) or `none`: any of them.")),
            ("duration", text("Seconds or M:SS, or a range.")),
            ("date_added", text("A day (YYYY-MM-DD) or a range of days.")),
            ("play_count", text("A count or a range.")),
            ("analysed", boolean("Analysed, or not.")),
            ("my_tags", texts("MyTag names: the track carries every one.")),
            (
                "my_tag_picks",
                json!({
                    "type": "array",
                    "description": "MyTags picked per category, as the Track Filter picks them.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "category": {"type": "string"},
                            "tags": {"type": "array", "items": {"type": "string"}},
                            "any": {"type": "boolean", "description": "Any of the tags passes, not only all."}
                        },
                        "required": ["category", "tags", "any"],
                        "additionalProperties": false
                    }
                }),
            ),
            ("playlist", text("Only this playlist's tracks, by name or identifier; a folder is everything beneath it.")),
            ("memory_cues", text("How many memory cues (memory loops included) the track has, or a range: `2..` is two or more, `0` none.")),
            ("hot_cues", text("How many hot cues the track has, or a range.")),
            ("intensity", text("The track's Intensity (0 to 1, by the method version in use, as last recorded) as a range: `0.6..`, `..0.4`, `0.5..0.7`; `none` is every track with no current Intensity. Each track is answered with its `intensity`.")),
            ("limit", integer(LIMIT)),
            ("offset", integer(OFFSET)),
        ],
        vec![],
    );
    b.read(
        "read_mytags",
        "mytags.list",
        "The MyTag categories and their tags, with identifiers and how many tracks carry each (`wreckordbox mytags list`).",
        vec![],
        vec![],
    );
    b.read(
        "read_track_mytags",
        "mytags.of_track",
        "The MyTags one track carries (`wreckordbox mytags show`).",
        vec![("id", text(TRACK_ID))],
        vec!["id"],
    );
    b.read(
        "read_mytag_tracks",
        "mytags.tracks",
        "The tracks carrying one MyTag (`wreckordbox mytags tracks`).",
        vec![
            ("id", text("The tag's identifier, from `read_mytags`.")),
            ("limit", integer(LIMIT)),
        ],
        vec!["id"],
    );
    b.read(
        "read_playlists",
        "playlists.tree",
        "The playlist tree: folders, playlists and intelligent playlists (`wreckordbox playlists tree`).",
        vec![],
        vec![],
    );
    b.read(
        "read_playlist_tracks",
        "playlists.tracks",
        "A playlist's tracks in order, each with its `entry_id` (`wreckordbox playlists tracks`).",
        vec![
            (
                "id",
                text("The playlist, by its identifier (from `read_playlists`) or its exact name; a name two lists carry is refused with the candidates."),
            ),
            ("include_recipe", boolean("Include saved Recipe text on the first page.")),
            ("limit", integer(LIMIT)),
        ],
        vec!["id"],
    );
    b.read(
        "read_history",
        "history.list",
        "The occasions play history was recorded on (`wreckordbox history list`).",
        vec![],
        vec![],
    );
    b.read(
        "read_history_tracks",
        "history.tracks",
        "What was played on one occasion, in order (`wreckordbox history tracks`).",
        vec![
            (
                "id",
                text("The occasion's identifier, from `read_history`."),
            ),
            ("limit", integer(LIMIT)),
        ],
        vec!["id"],
    );
    b.read(
        "read_protection",
        "protection.get",
        "Whether Library Protection is on: while it is, every Library change is refused (`wreckordbox protection`).",
        vec![],
        vec![],
    );
    b.read(
        "read_intake",
        "intake.list",
        "Tracks waiting for Intake (no Prep colour), each with what it still needs (`wreckordbox intake list`).",
        vec![("limit", integer(LIMIT)), ("offset", integer(OFFSET))],
        vec![],
    );
    b.read(
        "read_problems",
        "intake.problems",
        "Tracks marked Problem, each with what it still needs (`wreckordbox intake problems`).",
        vec![
            ("limit", integer(LIMIT)),
            ("offset", integer(OFFSET)),
            (
                "label",
                text("The colour label meaning Problem, when it is not called Problem."),
            ),
        ],
        vec![],
    );
    b.read(
        "read_intake_counts",
        "intake.counts",
        "How many tracks wait in Intake and in Problems (`wreckordbox intake count`).",
        vec![(
            "label",
            text("The colour label meaning Problem, when it is not called Problem."),
        )],
        vec![],
    );
    b.read(
        "read_prep_colours",
        "intake.colours",
        "The eight colour labels with the DJ's names, and which mean Clean and Problem (`wreckordbox intake colours`).",
        vec![],
        vec![],
    );
    b.add(
        "change_intake_colours", "intake.configure", Effect::Sidecar, Who::Request,
        "Choose the existing colour IDs meaning done and Problem; preserves label names. Stored in intake.toml beside the Tag schema. Zero restores Clean/Problem name defaults. `include_existing` puts the tracks the Library already held when wreckordbox first copied it (`set_aside` in read_intake_counts) in Intake too, or takes them out again. A change is recorded in the Ledger with what the colours were and its source; to put it back, set them again (`wreckordbox intake configure`).",
        vec![("done", json!({"type": "integer", "minimum": 0, "maximum": 8})), ("problem", json!({"type": "integer", "minimum": 0, "maximum": 8})), ("include_existing", boolean("Whether tracks from before the first copy wait in Intake. Left out, it stays as it is."))],
        vec!["done", "problem"], json!({}),
    );
    b.read(
        "read_track_tag_panel",
        "intake.tag_panel",
        "A track's tags as Intake's tag panel shows them: every dimension and what the track has (`wreckordbox intake tags`).",
        vec![("id", text(TRACK_ID))],
        vec!["id"],
    );
    b.read(
        "read_fact_kinds",
        "facts.kinds",
        "The declared kinds of Fact, each a Judgement or a Measurement, and its value type (`wreckordbox facts kinds`).",
        vec![],
        vec![],
    );
    b.read(
        "read_track_facts",
        "facts.of_track",
        "The Facts held for one track, newest first (`wreckordbox facts show`).",
        vec![
            ("id", text(TRACK_ID)),
            ("kind", text("Only Facts of this kind.")),
            ("all", boolean("Also stale, unverified and replaced Facts.")),
            (
                "check_audio",
                boolean("Verify Measurements against the audio (records nothing)."),
            ),
        ],
        vec!["id"],
    );
    b.read(
        "read_standing_fact",
        "facts.standing",
        "Which Fact stands for a track and kind, why, and what it superseded (`wreckordbox facts standing`). \
         `audio` says whether Measurements were compared with the audio file: `unchecked` means as last \
         recorded, not confirmed current.",
        vec![
            ("id", text(TRACK_ID)),
            ("kind", text("The kind of Fact.")),
            ("wait_ms", integer(WAIT_MS)),
        ],
        vec!["id", "kind"],
    );
    b.read(
        "read_runs",
        "runs.list",
        "Runs, newest first, with how many changes each made (`wreckordbox runs list`).",
        vec![("limit", integer(LIMIT)), ("offset", integer(OFFSET))],
        vec![],
    );
    b.read(
        "read_run",
        "runs.show",
        "One Run and every change it made, with the value before and after (`wreckordbox runs show`).",
        vec![
            ("id", integer("The Run's identifier.")),
            ("limit", integer(LIMIT)),
            ("offset", integer(OFFSET)),
        ],
        vec!["id"],
    );
    b.read(
        "read_decisions",
        "decisions.list",
        "Decisions, oldest first (`wreckordbox decisions list|pending|answered`).",
        vec![
            (
                "state",
                json!({"type": "string", "enum": ["pending", "answered", "all"], "description": "Which Decisions; `all` when left out."}),
            ),
            ("track", text("Only Decisions about this track.")),
            ("topic", text("Only Decisions of this topic.")),
            ("limit", integer(LIMIT)),
            ("offset", integer(OFFSET)),
        ],
        vec![],
    );
    b.read(
        "read_decision",
        "decisions.get",
        "One Decision with every answer it has been given (`wreckordbox decisions show`).",
        vec![("id", integer("The Decision's identifier."))],
        vec!["id"],
    );
    b.read(
        "read_lookup_description",
        "lookup.describe",
        "A track described for a web search: artist, title, mix name, duration, label, release date, \
         a ready search line, and the audio file's own tags (`wreckordbox lookup describe`). \
         Use `read_lookup_fetch` for MusicBrainz, Discogs or AcoustID, or your own search for other sources.",
        vec![("id", text(TRACK_ID))],
        vec!["id"],
    );
    b.read(
        "read_lookup_fetch",
        LOOKUP_FETCH,
        "Fetches metadata candidates for one track from configured outside sources (MusicBrainz, \
         Discogs, AcoustID) (`wreckordbox lookup fetch`). Returns candidates in the exact shape \
         `read_lookup_check` and `change_lookup_check` take, with each candidate's `source`, \
         `address` and `date`. Records nothing. Set `check: true` to run dry-run matching verdicts \
         beside each candidate.",
        vec![
            ("id", text(TRACK_ID)),
            (
                "sources",
                json!({
                    "type": "array",
                    "description": "Which metadata sources to query; left out, all three.",
                    "items": {"type": "string", "enum": ["musicbrainz", "discogs", "acoustid"]}
                }),
            ),
            (
                "check",
                boolean("Run dry-run `lookup check` on each candidate and include verdicts beside them."),
            ),
            (
                "tolerance_seconds",
                json!({"type": "number", "minimum": 0, "description": "Duration tolerance in seconds when `check` is true (default 3)."}),
            ),
        ],
        vec!["id"],
    );
    b.add(
        "read_lookup_check",
        "lookup.check",
        Effect::Read,
        Who::Nobody,
        "Checks a candidate you found against a track and says what recording it would be: accepted, \
         held for review or rejected, with the reason and the Facts it would record \
         (`wreckordbox lookup check --dry-run`). Records no Decision and no Fact; \
         `change_lookup_check` records them.",
        lookup_check_properties(),
        vec!["id", "candidate", "address", "date"],
        json!({"dry_run": true}),
    );
    b.read(
        "read_mutants",
        "mutants.list",
        "The Mutants, or those of one playlist or track (`wreckordbox mutants list`).",
        vec![
            ("playlist", text("Only this playlist's Mutants.")),
            ("track", text("Only Mutants of this track.")),
            (
                "check_audio",
                boolean("Verify audio where its cached verdict is missing."),
            ),
        ],
        vec![],
    );
    b.read(
        "read_mutant",
        "mutants.get",
        "One Mutant: its entry, parent track, edits and history (`wreckordbox mutants show`).",
        vec![
            ("id", integer("The Mutant's identifier.")),
            ("entry", text("Or the playlist entry it belongs to.")),
            (
                "check_audio",
                boolean("Verify audio where its cached verdict is missing."),
            ),
        ],
        vec![],
    );
    b.read(
        "read_review_waiting",
        "review.waiting",
        "The Facts Projection held back, and the titles, artists, native Genre and Label fields, tags and first beats agents proposed, for the DJ to decide \
         (`wreckordbox review waiting`). Show them to the \
         DJ: accepting or rejecting them is the DJ's decision and is not a tool. \
         `stale` names each listed Fact that can no longer be accepted as it stands, with why \
         (`grid changed since measured`): measure again and record the new value. \
         A proposed tag's `after.accept` is `add`, `remove`, or `replace` (a plain list adds to set tags in a multi-tag dimension \
         or replaces a single-tag one; `{\"add\": [...], \"remove\": [...]}` removes or replaces named terms).",
        vec![
            ("tracks", texts("Only these tracks.")),
            ("field", json!({"type": "string", "enum": ["energy", "prep_colour", "title", "artist", "genre_field", "label", "tag", "first_beat"]})),
            ("at_least", number("Only at or above this confidence, 0 to 1.")),
        ],
        vec![],
    );
    b.read(
        "read_facts_stale",
        wreckordbox_service::fact_warnings::STALE,
        "The Facts that can no longer be accepted or projected as they stand, with why and what to do: a \
         first-beat proposal measured against a beat grid the DJ has since edited (`grid changed since \
         measured`), or a Measurement of audio the track no longer has (`wreckordbox facts stale`). Pass \
         your own source as `from` to list yours, and measure them again without being asked.",
        vec![
            ("from", json!({
                "type": "object",
                "description": "Only Facts from this source, as `{\"kind\": \"agent\", \"name\": \"NAME\"}`.",
                "properties": {
                    "kind": {"type": "string", "enum": ["agent", "tool", "web"]},
                    "name": {"type": "string"}
                },
                "required": ["kind"],
                "additionalProperties": false
            })),
            ("tracks", texts("Only these tracks.")),
        ],
        vec![],
    );
    b.read(
        "read_review_rejected",
        "review.rejected",
        "The suggestions the DJ rejected (`wreckordbox review rejected`).",
        vec![
            ("tracks", texts("Only these tracks.")),
            (
                "field",
                json!({"type": "string", "enum": ["energy", "prep_colour", "title", "artist", "genre_field", "label", "tag", "first_beat"]}),
            ),
        ],
        vec![],
    );
    b.read(
        "read_projection_barriers",
        "projection.barriers",
        "Writes the Ledger cannot account for, which stop Projection filling fields (`wreckordbox projection barriers`).",
        vec![],
        vec![],
    );
    b.read(
        "read_projection_plan",
        "projection.plan",
        "What Projection would write from standing Facts into Energy and Prep colour, and what it holds \
         for the DJ, with the `plan` that `change_project` takes (`wreckordbox project --dry-run`).",
        vec![("tracks", texts("Only these tracks; every track with Facts when left out."))],
        vec![],
    );
    b.read(
        "read_sticks",
        "sticks.list",
        "The mounted Sticks: kind, whether protected, last load and room (`wreckordbox stick list`).",
        vec![],
        vec![],
    );
    b.read(
        "read_stick_load_preview",
        "sticks.dry_run",
        "What loading playlists onto a Stick would do: tracks and playlists added, changed and removed, \
         and the room before and after (`wreckordbox stick dry-run`). Writes nothing. Loading is CLI-only.",
        vec![
            ("stick", text("Where the Stick is mounted, as an absolute path: `path` in `read_sticks`.")),
            ("playlists", texts("The playlists, each by identifier or exact name; a folder stands for everything in it.")),
        ],
        vec!["stick", "playlists"],
    );
    b.add(
        "read_rebuild_from_stick",
        "library.rebuild_from_stick",
        Effect::Read,
        Who::Nobody,
        "What rebuilding the Library from a Stick would do: each Stick track matched to a file of the music \
         folder by its size and the start of its name (or why not), the playlists and folders, the My Tag \
         category slots and renames, and each value to be carried (`wreckordbox library rebuild-from-stick \
         --dry-run`). Writes nothing anywhere.",
        vec![
            ("stick", text("Where the Stick is mounted, as an absolute path. It is only read.")),
            ("music", text("The folder holding the audio files the tracks are linked to (searched with its subfolders).")),
            ("accept_retagged", boolean("Link a track to the one file of its name when no file has its size (retagged since the export).")),
            ("accept_uncertain", boolean("Link a track to the one file of its size whose name agrees only in part, or whose length differs.")),
            ("check_length", boolean("Compare each candidate's length from its header with the Stick's (default true); false for a slow network folder.")),
        ],
        vec!["stick", "music"],
        json!({"dry_run": true}),
    );
    b.read(
        "read_stems",
        "stems.show",
        "The Stems the Sidecar holds for one track (`wreckordbox stems show`).",
        vec![("id", text(TRACK_ID))],
        vec!["id"],
    );
    b.read(
        "read_intensity",
        "intensity.show",
        "The Intensity the Sidecar holds for one track, in a few numbers (`wreckordbox intensity show`): \
         `intensity` is the track at its hardest (0 to 1), `mean` and `low` its average and its calmest, \
         `version` the method version that measured it; `measured: false` with nulls when it has none. \
         `audio` says whether it was compared with the audio file: `unchecked` means as last recorded, \
         not confirmed. `needs_remeasure` means the value is of an older method version, on another \
         scale: never compare it with a current one. With `curve: true` the answer is the whole stored \
         Measurement instead (about 65 KB a track): the numbers are then at \
         `intensity.value.summary`, the curves at `intensity.value.curve` and `intensity.value.bars`. \
         For many tracks at once use `read_tracks_query` with `fields: [\"intensity\"]`.",
        vec![
            ("id", text(TRACK_ID)),
            ("wait_ms", integer(WAIT_MS)),
            ("curve", boolean("The whole Measurement with every curve, not the few numbers.")),
        ],
        vec!["id"],
    );
    b.read(
        "read_lyrics",
        "lyrics.show",
        "The lyrics the Sidecar holds for one track: `status` (lyrics, instrumental or unknown), the \
         `standing` record and every source's (`wreckordbox lyrics show`). Each record's `value` has \
         `text`, `synced` and timed `lines`, `language`, `origin` (embedded or supplied) and, for lyrics \
         from the web, `address` and `retrieved`.",
        vec![("id", text(TRACK_ID))],
        vec!["id"],
    );
    b.read(
        "read_lyrics_list",
        "lyrics.list",
        "The Library's tracks by what is known of their words: lyrics, instrumental or unknown, with \
         counts of each (`wreckordbox lyrics list`). Unknown tracks are the ones to look up.",
        vec![
            ("status", json!({"type": "string", "enum": ["lyrics", "instrumental", "unknown"], "description": "Only tracks in this state."})),
            ("limit", integer(LIMIT)),
            ("offset", integer(OFFSET)),
        ],
        vec![],
    );
    b.read(
        "read_lyrics_search",
        "lyrics.search",
        "Full-text search over the stored lyrics (SQLite FTS5): tracks whose words contain every word \
         given, best match first, with the match in context (`wreckordbox lyrics search`). Use it to \
         find tracks on a theme; the themes themselves are yours to judge.",
        vec![
            ("text", text("The words to find, in any case and order; punctuation is ignored.")),
            ("limit", integer(LIMIT)),
        ],
        vec!["text"],
    );
    b.add(
        "read_lyrics_embedded",
        "lyrics.import_embedded",
        Effect::Read,
        Who::Nobody,
        "Which tracks have lyrics in their own audio tags: found, none or failed per track, recording \
         nothing (`wreckordbox lyrics import-embedded --dry-run`).",
        vec![("tracks", texts("The tracks' identifiers; left out, every track."))],
        vec![],
        json!({"dry_run": true}),
    );
    b.add(
        "read_artwork_fill",
        "tracks.artwork.fill",
        Effect::Read,
        Who::Nobody,
        "Which tracks with no artwork have a cover embedded in their audio file: would_fill, kept (has \
         artwork), no_cover, failed or not_read (its disk did not answer) per track, changing nothing \
         (`wreckordbox tracks artwork fill`). Reads each file in turn, so name the tracks when you can.",
        vec![("tracks", texts("The tracks' identifiers; left out, every track."))],
        vec![],
        json!({"dry_run": true}),
    );
    b.read(
        "read_schema_check",
        "schema.check",
        "Checks the Library's Tag schema and shows the MyTag categories its deck view makes (`wreckordbox schema check`).",
        vec![],
        vec![],
    );
    b.read(
        "read_set_planning_guide",
        SET_PLANNING_GUIDE,
        "The set planning guide: harmonic mixing and the Camelot wheel, tempo and pitch, energy flow, \
         and how the Recipe and the Set plan's scores work, with example Recipes. Read it before \
         writing a Recipe. Answers its table of contents; ask for one `section`, or `search`. Needs no \
         service (`wreckordbox guide --set-planning`).",
        guide_properties(false),
        vec![],
    );
    b.read(
        "read_guide",
        GUIDE,
        "The guide for agents: every command and tool, what it reads or changes, recipes, and the DJ's \
         own decisions. Answers its table of contents, its version and what changed lately; ask for one \
         `section`, `search` for paragraphs, or `since` a version for only what changed after it \
         (`read_status` says the version). Needs no service (`wreckordbox guide`).",
        guide_properties(true),
        vec![],
    );
    b.read(
        "read_set_plan_check",
        "setplans.check",
        "Checks a Recipe's text: every mistake with its line, or the Recipe as read (`wreckordbox set-plan check`). \
         An `[intensity]` section must carry `version = 3`, the Intensity method version its numbers are \
         written for; without it the Recipe is refused with how to convert the numbers.",
        vec![("recipe", text("The Recipe's text (TOML, `version = 1`).")), ("stored", boolean("Read an existing draft’s Recipe as originally written."))],
        vec!["recipe"],
    );
    b.read(
        "read_set_plans",
        "setplans.list",
        "The Set plans kept in the Sidecar, newest first (`wreckordbox set-plan list`).",
        vec![],
        vec![],
    );
    b.read(
        "read_set_plan",
        "setplans.show",
        "One kept Set plan: the ordered tracks and each transition's score and reasons (`wreckordbox set-plan show`).",
        vec![("id", integer("The Set plan's identifier, from `read_set_plans`.")), ("full", boolean("Include the Recipe and every transition reason."))],
        vec!["id"],
    );

    // Library edits.
    let library = |b: &mut Builder,
                   name: &'static str,
                   command: &'static str,
                   description: &str,
                   properties: Vec<(&str, Value)>,
                   required: Vec<&'static str>,
                   fixed: Value| {
        b.add(
            name,
            command,
            Effect::Library,
            Who::Request,
            description,
            properties,
            required,
            fixed,
        );
    };
    let comments = boolean(
        "Also rewrite the tracks' comments with their MyTags: when the DJ's rekordbox adds My Tags to Comments.",
    );
    b.read(
        "read_cues",
        wreckordbox_service::cues::LIST,
        "A track's memory cues, hot cues and loops, in the order the player shows them, each with the `id` \
         `change_cues_remove` takes, its kind, hot-cue slot, position and time (`wreckordbox cues list`).",
        vec![("track", text(TRACK_ID))],
        vec!["track"],
    );
    library(
        &mut b,
        "change_cues_remove",
        wreckordbox_service::cues::REMOVE,
        "Removes cues (memory cues, hot cues, loops) from a track, by the ids `read_cues` lists: all of them \
         or, when one is not a cue of that track, none. Only when the DJ asked for those cues to go. One \
         Undo step in the window (\"Remove cues\"), and `change_run_unwind` of its Run puts the cues back \
         with their positions, colours, names and hot-cue slots; a pad taken by another cue since refuses \
         the Unwind (`wreckordbox cues remove`).",
        vec![
            ("track", text(TRACK_ID)),
            ("cues", texts("The ids of the cues to remove, as `read_cues` lists them.")),
        ],
        vec!["track", "cues"],
        json!({}),
    );
    library(
        &mut b,
        "change_track_rating",
        "tracks.rate",
        "Sets a track's star rating (its Energy), 0 to 5; 0 clears it (`wreckordbox tracks rate`).",
        vec![
            ("id", text(TRACK_ID)),
            (
                "rating",
                json!({"type": "integer", "minimum": 0, "maximum": 5}),
            ),
        ],
        vec!["id", "rating"],
        json!({"assert": true}),
    );
    library(
        &mut b,
        "change_prep_colour",
        "tracks.set_prep_colour",
        "Sets a track's Prep colour (its colour label): a colour takes it out of Intake, the one named \
         Problem puts it in Problems (`wreckordbox intake colour`).",
        vec![
            ("id", text(TRACK_ID)),
            ("prep_colour", text("The DJ's name for a label (`Clean`), the colour (`Green`), or `none`.")),
            ("colour_id", json!({"type": "integer", "minimum": 0, "maximum": 8, "description": "Or the label's number, 0 for none."})),
        ],
        vec!["id"],
        json!({"assert": true}),
    );
    library(
        &mut b,
        "change_mytag_assign",
        "mytags.assign",
        "Puts a MyTag on tracks; a track that has it is left as it is (`wreckordbox mytags assign`).",
        vec![
            ("id", text("The tag's identifier, from `read_mytags`.")),
            ("tracks", texts("The tracks' identifiers.")),
            ("comments", comments.clone()),
        ],
        vec!["id", "tracks"],
        json!({"assert": true}),
    );
    library(
        &mut b,
        "change_mytag_unassign",
        "mytags.unassign",
        "Takes a MyTag off tracks; the tag stays (`wreckordbox mytags unassign`).",
        vec![
            ("id", text("The tag's identifier, from `read_mytags`.")),
            ("tracks", texts("The tracks' identifiers.")),
            ("comments", comments.clone()),
        ],
        vec!["id", "tracks"],
        json!({"assert": true}),
    );
    library(
        &mut b,
        "change_mytag_create",
        "mytags.create",
        "Adds a MyTag at the end of a category (`wreckordbox mytags create`).",
        vec![
            (
                "category",
                text("The category's identifier, from `read_mytags`."),
            ),
            ("name", text("The new tag's name, unique in its category.")),
        ],
        vec!["category", "name"],
        json!({}),
    );
    library(
        &mut b,
        "change_mytag_rename",
        "mytags.rename",
        "Renames a MyTag or a category; tracks keep the tag (`wreckordbox mytags rename`).",
        vec![
            ("id", text("The tag's or category's identifier.")),
            ("name", text("The new name.")),
            ("comments", comments.clone()),
        ],
        vec!["id", "name"],
        json!({}),
    );
    library(
        &mut b,
        "change_mytag_move",
        "mytags.move",
        "Moves a MyTag within its category, or a category among categories (`wreckordbox mytags move`).",
        vec![
            ("id", text("The tag's or category's identifier.")),
            ("position", json!({"type": "integer", "minimum": 1, "description": "The place, from 1; past the end is the end."})),
        ],
        vec!["id", "position"],
        json!({}),
    );
    library(
        &mut b,
        "change_track_tags",
        "intake.set_tags",
        "Sets one dimension of a track to exactly these tags, none clearing it, as a click in Intake's tag \
         panel does: a deck-facing dimension as MyTags, any other as a Fact (`wreckordbox intake tag`).",
        vec![
            ("id", text(TRACK_ID)),
            ("dimension", text("The dimension's `id` in `read_track_tag_panel`.")),
            ("terms", texts("The tags' identifiers; in the genre tree the most specific (a parent is implied).")),
            ("drop_unmapped", texts("Values no tag stands for, to take off too.")),
            ("comments", comments),
        ],
        vec!["id", "dimension", "terms"],
        json!({"assert": true}),
    );
    library(
        &mut b,
        "change_playlist_copy",
        "playlists.copy",
        "Copies a playlist beside it, with its tracks in order and a copy of each Mutant (`wreckordbox playlists copy`).",
        vec![
            ("playlist", text("The playlist, by its identifier or its exact name.")),
            ("name", text("The copy's name; left out, the name and \"copy\".")),
        ],
        vec!["playlist"],
        json!({}),
    );
    library(
        &mut b,
        "change_playlist_remove_tracks",
        "playlists.remove",
        "Takes every entry of these tracks out of a playlist, with their Mutants (`wreckordbox playlists remove`).",
        vec![
            ("playlist", text("The playlist, by its identifier or its exact name.")),
            ("tracks", texts("The tracks' identifiers.")),
        ],
        vec!["playlist", "tracks"],
        json!({}),
    );
    library(
        &mut b,
        "change_playlist_reorder",
        "playlists.reorder",
        "Puts a playlist's entries in a new order; Mutants stay on their entries (`wreckordbox playlists reorder`).",
        vec![
            ("playlist", text("The playlist, by its identifier or its exact name.")),
            ("entries", texts("Every `entry_id` of the playlist once, in the new order.")),
        ],
        vec!["playlist", "entries"],
        json!({}),
    );
    let position = |what: &str| json!({"type": "integer", "minimum": 1, "description": format!("{what}, from 1; left out, the last.")});
    library(
        &mut b,
        "change_playlist_create",
        "playlists.create",
        "Makes a playlist, in a folder or at the top level, optionally with its first tracks in order; \
         answers its identifier as `playlist` (`wreckordbox playlists create`).",
        vec![
            ("name", text("The playlist's name.")),
            ("parent", text("The folder to make it in, by identifier (from `read_playlists`) or exact name; left out, the top level.")),
            ("at", position("Its place among the folder's items")),
            ("tracks", texts("Its first tracks' identifiers, in order.")),
        ],
        vec!["name"],
        json!({}),
    );
    library(
        &mut b,
        "change_playlist_create_folder",
        "playlists.create_folder",
        "Makes a folder, in a folder or at the top level; answers its identifier as `playlist` \
         (`wreckordbox playlists create-folder`).",
        vec![
            ("name", text("The folder's name.")),
            (
                "parent",
                text("The folder to make it in; left out, the top level."),
            ),
            ("at", position("Its place among the folder's items")),
        ],
        vec!["name"],
        json!({}),
    );
    library(
        &mut b,
        "change_playlist_add_tracks",
        "playlists.add",
        "Adds tracks to a playlist, at the end or from a position; a track already in it is skipped \
         unless `allow_duplicates`. An intelligent playlist is refused (`wreckordbox playlists add`).",
        vec![
            ("playlist", text("The playlist, by its identifier or its exact name.")),
            ("tracks", texts("The tracks' identifiers, in the order they go in.")),
            ("at", position("The position the first of them takes")),
            ("allow_duplicates", boolean("Add a track the playlist already holds again.")),
        ],
        vec!["playlist", "tracks"],
        json!({}),
    );
    library(
        &mut b,
        "change_playlist_rename",
        "playlists.rename",
        "Renames a playlist or folder (`wreckordbox playlists rename`).",
        vec![
            (
                "playlist",
                text("The playlist or folder, by its identifier or its exact name."),
            ),
            ("name", text("The new name.")),
        ],
        vec!["playlist", "name"],
        json!({}),
    );
    library(
        &mut b,
        "change_playlist_move",
        "playlists.move",
        "Moves a playlist or folder, with everything in it, into a folder or to the top level \
         (`wreckordbox playlists move`).",
        vec![
            (
                "playlist",
                text("The playlist or folder, by its identifier or its exact name."),
            ),
            (
                "parent",
                text("The folder to move it into; left out, the top level."),
            ),
            ("at", position("Its place among the folder's items")),
        ],
        vec!["playlist"],
        json!({}),
    );
    library(
        &mut b,
        "change_project",
        "projection.apply",
        "Applies Projection: standing Facts into Energy and Prep colour, exactly as the plan from \
         `read_projection_plan` listed, else refused with nothing written; never over a value the DJ set \
         by hand (`wreckordbox project --expect`).",
        vec![
            ("expect", text("The `plan` that `read_projection_plan` answered.")),
            ("tracks", texts("The same tracks given to `read_projection_plan`, if any.")),
        ],
        vec!["expect"],
        json!({}),
    );
    b.add(
        "change_rebuild_from_stick",
        "library.rebuild_from_stick",
        Effect::Library,
        // An import Run of its own, never a joined one (review 3.4).
        Who::OwnRun,
        "Rebuilds the Library from a Stick, as `read_rebuild_from_stick` reported: links each matched track \
         to its file in the music folder (never copies from the Stick), carries its rating, colour, comment, \
         My Tags, cues, loops and beat grid, renames the My Tag categories by slot and rebuilds the playlists; \
         one import Run of its own, answered as `run_id`; refused under Library Protection; the Stick is only \
         read. `runs unwind` cannot reverse it: the DJ puts the Library back by restoring the backup taken \
         first (`backup`, and the command in `unwind`), which is the DJ's decision. Show the DJ the dry run \
         first (`wreckordbox library rebuild-from-stick`).",
        vec![
            ("stick", text("Where the Stick is mounted, as an absolute path. It is only read.")),
            ("music", text("The folder holding the audio files the tracks are linked to (searched with its subfolders).")),
            ("accept_retagged", boolean("Link a track to the one file of its name when no file has its size (retagged since the export).")),
            ("accept_uncertain", boolean("Link a track to the one file of its size whose name agrees only in part, or whose length differs.")),
            ("check_length", boolean("Compare each candidate's length from its header with the Stick's (default true); false for a slow network folder.")),
        ],
        vec!["stick", "music"],
        json!({"dry_run": false}),
    );
    library(
        &mut b,
        "change_artwork_fill",
        "tracks.artwork.fill",
        "Fills missing artwork from the cover embedded in each track's audio file, as `read_artwork_fill` \
         reported; a track that has artwork keeps it. One Track Edit: one step of the window's Undo, \
         reversible with `runs unwind` (`wreckordbox tracks artwork fill --apply`). The audio files are \
         only read.",
        vec![("tracks", texts("The tracks' identifiers; left out, every track (then `all` is required)."))],
        vec![],
        json!({"dry_run": false}),
    );
    b.add(
        "read_import",
        "tracks.import",
        Effect::Read,
        Who::Nobody,
        "What an import of these audio files would do, per file: `would_import` with the title and artist \
         its tags give, `already_in_library` with the track that holds that path (a `note` says when its file \
         is missing), or `skipped` with a `code` (`not_audio`, `missing`, `unreadable`, `not_a_file`, \
         `no_audio_files`, `not_absolute`, `not_representable`) and a reason; `likely_copies` names tracks \
         already in the Library under another path with the same title and artists. A path means the file the \
         file system opens for it as given (one with `..` is resolved on disk; one it opens nothing for, \
         such as a file used as a folder or named with a trailing `/`, is `skipped` as `unreadable` or \
         `missing`, never another file in its place); a file or folder named twice is \
         answered once. Refused whole when the folders hold more than 200 audio files (`too_many_files`) or \
         cannot be walked to the end within 20000 entries and 16 folders below the nearest folder named \
         (`walk_limit`). Imports nothing \
         and writes nothing (`wreckordbox tracks import --dry-run`).",
        vec![("paths", texts("Audio files, or folders to walk for the audio files under them, as absolute paths; at most 200 files."))],
        vec!["paths"],
        json!({"dry_run": true}),
    );
    library(
        &mut b,
        "change_import",
        "tracks.import",
        "Adds audio files to the Library where they stand (Import), as `read_import` reported: nothing is \
         copied, moved or renamed, and one bad file does not fail the others. Per file: `imported` with the \
         new track's `id`, `title` and `artist`, `already_in_library` with the existing track's `id` \
         (nothing is changed or replaced; decided at the write, so a track removed since `read_import` is \
         imported again as a new one), or `skipped` with a `code` and a reason; `likely_copies` is \
         information only. Refused whole, with nothing added, on `too_many_files` or `walk_limit`. The Run's \
         Ledger entry names each added track and its path (`read_run`); `recording_pending` with a `warning` \
         means the tracks were added and that entry is still waiting to be written. A new track is not \
         analysed: no tempo, beat grid, waveform, analysed key or artwork until `change_analyze` gives it them; \
         then go on with Intake by its `id` (`wreckordbox tracks import`).",
        vec![("paths", texts("Audio files, or folders to walk for the audio files under them, as absolute paths; at most 200 files."))],
        vec!["paths"],
        json!({"dry_run": false}),
    );
    analyze::register(&mut b);
    apply::register(&mut b);
    backups::register(&mut b);
    b.add(
        "change_protection_on",
        "protection.set",
        Effect::Protection,
        Who::OwnRun,
        "Turns Library Protection on: every Library change is refused, here and in the window, until the \
         DJ turns it off (`wreckordbox protection on`). Turning it off is the DJ's decision.",
        vec![],
        vec![],
        json!({"protect_library": true}),
    );

    b.add(
        "change_protection_off", "protection.set", Effect::Protection, Who::OwnRun,
        "Turns Library Protection off, so the Library can be changed: a consequential change a person should confirm. An agent calls this ONLY when the DJ explicitly asked for exactly that: turning Library Protection off. Never infer permission from a request to edit tracks, and never call it to get past a `library_protected` refusal. The turn is recorded in the Ledger with its source and that the DJ asked (`wreckordbox protection off`).",
        vec![("dj_asked", json!({"type": "boolean", "enum": [true], "description": "Must be true: the DJ asked, in so many words, for Library Protection to be turned off. Recorded with the turn. If the DJ did not, do not call this tool."}))],
        vec!["dj_asked"], json!({"protect_library": false}),
    );

    // Sidecar writes.
    b.add(
        "change_run_start",
        "runs.start",
        Effect::Sidecar,
        Who::Starts,
        "Starts a Run: one piece of work whose changes belong together. Pass its `id` as `run` to every \
         change of the work, then `change_run_finish` (`wreckordbox runs start`).",
        vec![("description", text("What the work is, for the DJ."))],
        vec!["description"],
        json!({}),
    );
    b.add(
        "change_run_finish",
        "runs.finish",
        Effect::Sidecar,
        Who::Nobody,
        "Ends a Run; nothing more can be recorded in it (`wreckordbox runs finish`).",
        vec![
            ("id", integer("The Run's identifier.")),
            ("outcome", text("How it went, in a word or a sentence.")),
        ],
        vec!["id"],
        json!({}),
    );
    intensity::register(&mut b);
    sound::register(&mut b);
    set_plan::register(&mut b);
    b.add(
        "change_set_plan_build",
        "setplans.build",
        Effect::Sidecar,
        Who::Starts,
        "Builds a Set plan from a Recipe and a pool of tracks and keeps it, in a Run of its own \
         (`wreckordbox set-plan build`). The same Recipe, pool and Facts give the same plan. When no \
         plan keeps the Recipe's limits, answers `built: false` with the criterion in the way and \
         keeps nothing. Name the pool by `ids`, `selection`, or both.",
        vec![
            ("recipe", text("The Recipe's text (TOML, `version = 1`).")),
            ("full", boolean("Return the whole scored plan.")),
            ("recipe_file", text("Where the Recipe was read from, kept with the plan.")),
            ("ids", texts("Tracks of the pool by identifier.")),
            (
                "selection",
                json!({
                    "type": "object",
                    "description": "Tracks of the pool as `read_tracks_query` selects them.",
                    "properties": {
                        "search": {"type": "string"},
                        "playlist": {"type": "string"},
                        "genre": {"type": "string"},
                        "energy": {"type": "string"},
                        "my_tags": {"type":"array","items":{"type":"string"}}
                    },
                    "additionalProperties": false
                }),
            ),
        ],
        vec!["recipe"],
        json!({}),
    );
    b.add(
        "change_record_facts",
        "facts.record",
        Effect::Sidecar,
        Who::InArgs,
        "Records Facts about tracks, all or none, in one Run (`wreckordbox facts record`, `facts record-many`). \
         A kind must be declared (`read_fact_kinds`) and its value of the kind's type. `warnings` names \
         each value the DJ already rejected from this source (`previously rejected on DATE: recorded but \
         not shown`): propose a different value or ask the DJ. `dry_run` makes every check and gives the \
         warnings before anything is recorded.",
        vec![
            (
                "facts",
                json!({
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "properties": {
                            "track": {"type": "string"},
                            "kind": {"type": "string"},
                            "value": {"description": "Of the kind's type: text, a list of texts, a number, or for a Tag schema dimension {\"add\": [...], \"remove\": [...]} to remove or replace terms."},
                            "confidence": {"type": "number", "minimum": 0, "maximum": 1},
                            "reason": {"type": "string", "description": "Optional plain-text reason (up to 500 characters) shown in Review."}
                        },
                        "required": ["track", "kind", "value"],
                        "additionalProperties": false
                    }
                }),
            ),
            ("confidence", json!({"type": "number", "minimum": 0, "maximum": 1, "description": "How sure, 0 to 1, for every Fact that does not say."})),
            ("reason", text("Optional plain-text reason (up to 500 characters) for every Fact that does not say.")),
        ],
        vec!["facts"],
        json!({}),
    );
    b.add(
        "change_names_propose",
        "names.propose",
        Effect::Sidecar,
        Who::InArgs,
        "Records each certain Name style fix `read_names_check` proposes as a `title` or `artist` Fact \
         (a `label` Fact where a text kind `label` is declared), with the rule and the evidence as its \
         reason, in one Run (`wreckordbox names check --propose`). The Facts wait in Review for the DJ: \
         nothing is written to the Library, and Library Protection does not refuse it. A fix that \
         already waits, or whose value the DJ rejected, is not recorded again (`skipped` says which and \
         why); with nothing new to record no Run is made. At most 500 a call; `remaining` counts the \
         rest. `dry_run` says what would be recorded and records nothing.",
        vec![
            (
                "ids",
                texts("Only these tracks' fixes. Left out: the whole Library's."),
            ),
            ("dry_run", boolean("Say what would be proposed and record nothing.")),
        ],
        vec![],
        json!({}),
    );
    b.add(
        "change_lyrics_set",
        "lyrics.set",
        Effect::Sidecar,
        Who::InArgs,
        "Records a track's lyrics, or that it is instrumental, as a Fact that follows the music \
         (`wreckordbox lyrics set`). Lyrics found on the web need the page's `address` and the `date` \
         you took them; the record's source is then `web:<address>`. Never written to the Library or a Stick. \
         Your own record replaces your earlier one for the track.",
        vec![
            ("id", text(TRACK_ID)),
            ("text", text("The words, lines separated by newlines. Not with `lines` or `instrumental`.")),
            (
                "lines",
                json!({
                    "type": "array",
                    "description": "Synced lyrics: timed lines.",
                    "items": {
                        "type": "object",
                        "properties": {"at_ms": {"type": "integer", "minimum": 0}, "text": {"type": "string"}},
                        "required": ["at_ms", "text"],
                        "additionalProperties": false
                    }
                }),
            ),
            ("instrumental", boolean("The track has no words: nobody needs to look further.")),
            ("language", text("A language code such as `eng` or `en`.")),
            ("address", text("The web address the lyrics were taken from.")),
            ("date", text("The date they were taken, `YYYY-MM-DD`.")),
            ("confidence", json!({"type": "number", "minimum": 0, "maximum": 1, "description": "How sure, 0 to 1; left out, 1."})),
        ],
        vec!["id"],
        json!({}),
    );
    b.add(
        "change_lyrics_import_embedded",
        "lyrics.import_embedded",
        Effect::Sidecar,
        Who::InArgs,
        "Reads lyrics from the tracks' own audio tags and records those found, all in one Run \
         (`wreckordbox lyrics import-embedded`). The audio files are only read. Reports found, none or \
         failed per track.",
        vec![("tracks", texts("The tracks' identifiers; left out, every track."))],
        vec![],
        json!({}),
    );
    b.add(
        "change_lyrics_fetch",
        LYRICS_FETCH,
        Effect::Sidecar,
        Who::InArgs,
        "Fetches lyrics from LRCLIB for the named tracks (`wreckordbox lyrics fetch`), verifying \
         artist, title and duration before recording matched results through `lyrics.set` in a Run. \
         Output never contains lyric text: only per-track status (found, instrumental, not_found, \
         ambiguous, skipped, failed), whether lines are synced, line count, language and source \
         address. Never overwrites DJ-supplied or embedded lyrics unless `replace` is true. A track that \
         is not in the Library, or that the batch stopped before, is listed in `not_reached` with why \
         (`stopped` says why a batch ended early): ask again for only those.",
        vec![
            (
                "tracks",
                json!({
                    "type": "array",
                    "minItems": 1,
                    "items": {"type": "string"},
                    "description": "The tracks' identifiers to fetch lyrics for."
                }),
            ),
            (
                "dry_run",
                boolean("Fetch and evaluate without recording anything."),
            ),
            (
                "replace",
                boolean("Allow fetching even when DJ-supplied or embedded lyrics already exist."),
            ),
            (
                "tolerance_seconds",
                json!({"type": "number", "minimum": 0, "description": "Duration tolerance in seconds (default 3)."}),
            ),
        ],
        vec!["tracks"],
        json!({}),
    );
    b.add(
        "change_decision_create",
        "decisions.create",
        Effect::Sidecar,
        Who::RunAndSource,
        "Asks a Decision: a question between fixed candidates, pending until a Decider answers (`wreckordbox decisions create`).",
        vec![
            ("question_type", json!({"type": "string", "enum": ["choice", "yes_no"]})),
            ("question", text("The question; for yes_no, the statement that is true or not.")),
            ("candidates", texts("The candidates' names: two or more for `choice`, none for `yes_no`.")),
            ("context", json!({"type": "object", "description": "What a Decider answers from."})),
            ("topic", text("What kind of question, in lower-case letters, digits and underscores.")),
            ("track", text("The track the question is about.")),
        ],
        vec!["question_type", "question"],
        json!({}),
    );
    b.add(
        "change_decision_answer",
        "decisions.answer",
        Effect::Sidecar,
        Who::Decider,
        "Answers a Decision as a Decider, this agent unless `source` says otherwise (`wreckordbox decisions answer`).",
        vec![
            ("id", integer("The Decision's identifier.")),
            ("choice", text("A candidate's name, exactly.")),
            ("probability", json!({"type": "number", "minimum": 0, "maximum": 1, "description": "The probability that the choice is right."})),
            ("reason", text("Why, in a sentence.")),
        ],
        vec!["id", "choice"],
        json!({}),
    );
    b.add(
        "change_lookup_check",
        "lookup.check",
        Effect::Sidecar,
        Who::Run,
        "Checks a candidate you found against a track (`wreckordbox lookup check`) and records the check \
         as a Decision (topic `lookup_match`): accepted, held for review or rejected, with the reason. \
         Only an accepted candidate's fields become Facts, from `web:<address>`, waiting for the DJ's \
         Review like any Fact that is not the DJ's; with `propose_held`, a held candidate's do too, at \
         confidence 0.4 with the reason it was held, when you judge the hold is only a missing detail \
         (no duration given) and the DJ should see it.",
        lookup_check_properties(),
        vec!["id", "candidate", "address", "date"],
        json!({}),
    );
    b.add(
        "change_mutant_create",
        "mutants.create",
        Effect::Sidecar,
        Who::InArgs,
        "Makes a Mutant of one playlist entry: its own version of its track. Nothing audible changes until \
         it is edited (`wreckordbox mutants create`).",
        vec![
            ("entry", text("The entry's `entry_id`, from `read_playlist_tracks`.")),
            ("playlist", text("Or the playlist ...")),
            ("position", json!({"type": "integer", "minimum": 1, "description": "... and the entry's place in it, from 1."})),
        ],
        vec![],
        json!({}),
    );
    b.add(
        "change_mutant_edit",
        "mutants.edit",
        Effect::Sidecar,
        Who::InArgs,
        "Sets edits on a Mutant together: `key_shift`, `tempo`, `stems` (vocals, melody, bass, drums), \
         `cues` with `kind` and `position_ms` (`wreckordbox mutants edit`).",
        vec![
            ("id", integer("The Mutant's identifier.")),
            ("entry", text("Or its playlist entry.")),
            ("edits", json!({"type": "object", "description": "Omitted fields keep their current edits."})),
        ],
        vec!["edits"],
        json!({}),
    );
    b.add(
        "change_mutant_remove",
        "mutants.remove",
        Effect::Sidecar,
        Who::InArgs,
        "Removes a Mutant: its entry is the track again (`wreckordbox mutants remove`).",
        vec![
            ("id", integer("The Mutant's identifier.")),
            ("entry", text("Or its playlist entry.")),
        ],
        vec![],
        json!({}),
    );
    let selection = b
        .tools
        .iter()
        .find(|t| t.name == "read_tracks_query")
        .map(Tool::input_schema)
        .unwrap_or_default();
    for tool in &mut b.tools {
        if tool.command.starts_with("setplans.") && tool.who == Who::Starts {
            tool.properties
                .insert("description".into(), text("What this Run did."));
        }
        if tool.changes() && bulk_tracks(tool.command) {
            tool.properties
                .insert("selection".into(), selection.clone());
            tool.required.retain(|name| *name != "tracks");
        }
        if matches!(
            tool.name,
            "read_tracks"
                | "read_tracks_query"
                | "read_mytag_tracks"
                | "read_playlist_tracks"
                | "read_history_tracks"
                | "read_intake"
                | "read_problems"
        ) {
            tool.properties.insert(
                "fields".into(),
                texts("Additional track fields to include alongside the compact ones: any field of a track record, `memory_cues` and `hot_cues` (how many of each the track has), and, from `read_tracks_query` and `read_tracks` only, `intensity` (the track at its hardest, 0 to 1, by the method version in use; null for a track with none). An unknown name is refused with the valid ones."),
            );
            tool.properties.insert(
                "full".into(),
                boolean("Return every track field; pagination still applies."),
            );
            tool.properties.insert("offset".into(), integer(OFFSET));
            tool.properties.insert("limit".into(), json!({"type":"integer", "minimum":1, "maximum":200, "description":"The most rows to answer (1 to 200, default 20)."}));
            tool.description.push_str(" Compact rows by default: id, title, artist, BPM, key, Energy/rating, duration_seconds. Default page: 20; use next_offset until null. fields adds fields; full returns everything.");
        }
        if !tool.changes()
            && !tool.properties.contains_key("full")
            && !tool.properties.contains_key("skip")
        {
            tool.cut_to_budget = true;
            tool.properties.insert(
                "full".into(),
                boolean("Answer everything, even when it is longer than about 20,000 characters. Left out: the longest list is cut to fit and `truncated` says how to go on."),
            );
            tool.properties.insert(
                "skip".into(),
                integer(
                    "Rows of the cut list to skip: `truncated.next_skip` of the answer before.",
                ),
            );
        }
        // Said of a change: a command's dry-run tool changes nothing.
        if let Some(note) = crate::unwind_hint::beforehand(tool.command).filter(|_| tool.changes())
        {
            tool.description.push(' ');
            tool.description.push_str(&note);
        }
        if tool.changes() && (bulk_tracks(tool.command) || bulk_other(tool.command)) {
            tool.properties.insert(
                "max".into(),
                integer(
                    "Refuse before writing if the number of distinct tracks exceeds this ceiling.",
                ),
            );
            tool.properties.insert(
                "all".into(),
                boolean("Explicitly allow a selection matching the whole Library."),
            );
            tool.properties.insert(
                "dry_run".into(),
                boolean("Report affected_count without writing."),
            );
            tool.description.push_str(" Reports affected_count. Use dry_run to preview; max is a ceiling. Whole-Library selections require all=true.");
        }
    }
    b.tools
}

/// Tools whose bulk target is a list of track identifiers.
pub fn bulk_tracks(command: &str) -> bool {
    matches!(
        command,
        "mytags.assign"
            | "mytags.unassign"
            | "playlists.add"
            | "playlists.remove"
            | "playlists.create"
            | "projection.apply"
            | "lyrics.import_embedded"
            | "tracks.artwork.fill"
    )
}

/// Other tools acting on several tracks without a `tracks` argument.
pub fn bulk_other(command: &str) -> bool {
    matches!(
        command,
        "facts.record"
            | "tracks.apply"
            | "playlists.copy"
            | "playlists.reorder"
            | "setplans.build"
            | "setplans.to_playlist"
            | "mytags.rename"
            | "runs.unwind"
            | "library.rebuild_from_stick"
    )
}
