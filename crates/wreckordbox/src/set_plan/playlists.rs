use super::{commands, read, Args, Client, PathBuf, ServiceError};
use serde_json::{json, Value};

#[derive(Args)]
pub struct Save {
    id: i64,
    #[arg(long, conflicts_with = "replace")]
    name: Option<String>,
    #[arg(long, conflicts_with = "replace")]
    folder: Option<String>,
    #[arg(long)]
    replace: Option<String>,
    #[arg(long)]
    dry_run: bool,
    #[command(flatten)]
    attribution: super::Attribution,
}

#[derive(Args)]
pub struct FromPlaylist {
    playlist: String,
    #[arg(long)]
    recipe: Option<PathBuf>,
    #[arg(long)]
    name: Option<String>,
    #[command(flatten)]
    attribution: super::Attribution,
}

pub(super) fn save(
    client: &mut Client,
    as_json: bool,
    a: &Save,
) -> Result<(String, bool), ServiceError> {
    let description = match &a.replace {
        Some(playlist) => format!("Replace playlist {playlist} with Set plan {}", a.id),
        None => format!("Save Set plan {} as playlist", a.id),
    };
    client.in_run(Some(wreckordbox_service::ledger::RunArg {
        id: None,
        source: Some(a.attribution.source.clone()),
        description: Some(a.attribution.description.clone().unwrap_or(description)),
    }));
    let mut answer: Value = client.call(
        commands::SETPLANS_TO_PLAYLIST,
        json!({"id":a.id,"name":a.name,"folder":a.folder,"replace":a.replace,"dry_run":a.dry_run}),
    )?;
    answer["run"] = json!(client.last_run());
    Ok((
        if as_json {
            answer.to_string()
        } else if a.dry_run {
            format!(
                "Preview {}: {} tracks. Leaves {}. Joins {}. {}",
                answer["name"],
                answer["tracks"],
                answer["leaves"],
                answer["joins"],
                answer["message"].as_str().unwrap_or_default()
            )
        } else {
            format!(
                "Saved {} tracks to playlist {} {}.",
                answer["tracks"], answer["playlist"], answer["name"]
            )
        },
        true,
    ))
}

pub(super) fn from(
    client: &mut Client,
    as_json: bool,
    a: &FromPlaylist,
) -> Result<(String, bool), ServiceError> {
    let file = a.recipe.as_deref().map(read).transpose()?;
    let (recipe, path) = file.unzip();
    let plan:Value=client.call(commands::SETPLANS_FROM_PLAYLIST,json!({"playlist":a.playlist,"recipe":recipe,"recipe_file":path,"name":a.name,"source":a.attribution.source,"description":a.attribution.description}))?;
    Ok((
        if as_json {
            plan.to_string()
        } else {
            wreckordbox_service::set_plans::summary::compact(&plan)
        },
        true,
    ))
}

#[derive(Args)]
pub struct Unlink {
    /// The playlist, by identifier or by name.
    playlist: String,
    /// Say what would be removed without removing it.
    #[arg(long)]
    dry_run: bool,
    #[command(flatten)]
    attribution: super::Attribution,
}

pub(super) fn unlink(
    client: &mut Client,
    as_json: bool,
    a: &Unlink,
) -> Result<(String, bool), ServiceError> {
    let answer: Value = client.call(
        commands::SETPLANS_UNLINK,
        json!({"playlist":a.playlist,"dry_run":a.dry_run,"source":a.attribution.source,"description":a.attribution.description}),
    )?;
    Ok((
        if as_json {
            answer.to_string()
        } else {
            answer["message"].as_str().unwrap_or_default().to_owned()
        },
        true,
    ))
}
