//! `wreckordbox cues`: list a track's memory cues, hot cues and loops, and
//! remove some of them (`wreckordbox_service::cues`). Removing is a Library
//! edit through the single edit path: one Undo step, one Run, refused while
//! Library Protection is on.

use std::fmt::Write as _;

use clap::Subcommand;
use serde_json::json;
use wreckordbox_service::cues::{Cue, CueList, RemoveCues, Removed, TrackArg, LIST, REMOVE};
use wreckordbox_service::{Client, ServiceError};

#[derive(Subcommand, Debug, Clone)]
pub enum CueCommands {
    /// List a track's cues: memory cues, then hot cues by pad, each with
    /// the identifier `cues remove` takes, its position, and where a loop
    /// ends. Writes nothing.
    List {
        /// The track's identifier: the ID column of `tracks list`.
        #[arg(value_name = "TRACK_ID")]
        track: String,
    },
    /// Remove cues from a track, by the identifiers `cues list` prints: all
    /// of them, or none when one is not that track's cue. A Library edit:
    /// one step of the window's Undo, recorded in a Run, refused while
    /// Library Protection is on. Hot cue pads are not renumbered.
    Remove {
        /// The track's identifier.
        #[arg(value_name = "TRACK_ID")]
        track: String,
        /// The cues to remove: the CUE column of `cues list`.
        #[arg(value_name = "CUE", required = true)]
        cues: Vec<String>,
    },
}

impl CueCommands {
    /// Whether the command changes the Library, and so takes a Run.
    pub fn edits(&self) -> bool {
        matches!(self, Self::Remove { .. })
    }
}

fn line(out: &mut String, cue: &Cue) {
    let what = match &cue.slot {
        Some(slot) => format!("hot {slot}"),
        None if cue.active_loop => "memory (active loop)".to_owned(),
        None => "memory".to_owned(),
    };
    let _ = write!(out, "\n  {:<10}  {:<20}  {}", cue.id, what, cue.time);
    if let Some(out_ms) = cue.loop_out_ms {
        let _ = write!(
            out,
            "  loop of {:.2} s",
            f64::from(out_ms.saturating_sub(cue.position_ms)) / 1000.0
        );
    }
}

pub fn run(
    client: &mut Client,
    as_json: bool,
    command: &CueCommands,
) -> Result<String, ServiceError> {
    match command {
        CueCommands::List { track } => {
            let list: CueList = client.call(
                LIST,
                json!(TrackArg {
                    track: track.clone()
                }),
            )?;
            if as_json {
                return Ok(json!(list).to_string());
            }
            if list.cues.is_empty() {
                return Ok(format!(
                    "Track {} {:?} has no cues.",
                    list.track, list.title
                ));
            }
            let mut out = format!(
                "Track {} {:?}: {} cue(s)\n  {:<10}  {:<20}  TIME",
                list.track,
                list.title,
                list.cues.len(),
                "CUE",
                "KIND"
            );
            for cue in &list.cues {
                line(&mut out, cue);
            }
            Ok(out)
        }
        CueCommands::Remove { track, cues } => {
            let removed: Removed = client.call(
                REMOVE,
                json!(RemoveCues {
                    track: track.clone(),
                    cues: cues.clone(),
                }),
            )?;
            if as_json {
                return Ok(json!(removed).to_string());
            }
            let mut out = format!(
                "Removed {} cue(s) from track {} {:?}; {} left.",
                removed.removed.len(),
                removed.track,
                removed.title,
                removed.remaining.len()
            );
            for cue in &removed.removed {
                line(&mut out, cue);
            }
            Ok(out)
        }
    }
}
