//! The messages on the service's socket: one JSON object per line.
//!
//! A client sends a [`Request`]; the service answers with a [`Response`]
//! carrying the same `id`. A client that has sent the `subscribe` command is
//! also sent [`Event`]s, which carry no `id`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Raised when a message's meaning changes; reported by `status`.
pub const PROTOCOL_VERSION: u32 = 1;

/// The names of the commands the service answers.
pub mod commands {
    /// Reports the service and the Library it has open; answers a
    /// [`Status`](super::Status).
    pub const STATUS: &str = "status";
    /// Asks for [`Event`](super::Event)s on this connection from now on.
    pub const SUBSCRIBE: &str = "subscribe";
    /// Lists tracks in the Library: takes a [`TrackQuery`](super::TrackQuery),
    /// answers a [`TrackList`](super::TrackList).
    pub const TRACKS_LIST: &str = "tracks.list";
    /// Sets one track's rating: takes a [`RateTrack`](super::RateTrack),
    /// answers a [`RatedTrack`](super::RatedTrack), and sends every
    /// subscribed client a [`LIBRARY_CHANGED`](super::events::LIBRARY_CHANGED)
    /// event.
    pub const TRACKS_RATE: &str = "tracks.rate";
    /// Asks a service running by itself to stop and let go of the Library,
    /// so a front end can host the service instead. Answers `{}` and then
    /// closes every connection. A service hosted by the window answers
    /// [`STOP_REFUSED`](super::codes::STOP_REFUSED).
    pub const STOP: &str = "stop";
}

/// The names of the events the service sends.
pub mod events {
    /// The Library changed: `data` is a
    /// [`LibraryChanged`](super::LibraryChanged).
    pub const LIBRARY_CHANGED: &str = "library_changed";
}

/// The stable codes an error carries. A client decides on the code and shows
/// the message.
pub mod codes {
    /// No Library where one is configured.
    pub const LIBRARY_MISSING: &str = "library_missing";
    /// Library Protection is on, so nothing that changes the Library is
    /// done; the message is the window's own. See
    /// [`protection`](crate::protection).
    pub const LIBRARY_PROTECTED: &str = "library_protected";
    /// "Assistants may only propose" is on, so direct Library edits from
    /// `agent:*` sources are refused; the assistant should record a Fact for
    /// Review instead. See [`propose_only`](crate::propose_only).
    pub const PROPOSE_ONLY: &str = "propose_only";
    /// The Stick is protected (wbx-45.11): nothing is written to it until
    /// the DJ unlocks it, in the window or with `wreckordbox stick unlock`.
    pub const STICK_PROTECTED: &str = "stick_protected";
    /// Long background work (stem separation, Intensity measurement) is
    /// refused for a Sidecar kept on a Stick, locked or not (wbx-45.14).
    pub const SIDECAR_ON_STICK: &str = "sidecar_on_stick";
    /// The Library's database is locked by another program.
    pub const LIBRARY_LOCKED: &str = "library_locked";
    /// The Library is there and cannot be read as one.
    pub const LIBRARY_DAMAGED: &str = "library_damaged";
    /// Another service already has this Library.
    pub const SERVICE_ALREADY_RUNNING: &str = "service_already_running";
    /// No service answers on the socket.
    pub const SERVICE_NOT_RUNNING: &str = "service_not_running";
    /// A service could not be started, or stopped answering.
    pub const SERVICE_FAILED: &str = "service_failed";
    /// The runtime directory cannot hold the socket.
    pub const RUNTIME_DIR_UNUSABLE: &str = "runtime_dir_unusable";
    /// The service does not know the command.
    pub const UNKNOWN_COMMAND: &str = "unknown_command";
    /// A message that is not valid for this protocol.
    pub const BAD_REQUEST: &str = "bad_request";
    /// The Library has no track with that identifier.
    pub const TRACK_NOT_FOUND: &str = "track_not_found";
    /// A rating that is not a whole number of stars from 0 to 5.
    pub const INVALID_RATING: &str = "invalid_rating";
    /// A write guard refused the edit: rekordbox is running, a restore is
    /// unfinished, or a test tried to write to a real Library. Nothing was
    /// changed.
    pub const WRITE_REFUSED: &str = "write_refused";
    /// The window hosting the service is still reading the Library. Try
    /// again in a moment.
    pub const LIBRARY_LOADING: &str = "library_loading";
    /// The service is hosted by the window, which stops it by closing.
    pub const STOP_REFUSED: &str = "stop_refused";
    /// A stop asked only for an idle service (`stop` with `if_idle`, before
    /// a copy of the Library is made, wbx-689) found it working: a Run,
    /// a separation or a Stick load is under way, or another client is
    /// connected. Nothing was stopped. Also a service that could not start
    /// in time because the Stick its Library is kept on was being written,
    /// loaded, locked or ejected: nothing was started.
    pub const SERVICE_BUSY: &str = "service_busy";
    /// A restore that stopped midway could not be finished or rolled back,
    /// so neither the Library nor the Sidecar is opened. The message says
    /// why.
    pub const RESTORE_UNFINISHED: &str = "restore_unfinished";
    /// A restore was refused before anything was changed: the backup is
    /// damaged or another Library's, the Library is in use, rekordbox is
    /// running. The message says which.
    pub const RESTORE_REFUSED: &str = "restore_refused";
    /// A restore failed while it ran; it put back what it had changed,
    /// unless the message says otherwise.
    pub const RESTORE_FAILED: &str = "restore_failed";
    /// A restore's files are in place, and the Ledger entry recording it
    /// could not be written. Its journal stays, the Library is not opened
    /// for edits, and the next owner tries again.
    pub const RESTORE_UNRECORDED: &str = "restore_unrecorded";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub command: String,
    #[serde(default)]
    pub args: Value,
    /// For a command that edits the Library: the Run its changes belong
    /// to, or who they are by. See [`crate::ledger::RunArg`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<crate::ledger::RunArg>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    #[serde(flatten)]
    pub outcome: Outcome,
    /// The Run the command's changes are in, when it edited the Library
    /// or joined a Run: a `Run` as `runs.start` answers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Value>,
}

