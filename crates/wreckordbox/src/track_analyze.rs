//! `wreckordbox tracks analyze`: what the window's Analyze Track does, from
//! the command line, with an answer for each track.
//!
//! The service analyses a few tracks a call, so this asks a batch at a
//! time: progress is told as it goes, and stopping it (Ctrl-C) keeps every
//! track already done.

use std::fmt::Write as _;
use std::io::Write as _;

use clap::{ArgAction, Args};
use serde_json::json;
use wreckordbox_service::track_analyze::{
    outcomes, AnalysedTrack, Analyze, Answered, SettingsFrom, TRACKS_ANALYZE,
};
use wreckordbox_service::{Client, ServiceError};

use crate::ledger;

/// Tracks asked for in one call: a few seconds to half a minute each time.
const BATCH: usize = 8;

/// `tracks analyze`.
#[derive(Args, Debug, Clone)]
pub struct AnalyzeArgs {
    /// The tracks to analyse.
    #[arg(
        value_name = "TRACK_ID",
        required_unless_present = "unanalyzed",
        conflicts_with = "unanalyzed"
    )]
    ids: Vec<String>,
    /// Every track in the Library that is not analysed yet.
    #[arg(long, visible_alias = "unanalysed")]
    unanalyzed: bool,
    /// Say what would be analysed, decoding and writing nothing.
    #[arg(long)]
    dry_run: bool,
    /// Analyse tracks that are analysed already too. This replaces their
    /// beat grid, with any correction made to it, and nothing brings it
    /// back but a backup.
    #[arg(long)]
    force: bool,
    /// Look for a tempo in this range (40 to 300), instead of the window's
    /// own setting.
    #[arg(long, value_name = "MIN-MAX", value_parser = parse_range)]
    bpm_range: Option<(f64, f64)>,
    /// Find the key too (`true`), or keep the one each track has
    /// (`false`), instead of the window's own setting.
    #[arg(long, value_name = "true|false", action = ArgAction::Set)]
    key: Option<bool>,
    /// Add a memory cue on the first beat, unless one is there (`true`),
    /// or do not (`false`), instead of the window's own setting.
    #[arg(long, value_name = "true|false", action = ArgAction::Set)]
    first_beat_cue: Option<bool>,
}

fn parse_range(text: &str) -> Result<(f64, f64), String> {
    let bad = || format!("{text} is not a BPM range: give it as 70-180");
    let (min, max) = text.split_once('-').ok_or_else(bad)?;
    let number = |text: &str| text.trim().parse::<f64>().map_err(|_| bad());
    Ok((number(min)?, number(max)?))
}

impl AnalyzeArgs {
    fn request(&self) -> Analyze {
        Analyze {
            ids: self.ids.clone(),
            unanalysed: self.unanalyzed,
            dry_run: true,
            again: self.force,
            min_bpm: self.bpm_range.map(|(min, _)| min),
            max_bpm: self.bpm_range.map(|(_, max)| max),
            detect_key: self.key,
            first_beat_cue: self.first_beat_cue,
        }
    }
}

/// Runs `tracks analyze` and answers what to print.
pub fn run(client: &mut Client, as_json: bool, args: &AnalyzeArgs) -> Result<String, ServiceError> {
    let request = args.request();
    let mut answered: Answered = client.call(TRACKS_ANALYZE, json!(request))?;
    if !args.dry_run {
        analyse(client, as_json, &request, &mut answered)?;
    }
    if as_json {
        return Ok(json!(answered).to_string());
    }
    Ok(text(&answered))
}

