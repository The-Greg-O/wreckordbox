//! The `wreckordbox` command: a thin client of the Library service.
//!
//! Every subcommand talks to the service that owns the Library, starting one
//! when none is running. Results go to standard output, as text or with
//! `--json` as JSON; errors go to standard error with a non-zero status.

mod assistants;
mod backup;
mod barriers;
mod cues;
mod date_added;
mod decisions;
mod fact_warnings;
mod facts;
mod file_tags;
mod grid;
mod guide;
mod intake;
mod intensity;
mod intensity_reads;
mod ledger;
mod lookup;
mod lookup_fetch;
mod lyrics;
mod lyrics_fetch;
mod mutants;
mod mytag_edits;
mod names;
mod playlist_edits;
mod playlist_making;
mod project;
mod project_mytags;
mod retry;
mod set_plan;
mod set_plan_guide;
mod sound;
mod sources;
mod spills;
mod unwind;
mod whereabouts;
use playlist_edits as edits;
mod protection;
mod reading;
mod review;
mod schema;
mod standing;
mod stems;
mod stems_write;
mod stick;
mod stick_load;
mod stick_rebuild;
mod track_analyze;
mod track_apply;
mod track_fields;
mod track_import;
mod tracks;

use std::fmt::Write as _;
use std::io::Write;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::json;
use wreckordbox_service::{
    Client, Config, Launcher, RatedTrack, Service, ServiceError, Status, TrackList, TrackQuery,
    DEFAULT_TRACK_LIMIT,
};

