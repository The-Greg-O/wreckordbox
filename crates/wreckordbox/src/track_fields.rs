//! Selectable track fields for `tracks show --fields` and `tracks list --fields`.

use serde_json::{Map, Value};
use wreckordbox_service::protocol::codes;
use wreckordbox_service::tracks::TrackRecord;
use wreckordbox_service::ServiceError;

/// Every field name accepted by `--fields`, in the order `tracks show` displays them.
pub const VALID_FIELDS: &[&str] = &[
    "id",
    "title",
    "artist",
    "album",
    "genre",
    "label",
    "year",
    "bpm",
    "key",
    "energy",
    "rating",
    "prep_colour",
    "colour",
    "colour_id",
    "comment",
    "duration_seconds",
    "date_added",
    "play_count",
    "location",
    "file_name",
    "analysed",
    "my_tags",
    "playlists",
    "memory_cues",
    "hot_cues",
];

/// Validates every requested field name. An unknown or empty name fails with
/// `bad_request` listing all valid names.
pub fn validate(fields: &[String]) -> Result<(), ServiceError> {
    for field in fields {
        if !VALID_FIELDS.contains(&field.as_str()) {
            return Err(ServiceError::new(
                codes::BAD_REQUEST,
                format!(
                    "unknown track field {field:?}; valid fields: {}",
                    VALID_FIELDS.join(", ")
                ),
            ));
        }
    }
    Ok(())
}

/// Keeps only the requested fields of `record` as a JSON object.
pub fn project_json(record: &TrackRecord, fields: &[String]) -> Value {
    let full = serde_json::to_value(record).unwrap_or(Value::Null);
    let Some(object) = full.as_object() else {
        return Value::Object(Map::new());
    };
    let mut out = Map::new();
    for field in fields {
        if let Some(value) = object.get(field) {
            out.insert(field.clone(), value.clone());
        }
    }
    Value::Object(out)
}

