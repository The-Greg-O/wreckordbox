//! `tracks show` and `tracks query`: one track in full, and tracks selected
//! by any of their fields.
#![allow(
    clippy::doc_markdown,
    reason = "these comments are the command's help, where MyTag is a word, not code"
)]

use std::fmt::Write as _;

use clap::{Args, ValueEnum};
use serde_json::json;
use wreckordbox_service::protocol::codes;
use wreckordbox_service::track_filter::MyTagPick;
use wreckordbox_service::tracks::{
    TrackId, TrackPage, TrackRecord, TrackSelection, DEFAULT_PAGE_LIMIT, TRACKS_GET, TRACKS_QUERY,
};
use wreckordbox_service::{Client, ServiceError};

#[derive(Args)]
pub struct ShowArgs {
    /// One or more track identifiers: the ID column of `tracks list` and
    /// `tracks query`.
    #[arg(value_name = "ID", required = true, num_args = 1..)]
    ids: Vec<String>,
    /// Only these fields, separated by commas (in both text and `--json`).
    #[arg(long, value_delimiter = ',', value_name = "FIELDS")]
    fields: Vec<String>,
}

/// A number or a date is one value (`2021`) or an inclusive range
/// (`2019..2021`, `2019..`, `..2021`).
#[derive(Args)]
pub struct QueryArgs {
    /// Compact JSON rows (id, title, artist, BPM, key, Energy and length).
    #[arg(long)]
    compact: bool,
    /// Additional fields in compact JSON, separated by commas.
    #[arg(long, value_delimiter = ',', requires = "compact")]
    fields: Vec<String>,
    /// Only tracks matching this text, as the window's search box would:
    /// every word must appear somewhere in the track's details.
    #[arg(long, value_name = "TEXT")]
    search: Option<String>,
    /// Only tracks whose title contains this text, in any case.
    #[arg(long, value_name = "TEXT")]
    title: Option<String>,
    /// Only tracks whose artist contains this text.
    #[arg(long, value_name = "TEXT")]
    artist: Option<String>,
    /// Only tracks whose album contains this text.
    #[arg(long, value_name = "TEXT")]
    album: Option<String>,
    /// Only tracks whose genre contains this text.
    #[arg(long, value_name = "TEXT")]
    genre: Option<String>,
    /// Only tracks whose label contains this text.
    #[arg(long, value_name = "TEXT")]
    label: Option<String>,
    /// Only tracks whose comment contains this text.
    #[arg(long, value_name = "TEXT")]
    comment: Option<String>,
    /// Only tracks whose audio file's path contains this text.
    #[arg(long, value_name = "TEXT")]
    location: Option<String>,
    /// Only tracks released in this year, or range of years.
    #[arg(long, value_name = "YEAR")]
    year: Option<String>,
    /// Only tracks at this tempo: `128` is every track the Track Filter
    /// lists under 128, `128.03` is exact, `124..128.5` is a range.
    #[arg(long, value_name = "BPM")]
    bpm: Option<String>,
    /// Only tracks in this key, spelled as the Library spells it. Give it
    /// more than once for tracks in any of them.
    #[arg(long, value_name = "KEY")]
    key: Vec<String>,
    /// Only tracks with this Energy (the star rating), 1 to 5, or a range;
    /// 0 is a track with none.
    /// Give it more than once for tracks with any of them.
    #[arg(long, visible_alias = "rating", value_name = "ENERGY")]
    energy: Vec<String>,
    /// Only tracks whose tempo is in this range, to the hundredth
    /// (`123.50..128.49`). Give it more than once for tracks in any of them.
    #[arg(long, value_name = "LOW..HIGH")]
    bpm_range: Vec<String>,
    /// Only tracks with this Prep colour (the colour label): Pink, Red,
    /// Orange, Yellow, Green, Aqua, Blue or Purple, or `none`. Give it more
    /// than once for tracks with any of them.
    #[arg(
        long,
        visible_alias = "colour",
        alias = "prep-color",
        alias = "color",
        value_name = "COLOUR"
    )]
    prep_colour: Vec<String>,
    /// Only tracks this long: seconds or M:SS, or a range of either.
    #[arg(long, value_name = "TIME")]
    duration: Option<String>,
    /// Only tracks added on this day (YYYY-MM-DD), or in a range of days.
    #[arg(long, value_name = "DATE")]
    date_added: Option<String>,
    /// Only tracks played this many times, or a range.
    #[arg(long, value_name = "COUNT")]
    play_count: Option<String>,
    /// Only tracks that have, or have not, been analysed.
    #[arg(long, alias = "analyzed", value_name = "yes|no")]
    analysed: Option<YesNo>,
    /// Only tracks carrying this MyTag, by name. Give it more than once
    /// for tracks carrying every one.
    #[arg(long, value_name = "TAG")]
    mytag: Vec<String>,
    /// Only tracks carrying this MyTag of this category, as the Track
    /// Filter picks one: the category, then the tag, as two arguments
    /// (`--mytag-in Situation "Peak time"`), so either may hold a colon.
    /// Tags picked in one category must all be carried, unless the category
    /// is named by --mytag-any; every category picked must agree. A tag or
    /// category the Library no longer holds is left out, and said so.
    #[arg(long, num_args = 2, value_names = ["CATEGORY", "TAG"])]
    mytag_in: Vec<String>,
    /// Tracks carrying any of the tags picked by --mytag-in in this
    /// category pass, not only those carrying every one.
    #[arg(long, value_name = "CATEGORY")]
    mytag_any: Vec<String>,
    /// Only the tracks of this playlist, by name or identifier, in its
    /// order. A folder is every track beneath it.
    #[arg(long, value_name = "PLAYLIST")]
    playlist: Option<String>,
    /// Only tracks with this many memory cues (memory loops included), or
    /// a range: `2..` is two or more, `0` none.
    #[arg(long, value_name = "COUNT")]
    memory_cues: Option<String>,
    /// Only tracks with this many hot cues, or a range.
    #[arg(long, value_name = "COUNT")]
    hot_cues: Option<String>,
    /// Only tracks whose Intensity (0 to 1, the track at its hardest, by
    /// the method version in use, as last recorded) is in this range:
    /// `0.6..`, `..0.4`, `0.5..0.7`. `none` is every track with no current
    /// Intensity (never measured, or waiting to be measured again).
    #[arg(long, value_name = "LOW..HIGH")]
    intensity: Option<String>,
    /// The most rows in a page.
    #[arg(long, value_name = "ROWS", default_value_t = DEFAULT_PAGE_LIMIT)]
    limit: usize,
    /// How many matching tracks to skip. Each page says which offset
    /// fetches the next one.
    #[arg(long, value_name = "ROWS", default_value_t = 0)]
    offset: usize,
}

