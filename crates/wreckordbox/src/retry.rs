//! Which commands are asked once more when the Library service goes away
//! under them (the window restarting): only ones that are certain to
//! change nothing, since the service may have done a change before it
//! went ([`wreckordbox_service::retry`]).

use crate::facts::FactCommands;
use crate::lyrics::LyricsCommands;
use crate::reading::{MyTagCommands, PlaylistCommands};
use crate::review::ReviewCommands;
use crate::{Commands, TrackCommands};

/// Whether `command` only reads. A command not named here is treated as
/// one that may change something, and is never repeated.
pub fn reads_only(command: &Commands) -> bool {
    match command {
        Commands::Status | Commands::History { .. } => true,
        Commands::Tracks { command, .. } => matches!(
            command,
            TrackCommands::List { .. }
                | TrackCommands::Show(_)
                | TrackCommands::FileTags(_)
                | TrackCommands::Query(_)
        ),
        Commands::Mytags { command, .. } => matches!(
            command,
            MyTagCommands::List | MyTagCommands::Show { .. } | MyTagCommands::Tracks { .. }
        ),
        Commands::Playlists { command, .. } => {
            matches!(
                command,
                PlaylistCommands::Tree | PlaylistCommands::Tracks { .. }
            )
        }
        Commands::Cues { command, .. } => !command.edits(),
        Commands::Names { command } => command.reads_only(),
        Commands::Facts { command } => matches!(
            command,
            FactCommands::Show { .. }
                | FactCommands::Stale { .. }
                | FactCommands::Kinds
                | FactCommands::Standing { .. }
        ),
        Commands::Review { command } => {
            matches!(
                command,
                ReviewCommands::Waiting { .. } | ReviewCommands::Rejected { .. }
            )
        }
        Commands::Lyrics { command } => matches!(
            command,
            LyricsCommands::Show { .. }
                | LyricsCommands::List { .. }
                | LyricsCommands::Search { .. }
        ),
        _ => false,
    }
}
