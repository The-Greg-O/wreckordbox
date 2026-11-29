//! `wreckordbox grid`: read-only beat-grid measurements.

use std::fmt::Write as _;

use clap::Subcommand;
use serde_json::json;
use wreckordbox_service::first_beat::{
    commands, CandidateAgreement, ChosenCandidate, MeasureArgs, MeasuredFirstBeats, Status,
    TrackFirstBeat,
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
    if let Some(fk) = &m.first_kick {
        let _ = writeln!(
            out,
            "  first kick: beat {} of bar {} at {} (shift {} {})",
            fk.grid_beat,
            fk.grid_bar,
            format_time(fk.time_ms),
            fk.shift_beats,
            if fk.shift_beats == 1 { "beat" } else { "beats" },
        );
    } else {
        let _ = writeln!(out, "  first kick: none found");
    }
    if let Some(pa) = &m.phrase_anchored {
        let _ = writeln!(
            out,
            "  phrase-anchored: beat {} of bar {} at {} (shift {} {}, {}-beat phrases, {} of {} {} agree)",
            pa.grid_beat,
            pa.grid_bar,
            format_time(pa.time_ms),
            pa.shift_beats,
            if pa.shift_beats == 1 { "beat" } else { "beats" },
            pa.phrase_beats,
            pa.agreeing_landmarks,
            pa.total_landmarks,
            if pa.total_landmarks == 1 { "landmark" } else { "landmarks" },
        );
    } else {
        let _ = writeln!(
            out,
            "  phrase-anchored: none (no structural landmarks found)"
        );
    }
    let agreement_text = match m.agreement {
        CandidateAgreement::Agree => "agree",
        CandidateAgreement::Disagree => match m.chosen {
            ChosenCandidate::PhraseAnchored => "disagree (preferring phrase-anchored)",
            _ => "disagree (weak phrase evidence)",
        },
        CandidateAgreement::NoPhraseEvidence => "no phrase evidence",
        CandidateAgreement::PhraseOnly => "phrase only (no clear kick)",
        CandidateAgreement::Neither => "neither candidate found",
    };
    let _ = writeln!(
        out,
        "  agreement: {agreement_text} (confidence {:.2})",
        m.confidence
    );
    if !m.flags.is_empty() {
        let names: Vec<&str> = m.flags.iter().map(|f| f.as_str()).collect();
        let _ = writeln!(out, "  flags: {}", names.join(", "));
    }
    if let Some(slide) = track.proposal.as_ref().and_then(|p| p.slide_ms) {
        let _ = writeln!(
            out,
            "  head beat: a kick on the first sample, one beat before the grid's first beat; the grid has no beat there (it would sit {slide} ms before the start)"
        );
    }
    if let Some(cue) = &track.entry_cue {
        let mut line = if cue.present {
            "  entry cue: a memory cue is on the entry point".to_owned()
        } else {
            "  entry cue: no memory cue on the entry point".to_owned()
        };
        if let Some(earlier) = cue.earlier_memory_cue_ms {
            let _ = write!(
                line,
                "; an earlier memory cue at {} is the load point now (accepting removes it)",
                format_time(earlier)
            );
        }
        let _ = writeln!(out, "{line}");
    }
    match track.status {
        Status::Propose => {
            if let Some(p) = &track.proposal {
                let why = match (p.candidate, p.agreeing_landmarks) {
                    (Some(ChosenCandidate::Both), Some(n)) => format!(
                        "both agree; first phrase starts here, {n} {} agree",
                        if n == 1 { "landmark" } else { "landmarks" }
                    ),
                    (Some(ChosenCandidate::PhraseAnchored), Some(n)) => format!(
                        "phrase-anchored preferred; first phrase starts here, {n} {} agree",
                        if n == 1 { "landmark" } else { "landmarks" }
                    ),
                    (Some(ChosenCandidate::FirstKick), _) => {
                        "first kick; no phrase evidence".to_owned()
                    }
                    _ => "first kick".to_owned(),
                };
                if let Some(slide) = p.slide_ms {
                    let _ = writeln!(
                        out,
                        "  would propose: slide the grid {} ms {} so a beat sits at {}, with bar 1 and a memory cue there ({why})",
                        slide.unsigned_abs(),
                        if slide < 0 { "earlier" } else { "later" },
                        format_time(p.time_ms),
                    );
                } else if p.shift_beats == 0 {
                    let _ = writeln!(
                        out,
                        "  would propose: entry cue at {} (grid already right, shift 0; {why})",
                        format_time(p.time_ms),
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "  would propose: bar 1 + memory cue at {} (shift {} {}; {why})",
                        format_time(p.time_ms),
                        p.shift_beats,
                        if p.shift_beats == 1 { "beat" } else { "beats" },
                    );
                }
            }
        }
        Status::Aligned => {
            let _ = writeln!(
                out,
                "  would propose: nothing (already beat 1, entry cue in place)"
            );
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