#[derive(Clone, Copy, ValueEnum)]
enum YesNo {
    Yes,
    No,
}

/// `--mytag-in CATEGORY TAG` and `--mytag-any CATEGORY` as one pick per
/// category, in the order the categories were first named.
fn my_tag_picks(picked: &[String], any: &[String]) -> Result<Vec<MyTagPick>, ServiceError> {
    let mut picks: Vec<MyTagPick> = Vec::new();
    for pair in picked.chunks(2) {
        let [category, tag] = pair else {
            return Err(ServiceError::new(
                codes::BAD_REQUEST,
                "--mytag-in takes a category and a tag".to_owned(),
            ));
        };
        let at = picks.iter().position(|p| &p.category == category);
        let at = at.unwrap_or_else(|| {
            picks.push(MyTagPick {
                category: category.clone(),
                ..MyTagPick::default()
            });
            picks.len() - 1
        });
        if let Some(pick) = picks.get_mut(at) {
            pick.tags.push(tag.clone());
        }
    }
    for category in any {
        // A category switched to "any" with nothing picked is sent as it
        // is, and the service refuses it.
        match picks.iter_mut().find(|p| &p.category == category) {
            Some(pick) => pick.any = true,
            None => picks.push(MyTagPick {
                category: category.clone(),
                tags: Vec::new(),
                any: true,
            }),
        }
    }
    Ok(picks)
}

/// What `tracks show` prints.
pub fn show(client: &mut Client, args: &ShowArgs, as_json: bool) -> Result<String, ServiceError> {
    if !args.fields.is_empty() {
        crate::track_fields::validate(&args.fields)?;
    }
    let mut tracks = Vec::with_capacity(args.ids.len());
    for id in &args.ids {
        let track: TrackRecord = client.call(TRACKS_GET, json!(TrackId { id: id.clone() }))?;
        tracks.push(track);
    }
    if let [track] = tracks.as_slice() {
        return Ok(if as_json {
            if args.fields.is_empty() {
                json!(track).to_string()
            } else {
                crate::track_fields::project_json(track, &args.fields).to_string()
            }
        } else if args.fields.is_empty() {
            record_text(track)
        } else {
            crate::track_fields::single_text(track, &args.fields)
        });
    }
    Ok(if as_json {
        if args.fields.is_empty() {
            json!({ "tracks": tracks }).to_string()
        } else {
            let rows: Vec<_> = tracks
                .iter()
                .map(|track| crate::track_fields::project_json(track, &args.fields))
                .collect();
            json!({ "tracks": rows }).to_string()
        }
    } else if args.fields.is_empty() {
        tracks
            .iter()
            .map(record_text)
            .collect::<Vec<_>>()
            .join("\n\n")
    } else {
        crate::track_fields::table_text(&tracks, &args.fields)
    })
}

