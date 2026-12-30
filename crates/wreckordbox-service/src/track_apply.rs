//! `tracks.apply`: many tracks' My Tags and ratings changed by one call,
//! for a caller that has them all worked out (a file of them, from the
//! command line).
//!
//! Every change asked for is checked first, against the Library as it
//! stands, and every problem is answered at once: one that cannot be made
//! refuses the call with nothing changed. A dry run stops there and answers
//! what would change, track by track. What is written is at most three
//! edits, each through the single edit path and all in the call's one Run:
//! the new My Tags, then every track's tags as one step of Undo, then every
//! rating as another. `runs unwind` reverses the last two; a My Tag made
//! here stays, as one made by `mytags.create` does.
//!
//! Only what differs is written: a track that already is as asked is
//! answered unchanged, so the same call made twice does nothing the second
//! time.

use std::collections::HashSet;
use std::fmt::Write as _;

use rbl_db::write::stored::TrackTagEditParts;
use rbl_db::write::{TrackEdit, TrackTagEdit, Writer, MY_TAG_LIMIT};
use rbl_db::DbError;
use rbl_index::smart::my_tag_key;
use rbl_library::history::{LibraryEdit, TRACK_EDIT};
use rbl_library::{my_tags, Touched};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::library::{track, OpenLibrary, MAX_RATING};
use crate::mytag_edits::{Vocabulary, ROOT};
use crate::protocol::{codes as shared_codes, LibraryChanged, ServiceError};
use crate::stems::Stems;

pub const TRACKS_APPLY: &str = "tracks.apply";

/// The error codes this command adds.
pub mod codes {
    /// Something asked for cannot be done: the message lists every problem,
    /// and nothing was changed.
    pub const INVALID_CHANGES: &str = "invalid_changes";
}

/// How many problems a refusal spells out; it counts the rest.
const PROBLEMS_SHOWN: usize = 20;

/// The changes themselves: what a file of them holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Changes {
    /// My Tags to make first; one that is there already is used as it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub create_tags: Vec<NewTag>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<TrackChanges>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewTag {
    /// The category, by its identifier or its name.
    pub category: String,
    pub name: String,
}

/// One track's changes. A tag is named by its identifier, or as
/// `Category/Name` (which also names one of `create_tags`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackChanges {
    pub id: String,
    /// Stars, 0 to 5; 0 clears the rating. Left out: the rating stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove_tags: Vec<String>,
}

/// The arguments of `tracks.apply`: [`Changes`], and how to make them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Apply {
    #[serde(default)]
    pub create_tags: Vec<NewTag>,
    #[serde(default)]
    pub tracks: Vec<TrackChanges>,
    /// Check everything and answer what would change, writing nothing.
    #[serde(default)]
    pub dry_run: bool,
    /// Back up the Library and its Sidecar first, however few the tracks.
    #[serde(default)]
    pub backup: bool,
    /// As for `mytags.assign`: rekordbox's Add "My Tag" to the "Comments"
    /// is on, so rewrite the comments of the tracks whose tags change.
    #[serde(default)]
    pub comments: bool,
}

/// What `tracks.apply` answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    pub dry_run: bool,
    /// The My Tags made (for a dry run, to be made), as `Category/Name`.
    pub created_tags: Vec<String>,
    /// Each track named, in the order named.
    pub tracks: Vec<AppliedTrack>,
    /// How many of them change; the rest already are as asked.
    pub changed: usize,
    pub tags_added: usize,
    pub tags_removed: usize,
    pub ratings_changed: usize,
    /// Said when `runs unwind` leaves something of this behind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take_back: Option<String>,
    pub generation: u32,
    /// The backup taken first, when one was. Added to the answer by the
    /// service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_run: Option<Value>,
}

/// One track of an [`Applied`]: what changes, not what was asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedTrack {
    pub id: String,
    pub title: String,
    pub changed: bool,
    /// As `Category/Name`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<RatingChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatingChange {
    pub from: u8,
    pub to: u8,
}

