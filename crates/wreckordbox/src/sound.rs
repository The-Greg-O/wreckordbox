//! `sound measure`, `sound show`, `sound list` and `sound similar`: how a
//! track sounds, measured from its audio and kept in the Sidecar as its
//! Sound profile, and the tracks that sound most like it.

use std::fmt::Write as _;
use std::io::Write as _;

use clap::{Args, Subcommand};
use serde_json::json;
use wreckordbox_service::sound::{
    commands, ListArgs, Show, Similar, SimilarTracks, SoundList, State, TrackSound, Why,
};
use wreckordbox_service::{Client, ServiceError};
use wreckordbox_sound_model::measuring::{self, Measured, Status, TrackOutcome, Wanted};

#[derive(Subcommand)]
pub enum SoundCommands {
    /// Measure the Sound profile of tracks and keep each as a Measurement
    /// in the Sidecar. With no track named: every track that has no
    /// current one.
    ///
    /// A Sound profile is a vector for each ten seconds of the track and
    /// their mean, made by an audio model (LAION-CLAP's music-and-speech
    /// audio encoder, method version 1). `sound similar` compares them.
    ///
    /// The model runs in this command, not in the Library service. Its
    /// file (about 280 MB) is not part of wreckordbox: the first time, it
    /// is fetched from the address configured in
    /// `WRECKORDBOX_SOUND_MODEL_URL` into wreckordbox's data folder and
    /// its SHA-256 is checked; `WRECKORDBOX_SOUND_MODEL` names a copy to
    /// use instead. What is fetched, its size and where from are said on
    /// standard error.
    ///
    /// A track already measured from the audio it has now, by this model
    /// and method version, is not measured again; if its audio file has
    /// changed, the old Measurement is marked stale and it is measured
    /// afresh. Everything one command measures is one Run. Each track is
    /// recorded as soon as it is done, so interrupting keeps the tracks
    /// finished and running it again carries on. The Library is not
    /// changed. Progress is printed to standard error.
    Measure(MeasureArgs),
    /// Show the Sound profile the Sidecar holds for one track: which
    /// model made it, how many windows it has, whether it is current.
    Show {
        /// The track's identifier: the ID column of `tracks list`.
        #[arg(value_name = "TRACK_ID")]
        id: String,
        /// With `--json`: include the vectors (the profile as stored,
        /// 32-bit floats in base64; about 80 KB for a track of four and a
        /// half minutes).
        #[arg(long)]
        vectors: bool,
        /// How long to wait, in milliseconds, for the profile to be
        /// compared with the audio file when that takes a read of it.
        /// Past it the answer says `audio: unchecked`. Default: 30 seconds.
        #[arg(long, value_name = "MILLISECONDS")]
        wait_ms: Option<u64>,
    },
    /// List which tracks have a Sound profile, which have one of audio
    /// their file no longer holds (stale), and which have none, without
    /// reading any audio.
    List {
        /// Only these track IDs (repeat or pass several).
        #[arg(long = "track", value_name = "ID", num_args = 1..)]
        tracks: Vec<String>,
        /// Only tracks that are not measured: stale, waiting or unmeasured.
        #[arg(long)]
        missing: bool,
    },
    /// Rank the other tracks of the Library by how much they sound like
    /// one track, most alike first.
    ///
    /// Beside each result: the similarity (the cosine between the two
    /// Sound profiles; 1 is the same sound), its BPM and how far that is
    /// from the track's in percent, its key and whether that is
    /// compatible, its Energy and its Intensity. By default nothing is
    /// left out: the tracks are ranked and the distances shown. The
    /// filters leave tracks out.
    Similar(SimilarArgs),
}

#[derive(Args)]
pub struct MeasureArgs {
    /// Tracks by identifier: the ID column of `tracks list`. None: every
    /// track without a current Sound profile.
    #[arg(value_name = "TRACK_ID")]
    ids: Vec<String>,
    /// Measure again even where a current Measurement exists.
    #[arg(long)]
    force: bool,
    /// Who asked for the measuring: `dj`, `agent:NAME` or `tool:NAME`. It
    /// is the source of the Run the measuring is recorded in; the
    /// Measurements are the measuring tool's whoever asked. Left out, the
    /// Run is the tool's own.
    #[arg(long, value_name = "SOURCE", value_parser = crate::facts::parse_source)]
    source: Option<wreckordbox_service::facts::SourceArg>,
}

