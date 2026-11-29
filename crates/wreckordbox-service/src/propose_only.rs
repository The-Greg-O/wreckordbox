//! "Assistants may only propose": the DJ's switch, off by default, that
//! refuses every Library edit from an `agent:*` source with [`PROPOSE_ONLY`],
//! directing the assistant to record a Fact for Review instead.
//!
//! Kept beside Library Protection in the shared state folder via
//! [`rbl_library::propose_only`]. Enforced at the service's single edit path
//! (`OpenLibrary::change`) under the Library core's edit gate. Sidecar writes,
//! `dj`, `tool:*`, and the window's own edits are unaffected.

use serde::{Deserialize, Serialize};

use crate::protocol::ServiceError;

pub use rbl_library::propose_only::{file, read, store, FILE, MESSAGE};

/// The error code of an `agent:*` Library edit refused while propose-only is on.
pub use crate::protocol::codes::PROPOSE_ONLY;

/// Event sent to subscribed clients whenever the switch is turned.
pub const PROPOSE_ONLY_CHANGED: &str = "propose_only_changed";

/// Command names.
pub mod commands {
    /// No arguments; answers a [`ProposeOnly`](super::ProposeOnly).
    pub const GET: &str = "assistants.propose_only.get";
    /// A [`SetProposeOnly`](super::SetProposeOnly); answers a
    /// [`ProposeOnlySet`](super::ProposeOnlySet).
    pub const SET: &str = "assistants.propose_only.set";
}

/// Whether assistants may only propose, and the revision of the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposeOnly {
    pub propose_only: bool,
    #[serde(default)]
    pub revision: u64,
}

impl From<rbl_library::propose_only::ProposeOnlyState> for ProposeOnly {
    fn from(state: rbl_library::propose_only::ProposeOnlyState) -> Self {
        Self {
            propose_only: state.propose_only,
            revision: state.revision,
        }
    }
}

/// Turn "Assistants may only propose" on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProposeOnly {
    pub propose_only: bool,
    /// Whether the caller declared the DJ asked for this turn; kept in the Ledger.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dj_asked: bool,
}

/// The Ledger kind of a turn of "Assistants may only propose".
pub const LEDGER_KIND: &str = "assistants_propose_only";

/// What turning the switch did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposeOnlySet {
    pub propose_only: bool,
    pub previous: bool,
    #[serde(default)]
    pub revision: u64,
}

/// The refusal of an `agent:*` Library edit while propose-only is on.
#[must_use]
pub fn refusal() -> ServiceError {
    ServiceError::new(PROPOSE_ONLY, MESSAGE)
}
