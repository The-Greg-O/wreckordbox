//! `wreckordbox set-plan`: check a Recipe, build a Set plan from one and a
//! pool of tracks, and read the plans kept in the Sidecar (wbx-39).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use serde_json::json;
use wreckordbox_service::facts::SourceArg;
use wreckordbox_service::set_plans::{commands, Build, Built, Check, Checked, List, SetPlan, Show};
use wreckordbox_service::tracks::TrackSelection;
use wreckordbox_service::{codes, Client, ServiceError};

mod editing;
mod playlists;

#[derive(Args)]
pub(super) struct Attribution {
    /// Whose work this is.
    #[arg(long, default_value = "tool:wreckordbox", value_parser = crate::facts::parse_source)]
    source: SourceArg,
    /// What this Run did, in the DJ’s words.
    #[arg(long)]
    description: Option<String>,
}

#[derive(Subcommand)]
pub enum SetPlanCommands {
    /// Check a Recipe file, naming each mistake and its line. Fails when
    /// the Recipe cannot be used. A Recipe whose `[intensity]` numbers are
    /// not marked for the Intensity method version in use (`version = 3`)
    /// is a mistake, reported with how to convert them.
    Check {
        #[arg(value_name = "RECIPE")]
        file: PathBuf,
    },
    /// Build a Set plan from a Recipe and a pool of tracks, and keep it in
    /// the Sidecar.
    ///
    /// The plan is the ordered tracks and, for each transition, its score
    /// and each criterion's part of it with the reason. The same Recipe,
    /// pool and Facts always give the same plan. Tracks the Recipe cannot
    /// use (no Intensity, or no tempo or key under a limit) are named.
    /// When no plan keeps the Recipe's limits, it says which criterion is
    /// in the way, keeps nothing and fails. The Library is not changed.
    Build(BuildArgs),
    /// Show a kept Set plan. Use --full for every transition reason.
    Show {
        #[arg(value_name = "SET_PLAN_ID")]
        id: i64,
        #[arg(long)]
        full: bool,
    },
    /// Edit a draft. Positions are one-based and operations run left to right.
    Edit(editing::EditArgs),
    /// The best other tracks for one position of a draft, each with its
    /// score and what it does to the two transitions and the Recipe's
    /// limits. Reads only.
    Suggest(editing::SuggestArgs),
    /// List a draft's revisions, newest first: revision, when, source and
    /// what changed. `set-plan edit ID --restore REVISION` goes back to one.
    History {
        #[arg(value_name = "SET_PLAN_ID")]
        id: i64,
    },
    /// Remove the Recipe a playlist remembers from the Set plan it was
    /// saved from. The playlist's tracks are not changed.
    Unlink(playlists::Unlink),
    /// Save a draft to the Library as an ordinary playlist.
    ToPlaylist(playlists::Save),
    /// Start a Sidecar draft in a playlist's current order.
    FromPlaylist(playlists::FromPlaylist),
    /// Remove a kept draft from the Sidecar.
    Delete {
        id: i64,
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        attribution: Attribution,
    },
    /// Give a kept draft a new name.
    Rename {
        id: i64,
        name: String,
        #[command(flatten)]
        attribution: Attribution,
    },
    /// List the kept Set plans, newest first.
    List,
    /// Print the set planning guide for agents: the musical basis of
    /// harmonic mixing, tempo and energy flow, and how to turn it into a
    /// Recipe. Read it before writing a Recipe. With `--json`, in sections.
    /// Needs no service and no Library.
    Guide,
}

#[derive(Args)]
pub struct BuildArgs {
    /// Include every transition reason.
    #[arg(long)]
    full: bool,
    /// The Recipe file.
    #[arg(value_name = "RECIPE")]
    file: PathBuf,
    /// Tracks of the pool by identifier: the ID column of `tracks list`.
    #[arg(value_name = "TRACK_ID")]
    ids: Vec<String>,
    /// Every track in this playlist, by identifier or by name.
    #[arg(long, value_name = "PLAYLIST")]
    playlist: Option<String>,
    /// Every track matching this text, as the window's search box would.
    #[arg(long, value_name = "TEXT")]
    search: Option<String>,
    /// Every track whose genre contains this text.
    #[arg(long, value_name = "TEXT")]
    genre: Option<String>,
    /// Every track with this Energy (the star rating), or a range `3..5`.
    #[arg(long, value_name = "ENERGY")]
    energy: Option<String>,
    /// Require each My Tag in the pool selection (repeat for multiple tags).
    #[arg(long = "my-tag")]
    my_tags: Vec<String>,
    /// Every track in the Library.
    #[arg(long)]
    all: bool,
    /// Who builds it: `dj`, `agent:NAME` or `tool:NAME`.
    #[command(flatten)]
    attribution: Attribution,
}