/// Work on the wreckordbox Library from a terminal.
///
/// One background Library service owns the Library; this command and the
/// window are both clients of it. A service is started when none is running
/// and stops by itself when nothing is using it.
///
/// A window that has only just opened is still reading the Library: a
/// command waits for it, asking again for up to 15 seconds, before it
/// fails with `library_loading`. Set `WRECKORDBOX_LOADING_WAIT_SECS` to wait
/// another number of seconds; 0 does not wait.
#[derive(Parser)]
#[command(name = "wreckordbox", version, propagate_version = true)]
struct Cli {
    /// Print results as JSON on standard output, and errors as JSON on
    /// standard error.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Report whether the Library service is running and which Library it
    /// has open, starting the service if it is not running.
    Status,
    /// Find tracks in the Library.
    Tracks {
        #[command(flatten)]
        run: ledger::RunOptions,
        #[command(subcommand)]
        command: TrackCommands,
    },
    /// Read and edit the My Tag categories and tags, and which tracks carry
    /// them.
    Mytags {
        #[command(flatten)]
        run: ledger::RunOptions,
        #[command(subcommand)]
        command: reading::MyTagCommands,
    },
    /// Read the playlist tree and what is in a playlist, and edit
    /// playlists.
    Playlists {
        #[command(flatten)]
        run: ledger::RunOptions,
        #[command(subcommand)]
        command: reading::PlaylistCommands,
    },
    /// Rebuild the Library from a Stick, linking each track to a file in
    /// a music folder.
    Library {
        #[command(flatten)]
        run: ledger::RunOptions,
        #[command(subcommand)]
        command: stick_rebuild::LibraryCommands,
    },
    /// Read play history: what was played on which occasion, in order.
    History {
        #[command(subcommand)]
        command: reading::HistoryCommands,
    },
    /// Say whether Library Protection is on, or turn it on or off.
    ///
    /// While it is on, every command that changes the Library is refused,
    /// here and in the window; reading is not affected. It is the window's
    /// Preferences switch, and is on until someone turns it off.
    ///
    /// It also counts as on while nothing has been recorded, as on a
    /// machine where the window has never run, or while what was recorded
    /// cannot be read. `wreckordbox protection off` turns it off.
    ///
    /// A turn is recorded in the Ledger with who made it (`--source`;
    /// `tool:wreckordbox` without one), so the DJ can see later who turned
    /// Library Protection off and when.
    Protection {
        #[command(flatten)]
        run: ledger::RunOptions,
        #[command(subcommand)]
        command: Option<protection::ProtectionCommands>,
    },
    /// Configure how AI assistants may interact with the Library.
    Assistants {
        #[command(flatten)]
        run: ledger::RunOptions,
        #[command(subcommand)]
        command: assistants::AssistantsCommands,
    },
    /// Say whether a Stick is protected, or unlock or lock it.
    ///
    /// Every Stick is protected until it is unlocked: nothing writes to it,
    /// here or in the window. An unlock ends when the Stick is ejected,
    /// removed or put back. A Gig stick unlocks only with its name typed.
    Stick {
        #[command(subcommand)]
        command: stick::StickCommands,
    },
    /// Separate a track into Stems, kept in the Sidecar beside the Library,
    /// and write them to a Spare stick as Native stems.
    Stems {
        #[command(subcommand)]
        command: stems::StemCommands,
    },
    /// Record and read Facts: what is known about a track, kept in the
    /// Sidecar with its source and confidence. Never changes the Library.
    Facts {
        #[command(subcommand)]
        command: facts::FactCommands,
    },
    /// Start and end Runs: pieces of work whose changes belong together.
    Runs {
        #[command(subcommand)]
        command: facts::RunCommands,
    },
    /// Ask, list and answer Decisions: recorded judgements between fixed
    /// candidates, kept in the Sidecar. Never changes the Library.
    Decisions {
        #[command(subcommand)]
        command: decisions::DecisionCommands,
    },
    /// Describe a track for a lookup, fetch candidates from named metadata
    /// sources (CLI only, ADR 0009), and check a candidate against it.
    Lookup {
        #[command(subcommand)]
        command: lookup::LookupCommands,
    },
    /// Mutants: a playlist's own edited version of a track, kept for one
    /// playlist entry and never written into the Library.
    Mutants {
        #[command(subcommand)]
        command: mutants::MutantCommands,
    },
    /// Check the Library against the Name style, and propose the certain
    /// fixes as Facts for Review. Never changes the Library.
    Names {
        #[command(subcommand)]
        command: names::NamesCommands,
    },
    /// The Intake and Problems queues: tracks with no Prep colour, tracks
    /// marked Problem, and what each still needs.
    Intake {
        #[command(flatten)]
        run: ledger::RunOptions,
        #[command(subcommand)]
        command: intake::IntakeCommands,
    },
    /// Measure Intensity: how hard a track hits and how that changes over
    /// its length, from its audio. Kept in the Sidecar; never changes the
    /// Library.
    Intensity {
        #[command(subcommand)]
        command: intensity::IntensityCommands,
    },
    /// Measure Sound profiles (how a track sounds, as an audio model hears
    /// it) and find the tracks that sound most alike. Kept in the Sidecar;
    /// never changes the Library.
    Sound {
        #[command(subcommand)]
        command: sound::SoundCommands,
    },
    /// Beat-grid measurements (read-only).
    Grid {
        #[command(subcommand)]
        command: grid::GridCommands,
    },
    /// Build and edit Sidecar drafts from Recipes, and convert between drafts and playlists.
    SetPlan {
        #[command(subcommand)]
        command: set_plan::SetPlanCommands,
    },
    /// Lyrics: the words of a track, read from its own tags, fetched from
    /// LRCLIB (CLI only, ADR 0009), or handed in with their source, kept in
    /// the Sidecar for agents to read and search. Never written to the Library
    /// or a Stick.
    Lyrics {
        #[command(subcommand)]
        command: lyrics::LyricsCommands,
    },
    /// Check the Tag schema, or write a first one from the Library's
    /// MyTags.
    #[allow(
        clippy::doc_markdown,
        reason = "this is the command's help, where MyTag is a word, not code"
    )]
    Schema {
        #[command(subcommand)]
        command: schema::SchemaCommands,
    },
    /// Project standing Facts into the Library: Energy into the star
    /// rating and Prep colour into the colour label, under the policy in
    /// `projection-policy.toml` beside the Tag schema. Each kind of change waits
    /// for the DJ or applies at or above a confidence; values the DJ set by
    /// hand are never overwritten. Applying is one Run, by
    /// `tool:projection` unless `--source` names another tool or agent.
    Project {
        #[command(flatten)]
        run: ledger::RunOptions,
        #[command(flatten)]
        args: project::ProjectArgs,
    },
    /// See Projection's barriers (writes the Ledger cannot account for),
    /// and clear one as the DJ.
    Projection {
        #[command(subcommand)]
        command: barriers::ProjectionCommands,
    },
    /// Review the Facts Projection held back for the DJ: list them, and
    /// accept or reject them as the DJ's decision.
    Review {
        #[command(subcommand)]
        command: review::ReviewCommands,
    },
    /// Make, restore and list backups of the Library and its Sidecar.
    Backup {
        #[command(subcommand)]
        command: backup::BackupCommands,
    },
    /// Inspect configured outside lookup sources, or print their environment
    /// variables when enabled in Preferences › Sources. Needs no Library.
    Sources {
        #[command(subcommand)]
        command: sources::SourcesCommands,
    },
    /// List a track's memory cues, hot cues and loops, and remove some of
    /// them.
    Cues {
        #[command(flatten)]
        run: ledger::RunOptions,
        #[command(subcommand)]
        command: cues::CueCommands,
    },
    /// Read the guides for an agent in pieces: the table of contents, one
    /// section, the paragraphs matching a search, or what changed since a
    /// version. Needs no service and no Library.
    Guide(guide::GuideArgs),
    /// Stop the Library service running by itself, if one is. The window's
    /// service stops only when the window closes.
    Stop,
    /// Run the Library service in the foreground until interrupted.
    ///
    /// Not needed in ordinary use: the other subcommands start a service on
    /// demand. Refuses to run when a service already owns the Library.
    Serve {
        /// Run as the background service a client started.
        #[arg(long, hide = true)]
        spawned: bool,
    },
}

