//! Sound profile: keeping how a track sounds in the Sidecar, and reading
//! similarity from it.
//!
//! A Sound profile is a Measurement: an audio embedding of each ten
//! seconds of a track and their mean ([`wreckordbox_sound`]), recorded as
//! a Fact of the built-in kind `sound_profile` from the tool
//! [`SOURCE_NAME`], and tied to the fingerprint of the audio it was made
//! from. Nothing here writes to the Library.
//!
//! Unlike Intensity, the measuring is not done here. The model that hears
//! the audio is a file of a few hundred megabytes that has to be fetched,
//! and this service never uses the network (ADR 0005, ADR 0010): the
//! `wreckordbox` CLI (or `wreckordbox-mcp`) fetches the model, decodes the
//! audio and runs the model in its own process, and this service does the
//! rest:
//!
//! - [`commands::SOUND_PREPARE`] says whether a track needs measuring, and
//!   where its audio is and what its fingerprint is when it does. A track
//!   already measured from the audio it has now, by this version of the
//!   method and the model the client measures with, does not;
//! - [`commands::SOUND_RECORD`] takes the client's profile and records it,
//!   in the client's Run, only if it is a whole and valid profile by this
//!   version of the method and the file still holds the audio that was
//!   fingerprinted before the client read it; otherwise the client is told
//!   ([`codes::SOUND_AUDIO_CHANGED`]) and measures again. Each track is
//!   recorded in a transaction of its own, so stopping part-way loses only
//!   the tracks not finished;
//! - [`commands::SOUND_SHOW`], [`commands::SOUND_LIST`] and
//!   [`commands::SOUND_SIMILAR`] read what is stored. Similarity is the
//!   cosine between two profiles' vectors, and only profiles of one model
//!   and one method version are ever compared.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wreckordbox_sidecar::{Fact, Kind, NewFact};
use wreckordbox_sound::{SoundProfile, Stored};
pub use wreckordbox_sound::{METHOD_NAME, METHOD_VERSION};

use crate::protocol::{codes as service_codes, Request, ServiceError};
use crate::stems::{self, ParentAudio, SidecarChanged, Stems};
pub use crate::stems::{Fingerprint, Parent, RunId, Source, SourceKind};

/// The kind of Fact a Sound profile is.
pub const SOUND_PROFILE: Kind<'static> = Kind::measurement("sound_profile");
/// The tool that is the source of every Sound profile.
pub const SOURCE_NAME: &str = METHOD_NAME;
/// How many results `sound.similar` answers when not told.
pub const DEFAULT_SIMILAR_LIMIT: usize = 10;

/// The names of the Sound profile commands.
pub mod commands {
    /// Whether one track needs measuring, and what a client needs to
    /// measure it. Takes a [`Prepare`](super::Prepare), answers a
    /// [`Prepared`](super::Prepared). Records nothing.
    pub const SOUND_PREPARE: &str = "sound.prepare";
    /// Records a profile a client measured. Takes a
    /// [`Record`](super::Record), answers a [`Recorded`](super::Recorded).
    pub const SOUND_RECORD: &str = "sound.record";
    /// The Sound profile the Sidecar holds for one track. Takes a
    /// [`Show`](super::Show), answers a [`TrackSound`](super::TrackSound).
    pub const SOUND_SHOW: &str = "sound.show";
    /// Which tracks have a Sound profile, without reading any audio. Takes
    /// a [`ListArgs`](super::ListArgs), answers a
    /// [`SoundList`](super::SoundList).
    pub const SOUND_LIST: &str = "sound.list";
    /// The tracks that sound most like one track. Takes a
    /// [`Similar`](super::Similar), answers a
    /// [`SimilarTracks`](super::SimilarTracks).
    pub const SOUND_SIMILAR: &str = "sound.similar";
}

/// The error codes of the Sound profile commands, beside the service's own
/// and `track_file_missing` and `sidecar_failed` of the Stems commands.
pub mod codes {
    /// What was handed in is not a whole, valid Sound profile by this
    /// version of the method.
    pub const SOUND_INVALID: &str = "sound_invalid";
    /// The track's audio file no longer holds the audio the profile was
    /// measured from; nothing was recorded. Measure it again.
    pub const SOUND_AUDIO_CHANGED: &str = "sound_audio_changed";
    /// The track has no current Sound profile to compare with.
    pub const SOUND_NOT_MEASURED: &str = "sound_not_measured";
}