/// What `tracks query` prints.
pub fn query(client: &mut Client, args: &QueryArgs, as_json: bool) -> Result<String, ServiceError> {
    if args.compact && !as_json {
        return Err(ServiceError::new(
            codes::BAD_REQUEST,
            "--compact requires --json",
        ));
    }
    let selection = TrackSelection {
        search: args.search.clone().unwrap_or_default(),
        title: args.title.clone(),
        artist: args.artist.clone(),
        album: args.album.clone(),
        genre: args.genre.clone(),
        label: args.label.clone(),
        comment: args.comment.clone(),
        location: args.location.clone(),
        key: None,
        keys: args.key.clone(),
        year: args.year.clone(),
        bpm: args.bpm.clone(),
        energy: None,
        energies: args.energy.clone(),
        bpm_ranges: args.bpm_range.clone(),
        prep_colour: None,
        prep_colours: args.prep_colour.clone(),
        my_tag_picks: my_tag_picks(&args.mytag_in, &args.mytag_any)?,
        duration: args.duration.clone(),
        date_added: args.date_added.clone(),
        play_count: args.play_count.clone(),
        analysed: args.analysed.map(|answer| matches!(answer, YesNo::Yes)),
        my_tags: args.mytag.clone(),
        playlist: args.playlist.clone(),
        memory_cues: args.memory_cues.clone(),
        hot_cues: args.hot_cues.clone(),
        intensity: args.intensity.clone(),
        with_intensity: args.fields.iter().any(|field| field == "intensity"),
        limit: Some(args.limit),
        offset: args.offset,
    };
    let page: TrackPage = client.call(TRACKS_QUERY, json!(selection))?;
    Ok(if as_json {
        {
            let mut value = json!(page);
            wreckordbox_service::compact::rows(&mut value, &args.fields, !args.compact)?;
            value.to_string()
        }
    } else {
        let extras =
            args.memory_cues.is_some() || args.hot_cues.is_some() || args.intensity.is_some();
        let mut text = if extras {
            extras_text(&page)
        } else {
            page_text(&page)
        };
        if !page.dropped.is_empty() {
            let _ = write!(
                text,
                "\nLeft out of the filter, no longer in the Library: {}",
                page.dropped.join(", ")
            );
        }
        text
    })
}