fn read(file: &Path) -> Result<(String, String), ServiceError> {
    let absolute = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    let text = std::fs::read_to_string(&absolute).map_err(|e| {
        ServiceError::new(
            codes::BAD_REQUEST,
            format!("cannot read the Recipe {}: {e}", absolute.display()),
        )
    })?;
    Ok((text, absolute.display().to_string()))
}

fn build(
    client: &mut Client,
    as_json: bool,
    args: &BuildArgs,
) -> Result<(String, bool), ServiceError> {
    let (recipe, recipe_file) = read(&args.file)?;
    let selects = args.all
        || !args.my_tags.is_empty()
        || args.playlist.is_some()
        || args.search.is_some()
        || args.genre.is_some()
        || args.energy.is_some();
    if args.ids.is_empty() && !selects {
        return Err(ServiceError::new(
            codes::BAD_REQUEST,
            "name the pool: track ids, --playlist, --search, --genre, --energy, or --all",
        ));
    }
    let asked = Build {
        dry_run: false,
        description: args.attribution.description.clone(),
        recipe,
        recipe_file: Some(recipe_file),
        ids: args.ids.clone(),
        selection: selects.then(|| TrackSelection {
            search: args.search.clone().unwrap_or_default(),
            playlist: args.playlist.clone(),
            genre: args.genre.clone(),
            energy: args.energy.clone(),
            my_tags: args.my_tags.clone(),
            ..TrackSelection::default()
        }),
        source: args.attribution.source.clone(),
    };
    let built: Built = client.call(commands::SETPLANS_BUILD, json!(asked))?;
    let text = if as_json {
        json!(built).to_string()
    } else {
        let mut out = if let Some(plan) = &built.set_plan {
            display(plan, args.full)
        } else if let Some(why) = &built.unsatisfiable {
            let mut out = why.message.clone();
            for out_track in &why.left_out {
                let _ = write!(out, "\n  {}", out_track.message);
            }
            out
        } else {
            String::new()
        };
        if !built.waiting_remeasure.is_empty() {
            let count = built.waiting_remeasure.len();
            let _ = write!(
                        out,
                        "\n{count} {} of the pool {} waiting to be measured again (Intensity of an older method version, never mixed with this one) and {} not used: wreckordbox intensity measure {}",
                        if count == 1 { "track" } else { "tracks" },
                        if count == 1 { "is" } else { "are" },
                        if count == 1 { "was" } else { "were" },
                        built.waiting_remeasure.join(" ")
                    );
        }
        out
    };
    Ok((text, built.built))
}

/// Runs one `set-plan` subcommand: what to print, and whether it went well.
pub fn run(
    client: &mut Client,
    as_json: bool,
    command: &SetPlanCommands,
) -> Result<(String, bool), ServiceError> {
    match command {
        SetPlanCommands::Guide => Ok((crate::set_plan_guide::render(as_json), true)),
        SetPlanCommands::Check { file } => {
            let (recipe, _) = read(file)?;
            let checked: Checked = client.call(
                commands::SETPLANS_CHECK,
                json!(Check {
                    recipe,
                    stored: false
                }),
            )?;
            let text = if as_json {
                json!(checked).to_string()
            } else if checked.valid {
                format!("The Recipe {} is valid.", file.display())
            } else {
                let mut out = format!("The Recipe {} has mistakes:", file.display());
                for problem in &checked.problems {
                    let _ = write!(out, "\n  {problem}");
                }
                out
            };
            Ok((text, checked.valid))
        }
        SetPlanCommands::Build(args) => build(client, as_json, args),
        SetPlanCommands::Show { id, full } => {
            let plan: SetPlan = client.call(commands::SETPLANS_SHOW, json!(Show { id: *id }))?;
            Ok((
                if as_json {
                    json!(plan).to_string()
                } else {
                    display(&plan, *full)
                },
                true,
            ))
        }
        SetPlanCommands::ToPlaylist(args) => playlists::save(client, as_json, args),
        SetPlanCommands::FromPlaylist(args) => playlists::from(client, as_json, args),
        SetPlanCommands::Edit(args) => editing::run(client, as_json, args),
        SetPlanCommands::Suggest(args) => editing::suggest(client, as_json, args),
        SetPlanCommands::History { id } => editing::history(client, as_json, *id),
        SetPlanCommands::Unlink(args) => playlists::unlink(client, as_json, args),
        SetPlanCommands::Delete {
            id,
            dry_run,
            attribution,
        } => {
            let result: serde_json::Value = client.call(
                commands::SETPLANS_DELETE,
                json!({ "id": id, "dry_run": dry_run, "source": attribution.source, "description": attribution.description }),
            )?;
            Ok((
                if as_json {
                    result.to_string()
                } else {
                    result["message"].as_str().unwrap_or_default().to_owned()
                },
                true,
            ))
        }
        SetPlanCommands::Rename {
            id,
            name,
            attribution,
        } => {
            let result: serde_json::Value = client.call(
                commands::SETPLANS_RENAME,
                json!({ "id": id, "name": name, "source": attribution.source, "description": attribution.description }),
            )?;
            Ok((
                if as_json {
                    result.to_string()
                } else {
                    format!(
                        "Renamed Set plan {id} from {} to {name:?}.",
                        result["previous_name"]
                    )
                },
                true,
            ))
        }
        SetPlanCommands::List => {
            let list: List = client.call(commands::SETPLANS_LIST, json!({}))?;
            let text = if as_json {
                json!(list).to_string()
            } else if list.set_plans.is_empty() {
                "No Set plans.".to_owned()
            } else {
                let mut out = "PLAN  TRACKS  SCORE  RUN  NAME".to_owned();
                for plan in &list.set_plans {
                    let _ = write!(
                        out,
                        "\n{:<5} {:<7} {:<6} {:<4} {}",
                        plan.id,
                        plan.tracks,
                        plan.score.map_or_else(String::new, |s| format!("{s:.2}")),
                        plan.run,
                        plan.name
                    );
                }
                out
            };
            Ok((text, true))
        }
    }
}