#[derive(Args)]
pub struct SimilarArgs {
    /// The track's identifier: the ID column of `tracks list`.
    #[arg(
        value_name = "TRACK_ID",
        required_unless_present = "window",
        conflicts_with = "window"
    )]
    id: Option<String>,
    /// Compare one window of a track instead of the whole of it: the ten
    /// seconds holding this time, as `TRACK_ID@m:ss` (or `TRACK_ID@SECONDS`).
    /// Every other track is ranked by its window most like it, and where
    /// that window starts is shown.
    #[arg(long, value_name = "TRACK_ID@M:SS", value_parser = parse_window)]
    window: Option<(String, f64)>,
    /// How many results to show.
    #[arg(long, value_name = "N", default_value_t = wreckordbox_service::sound::DEFAULT_SIMILAR_LIMIT)]
    limit: usize,
    /// Only tracks whose BPM is within this many percent of the track's.
    #[arg(long, value_name = "PERCENT")]
    bpm_within: Option<f64>,
    /// Only tracks in a compatible key: the same place on the Camelot
    /// wheel, one step either way, or the relative major or minor.
    #[arg(long)]
    key_compatible: bool,
    /// Leave out tracks that share an artist with the track.
    #[arg(long)]
    exclude_artist: bool,
}

/// `TRACK_ID@m:ss`, `TRACK_ID@h:mm:ss` or `TRACK_ID@SECONDS`.
fn parse_window(text: &str) -> Result<(String, f64), String> {
    let wrong = || format!("`{text}` is not TRACK_ID@m:ss, such as 1234@1:30");
    let (id, time) = text.rsplit_once('@').ok_or_else(wrong)?;
    if id.is_empty() {
        return Err(wrong());
    }
    let mut seconds = 0.0_f64;
    for part in time.split(':') {
        let value: f64 = part.parse().map_err(|_| wrong())?;
        if !value.is_finite() || value < 0.0 {
            return Err(wrong());
        }
        seconds = seconds * 60.0 + value;
    }
    Ok((id.to_owned(), seconds))
}

/// Runs one Sound command and answers what to print.
pub fn run(
    client: &mut Client,
    as_json: bool,
    command: &SoundCommands,
) -> Result<String, ServiceError> {
    match command {
        SoundCommands::Measure(args) => {
            let mut say = |line: &str| {
                let _ = writeln!(std::io::stderr(), "{line}");
            };
            let mut embedder = measuring::embedder(&mut say)?;
            let wanted = Wanted {
                ids: args.ids.clone(),
                force: args.force,
                source: args.source.clone(),
            };
            let measured = measuring::measure(client, &mut embedder, &wanted, &mut |progress| {
                let outcome = progress.outcome;
                // With no track named every track is looked at: only those
                // measured (or failed) get a line.
                if as_json || (wanted.ids.is_empty() && outcome.status == Status::Current) {
                    return;
                }
                let _ = writeln!(
                    std::io::stderr(),
                    "[{}/{}] {}: {} \"{}\"",
                    progress.done,
                    progress.total,
                    outcome.status.name(),
                    outcome.track.id,
                    outcome.track.title
                );
            })?;
            Ok(if as_json {
                json!(measured).to_string()
            } else {
                measured_text(&measured, wanted.ids.is_empty())
            })
        }
        SoundCommands::Show {
            id,
            vectors,
            wait_ms,
        } => {
            let shown: TrackSound = client.call(
                commands::SOUND_SHOW,
                json!(Show {
                    id: id.clone(),
                    vectors: *vectors,
                    wait_ms: *wait_ms,
                }),
            )?;
            Ok(if as_json {
                json!(shown).to_string()
            } else {
                shown_text(&shown)
            })
        }
        SoundCommands::List { tracks, missing } => {
            let mut list: SoundList = client.call(
                commands::SOUND_LIST,
                json!(ListArgs {
                    tracks: tracks.clone()
                }),
            )?;
            if *missing {
                list.tracks.retain(|track| track.state != State::Measured);
            }
            Ok(if as_json {
                json!(list).to_string()
            } else {
                list_text(&list)
            })
        }
        SoundCommands::Similar(args) => {
            let (id, window_seconds) = match (&args.id, &args.window) {
                (_, Some((id, seconds))) => (id.clone(), Some(*seconds)),
                (Some(id), None) => (id.clone(), None),
                (None, None) => (String::new(), None),
            };
            let found: SimilarTracks = client.call(
                commands::SOUND_SIMILAR,
                json!(Similar {
                    id,
                    limit: Some(args.limit),
                    bpm_within: args.bpm_within,
                    key_compatible: args.key_compatible,
                    exclude_artist: args.exclude_artist,
                    window_seconds,
                }),
            )?;
            Ok(if as_json {
                json!(found).to_string()
            } else {
                similar_text(&found)
            })
        }
    }
}

