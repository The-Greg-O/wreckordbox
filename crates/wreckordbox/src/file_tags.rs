//! `tracks file-tags`: read every raw tag frame/field and an interpreted
//! summary from one or more tracks' audio files.

use std::fmt::Write as _;

use clap::Args;
use serde_json::json;
use wreckordbox_service::file_tags::{
    FileTagsResponse, TrackFileTags, MAX_TRACKS, TRACKS_FILE_TAGS,
};
use wreckordbox_service::file_tags_read::FieldValue;
use wreckordbox_service::{Client, ServiceError};

#[derive(Args)]
pub struct FileTagsArgs {
    /// One or more track identifiers (at most 50 per call).
    #[arg(required = true, num_args = 1.., value_name = "ID")]
    ids: Vec<String>,
    /// Omit raw tag frames and report only the interpreted summary.
    #[arg(long)]
    summary_only: bool,
}

/// Runs `tracks file-tags` and formats its output (text or JSON).
pub fn run(
    client: &mut Client,
    args: &FileTagsArgs,
    as_json: bool,
) -> Result<String, ServiceError> {
    if args.ids.len() > MAX_TRACKS {
        return Err(ServiceError::new(
            wreckordbox_service::protocol::codes::BAD_REQUEST,
            format!(
                "at most {MAX_TRACKS} tracks per call (got {}); split into smaller batches",
                args.ids.len()
            ),
        ));
    }
    let response: FileTagsResponse = client.call(
        TRACKS_FILE_TAGS,
        json!({
            "ids": args.ids,
            "raw": !args.summary_only,
        }),
    )?;
    if as_json {
        return Ok(json!(response).to_string());
    }
    Ok(render_text(&response))
}

fn render_text(response: &FileTagsResponse) -> String {
    let mut out = String::new();
    for (idx, track) in response.tracks.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        render_track(&mut out, track);
    }
    out
}

fn render_track(out: &mut String, track: &TrackFileTags) {
    if let Some(err) = &track.error {
        let _ = writeln!(
            out,
            "Track {}: error [{}] {}",
            track.id, err.code, err.message
        );
        if let Some(path) = &track.path {
            if !path.is_empty() {
                let _ = writeln!(out, "  path: {path}");
            }
        }
        return;
    }
    let format = track.format.as_deref().unwrap_or("unknown");
    let read_from = track.read_from.as_deref().unwrap_or("original");
    let tags = track
        .tag_formats
        .as_deref()
        .filter(|list| !list.is_empty())
        .map_or_else(|| "no tags".to_owned(), |list| list.join(", "));
    let _ = writeln!(out, "Track {} ({format}, {tags}, {read_from})", track.id);
    if let Some(path) = &track.path {
        let _ = writeln!(out, "  path: {path}");
    }
    if let Some(summary) = &track.summary {
        let _ = writeln!(out, "  Summary:");
        write_opt(out, "title", summary.title.as_ref());
        if let Some(artists) = &summary.artists {
            let _ = writeln!(
                out,
                "    artists: {} [{}]",
                artists.value.join(", "),
                artists.from
            );
        }
        if let Some(remixers) = &summary.remixers {
            let _ = writeln!(
                out,
                "    remixers: {} [{}]",
                remixers.value.join(", "),
                remixers.from
            );
        }
        write_opt(out, "album", summary.album.as_ref());
        write_opt(out, "label", summary.label.as_ref());
        write_opt(out, "catalogue_number", summary.catalogue_number.as_ref());
        write_opt(out, "genre", summary.genre.as_ref());
        write_opt(out, "isrc", summary.isrc.as_ref());
        write_opt(out, "release_date", summary.release_date.as_ref());
        write_opt(
            out,
            "original_release_date",
            summary.original_release_date.as_ref(),
        );
        write_opt(out, "key", summary.key.as_ref());
        write_opt(out, "bpm", summary.bpm.as_ref());
        write_opt(out, "comment", summary.comment.as_ref());
        if let Some(dur) = &summary.duration_seconds {
            let _ = writeln!(out, "    duration_seconds: {:.2} [{}]", dur.value, dur.from);
        }
        if summary.artwork.present {
            let from = summary.artwork.from.as_deref().unwrap_or("embedded");
            let _ = writeln!(
                out,
                "    artwork: {} ({}) [{from}]",
                summary.artwork.count,
                summary.artwork.items.join(", ")
            );
        } else {
            let _ = writeln!(out, "    artwork: none");
        }
        if !summary.shop_ids.is_empty() {
            for shop in &summary.shop_ids {
                let _ = writeln!(
                    out,
                    "    shop_id: {} {}={} [{}]",
                    shop.shop, shop.kind, shop.value, shop.from
                );
            }
        }
    }
    if let Some(raw) = &track.raw {
        let _ = writeln!(out, "  Raw frames ({}):", raw.len());
        for frame in raw {
            match &frame.description {
                Some(desc) => {
                    let _ = writeln!(
                        out,
                        "    [{}] {} ({desc}): {}",
                        frame.container, frame.id, frame.value
                    );
                }
                None => {
                    let _ = writeln!(
                        out,
                        "    [{}] {}: {}",
                        frame.container, frame.id, frame.value
                    );
                }
            }
        }
    }
}

fn write_opt(out: &mut String, name: &str, field: Option<&FieldValue<String>>) {
    if let Some(f) = field {
        let _ = writeln!(out, "    {name}: {} [{}]", f.value, f.from);
    }
}