/// A kept plan in words: the tracks in order, each transition's score and
/// reasons beneath the track it leads to, and what was left out.
fn display(kept: &SetPlan, full: bool) -> String {
    let summary = wreckordbox_service::set_plans::summary::compact(&json!(kept));
    if full {
        format!("{summary}\n{}", plan_text(kept))
    } else {
        summary
    }
}

fn plan_text(kept: &SetPlan) -> String {
    let plan = &kept.plan;
    let mut out = format!(
        "Set plan {} from the Recipe \"{}\" (Run {}): {} tracks, score {}.",
        kept.id,
        kept.name,
        kept.run,
        plan["tracks"].as_array().map_or(0, Vec::len),
        plan["score"]
    );
    let has_intensity = plan["tracks"]
        .as_array()
        .is_some_and(|tracks| tracks.iter().any(|track| track["intensity"].is_number()));
    match plan["intensity_version"].as_u64() {
        Some(version) => {
            let _ = write!(out, "\nIntensity values are of method version {version}.");
        }
        None if has_intensity => out.push_str(
            "\nBuilt with Intensity method version 2 or earlier: the Intensity values and targets below are on that version's scale, as they were when the plan was built, and are not comparable with a later version's. Build it again from a Recipe marked for the current version to plan on the current measure.",
        ),
        None => {}
    }
    let reasons = |criteria: &serde_json::Value, out: &mut String| {
        for c in criteria.as_array().into_iter().flatten() {
            let _ = write!(
                out,
                "\n      {:<10} {:>7}  {}",
                c["criterion"].as_str().unwrap_or_default(),
                c["score"],
                c["reason"].as_str().unwrap_or_default()
            );
        }
    };
    let transitions = plan["transitions"].as_array().cloned().unwrap_or_default();
    for (i, track) in plan["tracks"].as_array().into_iter().flatten().enumerate() {
        let bpm = track["bpm"]
            .as_f64()
            .map_or_else(String::new, |b| format!("{b:.2}"));
        let _ = write!(
            out,
            "\n{:>3}. {} \"{}\"  {}  {}",
            track["position"],
            track["id"].as_str().unwrap_or_default(),
            track["title"].as_str().unwrap_or_default(),
            bpm,
            track["key"].as_str().unwrap_or_default()
        );
        if i == 0 {
            reasons(&plan["opening"], &mut out);
        } else if let Some(t) = transitions.get(i - 1) {
            let _ = write!(out, "\n      transition score {}", t["score"]);
            reasons(&t["criteria"], &mut out);
        }
    }
    for left in plan["left_out"].as_array().into_iter().flatten() {
        let _ = write!(
            out,
            "\nLeft out: {}",
            left["message"].as_str().unwrap_or_default()
        );
    }
    out
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod attribution_tests {
    use clap::CommandFactory;
    #[test]
    fn changing_commands_never_default_to_the_dj() {
        fn inspect(command: &clap::Command) {
            for arg in command
                .get_arguments()
                .filter(|a| a.get_long() == Some("source"))
            {
                assert!(
                    !arg.get_default_values().iter().any(|s| *s == "dj"),
                    "{}",
                    command.get_name()
                );
            }
            for child in command.get_subcommands() {
                inspect(child);
            }
        }
        let cli = crate::Cli::command();
        inspect(&cli);
        let plans = cli.find_subcommand("set-plan").expect("Set plan commands");
        for change in [
            "build",
            "edit",
            "from-playlist",
            "to-playlist",
            "delete",
            "rename",
            "unlink",
        ] {
            let cmd = plans.find_subcommand(change).expect("changing command");
            assert!(
                cmd.get_arguments()
                    .any(|a| a.get_long() == Some("description")),
                "{change}"
            );
        }
    }
}