/// One track, a selected field to a line, in the order requested.
pub fn single_text(record: &TrackRecord, fields: &[String]) -> String {
    let rows: Vec<(&str, String)> = fields
        .iter()
        .map(|field| (single_label(field), cell_value(record, field, true)))
        .collect();
    let width = rows
        .iter()
        .map(|(name, _)| name.chars().count())
        .max()
        .unwrap_or(0);
    rows.iter()
        .map(|(name, value)| format!("{name:<width$}  {value}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Multiple tracks as an aligned table with one column per requested field.
pub fn table_text(records: &[TrackRecord], fields: &[String]) -> String {
    let mut rows: Vec<Vec<String>> = vec![fields
        .iter()
        .map(|field| column_header(field).to_owned())
        .collect()];
    rows.extend(records.iter().map(|record| {
        fields
            .iter()
            .map(|field| cell_value(record, field, false))
            .collect()
    }));
    let widths: Vec<usize> = (0..fields.len())
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(column))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    rows.iter()
        .map(|row| {
            let line: Vec<String> = row
                .iter()
                .zip(&widths)
                .map(|(cell, &width)| format!("{cell:<width$}"))
                .collect();
            line.join("  ").trim_end().to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A `tracks list --fields` table with the truncation notice when cut by `--limit`.
pub fn list_table_text(records: &[TrackRecord], total: usize, fields: &[String]) -> String {
    if total == 0 {
        return "No tracks.".to_owned();
    }
    let mut text = table_text(records, fields);
    if records.len() < total {
        use std::fmt::Write as _;
        let _ = write!(
            text,
            "\nShowing {} of {total} tracks; raise --limit to see more.",
            records.len(),
        );
    }
    text
}

fn single_label(field: &str) -> &'static str {
    match field {
        "id" => "ID",
        "title" => "Title",
        "artist" => "Artist",
        "album" => "Album",
        "genre" => "Genre",
        "label" => "Label",
        "year" => "Year",
        "bpm" => "BPM",
        "key" => "Key",
        "energy" => "Energy",
        "rating" => "Rating",
        "prep_colour" => "Prep colour",
        "colour" => "Colour",
        "colour_id" => "Colour ID",
        "comment" => "Comment",
        "duration_seconds" => "Duration",
        "date_added" => "Date added",
        "play_count" => "Play count",
        "location" => "Location",
        "file_name" => "File name",
        "analysed" => "Analysed",
        "my_tags" => "MyTags",
        "playlists" => "Playlists",
        "memory_cues" => "Memory cues",
        "hot_cues" => "Hot cues",
        _ => "Field",
    }
}

fn column_header(field: &str) -> &'static str {
    match field {
        "id" => "ID",
        "title" => "TITLE",
        "artist" => "ARTIST",
        "album" => "ALBUM",
        "genre" => "GENRE",
        "label" => "LABEL",
        "year" => "YEAR",
        "bpm" => "BPM",
        "key" => "KEY",
        "energy" => "ENERGY",
        "rating" => "RATING",
        "prep_colour" => "PREP COLOUR",
        "colour" => "COLOUR",
        "colour_id" => "COLOUR ID",
        "comment" => "COMMENT",
        "duration_seconds" => "DURATION",
        "date_added" => "DATE ADDED",
        "play_count" => "PLAY COUNT",
        "location" => "LOCATION",
        "file_name" => "FILE NAME",
        "analysed" => "ANALYSED",
        "my_tags" => "MYTAGS",
        "playlists" => "PLAYLISTS",
        "memory_cues" => "MEMORY CUES",
        "hot_cues" => "HOT CUES",
        _ => "FIELD",
    }
}

fn cell_value(track: &TrackRecord, field: &str, single: bool) -> String {
    match field {
        "id" => track.id.clone(),
        "title" => or_dash(&track.title),
        "artist" => or_dash(&track.artist),
        "album" => or_dash(&track.album),
        "genre" => or_dash(&track.genre),
        "label" => or_dash(&track.label),
        "year" => dash_or(track.year),
        "bpm" => track
            .bpm
            .map_or_else(|| "-".to_owned(), |bpm| format!("{bpm:.2}")),
        "key" => or_dash(&track.key),
        "energy" => dash_or(track.energy),
        "rating" => {
            if single {
                match track.rating {
                    1 => "1 star".to_owned(),
                    count => format!("{count} stars"),
                }
            } else {
                track.rating.to_string()
            }
        }
        "prep_colour" => dash_or(track.prep_colour.as_ref()),
        "colour" => {
            if single {
                track.colour.as_ref().map_or_else(
                    || "-".to_owned(),
                    |name| format!("{name} ({})", track.colour_id),
                )
            } else {
                dash_or(track.colour.as_ref())
            }
        }
        "colour_id" => track.colour_id.to_string(),
        "comment" => or_dash(&track.comment),
        "duration_seconds" => format!(
            "{}:{:02}",
            track.duration_seconds / 60,
            track.duration_seconds % 60
        ),
        "date_added" => dash_or(track.date_added.as_ref()),
        "play_count" => track.play_count.to_string(),
        "location" => or_dash(&track.location),
        "file_name" => or_dash(&track.file_name),
        "analysed" => if track.analysed { "yes" } else { "no" }.to_owned(),
        "my_tags" => or_dash(
            &track
                .my_tags
                .iter()
                .map(|tag| format!("{}: {}", tag.category, tag.tag))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        "playlists" => or_dash(
            &track
                .playlists
                .iter()
                .map(|playlist| playlist.name.clone())
                .collect::<Vec<_>>()
                .join(", "),
        ),
        "memory_cues" => dash_or(track.memory_cues),
        "hot_cues" => dash_or(track.hot_cues),
        _ => "-".to_owned(),
    }
}

fn dash_or<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| value.to_string())
}

fn or_dash(text: &str) -> String {
    if text.is_empty() {
        "-".to_owned()
    } else {
        text.to_owned()
    }
}
