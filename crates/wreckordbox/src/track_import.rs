//! `wreckordbox tracks import`: audio files added to the Library where
//! they stand, with an answer for each file.

use std::fmt::Write as _;
use std::path::PathBuf;

use clap::Args;
use serde_json::json;
use wreckordbox_service::track_import::{outcomes, Import, Imported, ImportedFile, TRACKS_IMPORT};
use wreckordbox_service::{Client, ServiceError};

/// `tracks import`.
#[derive(Args, Debug, Clone)]
pub struct ImportArgs {
    /// Audio files, or folders to walk for the audio files under them
    /// (hidden files and folders, and links inside a folder, are left
    /// out). A path relative to where the command is run is resolved here.
    /// A file or folder named twice is answered once.
    #[arg(value_name = "PATH", required = true)]
    paths: Vec<PathBuf>,
    /// Say what an import would do, importing nothing and writing nothing.
    #[arg(long)]
    dry_run: bool,
}

/// Runs `tracks import` and answers what to print.
pub fn run(client: &mut Client, as_json: bool, args: &ImportArgs) -> Result<String, ServiceError> {
    // The service does not know where this command was run.
    let absolute: Vec<PathBuf> = args
        .paths
        .iter()
        .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.clone()))
        .collect();
    // A path that is not Unicode cannot be sent as the path it is: it is
    // sent as it reads and marked, so that it is answered and never opened.
    let not_representable = absolute
        .iter()
        .enumerate()
        .filter(|(_, path)| path.to_str().is_none())
        .map(|(at, _)| at)
        .collect();
    let paths = absolute
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let imported: Imported = client.call(
        TRACKS_IMPORT,
        json!(Import {
            paths,
            dry_run: args.dry_run,
            not_representable,
        }),
    )?;
    if as_json {
        return Ok(json!(imported).to_string());
    }
    Ok(text(&imported))
}

fn text(imported: &Imported) -> String {
    let total = imported.files.len();
    let files = if total == 1 { "file" } else { "files" };
    let mut out = if imported.dry_run {
        format!(
            "Dry run: nothing was imported. Would import {} of {total} {files}",
            imported.would_import
        )
    } else {
        format!("Imported {} of {total} {files}", imported.imported)
    };
    let mut tail = Vec::new();
    if imported.already_in_library > 0 {
        tail.push(format!(
            "{} already in the Library",
            imported.already_in_library
        ));
    }
    if imported.skipped > 0 {
        tail.push(format!("{} skipped", imported.skipped));
    }
    if !tail.is_empty() {
        let _ = write!(out, "; {}", tail.join(", "));
    }
    out.push('.');
    for file in &imported.files {
        let _ = write!(out, "\n{}", line(file));
        for copy in &file.likely_copies {
            let mix = if copy.mix_name.is_empty() {
                String::new()
            } else {
                format!(" ({})", copy.mix_name)
            };
            let _ = write!(
                out,
                "\n    likely another copy of track {} \"{}\"{mix} by {}, {}:{:02}{}",
                copy.id,
                copy.title,
                copy.artist,
                copy.duration_seconds / 60,
                copy.duration_seconds % 60,
                if copy.same_mix {
                    ", the same mix"
                } else {
                    ", another mix or length"
                }
            );
        }
    }
    if imported.imported > 0 || imported.would_import > 0 {
        let _ = write!(out, "\n{}\n{}", imported.not_analysed, imported.take_back);
    }
    if let Some(warning) = &imported.warning {
        let _ = write!(out, "\nWarning: {warning}");
    }
    out
}

fn line(file: &ImportedFile) -> String {
    let named = || {
        let title = file.title.as_deref().unwrap_or_default();
        match file.artist.as_deref().filter(|artist| !artist.is_empty()) {
            Some(artist) => format!("\"{title}\" by {artist}"),
            None => format!("\"{title}\""),
        }
    };
    let id = file.id.as_deref().unwrap_or("-");
    match file.outcome.as_str() {
        outcomes::IMPORTED => format!("  imported track {id} {}: {}", named(), file.path),
        outcomes::WOULD_IMPORT => format!("  would import {}: {}", named(), file.path),
        outcomes::ALREADY_IN_LIBRARY => {
            format!(
                "  already in the Library as track {id} {}: {}{}",
                named(),
                file.path,
                file.note
                    .as_deref()
                    .map(|note| format!(" ({note})"))
                    .unwrap_or_default()
            )
        }
        _ => format!(
            "  skipped ({}): {}: {}",
            file.code.as_deref().unwrap_or_default(),
            file.path,
            file.reason.as_deref().unwrap_or_default()
        ),
    }
}
