//! `intensity measure`, `intensity show` and `intensity cancel`: how hard
//! a track hits, measured from its audio and kept in the Sidecar.

use std::fmt::Write as _;
use std::io::Write as _;

use clap::{Args, Subcommand};
use serde_json::json;
use wreckordbox_service::intensity::{
    commands, events, Cancelled, IntensityProgress, Measure, Measured, Measurement, Status,
    TrackIntensity, TrackOutcome,
};
use wreckordbox_service::stems::TrackId;
use wreckordbox_service::tracks::TrackSelection;
use wreckordbox_service::{Client, ServiceError};

#[derive(Subcommand)]
pub enum IntensityCommands {
    /// Measure the Intensity of one track, of several, or of every track
    /// a selection matches, and keep each as a Measurement in the Sidecar.
    ///
    /// Intensity is a summary from 0 to 1 (the track at its hardest) and a
    /// curve along the track, one point a second and, for a track with a
    /// beat grid, one point a bar. It is computed from how loud the track
    /// is, how hard its kick, its attacks and its bright end strike, and
    /// its tempo (method version 3).
    ///
    /// A track already measured from the audio it has now, by this method
    /// version, is not measured again. One measured by an older method
    /// version is measured again, and the answer says how many were. If its
    /// audio file has changed, the old Measurement is marked stale and it
    /// is measured afresh. Everything one command measures is
    /// one Run. The Library is not changed.
    ///
    /// Progress is printed to standard error. The work is done by the
    /// Library service, so interrupting this command does not stop it:
    /// `intensity cancel` does, keeping the tracks already finished.
    Measure(MeasureArgs),
    /// Show the Intensity the Sidecar holds for one track; with `--json`,
    /// in full, with every curve.
    Show {
        /// The track's identifier: the ID column of `tracks list`.
        #[arg(value_name = "TRACK_ID")]
        id: String,
        /// How long to wait, in milliseconds, for the Intensity to be
        /// compared with the audio file when that takes a read of it (the
        /// file changed, or was never read by this build). Past it the
        /// answer says `audio: unchecked` and the read goes on in the
        /// background. Default: 30 seconds.
        #[arg(long, value_name = "MILLISECONDS")]
        wait_ms: Option<u64>,
    },
    /// List stored Intensity summary values, method versions and Energy
    /// across tracks in one call, without reading any audio. Says how many
    /// tracks hold a value of an older method version and are waiting to
    /// be measured again; values of different versions are not comparable.
    List(crate::intensity_reads::ListArgs),
    /// Per-Energy summary statistics (count, Q1, median, Q3) of Intensity
    /// across rated tracks, for one method version only.
    Calibration(crate::intensity_reads::CalibrationArgs),
    /// Stop the measuring in progress. Tracks already measured are kept;
    /// measuring again later carries on with the rest.
    Cancel,
}