/// `"result": …` or `"error": {"code": …, "message": …}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Result(Value),
    Error(ServiceError),
}

/// Something that happened in the service, pushed to subscribed clients:
/// `{"event": "<name>", "data": {…}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub event: String,
    #[serde(default)]
    pub data: Value,
}

/// Why a command, or reaching the service at all, failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceError {
    /// One of [`codes`]; stable across releases.
    pub code: String,
    /// For a person; may change.
    pub message: String,
}

impl ServiceError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ServiceError {}

/// What `status` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Always true: a service that is not running does not answer.
    pub running: bool,
    pub pid: u32,
    pub version: String,
    pub protocol: u32,
    pub library: LibraryStatus,
    pub socket: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryStatus {
    /// The Library's `master.db`.
    pub path: PathBuf,
    /// Tracks in the Library, not counting deleted ones.
    pub tracks: u32,
}

/// The arguments of `tracks.list`. Every one may be left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackQuery {
    /// Text to search for, as typed into the window's search box: every
    /// word must appear somewhere in the track's details. Empty matches
    /// every track.
    #[serde(default)]
    pub filter: String,
    /// The most tracks to return; [`DEFAULT_TRACK_LIMIT`] when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    /// Only tracks missing any of these Intake needs:
    /// `energy`, `prep-colour`, `tags`, `hot-cues`, `grid`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// Only tracks with no Energy (rating 0).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unrated: bool,
    /// Return full track records instead of the default six-field rows, so a
    /// client can project any field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
}

/// How many tracks `tracks.list` returns when the client names no limit:
/// enough to browse, few enough that a large Library does not flood the
/// caller.
pub const DEFAULT_TRACK_LIMIT: usize = 50;

/// What `tracks.list` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackList {
    /// In the collection's own order, as the window lists them.
    pub tracks: Vec<Track>,
    /// How many tracks matched, which is more than were returned when the
    /// limit cut the list short.
    pub total: usize,
}

/// What `tracks.list` answers when `full` is set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FullTrackList {
    /// In the collection's own order, as full track records.
    pub tracks: Vec<crate::tracks::TrackRecord>,
    /// How many tracks matched before `limit`.
    pub total: usize,
}

/// One track, as a row of the window's track list shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// The track's identifier in the Library; what an edit names it by.
    pub id: String,
    pub title: String,
    /// Empty when the track has none.
    pub artist: String,
    /// Beats per minute; `null` for a track with no tempo.
    pub bpm: Option<f64>,
    /// As the Library spells it, for example `8A`; empty when not analysed.
    pub key: String,
    /// Stars, 0 to 5.
    pub rating: u8,
}

/// The arguments of `tracks.rate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateTrack {
    /// The track's identifier, as `tracks.list` gives it.
    pub id: String,
    /// Stars, 0 to 5; 0 clears the rating.
    pub rating: u8,
    /// A deliberate hand set (wbx-26): a track that already has `rating` is
    /// the DJ's assertion of it, recorded when the command is the DJ's.
    /// Without it, a rating the track already has records nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub assert: bool,
}

/// What `tracks.rate` answers: the track, and its rating before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatedTrack {
    pub id: String,
    pub title: String,
    /// Stars the track has now.
    pub rating: u8,
    /// Stars it had before this edit.
    pub previous_rating: u8,
    /// The Library's generation after the edit, as the change event carries
    /// it.
    pub generation: u32,
}

/// The data of a [`events::LIBRARY_CHANGED`] event: what the window's own
/// change events carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryChanged {
    /// Which kind of data was touched.
    pub kind: ChangeKind,
    /// The generation the Library is at now. Rows a client fetched under an
    /// older one are stale.
    pub generation: u32,
}

/// Which kind of data a change touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// Anything a list of tracks or the tree shows: every open list is
    /// stale. The window's `library:changed`.
    Library,
    /// Only the Tag List, under the same generation. The window's
    /// `tag-list:changed`.
    TagList,
}

impl LibraryChanged {
    /// The event that carries this change.
    #[must_use]
    pub fn event(self) -> Event {
        Event {
            event: events::LIBRARY_CHANGED.to_owned(),
            data: serde_json::json!(self),
        }
    }
}