/// A My Tag a change names.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Tag {
    Known(String),
    /// One of [`Plan::create`], by its place there.
    New(usize),
}

/// One track's tags to put on (`true`) or take off.
struct TagSteps {
    track: String,
    steps: Vec<(Tag, bool)>,
}

/// Everything checked, and only what differs from the Library.
struct Plan {
    /// The My Tags to make: category identifier, name.
    create: Vec<(String, String)>,
    tags: Vec<TagSteps>,
    ratings: Vec<(String, u8)>,
    answer: Applied,
}

impl Plan {
    fn is_empty(&self) -> bool {
        self.create.is_empty() && self.tags.is_empty() && self.ratings.is_empty()
    }

    fn changed_tracks(&self) -> Vec<String> {
        self.answer
            .tracks
            .iter()
            .filter(|track| track.changed)
            .map(|track| track.id.clone())
            .collect()
    }
}

/// Answers `tracks.apply`, and what to tell the hosting window when
/// something changed.
pub(crate) fn answer(
    library: &OpenLibrary,
    stems: &Stems,
    args: &Value,
) -> Result<(Value, Option<LibraryChanged>), ServiceError> {
    let request: Apply = serde_json::from_value(args.clone()).map_err(|e| {
        ServiceError::new(
            shared_codes::BAD_REQUEST,
            format!("bad arguments to {TRACKS_APPLY}: {e}"),
        )
    })?;
    if request.create_tags.is_empty() && request.tracks.is_empty() {
        return Err(ServiceError::new(
            shared_codes::BAD_REQUEST,
            "there are no changes to apply",
        ));
    }
    if !request.dry_run {
        crate::artwork::refuse_writes(library)?;
    }
    let first = plan(library, &request)?;
    if request.dry_run || first.is_empty() {
        return Ok((answered(&first.answer)?, None));
    }
    let tracks = first.changed_tracks();
    crate::mcp_guard::ceiling(tracks.len())?;
    // The entries hold each value before and after, and name the tracks:
    // the whole request is not kept beside them as well.
    crate::ledger::name_tracks(&tracks);
    crate::ledger::note("tracks", Value::Null);
    if request.backup {
        crate::large_run::before_write_backed_up(library, stems)?;
    } else {
        crate::large_run::before_write(library, stems, tracks.iter().cloned())?;
    }
    // Held to the end, so the writes find the Library as checked here: the
    // window may have edited it while a backup was made.
    let _gate = crate::large_run::bound(library, stems, &tracks)?;
    let plan = plan(library, &request)?;
    let (answer, changed) = write(library, plan, request.comments)?;
    Ok((answered(&answer)?, changed))
}

fn answered(answer: &Applied) -> Result<Value, ServiceError> {
    serde_json::to_value(answer)
        .map_err(|e| ServiceError::new(shared_codes::SERVICE_FAILED, e.to_string()))
}

