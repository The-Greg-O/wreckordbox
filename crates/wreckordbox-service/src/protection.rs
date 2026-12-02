//! Library Protection, as the service's clients see it: the DJ's switch
//! that refuses every change to the Library until it is turned off. On by
//! default.
//!
//! The switch and its rule belong to the Library core
//! ([`rbl_library::protection`]): it is kept in a file in the folder the
//! window and the service share, and the core refuses every write while it
//! is on, under the gate that serialises edits, whoever asks. The service
//! only answers `protection.get` and `protection.set` (which turns it
//! through the core) and maps the core's refusal to [`LIBRARY_PROTECTED`].
//! Reading is never refused, and nor is writing to the Sidecar, which is
//! not the Library.

use serde::{Deserialize, Serialize};

use crate::protocol::ServiceError;

pub use rbl_library::protection::{file, read, store, FILE, MESSAGE};

/// The error code of a change refused because Library Protection is on.
pub use crate::protocol::codes::LIBRARY_PROTECTED;

/// The event a service sends its subscribed clients whenever the switch
/// is turned, by whoever; its data is a [`Protection`]. Sent in order; one
/// with a lower `revision` than one already heard is stale.
pub const PROTECTION_CHANGED: &str = "protection_changed";

/// Command names.
pub mod commands {
    /// No arguments; answers a [`Protection`](super::Protection).
    pub const GET: &str = "protection.get";
    /// A [`SetProtection`](super::SetProtection); answers a
    /// [`ProtectionSet`](super::ProtectionSet).
    pub const SET: &str = "protection.set";
}

/// Whether Library Protection is on, and the revision of the change that
/// made it so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Protection {
    pub protect_library: bool,
    #[serde(default)]
    pub revision: u64,
}

impl From<rbl_library::protection::ProtectionState> for Protection {
    fn from(state: rbl_library::protection::ProtectionState) -> Self {
        Self {
            protect_library: state.protect_library,
            revision: state.revision,
        }
    }
}

/// Turn Library Protection on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProtection {
    pub protect_library: bool,
    /// The caller says the DJ asked for exactly this turn (an agent's
    /// `change_protection_off` must say so); kept with its Ledger entry.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dj_asked: bool,
}

/// The Ledger kind of a turn of Library Protection (review 1.2): payload
/// `{"before", "after", "dj_asked"}`, in the caller's Run, not reversible.
pub const LEDGER_KIND: &str = "library_protection";

/// What turning the switch did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtectionSet {
    pub protect_library: bool,
    /// What it was before.
    pub previous: bool,
    /// The revision of this change.
    #[serde(default)]
    pub revision: u64,
}

/// The refusal of a change while protection is on.
#[must_use]
pub fn refusal() -> ServiceError {
    ServiceError::new(LIBRARY_PROTECTED, MESSAGE)
}

/// What an agent is told when a change is refused: turning the switch is
/// the DJ's decision, so the refusal must not read as an instruction to
/// turn it.
pub const AGENT_MESSAGE: &str = "Library Protection is on. Turning it off is the DJ's decision: ask him to turn it off in Preferences, then try again.";

/// The refusal as an agent is told it: the same code, with
/// [`AGENT_MESSAGE`] in place of the DJ's [`MESSAGE`]. Any other error is
/// answered as it is.
#[must_use]
pub fn said_to_agent(mut error: ServiceError) -> ServiceError {
    if error.code == LIBRARY_PROTECTED && error.message.contains(MESSAGE) {
        error.message = error.message.replace(MESSAGE, AGENT_MESSAGE);
    }
    error
}

/// Whether a request's own arguments say its source is an agent: the
/// commands that take no Run on the request carry `source` there.
#[must_use]
pub fn agent_in_arguments(args: &serde_json::Value) -> bool {
    args.get("source")
        .and_then(|source| source.get("kind"))
        .and_then(serde_json::Value::as_str)
        == Some("agent")
}

/// Whether Library Protection is on in `state_dir`: on unless the file
/// says off.
#[must_use]
pub fn is_on(state_dir: &std::path::Path) -> bool {
    read(state_dir).protect_library
}