/// The arguments of `sound.prepare`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prepare {
    pub id: String,
    /// The model the client measures with: a profile by another model does
    /// not stand for one by this.
    pub model: String,
    /// Measure again even where a current profile exists.
    #[serde(default)]
    pub force: bool,
}

/// Why a track needs measuring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// It has never been measured.
    Unmeasured,
    /// Its audio file has changed since it was measured.
    AudioChanged,
    /// Its profile is by another version of the method.
    MethodVersion,
    /// Its profile is by another model.
    Model,
    /// The client asked for it to be measured again.
    Forced,
}

/// What `sound.prepare` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prepared {
    pub track: Parent,
    /// The Fact holding the track's current profile, when it needs no
    /// measuring; `null` when it does.
    pub current: Option<i64>,
    /// Why it needs measuring; `null` when it does not.
    pub why: Option<Why>,
    /// Where the track's audio is.
    pub path: std::path::PathBuf,
    /// The fingerprint of the audio the file holds now: handed back with
    /// the profile, so it is recorded only against this audio.
    pub fingerprint: Fingerprint,
    /// The method version of the current profile being replaced, when it
    /// is an older one.
    pub replaces_version: Option<u32>,
}

/// The arguments of `sound.record`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub id: String,
    /// The fingerprint `sound.prepare` answered before the audio was read.
    pub fingerprint: Fingerprint,
    /// The profile, as [`wreckordbox_sound::Stored`].
    pub profile: Value,
    /// The Run to record in, from `runs.start`.
    pub run: i64,
}

/// What `sound.record` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recorded {
    pub track: Parent,
    pub fact_id: i64,
    pub fingerprint: Fingerprint,
    /// Facts found stale because the track's audio is no longer the audio
    /// they were made from. They are kept, marked.
    pub marked_stale: Vec<i64>,
}

/// The arguments of `sound.show`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Show {
    pub id: String,
    /// Answer the vectors too ([`Entry::profile`]): about 80 KB of text
    /// for a track of four and a half minutes.
    #[serde(default)]
    pub vectors: bool,
    /// How long to wait, in milliseconds, for the audio to be compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_ms: Option<u64>,
}

/// A stored Sound profile, in a few numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub fact_id: i64,
    pub track_id: String,
    /// The fingerprint of the audio it was measured from.
    pub fingerprint: Option<Fingerprint>,
    /// The model that heard the track.
    pub model: Option<String>,
    pub method_version: Option<u32>,
    pub window_seconds: Option<f64>,
    /// Seconds of audio measured.
    pub seconds: Option<f64>,
    /// How many windows it has.
    pub windows: Option<usize>,
    /// Numbers in each vector.
    pub dimensions: Option<usize>,
    pub source: Source,
    pub run: RunId,
    /// Milliseconds since the Unix epoch.
    pub recorded_at: i64,
    /// The track's audio has changed since.
    pub stale: bool,
    /// A later measuring took its place.
    pub superseded: bool,
    /// The profile as stored ([`wreckordbox_sound::Stored`]), vectors
    /// included; only when asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Value>,
}

/// What `sound.show` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackSound {
    pub track: Parent,
    /// The track's Sound profile now: measured from the audio it has, and
    /// not replaced. `null` when it has none.
    pub sound_profile: Option<Entry>,
    /// Earlier ones that went stale or were replaced, newest first.
    pub previous: Vec<Entry>,
    /// Whether `sound_profile` was compared with the audio the file holds
    /// now; as `intensity.show` says it.
    #[serde(default)]
    pub audio: crate::audio_check::AudioState,
    /// In words, why the audio is unchecked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_note: Option<String>,
    /// The version of the method this build measures with.
    pub method_version: u32,
    /// `sound_profile` was made by another version of the method: it is
    /// not compared with profiles of this one, and the track is waiting to
    /// be measured again (`sound measure`).
    pub needs_remeasure: bool,
}