#[derive(Args)]
pub struct MeasureArgs {
    /// Tracks by identifier: the ID column of `tracks list`.
    #[arg(value_name = "TRACK_ID")]
    ids: Vec<String>,
    /// Every track in this playlist, by identifier or by name.
    #[arg(long, value_name = "PLAYLIST")]
    playlist: Option<String>,
    /// Every track matching this text, as the window's search box would.
    #[arg(long, value_name = "TEXT")]
    search: Option<String>,
    /// Every track whose genre contains this text.
    #[arg(long, value_name = "TEXT")]
    genre: Option<String>,
    /// Every track whose audio file's path contains this text.
    #[arg(long, value_name = "TEXT")]
    location: Option<String>,
    /// Every track with this Energy (the star rating), 1 to 5, or a range
    /// such as `3..5`; 0 is a track with none.
    #[arg(long, value_name = "ENERGY")]
    energy: Option<String>,
    /// Every track in the Library.
    #[arg(long)]
    all: bool,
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

impl MeasureArgs {
    fn request(&self) -> Measure {
        let selects = self.all
            || self.playlist.is_some()
            || self.search.is_some()
            || self.genre.is_some()
            || self.location.is_some()
            || self.energy.is_some();
        Measure {
            ids: self.ids.clone(),
            selection: selects.then(|| TrackSelection {
                search: self.search.clone().unwrap_or_default(),
                playlist: self.playlist.clone(),
                genre: self.genre.clone(),
                location: self.location.clone(),
                energy: self.energy.clone(),
                ..TrackSelection::default()
            }),
            force: self.force,
            source: self.source.clone(),
        }
    }
}

/// Runs one Intensity command and answers what to print.
pub fn run(
    client: &mut Client,
    as_json: bool,
    command: &IntensityCommands,
) -> Result<String, ServiceError> {
    match command {
        IntensityCommands::Measure(args) => {
            // Progress comes as events, which a connection must ask for.
            client.subscribe()?;
            let line = |done: usize, total: usize, status: &str, id: &str, title: &str| {
                let _ = writeln!(
                    std::io::stderr(),
                    "[{done}/{total}] {status}: {id} \"{title}\""
                );
            };
            let mut shown = std::collections::HashSet::new();
            let measured: Measured = client.call_watching(
                commands::INTENSITY_MEASURE,
                json!(args.request()),
                |event| {
                    if as_json || event.event != events::INTENSITY_PROGRESS {
                        return;
                    }
                    let Ok(progress) = serde_json::from_value::<IntensityProgress>(event.data)
                    else {
                        return;
                    };
                    // One line per track settled.
                    if progress.status != "measuring" && shown.insert(progress.track_id.clone()) {
                        line(
                            progress.done,
                            progress.total,
                            &progress.status,
                            &progress.track_id,
                            &progress.title,
                        );
                    }
                },
            )?;
            // Events travel apart from the answer and may come after it:
            // the tracks settled but not yet shown are shown from it.
            if !as_json {
                let mut done = shown.len();
                for track in &measured.tracks {
                    if track.status == Status::Cancelled || shown.contains(&track.track.id) {
                        continue;
                    }
                    done += 1;
                    line(
                        done,
                        measured.total,
                        status_word(track.status),
                        &track.track.id,
                        &track.track.title,
                    );
                }
            }
            Ok(if as_json {
                json!(measured).to_string()
            } else {
                measured_text(&measured)
            })
        }
        IntensityCommands::Show { id, wait_ms } => {
            let mut args = json!(TrackId { id: id.clone() });
            if let Some(wait_ms) = wait_ms {
                args["wait_ms"] = json!(wait_ms);
            }
            let shown: TrackIntensity = client.call(commands::INTENSITY_SHOW, args)?;
            Ok(if as_json {
                json!(shown).to_string()
            } else {
                shown_text(&shown)
            })
        }
        IntensityCommands::List(args) => crate::intensity_reads::list(client, as_json, args),
        IntensityCommands::Calibration(args) => {
            crate::intensity_reads::calibration(client, as_json, args)
        }
        IntensityCommands::Cancel => {
            let cancelled: Cancelled = client.call(commands::INTENSITY_CANCEL, json!({}))?;
            Ok(if as_json {
                json!(cancelled).to_string()
            } else if cancelled.cancelled {
                "Stopping the measuring; the tracks already measured are kept.".to_owned()
            } else {
                "Nothing is being measured.".to_owned()
            })
        }
    }
}

fn tracks(count: usize) -> String {
    format!("{count} {}", if count == 1 { "track" } else { "tracks" })
}

fn measured_text(measured: &Measured) -> String {
    if measured.total == 0 {
        return "No tracks to measure.".to_owned();
    }
    let mut text = if let [only] = measured.tracks.as_slice() {
        one_text(only)
    } else {
        let mut text = format!("Measured {}", tracks(measured.measured));
        if measured.reused > 0 {
            let _ = write!(text, ", {} already measured", measured.reused);
        }
        if measured.failed > 0 {
            let _ = write!(text, ", {} failed", measured.failed);
        }
        let _ = write!(text, ", of {}.", measured.total);
        for outcome in &measured.tracks {
            let _ = write!(text, "\n{}", line_text(outcome));
        }
        text
    };
    if measured.remeasured > 0 {
        let _ = write!(
            text,
            "\n{} had an Intensity of an older method version and {} measured again by version {}; the older Measurements are kept, replaced.",
            tracks(measured.remeasured),
            if measured.remeasured == 1 { "was" } else { "were" },
            measured.method_version
        );
    }
    if measured.cancelled {
        text.push_str("\nThe measuring was cancelled before every track was done.");
    }
    if let Some(run) = measured.run {
        let _ = write!(text, "\nRun {}", run.0);
    }
    text
}

/// One track of many: its identifier, what became of it, its Intensity.
fn line_text(outcome: &TrackOutcome) -> String {
    let track = &outcome.track;
    match (&outcome.summary, &outcome.error) {
        (Some(summary), _) => format!(
            "{:<8}  {:<8}  {:.2}  \"{}\"",
            track.id,
            status_word(outcome.status),
            summary.intensity,
            track.title
        ),
        (None, Some(error)) => format!(
            "{:<8}  {:<8}  -     \"{}\": {}",
            track.id,
            status_word(outcome.status),
            track.title,
            error.message
        ),
        (None, None) => format!(
            "{:<8}  {:<8}  -     \"{}\"",
            track.id,
            status_word(outcome.status),
            track.title
        ),
    }
}

fn status_word(status: Status) -> &'static str {
    match status {
        Status::Measured => "measured",
        Status::Reused => "reused",
        Status::Failed => "failed",
        Status::Cancelled => "not done",
    }
}

