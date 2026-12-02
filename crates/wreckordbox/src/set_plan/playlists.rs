use super::{commands, read, Args, Client, PathBuf, ServiceError, SourceArg};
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
    #[arg(long,value_parser=crate::facts::parse_source)]
    source: Option<SourceArg>,
}

#[derive(Args)]
pub struct FromPlaylist {
    playlist: String,
    #[arg(long)]
    recipe: Option<PathBuf>,
    #[arg(long)]
    name: Option<String>,
    #[arg(long,default_value="dj",value_parser=crate::facts::parse_source)]
    source: SourceArg,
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
        source: a.source.clone(),
        description: Some(description),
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
                "Preview {}: {} tracks. Leaves {}. Joins {}.",
                answer["name"], answer["tracks"], answer["leaves"], answer["joins"]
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
    let plan:Value=client.call(commands::SETPLANS_FROM_PLAYLIST,json!({"playlist":a.playlist,"recipe":recipe,"recipe_file":path,"name":a.name,"source":a.source}))?;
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
    #[arg(long,default_value="dj",value_parser=crate::facts::parse_source)]
    source: SourceArg,
}

pub(super) fn unlink(
    client: &mut Client,
    as_json: bool,
    a: &Unlink,
) -> Result<(String, bool), ServiceError> {
    let answer: Value = client.call(
        commands::SETPLANS_UNLINK,
        json!({"playlist":a.playlist,"dry_run":a.dry_run,"source":a.source}),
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