/// The arguments of `sound.list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ListArgs {
    /// Only these tracks, in this order. Empty lists every track of the
    /// Library in collection order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<String>,
}

/// Where a track stands, as last recorded: no audio is read to say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// It has a profile by this version of the method.
    Measured,
    /// It has a profile by another version of the method, waiting to be
    /// measured again.
    Waiting,
    /// Its only profiles are of audio its file no longer holds.
    Stale,
    /// It has none.
    Unmeasured,
}

/// One track of a [`SoundList`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub state: State,
    /// Of its profile, current or stale; `null` when it has none.
    pub model: Option<String>,
    pub method_version: Option<u32>,
    pub windows: Option<usize>,
}

/// What `sound.list` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundList {
    pub tracks: Vec<Listed>,
    pub total: usize,
    pub measured: usize,
    pub waiting: usize,
    pub stale: usize,
    pub unmeasured: usize,
    /// The version of the method this build measures with.
    pub method_version: u32,
}

/// The arguments of `sound.similar`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Similar {
    pub id: String,
    /// How many results; [`DEFAULT_SIMILAR_LIMIT`] when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    /// Only tracks whose BPM is within this many percent of the track's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm_within: Option<f64>,
    /// Only tracks in a compatible key: the same place on the Camelot
    /// wheel, one step either way on the same ring, or the same number on
    /// the other ring.
    #[serde(default)]
    pub key_compatible: bool,
    /// Leave out tracks that share an artist with the track.
    #[serde(default)]
    pub exclude_artist: bool,
    /// Compare one window of the track, the one holding this many seconds
    /// into it, with every window of every other track; each other track
    /// is answered once, by its window most like it. Left out, tracks are
    /// compared as wholes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_seconds: Option<f64>,
}

/// A track as `sound.similar` describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Described {
    pub id: String,
    pub title: String,
    pub artist: String,
    /// `null` when the Library has no tempo for it.
    pub bpm: Option<f64>,
    /// The key as the Library spells it; empty when it has none.
    pub key: String,
    /// The DJ's Energy, 1 to 5; `null` when unrated.
    pub energy: Option<u8>,
    /// The track's Intensity (0 to 1) by the method version in use, as
    /// last recorded; `null` when it has none.
    pub intensity: Option<f64>,
}

/// One result of `sound.similar`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimilarTrack {
    #[serde(flatten)]
    pub track: Described,
    /// The cosine between the two vectors: 1 is the same sound.
    pub similarity: f64,
    /// How much faster (or, negative, slower) than the track it is, in
    /// percent; `null` when either has no tempo.
    pub bpm_difference_percent: Option<f64>,
    /// Whether its key is compatible with the track's; `null` when either
    /// has no key on the wheel.
    pub key_compatible: Option<bool>,
    /// When one window was asked about: where this track's window most
    /// like it starts, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_start_seconds: Option<f64>,
}

/// What `sound.similar` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimilarTracks {
    pub track: Described,
    /// When one window was asked about: where it starts, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_start_seconds: Option<f64>,
    /// The model and method version of every profile compared.
    pub model: String,
    pub method_version: u32,
    /// The results, most alike first.
    pub results: Vec<SimilarTrack>,
    /// How many other tracks were compared with it.
    pub compared: usize,
    /// How many of those the filters left out.
    pub filtered_out: usize,
    /// Tracks with a current profile by another model or method version:
    /// never compared with this one.
    pub not_comparable: usize,
    /// Tracks of the Library with no current profile.
    pub unmeasured: usize,
}

/// Whether `command` is one of this module's.
pub(crate) fn answers(command: &str) -> bool {
    matches!(
        command,
        commands::SOUND_PREPARE
            | commands::SOUND_RECORD
            | commands::SOUND_SHOW
            | commands::SOUND_LIST
            | commands::SOUND_SIMILAR
    )
}

/// How these commands reach the Library: only to read, and never held
/// while anything else is done.
pub(crate) struct Library<'a> {
    pub(crate) track: &'a dyn Fn(&str) -> Result<ParentAudio, ServiceError>,
    pub(crate) index: &'a dyn Fn() -> Result<Arc<rbl_index::Library>, ServiceError>,
}