#[derive(Subcommand)]
enum TrackCommands {
    /// Fill missing artwork from the audio files' embedded covers.
    Artwork {
        #[command(subcommand)]
        command: tracks::ArtworkCommands,
    },
    /// List tracks with their identifier, title, artist, BPM, key and
    /// rating, in the order the window lists the collection.
    List {
        /// Only tracks matching this text, as the window's search box
        /// would: every word must appear in the track's title, artist,
        /// album or other details, in any case.
        #[arg(long, value_name = "TEXT", default_value = "")]
        filter: String,
        /// The most rows to print. The JSON result's `total` says how many
        /// tracks matched.
        #[arg(long, value_name = "ROWS", default_value_t = DEFAULT_TRACK_LIMIT)]
        limit: usize,
        /// Only tracks missing any of these Intake needs, separated by commas:
        /// `energy`, `prep-colour`, `tags`, `hot-cues`, `grid`.
        #[arg(long, value_delimiter = ',', value_name = "NEEDS")]
        missing: Vec<String>,
        /// Only tracks with no Energy (star rating 0).
        #[arg(long)]
        unrated: bool,
        /// Only these fields, separated by commas (in both text and `--json`).
        #[arg(long, value_delimiter = ',', value_name = "FIELDS")]
        fields: Vec<String>,
    },
    /// Set a track's rating and report what it was and what it is now.
    ///
    /// The window and every other client of the Library service see the
    /// change at once. Nothing is changed when the track is not in the
    /// Library, while rekordbox is running, or while Library Protection is
    /// on (see `wreckordbox protection`).
    Rate {
        /// The track's identifier: the ID column of `tracks list`.
        #[arg(value_name = "ID")]
        id: String,
        /// Stars, 0 to 5. 0 clears the rating.
        #[arg(value_name = "STARS")]
        stars: u8,
    },
    /// Set the day tracks were added to the collection (the window's Date
    /// Added), for tracks an import stamped with the day it ran.
    ///
    /// All the dates are set or, when a track is not in the Library or a
    /// date is not one, none. One step of the window's Undo and one Run,
    /// which `runs unwind` takes back. Refused while Library Protection is
    /// on.
    DateAdded(date_added::DateAddedArgs),
    /// Show everything the Library holds about one track.
    Show(tracks::ShowArgs),
    /// Read every tag frame and an interpreted summary from one or more
    /// tracks' audio files (at most 50 per call). Never changes the Library,
    /// the Sidecar or the files.
    FileTags(file_tags::FileTagsArgs),
    /// Find tracks by any of their fields, by MyTag and by playlist, a page
    /// at a time. Every option given must hold.
    ///
    /// A number or a date is one value (`2021`) or an inclusive range
    /// (`2019..2021`, `2019..`, `..2021`). Rows are each track's full
    /// record with `--json`, as `tracks show` gives it. `tracks list` is
    /// the short form: the same search, six columns.
    #[allow(
        clippy::doc_markdown,
        reason = "this is the command's help, where MyTag is a word, not code"
    )]
    Query(Box<tracks::QueryArgs>),
    /// Remove tracks from the collection and every playlist, saying first
    /// which Mutants go with them. Nothing is removed without `--confirm`.
    /// The audio files stay where they are.
    Remove(playlist_edits::RemoveArgs),
    /// Add audio files to the Library where they stand (Import), and say
    /// for each file what happened: `imported` with the new track's ID,
    /// `already_in_library` with the track that holds that path (and a
    /// note when its file is missing), or `skipped` with why. Nothing is
    /// copied, moved or renamed.
    ///
    /// A path means the file the file system opens for it: one with `..`
    /// in it is resolved on disk, any other is kept as given, links and
    /// all. A path it opens nothing for (a file used as a folder, a file
    /// named with a trailing `/`, a link to nothing or to itself) is
    /// skipped with why. A file is already in the Library when a track
    /// holds that same path at the moment of the write; a path that is
    /// not Unicode is skipped (`not_representable`).
    ///
    /// A new track has what its file's tags say and is not analysed: no
    /// tempo, beat grid, waveform, analysed key or artwork until
    /// `tracks analyze` gives it them. It is waiting for Intake
    /// (`intake list`).
    ///
    /// A file whose title and artists are those of a track already in
    /// the Library under another path is still imported; the answer names
    /// that track as a likely other copy.
    ///
    /// Refused while Library Protection is on. `runs unwind` does not
    /// reverse an import: `tracks remove ID --confirm` takes a track back
    /// out, and its audio file stays. The Run's Ledger entry names each
    /// added track and its path; with `--run`, each counts toward that
    /// Run's backup. At most 200 files at a time, from folders of at most
    /// 20000 entries, 16 folders below the nearest folder named: past any
    /// of these the whole import is refused (`too_many_files`,
    /// `walk_limit`) and nothing is added.
    Import(track_import::ImportArgs),
    /// Analyse tracks as Track > Analyze Track in the window does: BPM,
    /// beat grid, key, length and waveforms, and the file's cover for a
    /// track with no artwork. Each track is answered `analysed` (with its
    /// BPM and key), `already_analysed`, `locked` or `failed` with why;
    /// one that fails does not stop the others.
    ///
    /// Name the tracks, or `--unanalyzed` for every track that has no
    /// analysis yet. It uses the window's Preferences > Analysis unless
    /// told otherwise here. Keys go in the Library only, never into the
    /// audio files' tags.
    ///
    /// Several seconds a track. Each is saved as it is done, so stopping
    /// the command keeps the ones it has told of.
    ///
    /// Refused while Library Protection is on. `runs unwind` does not
    /// reverse an analysis, so a track that has one is left alone without
    /// `--force`, and a locked one always is.
    #[command(visible_alias = "analyse")]
    Analyze(track_analyze::AnalyzeArgs),
    /// Change many tracks' MyTags and ratings at once, from a JSON file.
    ///
    /// The file holds `tracks`, each with an `id` and any of `rating` (0
    /// to 5), `add_tags` and `remove_tags`, and may hold `create_tags`,
    /// each a `category` and `name`, to make first. A tag is named by its
    /// identifier or as `Category/Name`:
    ///
    ///   {"create_tags": [{"category": "Genre", "name": "Dub"}],
    ///    "tracks": [{"id": "10001", "rating": 4,
    ///                "add_tags": ["Genre/Dub"], "remove_tags": ["700003"]}]}
    ///
    /// Everything is checked before anything is written: one change that
    /// cannot be made refuses the file (`invalid_changes`, with every
    /// problem) and changes nothing. A track already as asked is left
    /// alone. `--dry-run` says what each track would get.
    ///
    /// It is one Run, and `runs unwind` puts back every tag and rating; a
    /// MyTag it created stays. Refused while Library Protection is on.
    #[command(verbatim_doc_comment)]
    #[allow(
        clippy::doc_markdown,
        clippy::doc_link_with_quotes,
        reason = "this is the command's help: MyTag is a word, and the brackets are JSON"
    )]
    Apply(track_apply::ApplyArgs),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // A read that loses the service (the window restarting) is asked once
    // more; a command that may change something never is.
    let outcome = if retry::reads_only(&cli.command) {
        wreckordbox_service::retry::once(|| run(&cli))
    } else {
        run(&cli)
    };
    match outcome {
        Ok(code) => code,
        Err(error) => {
            let mut stderr = std::io::stderr();
            let _ = if cli.json {
                writeln!(stderr, "{}", json!({ "error": error }))
            } else {
                writeln!(stderr, "wreckordbox: {error}").and_then(|()| {
                    protection::hint(&error)
                        .or_else(|| stick::hint(&error))
                        .map_or(Ok(()), |hint| writeln!(stderr, "{hint}"))
                })
            };
            ExitCode::FAILURE
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one arm per subcommand; each arm hands off to its module"
)]
fn run(cli: &Cli) -> Result<ExitCode, ServiceError> {
    // The guide is a document: no service, no Library, no configuration.
    if let Commands::SetPlan {
        command: set_plan::SetPlanCommands::Guide,
    } = &cli.command
    {
        print(&set_plan_guide::render(cli.json));
        return Ok(ExitCode::SUCCESS);
    }
    if let Commands::Guide(args) = &cli.command {
        print(&guide::render(args, cli.json)?);
        return Ok(ExitCode::SUCCESS);
    }
    // Lookup sources live in the per-user configuration file: no service and
    // no Library needed.
    if let Commands::Sources { command } = &cli.command {
        let output = sources::run(command, cli.json)?;
        if !output.is_empty() {
            print(&output);
        }
        return Ok(ExitCode::SUCCESS);
    }
    let config = Config::from_env()?;
    // The Run a command that edits the Library was given, sent with it.
    if let Commands::Tracks { run, .. }
    | Commands::Mytags { run, .. }
    | Commands::Intake { run, .. }
    | Commands::Playlists { run, .. } = &cli.command
    {
        ledger::begin(run, cli.json);
    }
    if let Commands::Cues { run, command } = &cli.command {
        if command.edits() {
            ledger::begin(run, cli.json);
        }
    }
    // Turning Library Protection is recorded with its source; reading it
    // takes no Run.
    if let Commands::Protection {
        run,
        command: Some(_),
    } = &cli.command
    {
        ledger::begin(run, cli.json);
    }
    if let Commands::Assistants {
        run,
        command: assistants::AssistantsCommands::ProposeOnly { command: Some(_) },
    } = &cli.command
    {
        ledger::begin(run, cli.json);
    }
    // A dry run writes nothing, so it takes no Run.
    if let Commands::Library { run, command } = &cli.command {
        if !command.dry_run() {
            ledger::begin(run, cli.json);
        }
    }
    if let Commands::Project { run, args } = &cli.command {
        if !args.dry_run() {
            ledger::begin(run, cli.json);
        }
    }
    match &cli.command {
        Commands::Status => {
            print(&whereabouts::status(&mut connect(&config)?, cli.json)?);
        }
        Commands::Tracks {
            command:
                TrackCommands::List {
                    filter,
                    limit,
                    missing,
                    unrated,
                    fields,
                },
            ..
        } => {
            let query = TrackQuery {
                filter: filter.clone(),
                limit: Some(*limit),
                missing: missing.clone(),
                unrated: *unrated,
                full: !fields.is_empty(),
            };
            if fields.is_empty() {
                let list = connect(&config)?.tracks(&query)?;
                if cli.json {
                    print(&json!(list).to_string());
                } else {
                    print(&tracks_text(&list));
                }
            } else {
                track_fields::validate(fields)?;
                let list = connect(&config)?.tracks_full(&query)?;
                if cli.json {
                    let rows: Vec<_> = list
                        .tracks
                        .iter()
                        .map(|track| track_fields::project_json(track, fields))
                        .collect();
                    print(&json!({ "tracks": rows, "total": list.total }).to_string());
                } else {
                    print(&track_fields::list_table_text(
                        &list.tracks,
                        list.total,
                        fields,
                    ));
                }
            }
        }
        Commands::Tracks {
            command: TrackCommands::Rate { id, stars },
            ..
        } => {
            // Typed at the command line: a deliberate hand set (wbx-26).
            let rated = connect(&config)?.assert_rating(id, *stars)?;
            if cli.json {
                print(&json!(rated).to_string());
            } else {
                print(&rated_text(&rated));
            }
        }
        Commands::Mytags { command, .. } => {
            print(&reading::my_tags(
                &mut connect(&config)?,
                cli.json,
                command,
            )?);
        }
        Commands::Playlists { command, .. } => {
            print(&reading::playlists(
                &mut connect(&config)?,
                cli.json,
                command,
            )?);
        }
        Commands::Library { command, .. } => {
            let (text, complete) = stick_rebuild::run(&mut connect(&config)?, cli.json, command)?;
            print(&text);
            if !complete {
                return Ok(ExitCode::FAILURE);
            }
        }
        Commands::History { command } => {
            print(&reading::history(
                &mut connect(&config)?,
                cli.json,
                command,
            )?);
        }
        Commands::Tracks {
            command: TrackCommands::Artwork { command },
            ..
        } => print(&tracks::artwork(&mut connect(&config)?, command, cli.json)?),
        Commands::Tracks {
            command: TrackCommands::DateAdded(args),
            ..
        } => print(&date_added::run(&mut connect(&config)?, cli.json, args)?),
        Commands::Tracks {
            command: TrackCommands::Show(args),
            ..
        } => print(&tracks::show(&mut connect(&config)?, args, cli.json)?),
        Commands::Tracks {
            command: TrackCommands::FileTags(args),
            ..
        } => print(&file_tags::run(&mut connect(&config)?, args, cli.json)?),
        Commands::Tracks {
            command: TrackCommands::Query(args),
            ..
        } => print(&tracks::query(&mut connect(&config)?, args, cli.json)?),
        Commands::Tracks {
            command: TrackCommands::Remove(args),
            ..
        } => print(&edits::remove(&mut connect(&config)?, cli.json, args)?),
        Commands::Tracks {
            command: TrackCommands::Analyze(args),
            ..
        } => print(&track_analyze::run(&mut connect(&config)?, cli.json, args)?),
        Commands::Tracks {
            command: TrackCommands::Apply(args),
            ..
        } => print(&track_apply::run(&mut connect(&config)?, cli.json, args)?),
        Commands::Tracks {
            command: TrackCommands::Import(args),
            ..
        } => print(&track_import::run(&mut connect(&config)?, cli.json, args)?),
        Commands::Stick { command } if stick_load::uses_service(command) => {
            let (text, ok) = stick_load::run(&mut connect(&config)?, cli.json, command)?;
            print(&text);
            if !ok {
                return Ok(ExitCode::FAILURE);
            }
        }
        Commands::Stick { command } => {
            print(&stick::stick(&config.recovery_dir, cli.json, command)?);
        }
        Commands::Protection { command, .. } => {
            print(&protection::protection(
                &mut connect(&config)?,
                cli.json,
                command.as_ref(),
            )?);
        }
        Commands::Assistants { command, .. } => {
            print(&assistants::run(
                &mut connect(&config)?,
                cli.json,
                command,
            )?);
        }
        Commands::Stems { command } => {
            print(&stems::run(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Facts { command } => {
            print(&facts::facts(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Runs { command } => {
            if let facts::RunCommands::Unwind {
                how,
                dry_run: false,
                ..
            } = command
            {
                ledger::begin(how, cli.json);
            }
            print(&facts::runs(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Decisions { command } => {
            print(&decisions::run(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Lookup { command } => {
            print(&lookup::run(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Mutants { command } => {
            print(&mutants::run(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Intake { command, .. } => {
            print(&intake::run(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Names { command } => {
            print(&names::run(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Intensity { command } => {
            print(&intensity::run(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Sound { command } => {
            print(&sound::run(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Cues { command, .. } => {
            print(&cues::run(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Grid { command } => {
            print(&grid::run(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::SetPlan { command } => {
            let (text, ok) = set_plan::run(&mut connect(&config)?, cli.json, command)?;
            print(&text);
            if !ok {
                return Ok(ExitCode::FAILURE);
            }
        }
        Commands::Lyrics { command } => {
            print(&lyrics::run(&mut connect(&config)?, cli.json, command)?);
        }
        Commands::Schema { command } => {
            let (text, ok) = schema::run(&mut connect(&config)?, cli.json, command)?;
            print(&text);
            if !ok {
                return Ok(ExitCode::FAILURE);
            }
        }
        Commands::Project { args, .. } => {
            print(&project::run(&mut connect(&config)?, cli.json, args)?);
        }
        Commands::Projection { command } => print(&barriers::run(&config, cli.json, command)?),
        Commands::Review { command } => print(&review::run(&config, cli.json, command)?),
        Commands::Backup {
            command: backup::BackupCommands::Create,
        } => print(&backup::create(&mut connect(&config)?, cli.json)?),
        Commands::Backup { command } => print(&backup::run(&config, cli.json, command)?),
        Commands::Stop => stop(&config, cli.json)?,
        Commands::Serve { spawned: true } => {
            return Ok(if wreckordbox_service::serve_spawned(config) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            });
        }
        Commands::Serve { spawned: false } => {
            let service = Service::start(wreckordbox_service::locate_library()?, &config)?;
            let status = service.status()?;
            if cli.json {
                print(&json!(status).to_string());
            } else {
                print(&status_text(&status));
            }
            service.wait();
        }
        Commands::Sources { .. } | Commands::Guide(_) => {}
    }
    Ok(ExitCode::SUCCESS)
}

/// A client of the service for this machine's Library, started if need be
/// by running this same program as `wreckordbox serve`.
/// `wreckordbox stop`: asks the service to stop, then waits until it no
/// longer answers and has let go of the Library.
fn stop(config: &Config, as_json: bool) -> Result<(), ServiceError> {
    let library = wreckordbox_service::locate_library()?;
    let socket = config.socket_path(&library);
    Client::connect(&socket)?.stop()?;
    // Answered before it stops: wait until it no longer answers.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while Client::connect(&socket).is_ok() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // And until it has let go of the Library: it stops answering
    // before it does, and a restore right after would be refused.
    while !wreckordbox_service::library_released(&library.master_db)
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    print(if as_json {
        "{}"
    } else {
        "Stopped the Library service."
    });
    Ok(())
}

fn connect(config: &Config) -> Result<Client, ServiceError> {
    let library = wreckordbox_service::locate_library()?;
    let program = std::env::current_exe().map_err(|e| {
        ServiceError::new(
            wreckordbox_service::codes::SERVICE_FAILED,
            format!("could not find this program: {e}"),
        )
    })?;
    let launcher = Launcher {
        program,
        args: vec!["serve".into(), "--spawned".into()],
    };
    let mut client = Client::connect_or_start(config, &library, &launcher)?;
    // A window that has only just opened is still reading the Library:
    // wait for it, for a bounded time, instead of failing at once.
    client.wait_while_loading(wreckordbox_service::loading_wait_from_env());
    ledger::attribute(&mut client);
    Ok(client)
}

fn status_text(status: &Status) -> String {
    let tracks = status.library.tracks;
    format!(
        "Library service is running (pid {})\nLibrary: {} ({tracks} {})\nSocket:  {}",
        status.pid,
        status.library.path.display(),
        if tracks == 1 { "track" } else { "tracks" },
        status.socket.display(),
    )
}

/// The tracks as a table: one line each under a header, columns two spaces
/// apart and as wide as their longest cell.
fn tracks_text(list: &TrackList) -> String {
    if list.total == 0 {
        return "No tracks.".to_owned();
    }
    let mut rows = vec![["ID", "TITLE", "ARTIST", "BPM", "KEY", "RATING"].map(str::to_owned)];
    rows.extend(list.tracks.iter().map(|track| {
        [
            track.id.clone(),
            or_dash(&track.title),
            or_dash(&track.artist),
            track
                .bpm
                .map_or_else(|| "-".to_owned(), |bpm| format!("{bpm:.2}")),
            or_dash(&track.key),
            track.rating.to_string(),
        ]
    }));
    let widths: [usize; 6] = std::array::from_fn(|column| {
        rows.iter()
            .map(|row| row[column].chars().count())
            .max()
            .unwrap_or(0)
    });
    let lines: Vec<String> = rows
        .iter()
        .map(|row| {
            let line: Vec<String> = row
                .iter()
                .zip(widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect();
            line.join("  ").trim_end().to_owned()
        })
        .collect();
    let mut text = lines.join("\n");
    if list.tracks.len() < list.total {
        let _ = write!(
            text,
            "\nShowing {} of {} tracks; raise --limit to see more.",
            list.tracks.len(),
            list.total
        );
    }
    text
}

/// One line saying what a rating edit did.
fn rated_text(rated: &RatedTrack) -> String {
    let stars = |count: u8| {
        if count == 1 {
            "1 star".to_owned()
        } else {
            format!("{count} stars")
        }
    };
    if rated.rating == rated.previous_rating {
        return format!(
            "Track {} \"{}\" already has {}.",
            rated.id,
            rated.title,
            stars(rated.rating)
        );
    }
    format!(
        "Rated track {} \"{}\": {}, was {}.",
        rated.id,
        rated.title,
        stars(rated.rating),
        stars(rated.previous_rating)
    )
}

/// A cell with nothing in it would shift the ones after it when read back.
fn or_dash(text: &str) -> String {
    if text.is_empty() {
        "-".to_owned()
    } else {
        text.to_owned()
    }
}

fn print(text: &str) {
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{}", ledger::with_run(text));
    let _ = stdout.flush();
}