/// Checks `request` in full against the Library, and works out what of it
/// is not so already.
fn plan(library: &OpenLibrary, request: &Apply) -> Result<Plan, ServiceError> {
    let vocabulary = Vocabulary::read(library)?;
    let index = library.index()?;
    let mut problems: Vec<String> = Vec::new();
    let create = tags_to_make(&vocabulary, &request.create_tags, &mut problems);
    let names = Names::new(&vocabulary, &create);
    let mut plan = Plan {
        tags: Vec::new(),
        ratings: Vec::new(),
        answer: Applied {
            dry_run: request.dry_run,
            created_tags: (0..create.len())
                .map(|at| names.shown(&Tag::New(at)))
                .collect(),
            generation: library.generation(),
            ..Applied::default()
        },
        create,
    };
    let mut seen: HashSet<u32> = HashSet::new();
    for (at, asked) in request.tracks.iter().enumerate() {
        let mut problem = |what: String| {
            problems.push(format!("tracks[{at}] (track {}): {what}", asked.id));
        };
        let Some(row) = index.row_of(&asked.id) else {
            problem("there is no such track in the Library".to_owned());
            continue;
        };
        if !seen.insert(row) {
            problem("it is listed more than once".to_owned());
            continue;
        }
        let found = track(&index, row);
        let mut answer = AppliedTrack {
            id: found.id.clone(),
            title: found.title,
            ..AppliedTrack::default()
        };
        match asked.rating {
            Some(stars) if stars > MAX_RATING => problem(format!(
                "{stars} is not a rating: a rating is 0 to {MAX_RATING} stars"
            )),
            Some(stars) if stars != found.rating => {
                answer.rating = Some(RatingChange {
                    from: found.rating,
                    to: stars,
                });
                plan.ratings.push((found.id.clone(), stars));
            }
            _ => {}
        }
        let carried = index.my_tag_keys(row as usize);
        let mut asked_for: Vec<(Tag, bool)> = Vec::new();
        let mut steps = Vec::new();
        let wanted = (asked.remove_tags.iter().map(|tag| (tag, false)))
            .chain(asked.add_tags.iter().map(|tag| (tag, true)));
        for (tag, on) in wanted {
            let tag = match names.find(tag) {
                Ok(tag) => tag,
                Err(why) => {
                    problem(why);
                    continue;
                }
            };
            if let Some((_, before)) = asked_for.iter().find(|(known, _)| *known == tag) {
                if *before != on {
                    problem(format!("{} is both added and removed", names.shown(&tag)));
                }
                continue;
            }
            asked_for.push((tag.clone(), on));
            let has = match &tag {
                Tag::Known(id) => carried.contains(&my_tag_key(id)),
                Tag::New(_) => false,
            };
            if has != on {
                let list = if on {
                    &mut answer.added
                } else {
                    &mut answer.removed
                };
                list.push(names.shown(&tag));
                steps.push((tag, on));
            }
        }
        if !steps.is_empty() {
            plan.tags.push(TagSteps {
                track: found.id,
                steps,
            });
        }
        answer.changed =
            answer.rating.is_some() || !answer.added.is_empty() || !answer.removed.is_empty();
        plan.answer.tracks.push(answer);
    }
    if !problems.is_empty() {
        return Err(refusal(&problems));
    }
    let answer = &mut plan.answer;
    answer.changed = answer.tracks.iter().filter(|track| track.changed).count();
    answer.tags_added = answer.tracks.iter().map(|track| track.added.len()).sum();
    answer.tags_removed = answer.tracks.iter().map(|track| track.removed.len()).sum();
    answer.ratings_changed = plan.ratings.len();
    if !answer.created_tags.is_empty() {
        answer.take_back = Some(
            "`runs unwind` puts back every track's tags and rating. A MyTag created here stays, \
             empty, until the DJ deletes it."
                .to_owned(),
        );
    }
    Ok(plan)
}

fn refusal(problems: &[String]) -> ServiceError {
    let count = problems.len();
    let mut text = format!(
        "{count} {} cannot be made, so nothing was changed:",
        if count == 1 { "change" } else { "changes" }
    );
    for problem in problems.iter().take(PROBLEMS_SHOWN) {
        text.push_str("\n- ");
        text.push_str(problem);
    }
    if count > PROBLEMS_SHOWN {
        let _ = write!(text, "\n- and {} more", count - PROBLEMS_SHOWN);
    }
    ServiceError::new(codes::INVALID_CHANGES, text)
}

