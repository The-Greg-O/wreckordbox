//! `wreckordbox grid`: read-only beat-grid measurements.

use std::fmt::Write as _;

use clap::Subcommand;
use serde_json::json;
use wreckordbox_service::first_beat::{
    commands, MeasureArgs, MeasuredFirstBeats, Status, TrackFirstBeat,
};
use wreckordbox_service::{Client, ServiceError};

#[derive(Subcommand)]
pub enum GridCommands {
    /// Measure where each track's first bar really starts against its existing
    /// beat grid. Read-only: writes nothing to the Library or Sidecar.
    FirstBeat {
        /// One or more track identifiers (`tracks list` IDs).
        #[arg(value_name = "TRACK_ID", required = true)]
        tracks: Vec<String>,
    },
}

pub fn run(
    client: &mut Client,
    as_json: bool,
    command: &GridCommands,
) -> Result<String, ServiceError> {
    match command {
        GridCommands::FirstBeat { tracks } => {
            let measured: MeasuredFirstBeats = client.call(
                commands::FIRST_BEAT,
                json!(MeasureArgs {
                    ids: tracks.clone(),
                }),
            )?;
            if as_json {
                return Ok(json!(measured).to_string());
            }
            Ok(format_text(&measured))
        }
    }
}

fn format_time(ms: u32) -> String {
    let mins = ms / 60_000;
    let secs = f64::from(ms % 60_000) / 1000.0;
    format!("{mins}:{secs:05.2}")
}

fn format_track(out: &mut String, track: &TrackFirstBeat) {
    let _ = write!(out, "{} {:?}", track.track_id, track.title);
    if !track.artist.is_empty() {
        let _ = write!(out, " ({})", track.artist);
    }
    let _ = writeln!(out);
    if let Some(error) = &track.error {
        let _ = writeln!(out, "  error: {} ({})", error.message, error.code);
        return;
    }
    let Some(m) = &track.measurement else {
        let _ = writeln!(out, "  no measurement");
        return;
    };
    match (m.time_ms, m.grid_bar, m.grid_beat, m.shift_beats) {
        (Some(ms), Some(bar), Some(beat), Some(shift)) => {
            let _ = writeln!(
                out,
                "  first kick: beat {beat} of bar {bar} at {} (shift {shift} {}, confidence {:.2})",
                format_time(ms),
                if shift == 1 { "beat" } else { "beats" },
                m.confidence
            );
        }
        _ => {
            let _ = writeln!(
                out,
                "  first kick: none found (confidence {:.2})",
                m.confidence
            );
        }
    }
    if !m.flags.is_empty() {
        let names: Vec<&str> = m.flags.iter().map(|f| f.as_str()).collect();
        let _ = writeln!(out, "  flags: {}", names.join(", "));
    }
    match track.status {
        Status::Propose => {
            if let Some(p) = &track.proposal {
                let _ = writeln!(
                    out,
                    "  would propose: bar 1 at {} (shift {} {})",
                    format_time(p.time_ms),
                    p.shift_beats,
                    if p.shift_beats == 1 { "beat" } else { "beats" }
                );
            }
        }
        Status::Aligned => {
            let _ = writeln!(out, "  would propose: nothing (already beat 1)");
        }
        Status::Uncertain => {
            let _ = writeln!(out, "  would propose: hold back for DJ (uncertain)");
        }
        Status::Error => {}
    }
}

fn format_text(measured: &MeasuredFirstBeats) -> String {
    let mut out = String::new();
    for track in &measured.tracks {
        format_track(&mut out, track);
    }
    out
}