/// Analyses what the dry run in `answered` says is to do, a batch at a
/// time, and puts the results in its place.
fn analyse(
    client: &mut Client,
    as_json: bool,
    request: &Analyze,
    answered: &mut Answered,
) -> Result<(), ServiceError> {
    let todo: Vec<usize> = answered
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| track.outcome == outcomes::WOULD_ANALYSE)
        .map(|(at, _)| at)
        .collect();
    answered.dry_run = false;
    // One Run for the whole command, however many calls it takes.
    let own_run = if todo.len() > BATCH {
        ledger::one_run(client, &format!("Analyze {} tracks", todo.len()))?
    } else {
        None
    };
    let mut done = 0;
    let mut stopped: Option<ServiceError> = None;
    for batch in todo.chunks(BATCH) {
        let call = Analyze {
            ids: batch
                .iter()
                .map(|at| answered.tracks[*at].id.clone())
                .collect(),
            unanalysed: false,
            dry_run: false,
            ..request.clone()
        };
        let part: Answered = match client.call(TRACKS_ANALYZE, json!(call)) {
            Ok(part) => part,
            Err(error) => {
                stopped = Some(error);
                break;
            }
        };
        for (at, track) in batch.iter().zip(part.tracks) {
            done += 1;
            if !as_json {
                let _ = writeln!(
                    std::io::stderr(),
                    "[{done}/{}] {}",
                    todo.len(),
                    line(&track)
                );
            }
            answered.tracks[*at] = track;
        }
        answered.generation = part.generation.or(answered.generation);
        answered.take_back = part.take_back.or(answered.take_back.take());
        answered.large_run = part.large_run.or(answered.large_run.take());
    }
    if let Some(run) = own_run {
        let outcome = stopped
            .as_ref()
            .map(|error| format!("stopped after {done} of {}: {}", todo.len(), error.message));
        if let Err(error) = ledger::end_run(client, run, outcome) {
            let _ = writeln!(std::io::stderr(), "Run {run} could not be ended: {error}");
        }
    }
    if let Some(error) = stopped {
        // Nothing was analysed: the refusal is the answer.
        if done == 0 {
            return Err(error);
        }
        // Some were, and that is not to be hidden: the rest say why not.
        for at in &todo[done..] {
            let track = &mut answered.tracks[*at];
            outcomes::FAILED.clone_into(&mut track.outcome);
            track.code = Some(error.code.clone());
            track.reason = Some(error.message.clone());
        }
    }
    answered.count();
    Ok(())
}

fn text(answered: &Answered) -> String {
    let total = answered.tracks.len();
    let mut out = if total == 0 {
        "No track is waiting for an analysis".to_owned()
    } else if answered.dry_run {
        format!(
            "Dry run: nothing was analysed. Would analyse {} of {total}",
            answered.would_analyse
        )
    } else {
        format!("Analysed {} of {total}", answered.analysed)
    };
    for (count, what) in [
        (answered.already_analysed, "already analysed"),
        (answered.locked, "locked"),
        (answered.failed, "failed"),
    ] {
        if count > 0 {
            let _ = write!(out, ", {count} {what}");
        }
    }
    out.push('.');
    for track in &answered.tracks {
        let _ = write!(out, "\n  {}", line(track));
    }
    if answered.already_analysed > 0 {
        out.push_str("\nA track analysed already is left alone; `--force` replaces its beat grid.");
    }
    if total > 0 {
        let settings = &answered.settings;
        let _ = write!(
            out,
            "\nSettings: {} to {} BPM, key {}, first-beat memory cue {} ({}).",
            settings.min_bpm,
            settings.max_bpm,
            if settings.detect_key { "on" } else { "off" },
            if settings.first_beat_cue { "on" } else { "off" },
            match answered.settings_from {
                SettingsFrom::Window => "from the window's Preferences",
                SettingsFrom::Defaults => "the defaults: the window has stored none here",
            }
        );
    }
    if let Some(take_back) = &answered.take_back {
        let _ = write!(out, "\n{take_back}");
    }
    out
}

fn line(track: &AnalysedTrack) -> String {
    let named = if track.artist.is_empty() {
        format!("{} \"{}\"", track.id, track.title)
    } else {
        format!("{} \"{}\" by {}", track.id, track.title, track.artist)
    };
    match track.outcome.as_str() {
        outcomes::ANALYSED => {
            let mut out = format!(
                "analysed {named}: {}, {}",
                track
                    .bpm
                    .map_or_else(|| "no tempo".to_owned(), |bpm| format!("{bpm:.2} BPM")),
                track.key.as_deref().unwrap_or("no key")
            );
            if track.first_beat_cue_ms.is_some() {
                out.push_str(", first-beat cue added");
            }
            if track.artwork_filled {
                out.push_str(", artwork added");
            }
            for warning in &track.warnings {
                let _ = write!(out, "\n    warning: {warning}");
            }
            out
        }
        outcomes::WOULD_ANALYSE => format!("would analyse {named}"),
        outcomes::ALREADY_ANALYSED => format!("already analysed {named}"),
        outcomes::LOCKED => format!("locked {named}"),
        _ => format!(
            "failed ({}) {named}: {}",
            track.code.as_deref().unwrap_or_default(),
            track.reason.as_deref().unwrap_or_default()
        ),
    }
}