/// Answers one of this module's commands.
pub(crate) fn answer(
    stems: &Arc<Stems>,
    request: &Request,
    library: &Library<'_>,
) -> Result<Value, ServiceError> {
    fn args<T: serde::de::DeserializeOwned + Default>(
        request: &Request,
        allow_none: bool,
    ) -> Result<T, ServiceError> {
        if allow_none && request.args.is_null() {
            return Ok(T::default());
        }
        crate::facts::arguments(request)
    }
    let answer = match request.command.as_str() {
        commands::SOUND_PREPARE => {
            serde_json::to_value(prepare(stems, &crate::facts::arguments(request)?, library)?)
        }
        commands::SOUND_RECORD => {
            serde_json::to_value(record(stems, crate::facts::arguments(request)?, library)?)
        }
        commands::SOUND_SHOW => {
            let patience = crate::audio_check::Patience::of(&request.args);
            serde_json::to_value(show(
                stems,
                &crate::facts::arguments(request)?,
                library,
                patience,
            )?)
        }
        commands::SOUND_LIST => {
            serde_json::to_value(list(stems, &args::<ListArgs>(request, true)?, library)?)
        }
        _ => serde_json::to_value(similar(stems, &crate::facts::arguments(request)?, library)?),
    };
    answer.map_err(|e| ServiceError::new(service_codes::SERVICE_FAILED, e.to_string()))
}

pub(crate) fn is_ours(fact: &Fact) -> bool {
    fact.source.kind == SourceKind::Tool && fact.source.name == SOURCE_NAME
}

/// What a stored value says of itself, without its vectors being decoded.
fn header(value: &Value) -> Option<Stored> {
    serde_json::from_value::<Stored>(value.clone()).ok()
}

fn entry(fact: Fact, with_profile: bool) -> Entry {
    let stored = header(&fact.value);
    Entry {
        stale: fact.is_stale(),
        superseded: !fact.is_live(),
        fact_id: fact.id,
        track_id: fact.track_id,
        fingerprint: fact.fingerprint,
        model: stored.as_ref().map(|stored| stored.model.clone()),
        method_version: stored.as_ref().map(|stored| stored.method.version),
        window_seconds: stored.as_ref().map(|stored| stored.window_seconds),
        seconds: stored.as_ref().map(|stored| stored.seconds),
        windows: stored
            .as_ref()
            .map(|stored| stored.windows.start_seconds.len()),
        dimensions: stored.as_ref().map(|stored| stored.dimensions),
        source: fact.source,
        run: fact.run,
        recorded_at: fact.recorded_at,
        profile: with_profile.then_some(fact.value),
    }
}

/// Every Sound profile recorded for a track, newest first.
fn ours(stems: &Stems, track_id: &str) -> Result<Vec<Fact>, ServiceError> {
    Ok(
        crate::mutant_reads::inspect(stems, |store| store.facts(track_id, SOUND_PROFILE.name))?
            .into_iter()
            .filter(is_ours)
            .collect(),
    )
}

fn prepare(
    stems: &Stems,
    wanted: &Prepare,
    library: &Library<'_>,
) -> Result<Prepared, ServiceError> {
    let found = (library.track)(&wanted.id)?;
    let parent = found.parent().clone();
    // A question, not a recording: the file is read only if it is not as
    // it was when last read. `sound.record` reads it again whatever.
    let fingerprint = stems.fingerprint_or_known(&parent, found.path())?;
    // The newest profile not replaced, of the audio the file holds now.
    let facts = ours(stems, &parent.id)?;
    let of_this_audio = facts.iter().find(|fact| {
        fact.is_live()
            && fact
                .fingerprint
                .as_ref()
                .is_some_and(|stored| fingerprint.matches_stored(stored))
    });
    let stored = of_this_audio.and_then(|fact| header(&fact.value));
    let whole = of_this_audio
        .is_some_and(|fact| serde_json::from_value::<SoundProfile>(fact.value.clone()).is_ok());
    let (current, why) = match (of_this_audio, &stored) {
        (None, _) if facts.is_empty() => (None, Some(Why::Unmeasured)),
        (None, _) => (None, Some(Why::AudioChanged)),
        (Some(_), Some(stored)) if stored.method.version != METHOD_VERSION => {
            (None, Some(Why::MethodVersion))
        }
        (Some(_), Some(stored)) if stored.model != wanted.model => (None, Some(Why::Model)),
        (Some(_), _) if !whole => (None, Some(Why::Unmeasured)),
        (Some(_), _) if wanted.force => (None, Some(Why::Forced)),
        (Some(fact), _) => (Some(fact.id), None),
    };
    Ok(Prepared {
        track: parent,
        current,
        why,
        path: found.path().to_path_buf(),
        fingerprint,
        replaces_version: stored
            .map(|stored| stored.method.version)
            .filter(|version| *version != METHOD_VERSION),
    })
}

