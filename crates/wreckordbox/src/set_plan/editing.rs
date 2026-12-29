use super::{commands, json, Args, Client, ServiceError, TrackSelection};
use std::fmt::Write as _;

use clap::{Arg, ArgAction, ArgMatches, Command, FromArgMatches};
use wreckordbox_service::set_plans::editing::Operation;
use wreckordbox_service::set_plans::summary::compact;

#[derive(Args)]
#[allow(clippy::struct_excessive_bools, reason = "each is a command-line flag")]
pub struct EditArgs {
    #[arg(value_name = "SET_PLAN_ID")]
    id: i64,
    #[arg(long)]
    full: bool,
    #[command(flatten)]
    operations: Operations,
    /// Take back the latest edit: the answer says which revision it undid.
    #[arg(long)]
    undo: bool,
    /// Go back to the draft as a revision left it (`set-plan history ID`
    /// lists them).
    #[arg(long, value_name = "REVISION")]
    restore: Option<i64>,
    /// After the operations, put pinned tracks back in their places,
    /// moving only them.
    #[arg(long)]
    hold_pins: bool,
    /// Keep the original number of positions when refilling a timed span.
    #[arg(long)]
    keep_count: bool,
    /// A refill draws from every track in the Library instead of the
    /// draft's own pool.
    #[arg(long, conflicts_with = "pool_playlist")]
    pool_all: bool,
    /// A refill draws from this playlist (identifier or name) instead of
    /// the draft's own pool.
    #[arg(long, value_name = "PLAYLIST")]
    pool_playlist: Option<String>,
    /// Preview the complete edit without keeping it.
    #[arg(long)]
    dry_run: bool,
    #[command(flatten)]
    attribution: super::Attribution,
    /// Refuse a stale draft revision.
    #[arg(long)]
    expected_run: Option<i64>,
}

struct Operations(Vec<Operation>);

const FLAGS: &[(&str, &[&str])] = &[
    ("pin", &["TRACK@TIME_OR_POSITION"]),
    ("unpin", &["TRACK"]),
    ("move", &["FROM", "TO"]),
    ("swap", &["FROM", "TO"]),
    ("remove", &["POSITION"]),
    ("insert", &["TRACK_ID", "POSITION"]),
    ("replace", &["POSITION", "TRACK_ID"]),
    ("reverse", &["FROM..TO"]),
    ("resequence", &["FROM..TO"]),
    ("refill", &["FROM..TO"]),
];

impl Args for Operations {
    fn augment_args(mut cmd: Command) -> Command {
        for &(name, values) in FLAGS {
            cmd = cmd.arg(
                Arg::new(name)
                    .long(name)
                    .value_names(values)
                    .num_args(values.len())
                    .action(ArgAction::Append),
            );
        }
        cmd
    }
    fn augment_args_for_update(cmd: Command) -> Command {
        Self::augment_args(cmd)
    }
}

impl FromArgMatches for Operations {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let invalid = |s: &str| {
            clap::Error::raw(
                clap::error::ErrorKind::InvalidValue,
                format!("invalid one-based position or span: {s}"),
            )
        };
        let number = |s: &str| {
            s.parse::<usize>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| invalid(s))
        };
        let mut ordered = Vec::new();
        for &(name, values) in FLAGS {
            let Some(words) = matches.get_many::<String>(name) else {
                continue;
            };
            let indexed: Vec<_> = matches
                .indices_of(name)
                .into_iter()
                .flatten()
                .zip(words.map(String::as_str))
                .collect();
            for chunk in indexed.chunks_exact(values.len()) {
                let (index, first) = chunk[0];
                let op = match name {
                    "pin" => {
                        let (track, at) = first.rsplit_once('@').ok_or_else(|| invalid(first))?;
                        Operation::Pin {
                            track: track.into(),
                            at: at.into(),
                        }
                    }
                    "unpin" => Operation::Unpin {
                        track: first.into(),
                    },
                    "move" => Operation::Move {
                        from: number(first)?,
                        to: number(chunk[1].1)?,
                    },
                    "swap" => Operation::Swap {
                        from: number(first)?,
                        to: number(chunk[1].1)?,
                    },
                    "remove" => Operation::Remove {
                        position: number(first)?,
                    },
                    "insert" => Operation::Insert {
                        track: first.into(),
                        position: number(chunk[1].1)?,
                    },
                    "replace" => Operation::Replace {
                        position: number(first)?,
                        track: chunk[1].1.into(),
                    },
                    "reverse" => {
                        let (a, b) = first.split_once("..").ok_or_else(|| invalid(first))?;
                        Operation::Reverse {
                            from: number(a)?,
                            to: number(b)?,
                        }
                    }
                    // Positions or clock times: the service reads the span
                    // against the draft's clock.
                    "resequence" => Operation::Resequence {
                        from: None,
                        to: None,
                        span: Some(first.into()),
                    },
                    _ => Operation::Refill {
                        from: None,
                        to: None,
                        span: Some(first.into()),
                    },
                };
                ordered.push((index, op));
            }
        }
        ordered.sort_by_key(|(i, _)| *i);
        Ok(Self(ordered.into_iter().map(|(_, op)| op).collect()))
    }
    fn update_from_arg_matches(&mut self, m: &ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(m)?;
        Ok(())
    }
}