/// The My Tags of `asked` that are not there yet, each once.
fn tags_to_make(
    vocabulary: &Vocabulary,
    asked: &[NewTag],
    problems: &mut Vec<String>,
) -> Vec<(String, String)> {
    let mut create: Vec<(String, String)> = Vec::new();
    for (at, new) in asked.iter().enumerate() {
        let mut problem = |what: String| {
            problems.push(format!("create_tags[{at}] (\"{}\"): {what}", new.name));
        };
        let mut categories = vocabulary
            .tags_in(ROOT)
            .filter(|row| row.id == new.category);
        let category = categories.next().or_else(|| {
            let mut named = vocabulary
                .tags_in(ROOT)
                .filter(|row| row.name == new.category);
            named.next().filter(|_| named.next().is_none())
        });
        let Some(category) = category else {
            problem(format!(
                "there is no one MyTag category \"{}\" in the Library",
                new.category
            ));
            continue;
        };
        if new.name.is_empty() {
            problem("a MyTag needs a name".to_owned());
            continue;
        }
        let there = vocabulary
            .tags_in(&category.id)
            .any(|row| row.name == new.name);
        let made = (category.id.clone(), new.name.clone());
        if there || create.contains(&made) {
            continue;
        }
        let have = vocabulary.tags_in(&category.id).count()
            + create.iter().filter(|(id, _)| *id == category.id).count();
        if have >= MY_TAG_LIMIT {
            problem(format!(
                "the category {} would hold more than {MY_TAG_LIMIT} MyTags, the most rekordbox allows",
                category.name
            ));
            continue;
        }
        create.push(made);
    }
    create
}

/// Every My Tag a change can name: by identifier, and as `Category/Name`.
struct Names {
    tags: Vec<(Tag, String)>,
}

impl Names {
    fn new(vocabulary: &Vocabulary, create: &[(String, String)]) -> Self {
        let mut tags = Vec::new();
        for category in vocabulary.tags_in(ROOT) {
            let shown = |name: &str| format!("{}/{name}", category.name);
            for row in vocabulary.tags_in(&category.id) {
                tags.push((Tag::Known(row.id.clone()), shown(&row.name)));
            }
            for (at, (parent, name)) in create.iter().enumerate() {
                if *parent == category.id {
                    tags.push((Tag::New(at), shown(name)));
                }
            }
        }
        Self { tags }
    }

    fn find(&self, text: &str) -> Result<Tag, String> {
        let by_id = |(tag, _): &&(Tag, String)| matches!(tag, Tag::Known(id) if id == text);
        if let Some((tag, _)) = self.tags.iter().find(by_id) {
            return Ok(tag.clone());
        }
        let mut named = self.tags.iter().filter(|(_, shown)| shown == text);
        match (named.next(), named.next()) {
            (Some((tag, _)), None) => Ok(tag.clone()),
            (Some(_), Some(_)) => Err(format!(
                "more than one MyTag is \"{text}\": name it by its identifier"
            )),
            (None, _) => Err(format!(
                "there is no MyTag \"{text}\": name it by its identifier or as Category/Name"
            )),
        }
    }

    fn shown(&self, tag: &Tag) -> String {
        self.tags
            .iter()
            .find(|(known, _)| known == tag)
            .map(|(_, shown)| shown.clone())
            .unwrap_or_default()
    }
}

/// Writes `plan`: the new tags, the tracks' tags, the ratings. Each edit is
/// made whole or not at all; one that fails says what stands before it.
fn write(
    library: &OpenLibrary,
    plan: Plan,
    comments: bool,
) -> Result<(Applied, Option<LibraryChanged>), ServiceError> {
    let mut last = None;
    let mut done: Vec<&str> = Vec::new();
    let mut made: Vec<String> = Vec::new();
    if !plan.create.is_empty() {
        let (ids, changed) =
            library.edit(Touched::Tracks, |writer| create(writer, &plan.create))?;
        made = ids;
        last = Some(changed);
        done.push("the new MyTags");
    }
    if !plan.tags.is_empty() {
        let ((), changed) = library
            .recorded_edit(Touched::Tracks, TRACK_EDIT, |writer| {
                let tags = put_tags(writer, &plan.tags, &made)?;
                let ids: Vec<String> = plan.tags.iter().map(|steps| steps.track.clone()).collect();
                let comments = if comments {
                    my_tags::refresh_comments(writer, &ids, &tags)?
                } else {
                    Vec::new()
                };
                Ok(((), LibraryEdit::TrackTags { tags, comments }))
            })
            .map_err(|error| part_way(error, &done, "the tracks' tags"))?;
        last = Some(changed);
        done.push("the tracks' tags");
    }
    if !plan.ratings.is_empty() {
        let ids = plan.ratings.iter().map(|(id, _)| id.clone()).collect();
        let ((), changed) = library
            .recorded_edit(Touched::Metadata(ids), TRACK_EDIT, |writer| {
                Ok(((), LibraryEdit::Track(rate(writer, &plan.ratings)?)))
            })
            .map_err(|error| part_way(error, &done, "the ratings"))?;
        last = Some(changed);
    }
    let mut answer = plan.answer;
    if let Some(changed) = &last {
        answer.generation = changed.generation;
    }
    Ok((answer, last))
}