fn record(
    stems: &Arc<Stems>,
    given: Record,
    library: &Library<'_>,
) -> Result<Recorded, ServiceError> {
    let found = (library.track)(&given.id)?;
    let parent = found.parent().clone();
    let invalid = |message: String| {
        ServiceError::new(
            codes::SOUND_INVALID,
            format!(
                "the Sound profile of track {} \"{}\" was not recorded: {message}",
                parent.id, parent.title
            ),
        )
    };
    // Decoding it is the check: every vector whole, finite and in order.
    let profile: SoundProfile =
        serde_json::from_value(given.profile.clone()).map_err(|e| invalid(e.to_string()))?;
    let named = given
        .profile
        .get("method")
        .and_then(|method| method.get("name"))
        .and_then(Value::as_str);
    if named != Some(METHOD_NAME) || profile.method_version != METHOD_VERSION {
        return Err(invalid(format!(
            "it is not by version {METHOD_VERSION} of {METHOD_NAME}, the method this build records"
        )));
    }
    if profile.model.trim().is_empty() {
        return Err(invalid("it does not name the model that made it".into()));
    }
    let run = crate::facts::open_run(stems, given.run)?.id;
    // Recorded only against the audio that was measured: the file is
    // fingerprinted again, and if it is not what it was, nothing is kept.
    let now = stems.fingerprint(&parent, found.path())?;
    if now != given.fingerprint {
        return Err(ServiceError::new(
            codes::SOUND_AUDIO_CHANGED,
            format!(
                "the audio file of track {} \"{}\" changed while it was measured; nothing was recorded. Measure it again.",
                parent.id, parent.title
            ),
        ));
    }
    let sidecar = stems.sidecar()?;
    // Observed and recorded under one hold of the Fact coordination, as
    // every Fact producer does.
    let _facts = stems.hold_facts();
    let (_, marked_stale) = stems.before_record(&found, Some(&now), Some(run))?;
    crate::fact_hold::about_to_commit("sound");
    let source = Source::new(SourceKind::Tool, SOURCE_NAME);
    let fact = sidecar
        .record(&NewFact {
            track_id: &parent.id,
            fingerprint: Some(&now),
            kind: SOUND_PROFILE,
            value: given.profile,
            source: &source,
            confidence: 1.0,
            run,
        })
        .map_err(|e| stems::sidecar_error(&e))?;
    stems.publish(
        stems::events::SIDECAR_CHANGED,
        json!(SidecarChanged {
            track_id: parent.id.clone(),
            kind: SOUND_PROFILE.name.to_owned(),
            fact_id: Some(fact.id),
            stale: Vec::new(),
        }),
    );
    Ok(Recorded {
        track: parent,
        fact_id: fact.id,
        fingerprint: now,
        marked_stale,
    })
}

