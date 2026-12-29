//! Create or replace one playlist in one guarded write. Match repeated tracks
//! by occurrence so surviving entries, including their Mutants, keep their IDs.
use crate::entry_copy::CopyIds;
use crate::entry_order::{is_plain_playlist, next_usn, refuse_while_rekordbox_runs, Immediate};
use rbl_db::{write::Writer, DbError};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: String,
    pub track: String,
    number: Option<i64>,
}

impl Member {
    /// An entry (`djmdSongPlaylist.ID`) of `track` at `number` (`TrackNo`).
    #[must_use]
    pub fn new(id: String, track: String, number: Option<i64>) -> Self {
        Self { id, track, number }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Edit {
    pub playlist: String,
    pub created: bool,
    /// An Unwind's step that takes a playlist away (with `created`): it
    /// runs the creation's steps the other way round, so forward tombstones
    /// the playlist with the entries in `after`, and Undo brings them back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removes: bool,
    name: String,
    parent: String,
    pub before: Vec<Member>,
    pub after: Vec<Member>,
    pub previous_origin: Value,
    pub origin: Value,
}

fn members(db: &Connection, id: &str) -> Result<Vec<Member>, DbError> {
    let mut q=db.prepare("SELECT ID,ContentID,TrackNo FROM djmdSongPlaylist WHERE PlaylistID=? AND rb_local_deleted=0 ORDER BY TrackNo,rowid")?;
    let rows = q.query_map([id], |r| {
        Ok(Member {
            id: r.get(0)?,
            track: r.get(1)?,
            number: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn check_folder(db: &Connection, parent: &str) -> Result<(), DbError> {
    if parent!="root" && !db.query_row("SELECT EXISTS(SELECT 1 FROM djmdPlaylist WHERE ID=? AND Attribute=1 AND rb_local_deleted=0)",[parent],|r|r.get::<_,bool>(0))? {
        return Err(DbError::WriteRefused("playlist folder is unavailable".into()));
    }
    Ok(())
}

fn conflict() -> DbError {
    DbError::Conflict("the playlist changed since this Set plan edit".into())
}

pub struct Save<'a> {
    pub replace: Option<&'a str>,
    pub name: &'a str,
    pub parent: &'a str,
    pub tracks: &'a [String],
    pub previous_origin: Value,
    pub origin: Value,
}

/// # Errors
/// The destination or tracks are unavailable, the writer is guarded, or the database refused the transaction.
pub fn save(writer: &mut Writer, save: Save<'_>) -> Result<Edit, DbError> {
    refuse_while_rekordbox_runs(writer)?;
    let db = writer.library().connection();
    let tx = Immediate::begin(db)?;
    let mut rng = rbl_core::ids::Rng::from_entropy();
    let stamp = rbl_core::time::now();
    let mut usn = next_usn(db)?;
    let (id, before) = if let Some(id) = save.replace {
        if !is_plain_playlist(db, id)? {
            return Err(DbError::WriteRefused(
                "replace needs an ordinary playlist".into(),
            ));
        }
        (id.to_owned(), members(db, id)?)
    } else {
        check_folder(db, save.parent)?;
        let id = CopyIds::fresh(db, 0)?.playlist;
        db.execute("INSERT INTO djmdPlaylist (ID, Seq,Name,Attribute,ParentID,UUID,rb_data_status,rb_local_data_status,rb_local_deleted,rb_local_synced,rb_local_usn,created_at,updated_at)
        SELECT ?1,COALESCE(MAX(Seq),0)+1,?2,0,?3,?4,0,0,0,0,?5,?6,?6 FROM djmdPlaylist WHERE ParentID=?3 AND rb_local_deleted=0",params![id,save.name,save.parent,rng.uuid4(),usn,stamp])?;
        (id, Vec::new())
    };
    let mut remaining: BTreeMap<&str, VecDeque<&str>> = BTreeMap::new();
    for m in &before {
        remaining.entry(&m.track).or_default().push_back(&m.id);
    }
    let after = save
        .tracks
        .iter()
        .zip(1_i64..)
        .map(|(track, number)| Member {
            id: remaining
                .get_mut(track.as_str())
                .and_then(VecDeque::pop_front)
                .map_or_else(|| rng.uuid4(), str::to_owned),
            track: track.clone(),
            number: Some(number),
        })
        .collect::<Vec<_>>();
    write_members(db, &id, &before, &after, &stamp, &mut usn, true)?;
    count(db, usn, &stamp)?;
    tx.commit()?;
    Ok(Edit {
        playlist: id,
        created: save.replace.is_none(),
        removes: false,
        name: save.name.into(),
        parent: save.parent.into(),
        before,
        after,
        previous_origin: save.previous_origin,
        origin: save.origin,
    })
}

fn count(db: &Connection, usn: i64, stamp: &str) -> Result<(), DbError> {
    if db.execute(
        "UPDATE agentRegistry SET int_1=?, updated_at=? WHERE registry_id='localUpdateCount'",
        params![usn, stamp],
    )? != 1
    {
        return Err(DbError::WriteRefused("missing local update counter".into()));
    }
    Ok(())
}

fn write_members(
    db: &Connection,
    id: &str,
    from: &[Member],
    to: &[Member],
    stamp: &str,
    usn: &mut i64,
    first: bool,
) -> Result<(), DbError> {
    let old: BTreeMap<_, _> = from.iter().map(|m| (&m.id, m)).collect();
    let new: BTreeMap<_, _> = to.iter().map(|m| (&m.id, m)).collect();
    let mut rng = rbl_core::ids::Rng::from_entropy();
    for m in from.iter().filter(|m| !new.contains_key(&m.id)) {
        *usn += 1;
        if db.execute("UPDATE djmdSongPlaylist SET rb_local_deleted=1, rb_local_usn=?,updated_at=? WHERE ID=? AND PlaylistID=? AND rb_local_deleted=0",params![*usn,stamp,m.id,id])?!=1{return Err(conflict());}
    }
    for m in to {
        if old.get(&m.id).is_some_and(|row| *row == m) {
            continue;
        }
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM djmdContent WHERE ID=? AND rb_local_deleted=0)",
            [&m.track],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(DbError::WriteRefused(format!(
                "track {} is missing from the Library",
                m.track
            )));
        }
        *usn += 1;
        if first && !old.contains_key(&m.id) {
            db.execute("INSERT INTO djmdSongPlaylist (ID,PlaylistID,ContentID,TrackNo,UUID,rb_data_status,rb_local_data_status,rb_local_deleted,rb_local_synced,rb_local_usn,created_at,updated_at) VALUES (?1,?2,?3,?4,?5,0,0,0,0,?6,?7,?7)",params![m.id,id,m.track,m.number,rng.uuid4(),*usn,stamp])?;
        } else if db.execute("UPDATE djmdSongPlaylist SET TrackNo=?1,rb_local_deleted=0,rb_local_usn=?2,updated_at=?3 WHERE ID=?4 AND PlaylistID=?5 AND ContentID=?6 AND rb_local_deleted=?7",params![m.number,*usn,stamp,m.id,id,m.track,!old.contains_key(&m.id)])?!=1 {return Err(conflict());}
    }
    Ok(())
}

impl Edit {
    /// The step from one state of a playlist to another, for an Unwind:
    /// `None` is "not there". Both `None` is nothing to do.
    #[must_use]
    pub fn between(
        playlist: &str,
        from: Option<Vec<Member>>,
        to: Option<Vec<Member>>,
    ) -> Option<Self> {
        let (created, removes, before, after) = match (from, to) {
            (Some(from), Some(to)) => (false, false, from, to),
            (Some(from), None) => (true, true, Vec::new(), from),
            (None, Some(to)) => (true, false, Vec::new(), to),
            (None, None) => return None,
        };
        Some(Self {
            playlist: playlist.to_owned(),
            created,
            removes,
            // Empty: the row's own name and folder are not compared.
            name: String::new(),
            parent: String::new(),
            before,
            after,
            previous_origin: Value::Null,
            origin: Value::Null,
        })
    }

    /// # Errors
    /// A changed playlist, missing track, or failed transaction leaves the order intact.
    pub fn step(&self, writer: &mut Writer, undo: bool) -> Result<(), DbError> {
        refuse_while_rekordbox_runs(writer)?;
        let db = writer.library().connection();
        let tx = Immediate::begin(db)?;
        // A removal runs the creation's steps the other way round.
        let undo = undo != self.removes;
        let (from, to) = if undo {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        if members(db, &self.playlist)? != *from {
            return Err(conflict());
        }
        let mut usn = next_usn(db)?;
        let stamp = rbl_core::time::now();
        if self.created {
            let found: Option<(String, String, bool)> = db
                .query_row(
                    "SELECT Name,ParentID,rb_local_deleted FROM djmdPlaylist WHERE ID=? AND Attribute=0",
                    [&self.playlist],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((name, parent, deleted)) = found else {
                return Err(conflict());
            };
            // Undo expects it there, a step forward expects it taken away.
            if deleted == undo
                || (!self.name.is_empty() && (name != self.name || parent != self.parent))
            {
                return Err(conflict());
            }
            if !undo {
                check_folder(db, &parent)?;
            }
            db.execute(
                "UPDATE djmdPlaylist SET rb_local_deleted=?,rb_local_usn=?,updated_at=? WHERE ID=?",
                params![undo, usn, stamp, self.playlist],
            )?;
        } else if !is_plain_playlist(db, &self.playlist)? {
            return Err(conflict());
        }
        write_members(db, &self.playlist, from, to, &stamp, &mut usn, false)?;
        count(db, usn, &stamp)?;
        tx.commit()
    }
}
