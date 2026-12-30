//! Backups of the Library: which there are, and making one. Restoring one is
//! the DJ's, from the command line.
use super::{Builder, Effect, Who};
use serde_json::json;

pub(super) fn register(b: &mut Builder) {
    b.add(
        "read_backups",
        "backup.list",
        Effect::Read,
        Who::Nobody,
        "This Library's backups, newest first: each one's `path`, `created_at` (Unix milliseconds) and size in \
         `bytes`, and whether it holds the Sidecar and Stem audio (`wreckordbox backup list`).",
        vec![],
        vec![],
        json!({}),
    );
    b.add(
        "change_backup_create",
        "backup.create",
        Effect::Backups,
        Who::Nobody,
        "Backs up the Library and its Sidecar now and answers the new backup. Make one before a change \
         `runs unwind` cannot take back. Works while Library Protection is on. Older backups are kept, so do \
         not make one before every small edit. Restoring one is the DJ's decision and has no tool \
         (`wreckordbox backup create`).",
        vec![],
        vec![],
        json!({}),
    );
}