/// Shows without reading the audio on this thread, as `intensity.show`
/// does: what the file holds is asked of `audio_check`.
fn show(
    stems: &Stems,
    wanted: &Show,
    library: &Library<'_>,
    patience: crate::audio_check::Patience,
) -> Result<TrackSound, ServiceError> {
    use crate::audio_check::Audio;
    let found = (library.track)(&wanted.id)?;
    let parent = found.parent().clone();
    let judged = stems.audio.judge(&parent.id, found.path(), patience);
    if let Audio::Unreadable(why) = &judged {
        return Err(ServiceError::new(
            stems::codes::TRACK_FILE_MISSING,
            format!(
                "the audio file of track {} \"{}\" cannot be read: {why}",
                parent.id, parent.title
            ),
        ));
    }
    let audio = match &judged {
        Audio::Known(fingerprint) => Some(fingerprint),
        _ => None,
    };
    let missing = judged == Audio::Missing;
    let mut current = None;
    let mut previous = Vec::new();
    for fact in ours(stems, &parent.id)? {
        let mut shown = entry(fact, wanted.vectors);
        if let Some(audio) = audio {
            shown.stale = !shown
                .fingerprint
                .as_ref()
                .is_some_and(|stored| audio.matches_stored(stored));
        }
        if !missing && !shown.superseded && !shown.stale && current.is_none() {
            current = Some(shown);
        } else {
            // Only the current one carries its vectors.
            shown.profile = None;
            previous.push(shown);
        }
    }
    let needs_remeasure = current
        .as_ref()
        .is_some_and(|entry| entry.method_version != Some(METHOD_VERSION));
    Ok(TrackSound {
        track: parent,
        sound_profile: current,
        previous,
        audio: judged.state(),
        audio_note: judged.note(),
        method_version: METHOD_VERSION,
        needs_remeasure,
    })
}

fn list(stems: &Stems, args: &ListArgs, library: &Library<'_>) -> Result<SoundList, ServiceError> {
    let index = (library.index)()?;
    // The newest profile of each track that has not been replaced, stale
    // or not: one read of the Sidecar, no audio.
    let mut newest: HashMap<String, (State, Option<Stored>)> = HashMap::new();
    let rows: Vec<rbl_index::Row> = if args.tracks.is_empty() {
        index
            .open_view(&rbl_index::ViewSpec {
                source: rbl_index::TrackSource::Collection,
                sort: rbl_index::SortColumn::TrackNo,
                descending: false,
                query: String::new(),
                filter: rbl_index::TrackFilter::default(),
            })
            .rows
    } else {
        let mut rows = Vec::new();
        for id in &args.tracks {
            rows.push(index.row_of(id).ok_or_else(|| {
                ServiceError::new(
                    service_codes::TRACK_NOT_FOUND,
                    format!("there is no track {id} in the Library"),
                )
            })?);
        }
        rows
    };
    let live =
        crate::mutant_reads::inspect(stems, |store| store.live_facts_of_kind(SOUND_PROFILE.name))?;
    for fact in live.into_iter().filter(is_ours) {
        newest.entry(fact.track_id.clone()).or_insert_with(|| {
            let stored = header(&fact.value);
            let state = match &stored {
                Some(stored) if stored.method.version == METHOD_VERSION => State::Measured,
                _ => State::Waiting,
            };
            (state, stored)
        });
    }
    let mut tracks = Vec::with_capacity(rows.len());
    for row in rows {
        let at = row as usize;
        let id = index.ids.get(at).copied().unwrap_or(0).to_string();
        let (state, stored) = if let Some((state, stored)) = newest.get(&id) {
            (*state, stored.clone())
        } else {
            // No live profile of the audio as last seen: stale ones, or none.
            match ours(stems, &id)?.into_iter().find(Fact::is_live) {
                Some(fact) => (State::Stale, header(&fact.value)),
                None => (State::Unmeasured, None),
            }
        };
        tracks.push(Listed {
            id,
            title: index.title.get(at).to_owned(),
            artist: index.artist_name(row).to_owned(),
            state,
            model: stored.as_ref().map(|stored| stored.model.clone()),
            method_version: stored.as_ref().map(|stored| stored.method.version),
            windows: stored
                .as_ref()
                .map(|stored| stored.windows.start_seconds.len()),
        });
    }
    let count = |state: State| tracks.iter().filter(|track| track.state == state).count();
    Ok(SoundList {
        total: tracks.len(),
        measured: count(State::Measured),
        waiting: count(State::Waiting),
        stale: count(State::Stale),
        unmeasured: count(State::Unmeasured),
        method_version: METHOD_VERSION,
        tracks,
    })
}

