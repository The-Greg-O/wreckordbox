//! `wreckordbox tracks date-added`: set the day tracks were added to the
//! collection (`wreckordbox_service::date_added`).

use std::fmt::Write as _;

use clap::Args;
use serde_json::json;
use wreckordbox_service::date_added::{
    DatesAdded, SetDatesAdded, TrackDate, TRACKS_SET_DATE_ADDED,
};
use wreckordbox_service::{Client, ServiceError};

#[derive(Args)]
pub struct DateAddedArgs {
    /// A track's identifier and the day it was added: `10001=2023-08-06`.
    #[arg(value_name = "ID=YYYY-MM-DD", required = true, value_parser = pair)]
    dates: Vec<TrackDate>,
    /// Say what would change, and change nothing.
    #[arg(long)]
    dry_run: bool,
}

fn pair(text: &str) -> Result<TrackDate, String> {
    let (id, date) = text
        .split_once('=')
        .ok_or("write a track's ID, `=`, and a date, as 10001=2023-08-06")?;
    Ok(TrackDate {
        id: id.to_owned(),
        date: date.to_owned(),
    })
}

pub fn run(
    client: &mut Client,
    as_json: bool,
    args: &DateAddedArgs,
) -> Result<String, ServiceError> {
    let request = SetDatesAdded {
        dates: args.dates.clone(),
        dry_run: args.dry_run,
    };
    let answer: serde_json::Value = client.call(TRACKS_SET_DATE_ADDED, json!(request))?;
    if as_json {
        return Ok(answer.to_string());
    }
    let done: DatesAdded = serde_json::from_value(answer).map_err(|e| {
        ServiceError::new(
            wreckordbox_service::protocol::codes::SERVICE_FAILED,
            e.to_string(),
        )
    })?;
    let mut out = format!(
        "{} the date added of {} of {} track(s).",
        if done.dry_run { "Would set" } else { "Set" },
        done.changed,
        done.tracks.len()
    );
    for track in &done.tracks {
        let previous = if track.previous.is_empty() {
            "none"
        } else {
            &track.previous
        };
        let _ = if track.changed {
            write!(
                out,
                "\n  {} {:?}: {}, was {previous}",
                track.id, track.title, track.date
            )
        } else {
            write!(
                out,
                "\n  {} {:?}: already {previous}",
                track.id, track.title
            )
        };
    }
    Ok(out)
}