fn tracks(count: usize) -> String {
    format!("{count} {}", if count == 1 { "track" } else { "tracks" })
}

fn why_text(why: Why) -> &'static str {
    match why {
        Why::Unmeasured => "never measured",
        Why::AudioChanged => "its audio had changed",
        Why::MethodVersion => "its profile was of another method version",
        Why::Model => "its profile was by another model",
        Why::Forced => "measured again as asked",
    }
}

fn outcome_line(outcome: &TrackOutcome) -> String {
    let track = &outcome.track;
    let mut line = format!(
        "{:<8}  {:<8}  \"{}\"",
        track.id,
        outcome.status.name(),
        track.title
    );
    match (outcome.status, &outcome.error) {
        (Status::Failed, Some(error)) => {
            let _ = write!(line, ": {}", error.message);
        }
        (Status::Measured, _) => {
            if let (Some(windows), Some(why)) = (outcome.windows, outcome.why) {
                let _ = write!(line, ": {windows} windows ({})", why_text(why));
            }
        }
        _ => {}
    }
    line
}

fn measured_text(measured: &Measured, every_track: bool) -> String {
    if measured.total == 0 {
        return "No tracks to measure.".to_owned();
    }
    if measured.measured == 0 && measured.failed == 0 {
        return format!(
            "{} already {} a current Sound profile; nothing was measured.",
            if measured.total == 1 {
                "The track".to_owned()
            } else {
                format!("All {} tracks", measured.total)
            },
            if measured.total == 1 { "has" } else { "have" }
        );
    }
    let mut text = format!(
        "Measured the Sound profile of {}",
        tracks(measured.measured)
    );
    if measured.current > 0 {
        let _ = write!(text, ", {} already current", measured.current);
    }
    if measured.failed > 0 {
        let _ = write!(text, ", {} failed", measured.failed);
    }
    let _ = write!(text, ", of {}.", measured.total);
    for outcome in &measured.tracks {
        // With no track named, the tracks left as they are are not listed.
        if every_track && outcome.status == Status::Current {
            continue;
        }
        let _ = write!(text, "\n{}", outcome_line(outcome));
    }
    if measured
        .tracks
        .iter()
        .any(|track| !track.marked_stale.is_empty())
    {
        text.push_str("\nWhere a track's audio had changed, its earlier Measurements were marked stale and kept.");
    }
    let _ = write!(
        text,
        "\nModel {} (method version {})",
        measured.model, measured.method_version
    );
    if let Some(run) = measured.run {
        let _ = write!(text, "\nRun {run}");
    }
    text
}

fn shown_text(shown: &TrackSound) -> String {
    let track = &shown.track;
    let mut text = match &shown.sound_profile {
        None => format!(
            "Track {} \"{}\" has no current Sound profile. `wreckordbox sound measure {}` makes one.",
            track.id, track.title, track.id
        ),
        Some(entry) => {
            let mut text = format!("Sound profile of track {} \"{}\"", track.id, track.title);
            let _ = write!(
                text,
                "\nModel      {} (method version {})",
                entry.model.as_deref().unwrap_or("unknown"),
                entry.method_version.map_or_else(|| "unknown".to_owned(), |version| version.to_string())
            );
            if let (Some(windows), Some(window_seconds), Some(seconds)) =
                (entry.windows, entry.window_seconds, entry.seconds)
            {
                let _ = write!(
                    text,
                    "\nWindows    {windows} of {window_seconds:.0} seconds, over {seconds:.0} seconds of audio"
                );
            }
            if let Some(dimensions) = entry.dimensions {
                let _ = write!(text, "\nVectors    {dimensions} numbers each (`--json --vectors` prints them)");
            }
            let _ = write!(text, "\nFact       {} (Run {})", entry.fact_id, entry.run.0);
            text
        }
    };
    if shown.needs_remeasure {
        let _ = write!(
            text,
            "\nWaiting to be measured again: this profile is of another method version than version {}'s, and the two are never compared. `wreckordbox sound measure {}` measures it again.",
            shown.method_version, track.id
        );
    }
    if let Some(note) = &shown.audio_note {
        let _ = write!(text, "\nAudio      unchecked: {note}");
    }
    if !shown.previous.is_empty() {
        let stale = shown.previous.iter().filter(|entry| entry.stale).count();
        let _ = write!(
            text,
            "\nEarlier    {} kept ({} stale: of audio the file no longer holds)",
            shown.previous.len(),
            stale
        );
    }
    text
}