/// Whether two keys mix: the same place on the Camelot wheel, one step
/// either way on the same ring, or the same number on the other ring.
/// `None` when either is not a key on the wheel.
fn keys_compatible(a: &str, b: &str) -> Option<bool> {
    let place = |name: &str| {
        let rank = rbl_index::key::camelot_rank(name);
        (rank < 24).then_some((rank / 2, rank % 2))
    };
    let ((a_number, a_ring), (b_number, b_ring)) = (place(a)?, place(b)?);
    Some(if a_ring == b_ring {
        let apart = (a_number + 12 - b_number) % 12;
        matches!(apart, 0 | 1 | 11)
    } else {
        a_number == b_number
    })
}

/// The names in an artist field, lower case: `A & B`, `A, B`, `A feat. B`.
fn artists(text: &str) -> Vec<String> {
    let mut lower = text.to_lowercase();
    for joiner in [
        " feat. ",
        " feat ",
        " ft. ",
        " featuring ",
        " vs. ",
        " vs ",
        " x ",
        " & ",
        " and ",
    ] {
        lower = lower.replace(joiner, ",");
    }
    lower
        .split(',')
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

fn round(value: f64, places: i32) -> f64 {
    let scale = 10_f64.powi(places);
    let rounded = (value * scale).round() / scale;
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one pass: find the seed, compare every other track, filter, rank"
)]
fn similar(
    stems: &Stems,
    wanted: &Similar,
    library: &Library<'_>,
) -> Result<SimilarTracks, ServiceError> {
    let bad = |message: &str| ServiceError::new(service_codes::BAD_REQUEST, message);
    if wanted
        .bpm_within
        .is_some_and(|percent| !percent.is_finite() || percent < 0.0)
    {
        return Err(bad("bpm_within is a number of percent, zero or more"));
    }
    if wanted
        .window_seconds
        .is_some_and(|seconds| !seconds.is_finite() || seconds < 0.0)
    {
        return Err(bad("window_seconds is a time into the track, in seconds"));
    }
    let index = (library.index)()?;
    let Some(seed_row) = index.row_of(&wanted.id) else {
        return Err(ServiceError::new(
            service_codes::TRACK_NOT_FOUND,
            format!("there is no track {} in the Library", wanted.id),
        ));
    };
    let intensity = crate::intensity_reads::stored_map(stems)?;
    let describe = |row: rbl_index::Row| -> Described {
        let at = row as usize;
        let id = index.ids.get(at).copied().unwrap_or(0).to_string();
        let bpm_x100 = index.bpm_x100.get(at).copied().unwrap_or(0);
        let rating = index.rating.get(at).copied().unwrap_or(0);
        Described {
            intensity: intensity
                .get(&id)
                .filter(|(_, version)| *version == wreckordbox_intensity::METHOD_VERSION)
                .map(|(value, _)| *value),
            id,
            title: index.title.get(at).to_owned(),
            artist: index.artist_name(row).to_owned(),
            bpm: (bpm_x100 > 0).then(|| f64::from(bpm_x100) / 100.0),
            key: index.key_name(row).to_owned(),
            energy: (rating > 0).then_some(rating),
        }
    };

    // The newest current profile of each track, as last recorded.
    let live =
        crate::mutant_reads::inspect(stems, |store| store.live_facts_of_kind(SOUND_PROFILE.name))?;
    let mut profiles: HashMap<String, Stored> = HashMap::new();
    for fact in live.into_iter().filter(is_ours) {
        if let (false, Some(stored)) = (profiles.contains_key(&fact.track_id), header(&fact.value))
        {
            profiles.insert(fact.track_id, stored);
        }
    }
    let seed = describe(seed_row);
    let not_measured = || {
        ServiceError::new(
            codes::SOUND_NOT_MEASURED,
            format!(
                "track {} \"{}\" has no current Sound profile to compare with: `wreckordbox sound measure {}` makes one",
                seed.id, seed.title, seed.id
            ),
        )
    };
    let seed_stored = profiles
        .get(&seed.id)
        .filter(|stored| stored.method.version == METHOD_VERSION)
        .ok_or_else(not_measured)?;
    let seed_profile = SoundProfile::try_from(seed_stored.clone()).map_err(|_| not_measured())?;
    let (query, window_start) = match wanted.window_seconds {
        None => (seed_profile.mean.clone(), None),
        Some(seconds) => {
            let window = seed_profile.window_at(seconds).ok_or_else(|| {
                bad(&format!(
                    "track {} \"{}\" is {:.0} seconds long: there is no window at {seconds} seconds",
                    seed.id, seed.title, seed_profile.seconds
                ))
            })?;
            (window.vector.clone(), Some(window.start_seconds))
        }
    };

    let seed_artists = artists(&seed.artist);
    let (mut compared, mut filtered_out, mut not_comparable, mut unmeasured) = (0, 0, 0, 0);
    let mut results = Vec::new();
    for row in 0..index.len() {
        let row = rbl_index::Row::try_from(row).unwrap_or(rbl_index::Row::MAX);
        if row == seed_row {
            continue;
        }
        let track = describe(row);
        let Some(stored) = profiles.get(&track.id) else {
            unmeasured += 1;
            continue;
        };
        let comparable = stored.method.version == METHOD_VERSION
            && stored.model == seed_stored.model
            && stored.dimensions == seed_stored.dimensions;
        let Some(profile) = comparable
            .then(|| SoundProfile::try_from(stored.clone()).ok())
            .flatten()
        else {
            not_comparable += 1;
            continue;
        };
        // As wholes: mean against mean. One window: against the other
        // track's window most like it.
        let best = if window_start.is_some() {
            profile
                .windows
                .iter()
                .filter_map(|window| {
                    wreckordbox_sound::cosine(&query, &window.vector)
                        .map(|cosine| (cosine, Some(window.start_seconds)))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))
        } else {
            wreckordbox_sound::cosine(&query, &profile.mean).map(|cosine| (cosine, None))
        };
        let Some((similarity, at)) = best else {
            not_comparable += 1;
            continue;
        };
        compared += 1;
        let bpm_difference_percent = match (seed.bpm, track.bpm) {
            (Some(ours), Some(theirs)) => Some(round((theirs - ours) / ours * 100.0, 1)),
            _ => None,
        };
        let key_compatible = keys_compatible(&seed.key, &track.key);
        let kept = wanted.bpm_within.is_none_or(|within| {
            bpm_difference_percent.is_some_and(|percent| percent.abs() <= within)
        }) && (!wanted.key_compatible || key_compatible == Some(true))
            && (!wanted.exclude_artist
                || !artists(&track.artist)
                    .iter()
                    .any(|name| seed_artists.contains(name)));
        if !kept {
            filtered_out += 1;
            continue;
        }
        results.push(SimilarTrack {
            track,
            similarity: round(similarity, 4),
            bpm_difference_percent,
            key_compatible,
            window_start_seconds: at,
        });
    }
    results.sort_by(|a, b| b.similarity.total_cmp(&a.similarity));
    results.truncate(wanted.limit.unwrap_or(DEFAULT_SIMILAR_LIMIT));
    Ok(SimilarTracks {
        track: seed,
        window_start_seconds: window_start,
        model: seed_stored.model.clone(),
        method_version: METHOD_VERSION,
        results,
        compared,
        filtered_out,
        not_comparable,
        unmeasured,
    })
}

#[cfg(test)]
mod tests {
    use super::{artists, keys_compatible};

    #[test]
    fn keys_mix_at_the_same_place_a_step_round_or_across_the_ring() {
        assert_eq!(keys_compatible("8A", "8A"), Some(true));
        assert_eq!(keys_compatible("8A", "9A"), Some(true));
        assert_eq!(keys_compatible("8A", "7A"), Some(true));
        assert_eq!(keys_compatible("12A", "1A"), Some(true));
        assert_eq!(keys_compatible("8A", "8B"), Some(true));
        assert_eq!(keys_compatible("8A", "9B"), Some(false));
        assert_eq!(keys_compatible("8A", "10A"), Some(false));
        assert_eq!(keys_compatible("8A", ""), None);
    }

    #[test]
    fn an_artist_field_is_read_as_its_names() {
        assert_eq!(
            artists("Ada Vale & The Lanterns feat. Mo"),
            ["ada vale", "the lanterns", "mo"]
        );
        assert_eq!(artists(" Ada Vale , Mo "), ["ada vale", "mo"]);
        assert_eq!(artists(""), Vec::<String>::new());
    }
}
