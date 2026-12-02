use rusqlite::{params, OptionalExtension};
use serde_json::Value;

use super::{now, Result, SetPlan, Sidecar, Source};

pub(crate) const REVISION_SCHEMA: &str = "
CREATE INDEX IF NOT EXISTS set_plan_edit_by_plan ON ledger(json_extract(payload,'$.id'),id) WHERE kind='set_plan_edit';
CREATE INDEX IF NOT EXISTS set_plan_origin_by_playlist ON ledger(json_extract(payload,'$.playlist'),id) WHERE kind='set_plan_playlist';
";

#[derive(Clone, Copy)]
pub enum PlanChange<'a> {
    Rename(&'a str),
    Delete,
    /// The new scored plan, and one line saying what changed, for the
    /// draft's history.
    Edit { plan: &'a Value, what: &'a str },
}

pub(super) fn revision(
    tx: &rusqlite::Transaction,
    run: super::RunId,
    source: &Source,
    label: &str,
    operation: &str,
    payload: &Value,
) -> Result<()> {
    use crate::ledger::{self, Action, NewEntry, Store};
    ledger::append_in(
        tx,
        &NewEntry {
            id: None,
            run,
            store: Store::Sidecar,
            source,
            at: None,
            action: Action::Edit,
            kind: &format!("set_plan_{operation}"),
            label,
            command: None,
            reverses: None,
            part_of: None,
            reversible: false,
            format: 1,
            payload: Some(payload),
        },
    )?;
    Ok(())
}

fn origin(db: &rusqlite::Connection, playlist: &str) -> Result<Option<Value>> {
    let text:Option<Option<String>>=db.query_row(
        "SELECT json_extract(payload, CASE action WHEN 'undo' THEN '$.previous_origin' ELSE '$.origin' END)
         FROM ledger WHERE kind='set_plan_playlist' AND json_extract(payload,'$.playlist')=?1
         ORDER BY id DESC LIMIT 1",[playlist],|row|row.get(0)).optional()?;
    text.flatten()
        .map(|s| serde_json::from_str(&s).map_err(|e| crate::SidecarError::Invalid(e.to_string())))
        .transpose()
}

/// A playlist that remembers the Recipe of the Set plan it was saved from.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LinkedPlaylist {
    pub playlist_id: String,
    /// The draft it was saved from. The draft may since have been deleted:
    /// `plan_exists` says whether it is still kept.
    pub plan_id: i64,
    #[serde(default)]
    pub plan_exists: bool,
    /// The draft's name when the playlist was saved.
    #[serde(default)]
    pub plan_name: Option<String>,
}

/// One revision of a draft: its build, an edit or a rename.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlanRevision {
    /// The Run that made it; `set-plan edit --restore` takes this number.
    pub revision: i64,
    /// Milliseconds since the Unix epoch.
    pub at: i64,
    /// `dj`, `agent:NAME` or `tool:NAME`.
    pub source: String,
    /// `create`, `edit` or `rename`.
    pub operation: String,
    /// One line: what changed.
    pub what: String,
    pub name: String,
    pub tracks: usize,
    pub score: Option<f64>,
    /// The draft is at this revision now.
    pub current: bool,
}

/// The latest edit of a draft: what [`Sidecar::change_plan`] would undo.
#[derive(Debug, Clone)]
pub struct LastEdit {
    pub revision: i64,
    pub what: String,
    /// The scored plan before that edit.
    pub before: Value,
}

const REVISION_KINDS: &str = "('set_plan_create','set_plan_edit','set_plan_rename')";

