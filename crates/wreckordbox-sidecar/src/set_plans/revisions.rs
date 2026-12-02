use rusqlite::{params, OptionalExtension};
use serde_json::Value;

use super::{now, Result, SetPlan, Sidecar, Source};

pub(crate) const REVISION_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS set_plan_revision (
    run_id INTEGER PRIMARY KEY REFERENCES run(id),
    plan_id INTEGER NOT NULL,
    operation TEXT NOT NULL,
    before_json TEXT NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS set_plan_revision_plan ON set_plan_revision(plan_id, run_id);
";

#[derive(Clone, Copy)]
pub enum PlanChange<'a> {
    Rename(&'a str),
    Delete,
    Edit(&'a Value),
}

impl Sidecar {
    /// The previous scored order from the most recent edit, including one before a rename.
    ///
    /// # Errors
    /// The Sidecar could not be read.
    pub fn previous_plan_order(&self, id: i64) -> Result<Option<Value>> {
        let text: Option<String> = self.db().query_row(
            "SELECT json_extract(before_json, '$.plan') FROM set_plan_revision WHERE plan_id=?1 AND operation='edit' ORDER BY run_id DESC LIMIT 1",
            [id], |r| r.get(0)).optional()?;
        text.map(|s| {
            serde_json::from_str(&s).map_err(|e| crate::SidecarError::Invalid(e.to_string()))
        })
        .transpose()
    }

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
        tx.execute(
            "INSERT INTO set_plan_revision VALUES (?1,?2,?3,?4)",
            params![
                run,
                before.id,
                operation,
                serde_json::json!(before).to_string()
            ],
        )?;
        tx.commit()?;
        Ok(run)
    }
}
