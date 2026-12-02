//! Stable, compact track rows shared by the CLI and MCP presentation layers.
use crate::ServiceError;
use serde_json::Value;

/// Keep the compact fields plus explicitly requested fields, or the full record.
pub fn rows(page: &mut Value, fields: &[String], full: bool) -> Result<(), ServiceError> {
    const CORE: &[&str] = &[
        "id",
        "title",
        "artist",
        "bpm",
        "key",
        "energy",
        "rating",
        "duration_seconds",
        "entry_id",
        "position",
        "needs",
    ];
    const EXTRA: &[&str] = &[
        "album",
        "genre",
        "label",
        "year",
        "prep_colour",
        "colour",
        "colour_id",
        "comment",
        "date_added",
        "play_count",
        "location",
        "file_name",
        "analysed",
        "my_tags",
        "playlists",
        "empty_dimensions",
        "grid",
        "suggestions",
        "intensity",
        "memory_cues",
        "hot_cues",
    ];
    for field in fields {
        if !CORE.contains(&field.as_str()) && !EXTRA.contains(&field.as_str()) {
            return Err(ServiceError::new(
                "bad_request",
                format!(
                    "unknown track field {field:?}; valid fields: {}",
                    CORE.iter()
                        .chain(EXTRA)
                        .copied()
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
    }
    if !full {
        if let Some(tracks) = page["tracks"].as_array_mut() {
            for track in tracks {
                if let Some(object) = track.as_object_mut() {
                    object.retain(|key, _| CORE.contains(&key.as_str()) || fields.contains(key));
                }
            }
        }
    }
    Ok(())
}
