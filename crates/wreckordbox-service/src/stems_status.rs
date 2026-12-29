//! Whether a track has Stems, for a reader that must not write (wbx-67).
//!
//! A window that asks each time the DJ loads a track must not write
//! anything by asking, so `stems.status` reads only: it compares the
//! track's audio with the recorded sets (staleness as the audio says now,
//! not as last stored), and leaves every set as it was. A Sidecar never
//! made stays unmade; the answer is then "none". `stems.show` reads the
//! same way since wbx-t3p (`stems_show`).
//!
//! It does not read the audio itself either (wbx-2ce): what the file holds
//! is asked of `audio_check`, which answers from kept evidence or reads in
//! the background. Until that is known the answer is the sets as last
//! recorded with `audio: "unchecked"`: a disk that does not answer makes
//! no Stems stale and no track's audio missing.
//!
//! It also says which track is being separated now, by any client, so a
//! window that did not start the separation (or was reloaded) can show it.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::audio_check::{Audio, AudioState, Patience};
use crate::protocol::{codes as service_codes, Request, ServiceError};
use crate::stems::{Parent, ParentAudio, StemSet, Stems, TrackId};

/// The command's name.
pub const STEMS_STATUS: &str = "stems.status";

/// What a track's Stems are now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StemsState {
    /// No Stems at all, or none whose files are still there.
    None,
    /// Stems made from the audio the track has now.
    Current,
    /// Stems made from audio the track no longer has (marked stale, or
    /// of another fingerprint).
    Stale,
}

/// Why the track's Stems cannot be judged now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unavailable {
    pub code: String,
    pub message: String,
}

/// What `stems.status` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StemsStatus {
    pub track: Parent,
    pub state: StemsState,
    /// When the set the state describes was recorded (ms since the epoch).
    pub made_at: Option<i64>,
    /// The Fact of that set.
    pub fact_id: Option<i64>,
    /// The track being separated now, by any client; `null` when none.
    pub separating: Option<String>,
    /// Why the state could not be read in full: the track's audio is
    /// missing (its Stems cannot be told current or stale), or the Sidecar
    /// is refused (on a protected Stick) or failed.
    pub unavailable: Option<Unavailable>,
    /// Whether `state` was compared with the audio the file holds now;
    /// `unchecked` when the disk has not answered or the file is being read
    /// in the background: `state` is then as last recorded.
    #[serde(default)]
    pub audio: AudioState,
    /// Why nothing can be separated on this computer: the separation
    /// engine's program is not there. `null` when it is. The engine is not
    /// run to find out, so one that is there can still fail when asked.
    #[serde(default)]
    pub engine_missing: Option<String>,
}

/// Answers `stems.status`. Writes nothing.
pub(crate) fn answer(
    stems: &Arc<Stems>,
    request: &Request,
    lookup: &dyn Fn(&str) -> Result<ParentAudio, ServiceError>,
) -> Result<Value, ServiceError> {
    let track: TrackId = serde_json::from_value(request.args.clone()).map_err(|e| {
        ServiceError::new(
            service_codes::BAD_REQUEST,
            format!("bad arguments to {}: {e}", request.command),
        )
    })?;
    let found = lookup(&track.id)?;
    serde_json::to_value(status(stems, &found, Patience::of(&request.args)))
        .map_err(|e| ServiceError::new(service_codes::SERVICE_FAILED, e.to_string()))
}

fn status(stems: &Stems, found: &ParentAudio, patience: Patience) -> StemsStatus {
    let mut answer = StemsStatus {
        track: found.parent().clone(),
        state: StemsState::None,
        made_at: None,
        fact_id: None,
        separating: stems.separating(),
        unavailable: None,
        audio: AudioState::Checked,
        engine_missing: stems.engine_missing(),
    };
    let unavailable = |error: ServiceError| Unavailable {
        code: error.code,
        message: error.message,
    };
    let judged = stems
        .audio
        .judge(&found.parent().id, found.path(), patience);
    answer.audio = judged.state();
    // Read without the Sidecar's writer (the writer's own connection when
    // it is open, else an immutable snapshot): nothing is opened, made or
    // written, so a Sidecar kept on a Stick, protected or not, is read and
    // left as it is (wbx-45.14).
    let dir = stems.sidecar_dir().to_path_buf();
    let sets: Vec<StemSet> =
        match crate::mutant_reads::inspect(stems, |store| store.stem_facts(&found.parent().id)) {
            Ok(facts) => facts
                .into_iter()
                .filter_map(|fact| StemSet::from_fact(&dir, fact))
                .collect(),
            Err(error) => {
                answer.unavailable = Some(unavailable(error));
                return answer;
            }
        };
    let parent = found.parent();
    let audio = match judged {
        Audio::Known(audio) => Some(audio),
        // Not compared yet: the sets as last recorded, said to be so.
        Audio::Unchecked(_) => None,
        Audio::Missing => {
            answer.unavailable = Some(unavailable(ServiceError::new(
                crate::stems::codes::TRACK_FILE_MISSING,
                format!(
                    "the audio file of track {} \"{}\" is missing: there is no {}",
                    parent.id,
                    parent.title,
                    found.path().display()
                ),
            )));
            return answer;
        }
        Audio::Unreadable(why) => {
            answer.unavailable = Some(unavailable(ServiceError::new(
                crate::stems::codes::TRACK_FILE_MISSING,
                format!(
                    "the audio file of track {} \"{}\" cannot be read: {why}",
                    parent.id, parent.title
                ),
            )));
            return answer;
        }
    };
    // Staleness as the audio says now, not as last stored (wbx-t3p).
    let sets: Vec<StemSet> = sets
        .into_iter()
        .map(|set| crate::stems_show::as_now(set, audio.as_ref()))
        .collect();
    let of_this_audio = |set: &StemSet| {
        audio
            .as_ref()
            .is_none_or(|audio| audio.matches_stored(&set.fingerprint))
    };
    let describe = |answer: &mut StemsStatus, set: &StemSet, state| {
        answer.state = state;
        answer.made_at = Some(set.recorded_at);
        answer.fact_id = Some(set.fact_id);
    };
    // Newest first: the newest current set of this audio with its files.
    if let Some(set) = sets
        .iter()
        .find(|set| set.is_current() && of_this_audio(set) && set.audio_present())
    {
        describe(&mut answer, set, StemsState::Current);
    } else if let Some(set) = sets
        .iter()
        .find(|set| set.stale || (!set.superseded && !of_this_audio(set)))
    {
        describe(&mut answer, set, StemsState::Stale);
    }
    answer
}
