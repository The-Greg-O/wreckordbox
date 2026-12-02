//! `wreckordbox guide`: the guides for an outside agent, read in pieces
//! (`wreckordbox_guide`): the table of contents, one section, the
//! paragraphs matching a search, or the sections changed since a version.
//! Printing it needs no service and no Library, and writes nothing.

use clap::Args;
use wreckordbox_guide::{Ask, AGENT, SET_PLANNING};
use wreckordbox_service::ServiceError;

#[derive(Args, Debug, Clone)]
pub struct GuideArgs {
    /// The section to print: its id from the table of contents, or a
    /// command's name (`"tracks rate"`). Left out: the table of contents.
    #[arg(value_name = "SECTION")]
    section: Vec<String>,
    /// Print the paragraphs in which every word of TEXT appears, each with
    /// the section it is in.
    #[arg(long, value_name = "TEXT", conflicts_with_all = ["section", "since"])]
    search: Option<String>,
    /// Print what changed after this version of the guide, and the sections
    /// those changes touch. `wreckordbox status` says the version this
    /// build carries.
    #[arg(long, value_name = "VERSION", conflicts_with = "section")]
    since: Option<u32>,
    /// The set planning guide (keys, tempo, energy, the Recipe and its
    /// scores) instead of the agent guide.
    #[arg(long)]
    set_planning: bool,
    /// Everything asked for, however long: the whole guide without a
    /// section, a section with all its subsections.
    #[arg(long)]
    full: bool,
    /// The most matching paragraphs of a search to print.
    #[arg(long, value_name = "PARAGRAPHS")]
    limit: Option<usize>,
    /// Paragraphs of a search to skip, or characters of a long section.
    #[arg(long, value_name = "N", default_value_t = 0)]
    offset: usize,
}

/// What `wreckordbox guide` prints.
pub fn render(args: &GuideArgs, as_json: bool) -> Result<String, ServiceError> {
    let guide = if args.set_planning {
        SET_PLANNING
    } else {
        AGENT
    };
    let ask = Ask {
        section: (!args.section.is_empty()).then(|| args.section.join(" ")),
        search: args.search.clone(),
        since: args.since,
        full: args.full,
        limit: args.limit,
        offset: args.offset,
    };
    let answer = guide
        .answer(&ask)
        .map_err(|why| ServiceError::new(wreckordbox_service::codes::BAD_REQUEST, why))?;
    Ok(if as_json {
        answer.to_string()
    } else {
        wreckordbox_guide::as_text(&answer)
    })
}
