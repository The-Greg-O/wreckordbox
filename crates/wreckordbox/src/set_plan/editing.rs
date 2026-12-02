use super::{commands, json, Args, Client, ServiceError, SourceArg};
use std::fmt::Write as _;
use clap::{Arg, ArgAction, ArgMatches, Command, FromArgMatches};
use wreckordbox_service::set_plans::editing::Operation;

#[derive(Args)]
pub struct EditArgs {
    id: i64,
    #[command(flatten)]
    operations: Operations,
    /// Restore the previous scored order.
    #[arg(long)]
    undo: bool,
    /// Preview the complete edit without keeping it.
    #[arg(long)]
    dry_run: bool,
    #[arg(long, default_value = "dj", value_parser = crate::facts::parse_source)]
    source: SourceArg,
}

struct Operations(Vec<Operation>);

const FLAGS: &[(&str, &[&str])] = &[
    ("move", &["FROM", "TO"]),
    ("swap", &["FROM", "TO"]),
    ("remove", &["POSITION"]),
    ("insert", &["TRACK_ID", "POSITION"]),
    ("replace", &["POSITION", "TRACK_ID"]),
    ("reverse", &["FROM..TO"]),
    ("resequence", &["FROM..TO"]),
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
                    _ => {
                        let (a, b) = first.split_once("..").ok_or_else(|| invalid(first))?;
                        let (from, to) = (number(a)?, number(b)?);
                        if name == "reverse" {
                            Operation::Reverse { from, to }
                        } else {
                            Operation::Resequence { from, to }
                        }
                    }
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
    let result: serde_json::Value = client.call(commands::SETPLANS_EDIT,json!({"id":args.id,"operations":args.operations.0,"source":args.source,"dry_run":args.dry_run,"undo":args.undo}))?;
    if as_json {
        return Ok((result.to_string(), true));
    }
    let mut text = format!(
        "{} Set plan {}.",
        if args.dry_run { "Preview of" } else { "Edited" },
        args.id
    );
    for track in result["plan"]["tracks"].as_array().into_iter().flatten() {
        let _ = write!(
            text,
            "\n{} {} {}",
            track["position"], track["id"], track["title"]
        );
    }
    for why in result["plan"]["violations"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let _ = write!(text, "\n{}", why.as_str().unwrap_or_default());
    }
    Ok((text, true))
}