pub(super) fn run(
    client: &mut Client,
    as_json: bool,
    args: &EditArgs,
) -> Result<(String, bool), ServiceError> {
    let pool = if args.pool_all {
        Some(TrackSelection::default())
    } else {
        args.pool_playlist.as_ref().map(|playlist| TrackSelection {
            playlist: Some(playlist.clone()),
            ..TrackSelection::default()
        })
    };
    let result: serde_json::Value = client.call(
        commands::SETPLANS_EDIT,
        json!({
            "id": args.id, "operations": args.operations.0, "source": args.attribution.source, "description":args.attribution.description, "expected_run":args.expected_run,
            "dry_run": args.dry_run, "undo": args.undo, "restore": args.restore,
            "hold_pins": args.hold_pins, "keep_count": args.keep_count, "pool": pool,
        }),
    )?;
    if as_json {
        return Ok((result.to_string(), true));
    }
    let mut text = compact(&result);
    if args.full {
        text.push('\n');
        text.push_str(&result["plan"].to_string());
    }
    if args.dry_run {
        text.insert_str(0, "Preview · ");
    }
    Ok((text, true))
}

#[derive(Args)]
pub struct SuggestArgs {
    #[arg(value_name = "SET_PLAN_ID")]
    id: i64,
    /// The position to find other tracks for, from 1.
    position: usize,
    /// How many to answer, best first (1 to 50).
    #[arg(long, default_value_t = 5)]
    count: usize,
    /// Draw from every track in the Library instead of the draft's own pool.
    #[arg(long, conflicts_with = "playlist")]
    all: bool,
    /// Draw from this playlist (identifier or name) instead of the draft's
    /// own pool.
    #[arg(long, value_name = "PLAYLIST")]
    playlist: Option<String>,
}

/// The strings of a JSON list.
fn list(v: &serde_json::Value) -> Vec<&str> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect()
}

fn transit(label: &str, t: &serde_json::Value) -> String {
    if t.is_null() {
        return String::new();
    }
    let mut out = format!(
        "\n     {label} {:?}: score {}; {}",
        t["title"].as_str().unwrap_or_default(),
        t["score"],
        list(&t["reasons"]).join("; ")
    );
    let breaks = list(&t["breaks"]);
    if !breaks.is_empty() {
        let _ = write!(out, "; BREAKS {}", breaks.join(" and "));
    }
    out
}

fn suggestion(rank: &str, s: &serde_json::Value) -> String {
    let mut out = format!(
        "\n{rank}  {}  {:?}  {}  {} BPM  {}  score {}  draft {:+}  {}",
        s["id"].as_str().unwrap_or_default(),
        s["title"].as_str().unwrap_or_default(),
        s["artist"].as_str().unwrap_or_default(),
        s["bpm"],
        s["key"].as_str().unwrap_or_default(),
        s["score"],
        s["plan_score_change"].as_f64().unwrap_or_default(),
        if s["fits"] == true { "fits" } else { "adds problems" }
    );
    out.push_str(&transit("from", &s["from_previous"]));
    out.push_str(&transit("into", &s["to_next"]));
    for (label, key) in [("adds", "new_problems"), ("clears", "cleared_problems")] {
        for problem in s[key].as_array().into_iter().flatten() {
            let _ = write!(out, "\n     {label}: {}", problem.as_str().unwrap_or_default());
        }
    }
    out
}

pub(super) fn suggest(
    client: &mut Client,
    as_json: bool,
    args: &SuggestArgs,
) -> Result<(String, bool), ServiceError> {
    let pool = if args.all {
        Some(TrackSelection::default())
    } else {
        args.playlist.as_ref().map(|playlist| TrackSelection {
            playlist: Some(playlist.clone()),
            ..TrackSelection::default()
        })
    };
    let answer: serde_json::Value = client.call(
        commands::SETPLANS_SUGGEST,
        json!({"id": args.id, "position": args.position, "count": args.count, "pool": pool}),
    )?;
    if as_json {
        return Ok((answer.to_string(), true));
    }
    let mut out = format!(
        "Set plan {} · {} · position {} · {} tracks weighed",
        answer["id"],
        answer["name"].as_str().unwrap_or_default(),
        answer["position"],
        answer["considered"]
    );
    out.push_str(&suggestion("now", &answer["current"]));
    for (i, s) in answer["suggestions"].as_array().into_iter().flatten().enumerate() {
        out.push_str(&suggestion(&format!("{:>3}", i + 1), s));
    }
    if let Some(note) = answer["note"].as_str() {
        let _ = write!(out, "\n{note}");
    }
    Ok((out, true))
}

pub(super) fn history(
    client: &mut Client,
    as_json: bool,
    id: i64,
) -> Result<(String, bool), ServiceError> {
    let answer: serde_json::Value = client.call(commands::SETPLANS_HISTORY, json!({ "id": id }))?;
    if as_json {
        return Ok((answer.to_string(), true));
    }
    let mut out = format!(
        "Set plan {} · {}\nREVISION  WHEN (UTC)  SOURCE  TRACKS  SCORE  WHAT",
        answer["id"],
        answer["name"].as_str().unwrap_or_default()
    );
    for r in answer["revisions"].as_array().into_iter().flatten() {
        let at = r["at"].as_i64().unwrap_or_default() / 1000;
        let (day, second) = (at.div_euclid(86_400), at.rem_euclid(86_400));
        // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
        let z = day + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
        let y = yoe + era * 400 + i64::from(m <= 2);
        let _ = write!(out, "\n{}{}  {y:04}-{m:02}-{d:02} {:02}:{:02}  {}  {}  {}  {}",
            r["revision"],
            if r["current"] == true { " (now)" } else { "" },
            second / 3600,
            second / 60 % 60,
            r["source"].as_str().unwrap_or_default(),
            r["tracks"],
            r["score"],
            r["what"].as_str().unwrap_or_default()
        );
    }
    Ok((out, true))
}