fn list_text(list: &SoundList) -> String {
    let mut text = format!("{} of {} measured", list.measured, tracks(list.total));
    for (count, word) in [
        (list.stale, "stale"),
        (list.waiting, "waiting to be measured again"),
        (list.unmeasured, "unmeasured"),
    ] {
        if count > 0 {
            let _ = write!(text, ", {count} {word}");
        }
    }
    text.push('.');
    if list.measured < list.total {
        text.push_str(" `wreckordbox sound measure` measures the rest.");
    }
    if list.tracks.is_empty() {
        return text;
    }
    let _ = write!(
        text,
        "\n{:<8}  {:<10}  {:>7}  TITLE",
        "ID", "STATE", "WINDOWS"
    );
    for track in &list.tracks {
        let state = match track.state {
            State::Measured => "measured",
            State::Waiting => "waiting",
            State::Stale => "stale",
            State::Unmeasured => "unmeasured",
        };
        let _ = write!(
            text,
            "\n{:<8}  {:<10}  {:>7}  \"{}\"{}",
            track.id,
            state,
            track
                .windows
                .map_or_else(|| "-".to_owned(), |windows| windows.to_string()),
            track.title,
            if track.artist.is_empty() {
                String::new()
            } else {
                format!(" by {}", track.artist)
            }
        );
    }
    text
}

fn time_text(seconds: f64) -> String {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a time into a track, never negative"
    )]
    let whole = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

fn similar_text(found: &SimilarTracks) -> String {
    let seed = &found.track;
    let dash = || "-".to_owned();
    let mut text = format!("Tracks that sound most like {} \"{}\"", seed.id, seed.title);
    if !seed.artist.is_empty() {
        let _ = write!(text, " by {}", seed.artist);
    }
    if let Some(start) = found.window_start_seconds {
        let _ = write!(text, ", in the ten seconds from {}", time_text(start));
    }
    let _ = write!(
        text,
        "\n({} BPM, key {}, Energy {}, Intensity {})",
        seed.bpm.map_or_else(dash, |bpm| format!("{bpm:.2}")),
        if seed.key.is_empty() { "-" } else { &seed.key },
        seed.energy.map_or_else(dash, |energy| energy.to_string()),
        seed.intensity
            .map_or_else(dash, |intensity| format!("{intensity:.2}")),
    );
    if found.results.is_empty() {
        text.push_str("\nNo tracks to show.");
    } else {
        let windowed = found.window_start_seconds.is_some();
        let _ = write!(
            text,
            "\n{:<6}  {}{:>7}  {:>6}  {:<4}  {:<5}  {:<6}  {:<9}  {:<8}  TITLE",
            "ALIKE",
            if windowed { "AT     " } else { "" },
            "BPM",
            "+/-%",
            "KEY",
            "FITS",
            "ENERGY",
            "INTENSITY",
            "ID"
        );
        for result in &found.results {
            let track = &result.track;
            let _ = write!(
                text,
                "\n{:<6.4}  {}{:>7}  {:>6}  {:<4}  {:<5}  {:<6}  {:<9}  {:<8}  \"{}\"{}",
                result.similarity,
                match (windowed, result.window_start_seconds) {
                    (true, Some(start)) => format!("{:<7}", time_text(start)),
                    (true, None) => format!("{:<7}", "-"),
                    (false, _) => String::new(),
                },
                track.bpm.map_or_else(dash, |bpm| format!("{bpm:.2}")),
                result
                    .bpm_difference_percent
                    .map_or_else(dash, |percent| format!("{percent:+.1}")),
                if track.key.is_empty() {
                    "-"
                } else {
                    &track.key
                },
                match result.key_compatible {
                    Some(true) => "yes",
                    Some(false) => "no",
                    None => "-",
                },
                track.energy.map_or_else(dash, |energy| energy.to_string()),
                track
                    .intensity
                    .map_or_else(dash, |intensity| format!("{intensity:.2}")),
                track.id,
                track.title,
                if track.artist.is_empty() {
                    String::new()
                } else {
                    format!(" by {}", track.artist)
                }
            );
        }
    }
    let _ = write!(text, "\nCompared with {}", tracks(found.compared));
    if found.filtered_out > 0 {
        let _ = write!(text, "; the filters left out {}", found.filtered_out);
    }
    if found.not_comparable > 0 {
        let _ = write!(
            text,
            "; {} measured by another model or method version, never compared",
            found.not_comparable
        );
    }
    if found.unmeasured > 0 {
        let _ = write!(
            text,
            "; {} with no current Sound profile (`wreckordbox sound measure`)",
            tracks(found.unmeasured)
        );
    }
    text.push('.');
    text
}
