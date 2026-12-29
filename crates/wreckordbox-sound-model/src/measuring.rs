//! Measuring Sound profiles, as a client of the Library service does it.
//!
//! For each track: the service is asked whether it needs measuring
//! (`sound.prepare`); if it does, its audio is decoded and heard here, and
//! the profile is handed back to be recorded against the audio that was
//! fingerprinted first (`sound.record`). Everything one call measures is
//! one Run, started when the first track is recorded. Each track is
//! recorded as soon as it is done, so stopping part-way keeps the tracks
//! finished, and asking again carries on with the rest.

use serde::{Deserialize, Serialize};
use serde_json::json;
use wreckordbox_service::facts::{commands as fact_commands, Run, SourceArg, SourceKind};
use wreckordbox_service::sound::{
    codes, commands, ListArgs, Prepare, Prepared, Record, Recorded, SoundList, Why, METHOD_VERSION,
    SOURCE_NAME,
};
use wreckordbox_service::stems::Parent;
use wreckordbox_service::{Client, ServiceError};
use wreckordbox_sound::Embedder;

/// The error code of a model that could not be found, fetched or loaded.
pub const SOUND_MODEL_UNAVAILABLE: &str = "sound_model_unavailable";
/// The error code of audio that could not be decoded or heard.
pub const SOUND_FAILED: &str = "sound_failed";
/// How many times a track whose file changes under the measuring is tried.
const ATTEMPTS: usize = 3;

/// What to measure.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    /// Tracks by identifier, in this order. Empty: every track of the
    /// Library; those with a current profile by this model are left as
    /// they are.
    pub ids: Vec<String>,
    /// Measure again even where a current profile exists.
    pub force: bool,
    /// Who asked: the source of the Run. Left out, the Run is the
    /// measuring tool's own. The profiles are always the tool's.
    pub source: Option<SourceArg>,
}

/// What became of one track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Decoded, heard and recorded.
    Measured,
    /// Already measured from this audio by this model; nothing was decoded.
    Current,
    /// Could not be measured; `error` says why. Nothing was recorded.
    Failed,
}

impl Status {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Measured => "measured",
            Self::Current => "current",
            Self::Failed => "failed",
        }
    }
}

/// One track of a [`Measured`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackOutcome {
    pub track: Parent,
    pub status: Status,
    /// The Fact holding the track's Sound profile now.
    pub fact_id: Option<i64>,
    /// Why it was measured; `null` for a track that was current or failed
    /// before that was known.
    pub why: Option<Why>,
    /// How many windows the profile has; `null` unless measured now.
    pub windows: Option<usize>,
    /// Seconds of audio measured; `null` unless measured now.
    pub seconds: Option<f64>,
    /// The method version of the profile this one replaced, when that was
    /// another version.
    pub replaced_version: Option<u32>,
    /// Facts found stale because the track's audio is no longer the audio
    /// they were made from.
    pub marked_stale: Vec<i64>,
    pub error: Option<ServiceError>,
}

/// What a measuring answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Measured {
    /// The Run everything measured belongs to; `null` when nothing needed
    /// measuring.
    pub run: Option<i64>,
    /// The model that heard the tracks.
    pub model: String,
    /// The version of the method this build measures with.
    pub method_version: u32,
    pub total: usize,
    pub measured: usize,
    pub current: usize,
    pub failed: usize,
    /// One per track, in the order measured.
    pub tracks: Vec<TrackOutcome>,
}

/// One track settled: what [`measure`] tells as it goes.
#[derive(Debug, Clone, Copy)]
pub struct Progress<'a> {
    /// How many tracks are settled, this one included.
    pub done: usize,
    pub total: usize,
    pub outcome: &'a TrackOutcome,
}

/// The tracks a measuring with nothing named is about: every track of the
/// Library. Each is asked about in turn (`sound.prepare`), which is what
/// notices audio that has changed since it was measured; a track with a
/// current profile costs a look at its file, not a read of it.
///
/// # Errors
///
/// When the service cannot list the Library.
pub fn every_track(client: &mut Client) -> Result<Vec<String>, ServiceError> {
    let list: SoundList = client.call(commands::SOUND_LIST, json!(ListArgs::default()))?;
    Ok(list.tracks.into_iter().map(|track| track.id).collect())
}

struct Measuring<'a> {
    client: &'a mut Client,
    embedder: &'a mut dyn Embedder,
    wanted: &'a Wanted,
    total: usize,
    run: Option<Run>,
}

