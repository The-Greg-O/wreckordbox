//! `wreckordbox tracks apply`: many tracks' My Tags and ratings changed
//! from one file.

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::PathBuf;

use clap::Args;
use serde_json::json;
use wreckordbox_service::track_apply::{arguments, Applied, AppliedTrack, Changes, TRACKS_APPLY};
use wreckordbox_service::{codes, Client, ServiceError};

/// `tracks apply`.
#[derive(Args, Debug, Clone)]
pub struct ApplyArgs {
    /// The file of changes (JSON), or `-` for standard input.
    #[arg(value_name = "FILE")]
    file: PathBuf,
    /// Check every change and say what each track would get, writing
    /// nothing.
    #[arg(long)]
    dry_run: bool,
    /// Back up the Library and its Sidecar first. Without it, only a Run
    /// that changes more tracks than the backup threshold is backed up.
    #[arg(long)]
    backup: bool,
    /// Rewrite the comments of the tracks whose tags change, for a Library
    /// whose rekordbox preference Add "`MyTag`" to the "Comments" is on.
    #[arg(long)]
    comments: bool,
}

/// Runs `tracks apply` and answers what to print.
pub fn run(client: &mut Client, as_json: bool, args: &ApplyArgs) -> Result<String, ServiceError> {
    let changes = read(args)?;
    let applied: Applied = client.call(
        TRACKS_APPLY,
        arguments(&changes, args.dry_run, args.backup, args.comments),
    )?;
    if as_json {
        return Ok(json!(applied).to_string());
    }
    Ok(text(&applied))
}

fn read(args: &ApplyArgs) -> Result<Changes, ServiceError> {
    let bad = |message: String| ServiceError::new(codes::BAD_REQUEST, message);
    let (text, named) = if args.file.as_os_str() == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| bad(format!("cannot read standard input: {e}")))?;
        (text, "standard input".to_owned())
    } else {
        let named = args.file.display().to_string();
        let text = std::fs::read_to_string(&args.file)
            .map_err(|e| bad(format!("cannot read {named}: {e}")))?;
        (text, named)
    };
    serde_json::from_str(&text)
        .map_err(|e| bad(format!("{named} is not a file of track changes: {e}")))
}

fn text(applied: &Applied) -> String {
    let total = applied.tracks.len();
    let mut out = if applied.dry_run {
        format!(
            "Dry run: nothing was changed. Would change {} of {total} tracks",
            applied.changed
        )
    } else {
        format!("Changed {} of {total} tracks", applied.changed)
    };
    let _ = write!(
        out,
        ": {} tags added, {} taken off, {} ratings set.",
        applied.tags_added, applied.tags_removed, applied.ratings_changed
    );
    if !applied.created_tags.is_empty() {
        let _ = write!(
            out,
            "\n{}: {}",
            if applied.dry_run {
                "Would create MyTags"
            } else {
                "Created MyTags"
            },
            applied.created_tags.join(", ")
        );
    }
    for track in applied.tracks.iter().filter(|track| track.changed) {
        let _ = write!(out, "\n  {}", line(track));
    }
    let backup = applied.large_run.as_ref().and_then(|run| {
        run["backup"]["path"]
            .as_str()
            .or(run["run_backup"].as_str())
    });
    if let Some(backup) = backup {
        let _ = write!(out, "\nBacked up first: {backup}");
    }
    if let Some(take_back) = &applied.take_back {
        let _ = write!(out, "\n{take_back}");
    }
    out
}

fn line(track: &AppliedTrack) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.extend(track.added.iter().map(|tag| format!("+{tag}")));
    parts.extend(track.removed.iter().map(|tag| format!("-{tag}")));
    if let Some(rating) = track.rating {
        parts.push(format!("rating {} to {}", rating.from, rating.to));
    }
    format!("{} \"{}\": {}", track.id, track.title, parts.join(", "))
}
