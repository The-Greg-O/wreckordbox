//! `wreckordbox assistants propose-only [on|off]`: see and toggle the switch
//! that refuses direct Library edits from `agent:*` sources so assistants
//! record Facts for Review instead.

use clap::Subcommand;
use serde_json::json;
use wreckordbox_service::propose_only::{commands, ProposeOnly, ProposeOnlySet, SetProposeOnly};
use wreckordbox_service::{Client, ServiceError};

#[derive(Subcommand)]
pub enum AssistantsCommands {
    /// Say whether assistants may only propose changes, or turn it on or off.
    ///
    /// When on, every Library edit whose source is `agent:*` is refused with
    /// `propose_only`, directing the assistant to record a Fact for Review
    /// instead. Sidecar writes (Facts, Runs, Decisions) are still allowed, and
    /// edits by `dj`, `tool:*` or the window are unaffected.
    ///
    /// Turning it off is the DJ's own decision; never run `off` unless the DJ
    /// asked for exactly that.
    ProposeOnly {
        #[command(subcommand)]
        command: Option<ProposeOnlyCommands>,
    },
}

#[derive(Subcommand)]
pub enum ProposeOnlyCommands {
    /// Refuse direct Library edits from `agent:*` sources; assistants may only
    /// record Facts for Review. Always safe to run.
    On,
    /// Allow `agent:*` sources to edit the Library directly again (subject to
    /// Library Protection). Only when the DJ asks for exactly that.
    Off,
}

/// What to print for `wreckordbox assistants propose-only [on|off]`.
pub fn run(
    client: &mut Client,
    as_json: bool,
    command: &AssistantsCommands,
) -> Result<String, ServiceError> {
    let AssistantsCommands::ProposeOnly { command } = command;
    let Some(command) = command else {
        let now: ProposeOnly = client.call(commands::GET, json!({}))?;
        return Ok(if as_json {
            json!(now).to_string()
        } else if now.propose_only {
            "Assistants may only propose: direct Library edits from agents are refused.".to_owned()
        } else {
            "Assistants may edit the Library directly (subject to Library Protection).".to_owned()
        });
    };
    let propose_only = matches!(command, ProposeOnlyCommands::On);
    let set: ProposeOnlySet = client.call(
        commands::SET,
        json!(SetProposeOnly {
            propose_only,
            dj_asked: false,
        }),
    )?;
    if as_json {
        return Ok(json!(set).to_string());
    }
    let state = if set.propose_only { "on" } else { "off" };
    Ok(if set.previous == set.propose_only {
        format!("Assistants propose-only was already {state}.")
    } else {
        format!("Assistants propose-only is now {state}.")
    })
}
