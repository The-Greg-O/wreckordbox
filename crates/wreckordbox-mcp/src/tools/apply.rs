//! Many tracks' My Tags and ratings changed by one call.
use super::{boolean, text, texts, Builder, Effect, Who};
use serde_json::{json, Value};

fn changes() -> Vec<(&'static str, Value)> {
    let tag = "Each by its identifier from `read_mytags`, or as `Category/Name`.";
    vec![
        (
            "tracks",
            json!({
                "type": "array",
                "description": "One entry a track, with only what is to change.",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": text("The track's identifier."),
                        "rating": {"type": "integer", "minimum": 0, "maximum": 5,
                            "description": "Stars (its Energy); 0 clears it. Left out: it stays."},
                        "add_tags": texts(&format!("MyTags to put on. {tag}")),
                        "remove_tags": texts(&format!("MyTags to take off. {tag}")),
                    },
                    "required": ["id"],
                    "additionalProperties": false,
                },
            }),
        ),
        (
            "create_tags",
            json!({
                "type": "array",
                "description": "MyTags to make first; one that is there already is used as it is.",
                "items": {
                    "type": "object",
                    "properties": {
                        "category": text("The category's identifier or name."),
                        "name": text("The new tag's name."),
                    },
                    "required": ["category", "name"],
                    "additionalProperties": false,
                },
            }),
        ),
    ]
}

pub(super) fn register(b: &mut Builder) {
    b.add(
        "read_apply",
        "tracks.apply",
        Effect::Read,
        Who::Nobody,
        "What `change_apply` would do with the same `tracks` and `create_tags`: per track, the tags `added` \
         and `removed` and the `rating` from and to, leaving out what is so already. Refused \
         (`invalid_changes`) with every problem found (`wreckordbox tracks apply --dry-run`).",
        changes(),
        vec!["tracks"],
        json!({"dry_run": true}),
    );
    let mut change = changes();
    change.extend([
        (
            "backup",
            boolean("Back up the Library and its Sidecar first, however few the tracks."),
        ),
        (
            "comments",
            boolean("The DJ has rekordbox's Add \"My Tag\" to the \"Comments\" on: rewrite the comments of the tracks whose tags change."),
        ),
    ]);
    b.add(
        "change_apply",
        "tracks.apply",
        Effect::Library,
        Who::Request,
        "Changes many tracks' MyTags and ratings in one call and one Run: use it rather than a call a track. \
         Everything is checked first, and one change that cannot be made refuses them all \
         (`invalid_changes`). A track already as asked is left alone. The tags are one Undo step \
         and the ratings another. A MyTag it creates stays after \
         an Unwind (`wreckordbox tracks apply`).",
        change,
        vec!["tracks"],
        json!({}),
    );
}