/// `error`, saying what of the call was written before it.
fn part_way(mut error: ServiceError, done: &[&str], failed: &str) -> ServiceError {
    if !done.is_empty() {
        error.message = format!(
            "{failed} could not be written: {}. Written before that, in the same Run: {}. \
             Applying the same changes again makes only what is missing.",
            error.message,
            done.join(" and ")
        );
    }
    error
}

/// Makes each My Tag as `mytags.create` does; all of them, or none.
fn create(writer: &mut Writer, tags: &[(String, String)]) -> Result<Vec<String>, DbError> {
    let mut made: Vec<String> = Vec::with_capacity(tags.len());
    for (category, name) in tags {
        let step = writer.create_my_tag(category).and_then(|tag| {
            made.push(tag.id.clone());
            writer.rename_my_tag(&tag.id, name)
        });
        if let Err(error) = step {
            for id in made.iter().rev() {
                if let Err(back) = writer.delete_my_tag(id) {
                    tracing::error!(%back, "a My Tag could not be taken away after a failure");
                }
            }
            return Err(error);
        }
    }
    Ok(made)
}

/// Every track's tags, one edit a track; all of them, or none.
fn put_tags(
    writer: &mut Writer,
    tracks: &[TagSteps],
    made: &[String],
) -> Result<Vec<TrackTagEdit>, DbError> {
    let mut edits: Vec<TrackTagEdit> = Vec::with_capacity(tracks.len());
    for track in tracks {
        let mut parts: Option<TrackTagEditParts> = None;
        for (tag, on) in &track.steps {
            let tag = match tag {
                Tag::Known(id) => Some(id),
                Tag::New(at) => made.get(*at),
            };
            let step = match tag {
                Some(tag) => writer.put_my_tag_with_undo(&track.track, tag, *on),
                None => Err(DbError::Conflict("a new MyTag was not made".to_owned())),
            };
            match step {
                Ok((_, edit)) => {
                    let step = edit.parts();
                    match &mut parts {
                        Some(parts) => parts.after = step.after,
                        None => parts = Some(step),
                    }
                }
                Err(error) => {
                    edits.extend(parts.map(TrackTagEdit::from_parts));
                    my_tags::undo_tag_edits(writer, &edits);
                    return Err(error);
                }
            }
        }
        edits.extend(
            parts
                .map(TrackTagEdit::from_parts)
                .filter(|edit| !edit.is_empty()),
        );
    }
    Ok(edits)
}

/// Every rating; all of them, or none.
fn rate(writer: &mut Writer, ratings: &[(String, u8)]) -> Result<Vec<TrackEdit>, DbError> {
    let mut edits: Vec<TrackEdit> = Vec::with_capacity(ratings.len());
    for (track, stars) in ratings {
        match writer.set_rating_with_undo(track, *stars) {
            Ok((_, edit)) => {
                if !edit.is_empty() {
                    edits.push(edit);
                }
            }
            Err(error) => {
                for edit in edits.iter().rev() {
                    if let Err(back) = writer.undo_track_edit(edit) {
                        tracing::error!(%back, "a rating could not be put back after a failure");
                    }
                }
                return Err(error);
            }
        }
    }
    Ok(edits)
}

/// The arguments for `changes`.
#[must_use]
pub fn arguments(changes: &Changes, dry_run: bool, backup: bool, comments: bool) -> Value {
    json!(Apply {
        create_tags: changes.create_tags.clone(),
        tracks: changes.tracks.clone(),
        dry_run,
        backup,
        comments,
    })
}