fn one_text(outcome: &TrackOutcome) -> String {
    let track = &outcome.track;
    let mut text = match outcome.status {
        Status::Measured => format!(
            "Measured the Intensity of track {} \"{}\".",
            track.id, track.title
        ),
        Status::Reused => format!(
            "Track {} \"{}\" is already measured from this audio; it was not measured again.",
            track.id, track.title
        ),
        Status::Failed => format!(
            "Track {} \"{}\" could not be measured: {}",
            track.id,
            track.title,
            outcome
                .error
                .as_ref()
                .map_or("no reason given", |error| error.message.as_str())
        ),
        Status::Cancelled => format!("Track {} \"{}\" was not measured.", track.id, track.title),
    };
    if !outcome.marked_stale.is_empty() {
        text.push_str(
            "\nThe track's audio has changed: its earlier Measurements were marked stale and kept.",
        );
    }
    if let Some(summary) = &outcome.summary {
        let _ = write!(
            text,
            "\nIntensity    {:.2} at its hardest (mean {:.2}, calmest {:.2})",
            summary.intensity, summary.mean, summary.low
        );
        let _ = write!(
            text,
            "\nLoudness     {:.1} LUFS integrated",
            summary.loudness_integrated_lufs
        );
    }
    if let Some(points) = outcome.points {
        let _ = write!(text, "\nCurve        {points} points, one a second");
        match outcome.bars {
            Some(bars) => {
                let _ = write!(text, "; {bars} bars");
            }
            None => text.push_str("; no beat grid, so no bars"),
        }
    }
    if let Some(fingerprint) = &outcome.fingerprint {
        let _ = write!(text, "\nFingerprint  {fingerprint}");
    }
    text
}

fn shown_text(shown: &TrackIntensity) -> String {
    let track = &shown.track;
    let mut text = match &shown.intensity {
        Some(measurement) => format!(
            "Track {} \"{}\" has an Intensity.\n{}",
            track.id,
            track.title,
            measurement_text(measurement)
        ),
        None => format!(
            "Track {} \"{}\" has no Intensity from the audio it has now.",
            track.id, track.title
        ),
    };
    if shown.needs_remeasure {
        let _ = write!(
            text,
            "\nWaiting to be measured again: this Intensity is of an older method version, on another scale than version {}'s. `wreckordbox intensity measure {}` measures it again.",
            shown.method_version, track.id
        );
    }
    if let Some(note) = &shown.audio_note {
        let _ = write!(text, "\nNot checked against the audio yet: {note}.");
    }
    for earlier in &shown.previous {
        let why = match (earlier.stale, earlier.superseded) {
            (true, true) => "stale and replaced",
            (true, false) => "stale",
            (false, true) => "replaced",
            (false, false) => "unverified: audio unavailable",
        };
        let _ = write!(
            text,
            "\nEarlier Intensity ({why}): Fact {}",
            earlier.fact_id
        );
        if let Ok(intensity) = earlier.intensity() {
            let _ = write!(text, ", {:.2}", intensity.summary.intensity);
        }
    }
    text
}

fn measurement_text(measurement: &Measurement) -> String {
    let mut text = String::new();
    match measurement.intensity() {
        Ok(intensity) => {
            let summary = &intensity.summary;
            let _ = write!(
                text,
                "Intensity    {:.2} at its hardest (mean {:.2}, calmest {:.2})",
                summary.intensity, summary.mean, summary.low
            );
            let _ = write!(
                text,
                "\nLoudness     {:.1} LUFS integrated, {:.1} LUFS loudest three seconds",
                summary.loudness_integrated_lufs, summary.loudness_short_term_max_lufs
            );
            let _ = write!(
                text,
                "\nFlux         kick {:.1}, attack {:.1}, bright {:.1} a second",
                summary.features.kick, summary.features.attack, summary.features.bright
            );
            match summary.tempo_bpm {
                Some(bpm) => {
                    let _ = write!(text, "\nTempo        {bpm:.2} BPM from the beat grid");
                }
                None => text.push_str("\nTempo        no beat grid, so tempo does not count"),
            }
            let _ = write!(
                text,
                "\nCurve        {} points, one every {} s",
                intensity.curve.intensity.len(),
                intensity.curve.step_seconds
            );
            match &intensity.bars {
                Some(bars) => {
                    let _ = write!(text, "; {} bars", bars.intensity.len());
                }
                None => text.push_str("; no beat grid, so no bars"),
            }
            let _ = write!(
                text,
                "\nMethod       {} version {}",
                intensity.method.name, intensity.method.version
            );
        }
        Err(_) => match measurement
            .value
            .pointer("/method/version")
            .and_then(serde_json::Value::as_u64)
        {
            Some(version) => {
                let _ = write!(text, "Intensity    ");
                match measurement
                    .value
                    .pointer("/summary/intensity")
                    .and_then(serde_json::Value::as_f64)
                {
                    Some(value) => {
                        let _ = write!(text, "{value:.2} on method version {version}'s scale");
                    }
                    None => {
                        let _ = write!(text, "measured by method version {version}");
                    }
                }
                let _ = write!(
                    text,
                    "\nMethod       {} version {version}",
                    wreckordbox_service::intensity::METHOD_NAME
                );
            }
            None => text.push_str("Its value is of a shape this version does not read."),
        },
    }
    let _ = write!(
        text,
        "\nFact         {}, Run {}",
        measurement.fact_id, measurement.run.0
    );
    if let Some(fingerprint) = &measurement.fingerprint {
        let _ = write!(text, "\nFingerprint  {fingerprint}");
    }
    text
}