/// One track, a field to a line.
fn record_text(track: &TrackRecord) -> String {
    let stars = match track.rating {
        1 => "1 star".to_owned(),
        count => format!("{count} stars"),
    };
    let rows = [
        ("ID", track.id.clone()),
        ("Title", or_dash(&track.title)),
        ("Artist", or_dash(&track.artist)),
        ("Album", or_dash(&track.album)),
        ("Genre", or_dash(&track.genre)),
        ("Label", or_dash(&track.label)),
        ("Year", dash_or(track.year)),
        ("BPM", bpm_text(track.bpm)),
        ("Key", or_dash(&track.key)),
        ("Energy", dash_or(track.energy)),
        ("Rating", stars),
        ("Prep colour", dash_or(track.prep_colour.as_ref())),
        (
            "Colour",
            track.colour.as_ref().map_or_else(
                || "-".to_owned(),
                |name| format!("{name} ({})", track.colour_id),
            ),
        ),
        ("Comment", or_dash(&track.comment)),
        ("Duration", duration_text(track.duration_seconds)),
        ("Date added", dash_or(track.date_added.as_ref())),
        ("Play count", track.play_count.to_string()),
        ("Location", or_dash(&track.location)),
        (
            "Analysed",
            if track.analysed { "yes" } else { "no" }.to_owned(),
        ),
        (
            "MyTags",
            or_dash(
                &track
                    .my_tags
                    .iter()
                    .map(|tag| format!("{}: {}", tag.category, tag.tag))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        ),
        (
            "Playlists",
            or_dash(
                &track
                    .playlists
                    .iter()
                    .map(|playlist| playlist.name.clone())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        ),
    ];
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

/// [`page_text`] with the cue counts and Intensity beside each track: what
/// a query that filters on them is asking about.
fn extras_text(page: &TrackPage) -> String {
    let plain = page_text(page);
    if page.tracks.is_empty() {
        return plain;
    }
    let mut rows = vec![[
        "ID",
        "TITLE",
        "ARTIST",
        "BPM",
        "KEY",
        "ENERGY",
        "MEMORY CUES",
        "HOT CUES",
        "INTENSITY",
    ]
    .map(str::to_owned)];
    rows.extend(page.tracks.iter().map(|track| {
        [
            track.id.clone(),
            or_dash(&track.title),
            or_dash(&track.artist),
            bpm_text(track.bpm),
            or_dash(&track.key),
            dash_or(track.energy),
            dash_or(track.memory_cues),
            dash_or(track.hot_cues),
            track
                .intensity
                .flatten()
                .map_or_else(|| "-".to_owned(), |value| format!("{value:.2}")),
        ]
    }));
    let mut text = table(&rows);
    // The plain table's footer: which tracks of how many, and the next page.
    for line in plain.lines().skip(page.tracks.len() + 1) {
        text.push('\n');
        text.push_str(line);
    }
    text
}

/// A page of tracks as a table, and which tracks of how many it holds.
fn page_text(page: &TrackPage) -> String {
    if page.total == 0 {
        return "No tracks.".to_owned();
    }
    if page.tracks.is_empty() {
        return format!(
            "No tracks from offset {}: {} matched.",
            page.offset, page.total
        );
    }
    let mut rows = vec![[
        "ID",
        "TITLE",
        "ARTIST",
        "GENRE",
        "BPM",
        "KEY",
        "ENERGY",
        "PREP COLOUR",
        "TIME",
    ]
    .map(str::to_owned)];
    rows.extend(page.tracks.iter().map(|track| {
        [
            track.id.clone(),
            or_dash(&track.title),
            or_dash(&track.artist),
            or_dash(&track.genre),
            bpm_text(track.bpm),
            or_dash(&track.key),
            dash_or(track.energy),
            dash_or(track.prep_colour.as_ref()),
            duration_text(track.duration_seconds),
        ]
    }));
    let mut text = table(&rows);
    let shown = page.tracks.len();
    if shown < page.total {
        let _ = write!(
            text,
            "\nTracks {} to {} of {}",
            page.offset + 1,
            page.offset + shown,
            page.total
        );
        match page.next_offset {
            Some(next) => {
                let _ = write!(text, "; next page: --offset {next}");
            }
            None => text.push('.'),
        }
    }
    text
}

/// Rows as lines, columns two spaces apart and as wide as their longest
/// cell.
fn table<const N: usize>(rows: &[[String; N]]) -> String {
    let widths: [usize; N] = std::array::from_fn(|column| {
        rows.iter()
            .map(|row| row[column].chars().count())
            .max()
            .unwrap_or(0)
    });
    rows.iter()
        .map(|row| {
            let line: Vec<String> = row
                .iter()
                .zip(widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect();
            line.join("  ").trim_end().to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn bpm_text(bpm: Option<f64>) -> String {
    bpm.map_or_else(|| "-".to_owned(), |bpm| format!("{bpm:.2}"))
}

fn duration_text(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn dash_or<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| value.to_string())
}

/// A cell with nothing in it would shift the ones after it when read back.
fn or_dash(text: &str) -> String {
    if text.is_empty() {
        "-".to_owned()
    } else {
        text.to_owned()
    }
}

/// Local artwork repair. Without --apply this only reports a plan.
#[derive(clap::Subcommand)]
pub enum ArtworkCommands {
    /// Read embedded covers for tracks with no Library artwork.
    Fill {
        /// Track IDs; omit to consider the whole Library.
        ids: Vec<String>,
        /// Report the plan without writing (the default).
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        /// Apply the fill as one Run, respecting Library Protection.
        #[arg(long)]
        apply: bool,
    },
}

pub fn artwork(
    client: &mut Client,
    command: &ArtworkCommands,
    as_json: bool,
) -> Result<String, ServiceError> {
    let ArtworkCommands::Fill { ids, apply, .. } = command;
    let result: serde_json::Value = client.call(
        wreckordbox_service::artwork::TRACKS_ARTWORK_FILL,
        json!({"ids": ids, "dry_run": !apply}),
    )?;
    if as_json {
        return Ok(result.to_string());
    }
    let mut rows = vec![["ID".to_owned(), "ARTWORK".to_owned(), "REASON".to_owned()]];
    for row in result["tracks"].as_array().into_iter().flatten() {
        rows.push([
            row["id"].as_str().unwrap_or_default().to_owned(),
            row["outcome"].as_str().unwrap_or_default().to_owned(),
            row["reason"].as_str().unwrap_or_default().to_owned(),
        ]);
    }
    let heading = if *apply {
        format!("{} artwork filled", result["filled"])
    } else {
        "Dry run: no artwork changed. Use --apply after reviewing this plan.".to_owned()
    };
    Ok(format!("{heading}\n{}", table(&rows)))
}
