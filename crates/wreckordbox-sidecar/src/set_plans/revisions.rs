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
    Edit(&'a Value),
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

/// A playlist whose latest conversion still points to a Set plan.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LinkedPlaylist {
    pub playlist_id: String,
    pub plan_id: i64,
}

fn linked_playlists(db: &rusqlite::Connection) -> Result<Vec<LinkedPlaylist>> {
    let mut stmt = db.prepare(
        "WITH origins AS (
             SELECT json_extract(payload, '$.playlist') AS playlist,
                    json_extract(payload, CASE action WHEN 'undo' THEN '$.previous_origin.id'
                                               ELSE '$.origin.id' END) AS plan,
                    row_number() OVER (PARTITION BY json_extract(payload, '$.playlist') ORDER BY id DESC) AS revision
             FROM ledger WHERE kind = 'set_plan_playlist'
         ) SELECT playlist, plan FROM origins WHERE revision = 1 AND plan IS NOT NULL ORDER BY playlist",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(LinkedPlaylist {
            playlist_id: r.get(0)?,
            plan_id: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

impl super::FactsReader {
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
    ) -> Result<i64> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let (operation, outcome) = match change {
            PlanChange::Rename(name) => {
                ("rename", format!("Renamed {:?} to {name:?}", before.name))
            }
            PlanChange::Edit(_) => ("edit", format!("Edited {:?}", before.name)),
            PlanChange::Delete => ("delete", format!("Deleted {:?}", before.name)),
        };
        let description = format!("{outcome} (Set plan {})", before.id);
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
            PlanChange::Edit(plan) => tx.execute(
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
            &description,
            operation,
            &serde_json::json!({"id":before.id,"before":before,"after":after}),
        )?;
        tx.commit()?;
        Ok(run)
    }
}