fn history(db: &rusqlite::Connection, id: i64) -> Result<Vec<PlanRevision>> {
    let current: Option<i64> = db
        .query_row("SELECT run_id FROM set_plan WHERE id=?1", [id], |r| r.get(0))
        .optional()?;
    let mut stmt = db.prepare(&format!(
        "SELECT run_id, at, source_kind, source_name, kind,
                json_extract(payload,'$.what'), label,
                json_extract(payload,'$.after.name'),
                json_array_length(payload,'$.after.plan.tracks'),
                json_extract(payload,'$.after.plan.score')
         FROM ledger WHERE kind IN {REVISION_KINDS} AND json_extract(payload,'$.id')=?1
         ORDER BY id DESC"
    ))?;
    let rows = stmt.query_map([id], |r| {
        let revision: i64 = r.get(0)?;
        let kind: String = r.get(2)?;
        let name: String = r.get(3)?;
        let operation = r.get::<_, String>(4)?.replacen("set_plan_", "", 1);
        let what: Option<String> = r.get(5)?;
        let label: String = r.get(6)?;
        Ok(PlanRevision {
            revision,
            at: r.get(1)?,
            source: if kind == "dj" { kind } else { format!("{kind}:{name}") },
            what: what.unwrap_or_else(|| match operation.as_str() {
                "edit" => "edited".to_owned(),
                _ => label,
            }),
            operation,
            name: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
            tracks: r
                .get::<_, Option<i64>>(8)?
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or_default(),
            score: r.get(9)?,
            current: current == Some(revision),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn revision_plan(db: &rusqlite::Connection, id: i64, revision: i64) -> Result<Option<Value>> {
    let text: Option<Option<String>> = db
        .query_row(
            &format!(
                "SELECT json_extract(payload,'$.after.plan') FROM ledger
                 WHERE kind IN {REVISION_KINDS} AND json_extract(payload,'$.id')=?1 AND run_id=?2
                 ORDER BY id DESC LIMIT 1"
            ),
            [id, revision],
            |r| r.get(0),
        )
        .optional()?;
    text.flatten()
        .map(|s| serde_json::from_str(&s).map_err(|e| crate::SidecarError::Invalid(e.to_string())))
        .transpose()
}

fn last_edit(db: &rusqlite::Connection, id: i64) -> Result<Option<LastEdit>> {
    let found: Option<(i64, Option<String>, Option<String>)> = db
        .query_row(
            "SELECT run_id, json_extract(payload,'$.what'), json_extract(payload, '$.before.plan') FROM ledger WHERE json_extract(payload,'$.id')=?1 AND kind='set_plan_edit' ORDER BY id DESC LIMIT 1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((revision, what, Some(before))) = found else {
        return Ok(None);
    };
    Ok(Some(LastEdit {
        revision,
        what: what.unwrap_or_else(|| "edited".to_owned()),
        before: serde_json::from_str(&before)
            .map_err(|e| crate::SidecarError::Invalid(e.to_string()))?,
    }))
}

fn linked_playlists(db: &rusqlite::Connection) -> Result<Vec<LinkedPlaylist>> {
    let mut stmt = db.prepare(
        "WITH origins AS (
             SELECT json_extract(payload, '$.playlist') AS playlist,
                    json_extract(payload, CASE action WHEN 'undo' THEN '$.previous_origin.id'
                                               ELSE '$.origin.id' END) AS draft,
                    json_extract(payload, CASE action WHEN 'undo' THEN '$.previous_origin.name'
                                               ELSE '$.origin.name' END) AS draft_name,
                    row_number() OVER (PARTITION BY json_extract(payload, '$.playlist') ORDER BY id DESC) AS revision
             FROM ledger WHERE kind = 'set_plan_playlist'
         ) SELECT playlist, draft, draft_name,
                  EXISTS (SELECT 1 FROM set_plan WHERE set_plan.id = origins.draft)
           FROM origins WHERE revision = 1 AND draft IS NOT NULL ORDER BY playlist",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(LinkedPlaylist {
            playlist_id: r.get(0)?,
            plan_id: r.get(1)?,
            plan_name: r.get(2)?,
            plan_exists: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

impl super::FactsReader {
    /// [`Sidecar::plan_history`], through the read-only snapshot.
    ///
    /// # Errors
    /// The snapshot could not be read.
    pub fn plan_history(&self, id: i64) -> Result<Vec<PlanRevision>> {
        history(self.connection(), id)
    }

    /// [`Sidecar::plan_at_revision`], through the read-only snapshot.
    ///
    /// # Errors
    /// The snapshot could not be read.
    pub fn plan_at_revision(&self, id: i64, revision: i64) -> Result<Option<Value>> {
        revision_plan(self.connection(), id, revision)
    }

    /// [`Sidecar::last_plan_edit`], through the read-only snapshot.
    ///
    /// # Errors
    /// The snapshot could not be read.
    pub fn last_plan_edit(&self, id: i64) -> Result<Option<LastEdit>> {
        last_edit(self.connection(), id)
    }

    /// Playlist origins for the Tree, including those whose draft has been deleted.
    ///
    /// # Errors
    /// The Ledger could not be read.
    pub fn linked_playlists(&self) -> Result<Vec<LinkedPlaylist>> {
        linked_playlists(self.connection())
    }

    /// The scored order before the most recent edit.
    ///
    /// # Errors
    /// The snapshot could not be read.
    pub fn previous_plan_order(&self, id: i64) -> Result<Option<Value>> {
        previous(self.connection(), id)
    }

    /// The Recipe associated with this playlist by its latest conversion or Undo.
    ///
    /// # Errors
    /// The snapshot could not be read.
    pub fn playlist_origin(&self, playlist: &str) -> Result<Option<Value>> {
        origin(self.connection(), playlist)
    }
}

impl Sidecar {
    /// A draft's revisions, newest first: its build, every edit and rename,
    /// each with the Run that made it, when, by whom and what changed.
    ///
    /// # Errors
    /// The Ledger could not be read.
    pub fn plan_history(&self, id: i64) -> Result<Vec<PlanRevision>> {
        history(&self.db(), id)
    }

    /// The scored plan as revision `revision` left it.
    ///
    /// # Errors
    /// The Ledger could not be read.
    pub fn plan_at_revision(&self, id: i64, revision: i64) -> Result<Option<Value>> {
        revision_plan(&self.db(), id, revision)
    }

    /// The draft's latest edit and the plan before it.
    ///
    /// # Errors
    /// The Ledger could not be read.
    pub fn last_plan_edit(&self, id: i64) -> Result<Option<LastEdit>> {
        last_edit(&self.db(), id)
    }

    /// Changes which Recipe a playlist remembers, without touching the
    /// Library: `origin` is the new link (`null` removes it). Recorded in
    /// its own finished Run, as the kind the origin is read from, so the
    /// latest entry for the playlist is the truth.
    ///
    /// # Errors
    /// The Sidecar refused the write.
    pub fn set_playlist_origin(
        &self,
        playlist: &str,
        origin: &Value,
        previous: &Value,
        source: &Source,
        description: &str,
    ) -> Result<i64> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO run (source_kind, source_name, description, started_at, finished_at, outcome)
             VALUES (?1, ?2, ?3, ?4, ?4, ?3)",
            params![source.kind.as_str(), source.name, description, now()],
        )?;
        let run = tx.last_insert_rowid();
        revision(
            &tx,
            super::RunId(run),
            source,
            description,
            "playlist",
            &serde_json::json!({"playlist":playlist,"origin":origin,"previous_origin":previous,"link_only":true}),
        )?;
        tx.commit()?;
        Ok(run)
    }

    /// Playlist origins for the Tree, including those whose draft has been deleted.
    ///
    /// # Errors
    /// The Ledger could not be read.
    pub fn linked_playlists(&self) -> Result<Vec<LinkedPlaylist>> {
        linked_playlists(&self.db())
    }

    /// The Recipe associated with this playlist by its latest conversion or Undo.
    ///
    /// # Errors
    /// The Ledger could not be read.
    pub fn playlist_origin(&self, playlist: &str) -> Result<Option<Value>> {
        origin(&self.db(), playlist)
    }

    /// The previous scored order from the most recent edit, including one before a rename.
    ///
    /// # Errors
    /// The Sidecar could not be read.
    pub fn previous_plan_order(&self, id: i64) -> Result<Option<Value>> {
        previous(&self.db(), id)
    }
}

fn previous(db: &rusqlite::Connection, id: i64) -> Result<Option<Value>> {
    let text: Option<String> = db.query_row(
            "SELECT json_extract(payload, '$.before.plan') FROM ledger WHERE json_extract(payload,'$.id')=?1 AND kind='set_plan_edit' ORDER BY id DESC LIMIT 1",
            [id], |r| r.get(0)).optional()?;
    text.map(|s| serde_json::from_str(&s).map_err(|e| crate::SidecarError::Invalid(e.to_string())))
        .transpose()
}

impl Sidecar {
    /// Records a change and its previous value atomically. A stale read cannot overwrite another edit.
    ///
    /// # Errors
    /// The plan changed since it was read, or the Sidecar refused the write.
    pub fn change_plan(
        &self,
        before: &SetPlan,
        change: PlanChange<'_>,
        source: &Source,
        description: Option<&str>,
    ) -> Result<i64> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let (operation, outcome) = match change {
            PlanChange::Rename(name) => {
                ("rename", format!("Renamed {:?} to {name:?}", before.name))
            }
            PlanChange::Edit { what, .. } => ("edit", format!("Edited {:?}: {what}", before.name)),
            PlanChange::Delete => ("delete", format!("Deleted {:?}", before.name)),
        };
        let default_description = format!("{outcome} (Set plan {})", before.id);
        let description = description.unwrap_or(&default_description);
        tx.execute(
            "INSERT INTO run (source_kind, source_name, description, started_at, finished_at, outcome)
             VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
            params![source.kind.as_str(), source.name, description, now(), outcome],
        )?;
        let run = tx.last_insert_rowid();
        let affected = match change {
            PlanChange::Rename(name) => tx.execute(
                "UPDATE set_plan SET name=?1, run_id=?2 WHERE id=?3 AND run_id=?4",
                params![name, run, before.id, before.run],
            )?,
            PlanChange::Edit { plan, .. } => tx.execute(
                "UPDATE set_plan SET plan=?1,run_id=?2 WHERE id=?3 AND run_id=?4",
                params![plan.to_string(), run, before.id, before.run],
            )?,
            PlanChange::Delete => tx.execute(
                "DELETE FROM set_plan WHERE id=?1 AND run_id=?2",
                params![before.id, before.run],
            )?,
        };
        if affected != 1 {
            return Err(crate::SidecarError::Invalid(
                "Set plan changed since it was read; read it again".into(),
            ));
        }
        let after = super::set_plan_in(&tx, before.id)?;
        revision(
            &tx,
            super::RunId(run),
            source,
            description,
            operation,
            &match change {
                PlanChange::Edit { what, .. } => {
                    serde_json::json!({"id":before.id,"before":before,"after":after,"what":what})
                }
                PlanChange::Rename(name) => serde_json::json!({
                    "id":before.id,"before":before,"after":after,
                    "what":format!("renamed from {:?} to {name:?}", before.name)
                }),
                PlanChange::Delete => {
                    serde_json::json!({"id":before.id,"before":before,"after":after})
                }
            },
        )?;
        tx.commit()?;
        Ok(run)
    }
}