impl Measuring<'_> {
    /// The Run, started when the first track is recorded.
    fn run(&mut self, first: &Parent) -> Result<i64, ServiceError> {
        if let Some(run) = &self.run {
            return Ok(run.id.0);
        }
        let description = if self.wanted.ids.len() == 1 {
            format!(
                "Measure the Sound profile of track {} \"{}\"",
                first.id, first.title
            )
        } else if self.wanted.ids.is_empty() {
            "Measure the Sound profile of every track without a current one".to_owned()
        } else {
            format!("Measure the Sound profile of {} tracks", self.total)
        };
        let source = self.wanted.source.clone().unwrap_or(SourceArg {
            kind: SourceKind::Tool,
            name: SOURCE_NAME.to_owned(),
        });
        let run: Run = self.client.call(
            fact_commands::RUNS_START,
            json!({ "source": source, "description": description }),
        )?;
        let id = run.id.0;
        self.run = Some(run);
        Ok(id)
    }

    fn one(&mut self, id: &str) -> TrackOutcome {
        let mut outcome = TrackOutcome {
            track: Parent {
                id: id.to_owned(),
                title: String::new(),
            },
            status: Status::Failed,
            fact_id: None,
            why: None,
            windows: None,
            seconds: None,
            replaced_version: None,
            marked_stale: Vec::new(),
            error: None,
        };
        // A file that changes while it is measured is measured again from
        // what it holds now, a few times at most.
        for _ in 0..ATTEMPTS {
            let prepared: Prepared = match self.client.call(
                commands::SOUND_PREPARE,
                json!(Prepare {
                    id: id.to_owned(),
                    model: self.embedder.model().to_owned(),
                    force: self.wanted.force,
                }),
            ) {
                Ok(prepared) => prepared,
                Err(error) => {
                    outcome.error = Some(error);
                    return outcome;
                }
            };
            outcome.track = prepared.track.clone();
            outcome.why = prepared.why;
            outcome.replaced_version = prepared.replaces_version;
            if let Some(current) = prepared.current {
                outcome.status = Status::Current;
                outcome.fact_id = Some(current);
                return outcome;
            }
            let profile =
                match wreckordbox_sound::measure_file(&prepared.path, self.embedder, &|| false) {
                    Ok(Some(profile)) => profile,
                    Ok(None) => continue,
                    Err(error) => {
                        outcome.error = Some(ServiceError::new(
                            SOUND_FAILED,
                            format!(
                                "the audio of track {} \"{}\" could not be measured: {error}",
                                prepared.track.id, prepared.track.title
                            ),
                        ));
                        return outcome;
                    }
                };
            let run = match self.run(&prepared.track) {
                Ok(run) => run,
                Err(error) => {
                    outcome.error = Some(error);
                    return outcome;
                }
            };
            let recorded: Result<Recorded, ServiceError> = self.client.call(
                commands::SOUND_RECORD,
                json!(Record {
                    id: id.to_owned(),
                    fingerprint: prepared.fingerprint,
                    profile: json!(profile),
                    run,
                }),
            );
            match recorded {
                Ok(recorded) => {
                    outcome.status = Status::Measured;
                    outcome.fact_id = Some(recorded.fact_id);
                    outcome.windows = Some(profile.windows.len());
                    outcome.seconds = Some(profile.seconds);
                    outcome.marked_stale = recorded.marked_stale;
                    return outcome;
                }
                Err(error) if error.code == codes::SOUND_AUDIO_CHANGED => {
                    outcome.error = Some(error);
                }
                Err(error) => {
                    outcome.error = Some(error);
                    return outcome;
                }
            }
        }
        outcome
    }
}

/// Measures the tracks `wanted` names with `embedder`, telling `progress`
/// as each is settled. A track that cannot be measured (its file is
/// missing or unreadable) is reported and the rest carry on.
///
/// # Errors
///
/// When the tracks cannot be listed, or the Run cannot be ended.
pub fn measure(
    client: &mut Client,
    embedder: &mut dyn Embedder,
    wanted: &Wanted,
    progress: &mut dyn FnMut(Progress<'_>),
) -> Result<Measured, ServiceError> {
    let model = embedder.model().to_owned();
    let ids = if wanted.ids.is_empty() {
        every_track(client)?
    } else {
        let mut seen = std::collections::HashSet::new();
        wanted
            .ids
            .iter()
            .filter(|id| seen.insert(id.as_str()))
            .cloned()
            .collect()
    };
    let mut measuring = Measuring {
        client,
        embedder,
        wanted,
        total: ids.len(),
        run: None,
    };
    let mut tracks = Vec::with_capacity(ids.len());
    for id in &ids {
        let outcome = measuring.one(id);
        progress(Progress {
            done: tracks.len() + 1,
            total: ids.len(),
            outcome: &outcome,
        });
        tracks.push(outcome);
    }
    let count = |status: Status| tracks.iter().filter(|track| track.status == status).count();
    let measured = Measured {
        run: measuring.run.as_ref().map(|run| run.id.0),
        model,
        method_version: METHOD_VERSION,
        total: tracks.len(),
        measured: count(Status::Measured),
        current: count(Status::Current),
        failed: count(Status::Failed),
        tracks,
    };
    if let Some(run) = measured.run {
        let _: Run = measuring.client.call(
            fact_commands::RUNS_FINISH,
            json!({
                "id": run,
                "outcome": format!(
                    "measured {}, already current {}, failed {} of {} tracks",
                    measured.measured, measured.current, measured.failed, measured.total
                ),
            }),
        )?;
    }
    Ok(measured)
}

/// How many CPU threads the model may use, when set to a whole number
/// above zero. Unset, every core.
pub const THREADS_ENV: &str = "WRECKORDBOX_SOUND_THREADS";

/// The model, ready to hear: found on this machine or fetched first
/// ([`crate::model::ensure`]), then loaded. `say` is told what is fetched.
///
/// # Errors
///
/// [`SOUND_MODEL_UNAVAILABLE`] when there is no model and none can be
/// fetched, or the file is not a model.
pub fn embedder(say: &mut dyn FnMut(&str)) -> Result<crate::OnnxEmbedder, ServiceError> {
    let unavailable = |message: String| ServiceError::new(SOUND_MODEL_UNAVAILABLE, message);
    let settings =
        crate::model::Settings::load().map_err(|error| unavailable(error.to_string()))?;
    let file = crate::model::ensure(&settings, crate::model::models_dir().as_deref(), say)
        .map_err(|error| unavailable(error.to_string()))?;
    let threads = std::env::var(THREADS_ENV)
        .ok()
        .and_then(|text| text.trim().parse::<usize>().ok())
        .filter(|threads| *threads > 0);
    crate::OnnxEmbedder::open(&file, threads).map_err(|error| unavailable(error.to_string()))
}
