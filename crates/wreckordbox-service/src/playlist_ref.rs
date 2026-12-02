//! One way to name a playlist or a folder, for every command that takes
//! one: its identifier, or its exact name.
//!
//! An identifier is tried first, so a list whose name happens to be a
//! number never hides the list with that identifier. A name that more than
//! one list carries is refused with every candidate, its identifier and
//! where it is in the tree, so the caller can name the one meant.
//!
//! [`canonical`] rewrites the playlist arguments of a request to
//! identifiers before the command is dispatched, so each command's own
//! code (and the Ledger's record of the command) sees identifiers only.

use rbl_index::Playlists;
use serde_json::Value;

use crate::protocol::{codes, Request, ServiceError};

/// The top level of the tree, where a command takes a parent folder.
const ROOT: &str = "root";

/// What [`find`] could not settle.
pub(crate) enum Missed {
    /// No list has that identifier or name.
    NotFound,
    /// More than one list has that name.
    Ambiguous(ServiceError),
}

/// Where a list is: `the top level`, or the folders above it.
fn place(lists: &Playlists, at: usize) -> String {
    let mut folders = Vec::new();
    let mut here = at;
    // A tree is never deeper than its length.
    for _ in 0..lists.len() {
        let Some(&parent) = lists.parent.get(here) else {
            break;
        };
        let parent = parent as usize;
        if parent >= lists.len() || parent == here {
            break;
        }
        folders.push(lists.name(parent).to_owned());
        here = parent;
    }
    if folders.is_empty() {
        "at the top level".to_owned()
    } else {
        folders.reverse();
        format!("in {}", folders.join(" / "))
    }
}

fn kind(lists: &Playlists, at: usize) -> &'static str {
    if lists.is_folder(at) {
        "folder"
    } else if lists.is_smart(at) {
        "intelligent playlist"
    } else {
        "playlist"
    }
}

/// The list `wanted` names: by identifier, else by exact name.
pub(crate) fn find(lists: &Playlists, wanted: &str) -> Result<usize, Missed> {
    let by_id =
        (0..lists.len()).find(|&at| lists.ids.get(at).is_some_and(|id| id.to_string() == wanted));
    if let Some(at) = by_id {
        return Ok(at);
    }
    let named: Vec<usize> = (0..lists.len())
        .filter(|&at| lists.name(at) == wanted)
        .collect();
    match named.as_slice() {
        [] => Err(Missed::NotFound),
        [one] => Ok(*one),
        several => {
            let candidates: Vec<String> = several
                .iter()
                .map(|&at| {
                    format!(
                        "{} ({} {})",
                        lists.ids.get(at).copied().unwrap_or(0),
                        kind(lists, at),
                        place(lists, at)
                    )
                })
                .collect();
            Err(Missed::Ambiguous(ServiceError::new(
                codes::BAD_REQUEST,
                format!(
                    "{} playlists are named {wanted:?}; name one by its identifier: {}",
                    several.len(),
                    candidates.join(", ")
                ),
            )))
        }
    }
}

/// Which arguments of which commands name a playlist or a folder.
fn arguments(command: &str) -> &'static [&'static str] {
    match command {
        "playlists.tracks" => &["id"],
        "playlists.remove" | "playlists.delete" | "playlists.reorder" | "playlists.copy"
        | "playlists.add" | "playlists.rename" | "mutants.create" | "mutants.list" => &["playlist"],
        "playlists.move" => &["playlist", "parent"],
        "playlists.create" | "playlists.create_folder" => &["parent"],
        "sticks.dry_run" | "sticks.load" => &["playlists"],
        _ => &[],
    }
}

/// Whether [`canonical`] has anything to do for `request`.
pub(crate) fn applies(request: &Request) -> bool {
    arguments(&request.command)
        .iter()
        .any(|name| request.args.get(name).is_some_and(|v| !v.is_null()))
}

/// Rewrites the playlist arguments of `request` from names to identifiers.
/// A name no list carries is left as it is: the command says what is
/// missing in its own words.
///
/// # Errors
/// A name more than one list carries, with the candidates.
pub(crate) fn canonical(lists: &Playlists, request: &mut Request) -> Result<(), ServiceError> {
    let resolve = |value: &mut Value| -> Result<(), ServiceError> {
        let Some(wanted) = value.as_str() else {
            return Ok(());
        };
        if wanted == ROOT {
            return Ok(());
        }
        match find(lists, wanted) {
            Ok(at) => {
                if let Some(id) = lists.ids.get(at) {
                    *value = Value::String(id.to_string());
                }
                Ok(())
            }
            Err(Missed::NotFound) => Ok(()),
            Err(Missed::Ambiguous(refused)) => Err(refused),
        }
    };
    for name in arguments(&request.command) {
        match request.args.get_mut(name) {
            Some(Value::Array(items)) => {
                for item in items {
                    resolve(item)?;
                }
            }
            Some(value) => resolve(value)?,
            None => {}
        }
    }
    Ok(())
}
