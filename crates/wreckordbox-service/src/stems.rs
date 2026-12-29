//! Stems: separating a track and keeping the result in the Sidecar.
//!
//! The service owns the Sidecar as it owns the Library, whether it runs by
//! itself or the window hosts it: [`Stems`] opens it on the first command
//! that needs it and is the only thing that writes to it. Nothing here
//! writes to the Library, so no `library_changed` is ever sent; a change to
//! the Sidecar is announced as [`events::SIDECAR_CHANGED`].
//!
//! A separation is long (the real engine takes about four and a half times
//! the track's length), so it does not run inside the command that asked
//! for it:
//!
//! - it runs on a thread of its own, holding no lock on the Library, so
//!   every other command is answered meanwhile;
//! - the command that asked waits for it and is answered when it is done,
//!   with [`events::STEMS_PROGRESS`] sent to subscribed clients on the way;
//! - a client that goes away (an interrupted terminal, an agent's timeout)
//!   stops nothing: the separation finishes and is recorded, and asking
//!   again answers from the Sidecar without running the engine;
//! - asking again for the same track while it is still being separated
//!   joins the wait; asking for another track answers
//!   [`codes::SEPARATION_BUSY`], since one separation uses most of the
//!   machine;
//! - the Sidecar is touched once, at the end, when the finished Stems are
//!   checked and recorded in one step. Until then the engine writes in a
//!   work folder, so a separation that fails, or a service that stops or
//!   dies part-way, leaves the Sidecar as it was.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wreckordbox_sidecar::stems::NewStems;
pub use wreckordbox_sidecar::stems::{Role, Stem, StemSet};
pub use wreckordbox_sidecar::{Fingerprint, RunId, Source, SourceKind};
use wreckordbox_sidecar::{Sidecar, SidecarError};

use crate::library::OpenLibrary;
use crate::protocol::{codes as service_codes, Event, Request, ServiceError};
use crate::separation::{self, Cancel};

/// Names the Sidecar's folder, instead of `wreckordbox-sidecar` beside the
/// Library's `master.db`. What a test points at a temporary folder, and
/// what puts the Stems on another disk.
pub const SIDECAR_DIR_ENV: &str = "WRECKORDBOX_SIDECAR_DIR";
/// The command that runs the separation engine's worker: a JSON array of
/// strings (`["/path/python", "-m", "stemsplitter_engine", "--model-dir",
/// "/path/models"]`), or plain words separated by spaces when none of them
/// holds a space. Unset, the engine in this checkout's
/// `separation-engine/.venv` is run with the model folder
/// `~/.cache/wreckordbox/separation/models`.
pub const SEPARATION_COMMAND_ENV: &str = "WRECKORDBOX_SEPARATION_COMMAND";

/// The names of the Stems commands.
pub mod commands {
    /// Separates one track into its four Stems and records them in the
    /// Sidecar, or answers the Stems it already has when its audio has not
    /// changed. Takes a [`TrackId`](super::TrackId), answers a
    /// [`Separated`](super::Separated). Answers when the separation is
    /// done.
    pub const STEMS_SEPARATE: &str = "stems.separate";
    /// The Stems the Sidecar holds for one track. Takes a
    /// [`TrackId`](super::TrackId), answers a
    /// [`TrackStems`](super::TrackStems).
    pub const STEMS_SHOW: &str = "stems.show";
}

/// The names of the events these commands send.
pub mod events {
    /// How far a separation has got: `data` is a
    /// [`StemsProgress`](super::StemsProgress).
    pub const STEMS_PROGRESS: &str = "stems_progress";
    /// Facts in the Sidecar changed: `data` is a
    /// [`SidecarChanged`](super::SidecarChanged). Not a change to the
    /// Library.
    pub const SIDECAR_CHANGED: &str = "sidecar_changed";
}

/// The error codes of the Stems commands, beside the service's own.
pub mod codes {
    /// The track's audio file is not where the Library says it is.
    pub const TRACK_FILE_MISSING: &str = "track_file_missing";
    /// The separation engine could not be started.
    pub const SEPARATION_ENGINE_MISSING: &str = "separation_engine_missing";
    /// The engine started and did not produce Stems.
    pub const SEPARATION_FAILED: &str = "separation_failed";
    /// Another track is being separated; one at a time.
    pub const SEPARATION_BUSY: &str = "separation_busy";
    /// The service stopped while the track was being separated.
    pub const SEPARATION_CANCELLED: &str = "separation_cancelled";
    /// A Stem is not exactly as long as its parent. Nothing was recorded.
    pub const STEM_LENGTH_MISMATCH: &str = "stem_length_mismatch";
    /// The Sidecar could not be opened, read or written.
    pub const SIDECAR_FAILED: &str = "sidecar_failed";
}

/// The arguments of both commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackId {
    /// The track's identifier, as every track listing gives it.
    pub id: String,
}

/// The parent track, as the answers name it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parent {
    pub id: String,
    pub title: String,
}

/// What `stems.separate` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Separated {
    pub track: Parent,
    /// True when the track already had Stems made from this same audio and
    /// the engine was not run.
    pub reused: bool,
    /// The track's Stems now.
    pub stems: StemSet,
    /// Facts this command found stale because the track's audio is no
    /// longer the audio they were made from. They are kept, marked.
    pub marked_stale: Vec<i64>,
}

/// What `stems.show` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackStems {
    pub track: Parent,
    /// The track's Stems now: made from the audio it has, and not replaced.
    /// `null` when it has none.
    pub stems: Option<StemSet>,
    /// Earlier Stem sets that went stale or were replaced, newest first.
    pub previous: Vec<StemSet>,
}

/// The data of a [`events::STEMS_PROGRESS`] event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StemsProgress {
    pub track_id: String,
    /// The engine's word for what it is doing: `loading_model`,
    /// `separating`, `writing`.
    pub stage: String,
    /// 0 to 1. The engine's estimate from the clock, not a measure.
    pub fraction: f64,
}

/// The data of a [`events::SIDECAR_CHANGED`] event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidecarChanged {
    pub track_id: String,
    /// The kind of Fact that changed: `stems`, `genre`, ...
    pub kind: String,
    /// The Fact that was recorded, when one was.
    pub fact_id: Option<i64>,
    /// Facts marked stale.
    pub stale: Vec<i64>,
}

/// Whether `command` is one of this module's.
pub(crate) fn answers(command: &str) -> bool {
    matches!(
        command,
        commands::STEMS_SEPARATE | commands::STEMS_SHOW | crate::stems_status::STEMS_STATUS
    )
}

/// The parent track and where its audio is, from the Library.
pub(crate) struct ParentAudio {
    parent: Parent,
    path: PathBuf,
    pub(crate) identity: wreckordbox_sidecar::attachments::IdentifyingFields,
    pub(crate) index: Arc<rbl_index::Library>,
}

impl ParentAudio {
    pub(crate) fn parent(&self) -> &Parent {
        &self.parent
    }

    /// Where the Library says the track's audio file is.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

/// Looks the track up in the Library, the way every command does.
pub(crate) fn parent(library: &OpenLibrary, id: &str) -> Result<ParentAudio, ServiceError> {
    let index = library.index()?;
    let Some(row) = index.row_of(id) else {
        return Err(ServiceError::new(
            service_codes::TRACK_NOT_FOUND,
            format!("there is no track {id} in the Library"),
        ));
    };
    Ok(audio_at(&index, row))
}

/// A track of the index by its row, as [`parent`] finds it.
pub(crate) fn audio_at(index: &Arc<rbl_index::Library>, row: rbl_index::Row) -> ParentAudio {
    let at = row as usize;
    ParentAudio {
        identity: wreckordbox_sidecar::attachments::IdentifyingFields {
            title: index.title.get(at).to_owned(),
            artist: index.artist_name(row).to_owned(),
            mix_name: index.mix_name(row).to_owned(),
            duration: index.length_sec.get(at).copied().unwrap_or(0),
        },
        index: Arc::clone(index),
        parent: Parent {
            id: index.ids.get(at).copied().unwrap_or(0).to_string(),
            title: index.title.get(at).to_owned(),
        },
        // Read from its offline copy when it has one (wreckordbox_offline).
        path: wreckordbox_offline::readable(Path::new(index.folder_path.get(at))),
    }
}

/// Answers one of this module's commands. `lookup` finds a track in the
/// Library; it is the only thing here that takes the Library's lock, and it
/// lets go before any separation starts.
pub(crate) fn answer(
    stems: &Arc<Stems>,
    request: &Request,
    lookup: &dyn Fn(&str) -> Result<ParentAudio, ServiceError>,
) -> Result<Value, ServiceError> {
    if request.command == crate::stems_status::STEMS_STATUS {
        // Reads only (wbx-67).
        return crate::stems_status::answer(stems, request, lookup);
    }
    let track: TrackId = serde_json::from_value(request.args.clone()).map_err(|e| {
        ServiceError::new(
            service_codes::BAD_REQUEST,
            format!("bad arguments to {}: {e}", request.command),
        )
    })?;
    let found = lookup(&track.id)?;
    let answer = match request.command.as_str() {
        commands::STEMS_SEPARATE => {
            // `again`: separate even when current Stems exist (the DJ
            // confirmed it, wbx-67). A run for the track is still joined.
            let again = request.args.get("again").and_then(Value::as_bool) == Some(true);
            serde_json::to_value(stems.separate(found, again)?)
        }
        // Reads only (wbx-t3p).
        _ => serde_json::to_value(crate::stems_show::show(stems, &found)?),
    };
    answer.map_err(|e| ServiceError::new(service_codes::SERVICE_FAILED, e.to_string()))
}

/// The service's Stems: the Sidecar, the engine, and the one separation
/// that may be running.
pub(crate) struct Stems {
    sidecar_dir: PathBuf,
    /// The shared state folder, where Stick Protection is kept: a Sidecar
    /// on a Stick is used only while that Stick is unlocked (wbx-45.11).
    state_dir: PathBuf,
    pub(crate) mutant_edits: Mutex<std::collections::HashMap<i64, std::sync::Weak<Mutex<()>>>>,
    pub(crate) run_status: Mutex<crate::run_status::RunStatus>,
    /// Held by every command that records, supersedes or reattaches a Fact
    /// (taken before its Library lookup) and by every Fact write's shared
    /// observation ([`Self::before_record`]), and by Review's decisions
    /// from their check to the end of their write (wbx-27). Re-entrant:
    /// a command holding it reaches `before_record` on the same thread.
    pub(crate) fact_writes: parking_lot::ReentrantMutex<()>,
    command: Vec<OsString>,
    sidecar: Mutex<Option<Arc<Sidecar>>>,
    /// The folder holding the Library's `master.db`: a Library hosted on a
    /// Stick records nothing in its Sidecar (wbx-8yh, `sidecar_stick`).
    library_dir: PathBuf,
    /// Set, under the `sidecar` lock, when the service stops: the Sidecar
    /// is not opened again (wbx-45.7).
    closed: AtomicBool,
    /// The separation in progress, if any.
    running: Mutex<Option<Arc<Job>>>,
    /// Where events go to reach clients and the host.
    events: Mutex<Sender<Event>>,
    /// The Intensity measuring on this Sidecar, and whether the service has
    /// closed it.
    pub(crate) intensity: crate::intensity::Lifecycle,
    /// What is known of each track's audio without reading it, and the
    /// background reads that find out the rest (wbx-2ce).
    pub(crate) audio: crate::audio_check::AudioCheck,
}

struct Job {
    track_id: String,
    outcome: Mutex<Option<Result<Separated, ServiceError>>>,
    done: Condvar,
    cancel: Cancel,
}

impl Stems {
    /// For the Library at `master_db`, configured from the environment
    /// ([`SIDECAR_DIR_ENV`], [`SEPARATION_COMMAND_ENV`]). Opens nothing
    /// yet: a service that is never asked about Stems makes no Sidecar.
    pub(crate) fn from_env(master_db: &Path, state_dir: &Path, events: Sender<Event>) -> Arc<Self> {
        let sidecar_dir = std::env::var_os(SIDECAR_DIR_ENV)
            .filter(|dir| !dir.is_empty())
            .map_or_else(
                || wreckordbox_sidecar::default_dir(master_db),
                PathBuf::from,
            );
        let command = std::env::var(SEPARATION_COMMAND_ENV)
            .ok()
            .filter(|command| !command.trim().is_empty())
            .map_or_else(default_command, |command| parse_command(&command));
        let library_dir = master_db
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        Arc::new(Self {
            mutant_edits: Mutex::new(HashMap::default()),
            run_status: Mutex::new(crate::run_status::RunStatus::new(&sidecar_dir)),
            fact_writes: parking_lot::ReentrantMutex::new(()),
            audio: crate::audio_check::AudioCheck::new(
                state_dir,
                &library_dir,
                &sidecar_dir,
                events.clone(),
            ),
            library_dir,
            sidecar_dir,
            state_dir: state_dir.to_path_buf(),
            command,
            sidecar: Mutex::new(None),
            closed: AtomicBool::new(false),
            running: Mutex::new(None),
            events: Mutex::new(events),
            intensity: crate::intensity::Lifecycle::default(),
        })
    }

    /// Stops the separation in progress, if there is one: the engine is
    /// killed and nothing of it is recorded. For a service that is
    /// stopping.
    pub(crate) fn cancel(&self) {
        if let Some(job) = lock(&self.running).as_ref() {
            job.cancel.cancel();
        }
    }

    /// The track being separated now, if any (`stems.status`, wbx-67).
    pub(crate) fn separating(&self) -> Option<String> {
        lock(&self.running).as_ref().map(|job| job.track_id.clone())
    }

    /// Inspect an existing writer without opening it; retain the guard so a
    /// status snapshot cannot race an opening writer. Busy means unknown.
    pub(crate) fn with_current_sidecar<T>(
        &self,
        read: impl FnOnce(Option<&Sidecar>) -> T,
    ) -> Option<T> {
        self.sidecar
            .try_lock()
            .ok()
            .map(|open| read(open.as_deref()))
    }

    /// Commands wait for the slot; only status snapshots may answer busy.
    pub(crate) fn with_sidecar_wait<T>(
        &self,
        read: impl FnOnce(Option<&Sidecar>) -> T,
    ) -> Result<T, ServiceError> {
        let guard =
            crate::mutant_reads::wait_for_slot(&self.sidecar, std::time::Duration::from_secs(5))?;
        Ok(read(guard.as_deref()))
    }

    pub(crate) fn mutant_lock(&self, id: i64) -> Arc<Mutex<()>> {
        let mut locks = lock(&self.mutant_edits);
        locks.retain(|_, lock| lock.strong_count() > 0);
        if let Some(lock) = locks.get(&id).and_then(std::sync::Weak::upgrade) {
            return lock;
        }
        let mutex = Arc::new(Mutex::new(()));
        locks.insert(id, Arc::downgrade(&mutex));
        mutex
    }

    pub(crate) fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    pub(crate) fn library_dir(&self) -> &Path {
        &self.library_dir
    }

    pub(crate) fn sidecar_dir(&self) -> &Path {
        &self.sidecar_dir
    }

    /// Recovery must stay local when a Library's Stick is locked or removed.
    /// Hash only the path, never audio or Library contents.
    pub(crate) fn bulk_recovery_dir(&self) -> PathBuf {
        self.state_dir.join("ledger").join(format!(
            "{:016x}",
            crate::fnv1a(self.sidecar_dir.as_os_str().as_encoded_bytes())
        ))
    }

    /// Bulk publication is outside the native edit guard, so holds its own
    /// Stick authorization for the recording transaction (no Library gate).
    pub(crate) fn bulk_access(
        &self,
    ) -> Result<wreckordbox_stick_protection::Authorization, String> {
        if let Some(root) = wreckordbox_stick_protection::stick_root(&self.sidecar_dir) {
            let Some(_held) = wreckordbox_stick_protection::try_exec_lock(&self.state_dir, &root)
                .map_err(|error| error.to_string())?
            else {
                return Err(
                    "Stick is busy; recording is deferred to local recovery storage".into(),
                );
            };
            // Execution locks are reentrant on this thread: authorization
            // cannot wait after the successful try, and retains the hold.
            return wreckordbox_stick_protection::authorize_stick(&self.state_dir, &root)
                .map_err(|error| error.to_string());
        }
        wreckordbox_stick_protection::authorize(&self.state_dir, &self.sidecar_dir)
            .map_err(|error| error.to_string())
    }

    /// Lets go of the Sidecar for a service that is stopping, as it lets go
    /// of the Library: the writer is closed now (its journal folded in),
    /// not when the last of the service's threads ends, and is not opened
    /// again. A command still holding it closes it when that command ends.
    pub(crate) fn close(&self) {
        self.audio.close();
        let mut sidecar = lock(&self.sidecar);
        self.closed.store(true, Ordering::Release);
        drop(sidecar.take());
    }

    /// The Sidecar, opened on first use; refused once the service stopped.
    ///
    /// A Sidecar on a Stick (wbx-45.11) is handed out, opened (which
    /// writes), or made only while the DJ has that Stick unlocked: checked
    /// on every use, so a command after a lock or an eject is refused.
    pub(crate) fn sidecar(&self) -> Result<Arc<Sidecar>, ServiceError> {
        if let Some(root) = wreckordbox_stick_protection::stick_root(&self.sidecar_dir) {
            if wreckordbox_stick_protection::status(&self.state_dir, &root).protected {
                return Err(ServiceError::new(
                    service_codes::STICK_PROTECTED,
                    wreckordbox_stick_protection::refusal(&root),
                ));
            }
        }
        let mut sidecar =
            crate::mutant_reads::wait_for_slot(&self.sidecar, std::time::Duration::from_secs(5))?;
        if let Some(open) = sidecar.as_ref() {
            return Ok(Arc::clone(open));
        }
        if self.closed.load(Ordering::Acquire) {
            return Err(ServiceError::new(
                service_codes::SERVICE_NOT_RUNNING,
                "the service has stopped and closed the Sidecar".to_owned(),
            ));
        }
        let open = Arc::new(Sidecar::open(&self.sidecar_dir).map_err(|e| sidecar_error(&e))?);
        // Every later write of this handle passes it (wbx-8yh).
        open.set_write_admission(crate::sidecar_stick::admission(
            &self.library_dir,
            &self.sidecar_dir,
            self.state_dir.clone(),
        ));
        *sidecar = Some(Arc::clone(&open));
        Ok(open)
    }

    /// The Sidecar when there is one already, opened or on disk; a reader
    /// that should not be what first makes it asks this way.
    pub(crate) fn sidecar_if_made(&self) -> Result<Option<Arc<Sidecar>>, ServiceError> {
        if lock(&self.sidecar).is_none() && !self.sidecar_dir.join("sidecar.db").is_file() {
            return Ok(None);
        }
        self.sidecar().map(Some)
    }

    /// Sends an event to subscribed clients and the host.
    pub(crate) fn publish(&self, event: &str, data: Value) {
        let _ = lock(&self.events).send(Event {
            event: event.to_owned(),
            data,
        });
    }

    fn separate(
        self: &Arc<Self>,
        found: ParentAudio,
        again: bool,
    ) -> Result<Separated, ServiceError> {
        // Before anything is written, the fingerprint's Facts included, and
        // whether or not `again` (wbx-45.14).
        crate::sidecar_stick::refuse_background_work(
            &self.library_dir,
            &self.sidecar_dir,
            "Stem separation",
        )?;
        let fingerprint = self.fingerprint(found.parent(), found.path())?;
        let (_, marked_stale) = self.before_record(&found, Some(&fingerprint), None)?;
        let parent = found.parent().clone();
        let job = {
            // Held while deciding, so two requests for one track cannot
            // both decide to separate it.
            let mut running = lock(&self.running);
            if let Some(job) = running.as_ref() {
                if job.track_id != parent.id {
                    return Err(ServiceError::new(
                        codes::SEPARATION_BUSY,
                        format!(
                            "track {} is being separated; one track at a time. Try again when it is done.",
                            job.track_id
                        ),
                    ));
                }
                Arc::clone(job)
            } else {
                let sidecar = self.sidecar()?;
                let current = sidecar
                    .current_stems(&parent.id, &fingerprint)
                    .map_err(|e| sidecar_error(&e))?
                    // Stems whose files have been removed are not Stems.
                    .filter(|set| set.stems.iter().all(|stem| stem.path.is_file()))
                    .filter(|_| !again);
                if let Some(stems) = current {
                    return Ok(Separated {
                        track: parent,
                        reused: true,
                        stems,
                        marked_stale,
                    });
                }
                let job = Arc::new(Job {
                    track_id: parent.id.clone(),
                    outcome: Mutex::new(None),
                    done: Condvar::new(),
                    cancel: Cancel::default(),
                });
                *running = Some(Arc::clone(&job));
                let (stems, work) = (Arc::clone(self), Arc::clone(&job));
                std::thread::spawn(move || {
                    let outcome = stems.run(&sidecar, &work, &found, &fingerprint, marked_stale);
                    *lock(&stems.running) = None;
                    *lock(&work.outcome) = Some(outcome);
                    work.done.notify_all();
                });
                job
            }
        };
        let mut outcome = lock(&job.outcome);
        loop {
            if let Some(outcome) = outcome.as_ref() {
                return outcome.clone();
            }
            outcome = job
                .done
                .wait(outcome)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// One separation, start to finish, on its own thread: a Run, the
    /// engine, then the check and the record.
    fn run(
        &self,
        sidecar: &Sidecar,
        job: &Job,
        found: &ParentAudio,
        fingerprint: &Fingerprint,
        marked_stale: Vec<i64>,
    ) -> Result<Separated, ServiceError> {
        let parent = found.parent().clone();
        let path = found.path();
        let source = Source::new(SourceKind::Tool, "separation-engine");
        let run = sidecar
            .begin_run(
                &source,
                &format!(
                    "Separate track {} \"{}\" into Stems",
                    parent.id, parent.title
                ),
            )
            .map_err(|e| sidecar_error(&e))?;
        let recorded = sidecar
            .workspace(run)
            .map_err(|e| sidecar_error(&e))
            .and_then(|workspace| {
                let mut progress = |stage: &str, fraction: f64| {
                    self.publish(
                        events::STEMS_PROGRESS,
                        json!(StemsProgress {
                            track_id: parent.id.clone(),
                            stage: stage.to_owned(),
                            fraction,
                        }),
                    );
                };
                separation::separate(&self.command, path, &workspace, &job.cancel, &mut progress)
            })
            .and_then(|separation| {
                let files: Vec<(Role, PathBuf)> = separation
                    .stems
                    .iter()
                    .filter_map(|(name, file)| Some((Role::named(name)?, file.clone())))
                    .collect();
                // Observed and recorded under one hold: no accept between
                // (wbx-j8k).
                let _facts = self.hold_facts();
                self.before_record(found, Some(fingerprint), Some(run))?;
                crate::fact_hold::about_to_commit("stems");
                sidecar
                    .record_stems(&NewStems {
                        track_id: &parent.id,
                        fingerprint,
                        parent_samples: separation.source_samples,
                        sample_rate: separation.sample_rate,
                        files: &files,
                        source: &source,
                        produced_by: json!({
                            "engine": "separation-engine",
                            "engine_version": separation.engine_version,
                            "model": separation.model,
                            "mode": "four_stem",
                            "quality": "standard",
                        }),
                        run,
                    })
                    .map_err(|e| sidecar_error(&e))
            });
        sidecar.discard_workspace(run);
        let _ = sidecar.finish_run(
            run,
            &match &recorded {
                Ok(_) => "recorded".to_owned(),
                Err(error) => format!("{}: {}", error.code, error.message),
            },
        );
        let stems = recorded?;
        self.changed(&parent.id, Some(stems.fact_id), &[]);
        Ok(Separated {
            track: parent,
            reused: false,
            stems,
            marked_stale,
        })
    }

    fn changed(&self, track_id: &str, fact_id: Option<i64>, stale: &[i64]) {
        self.publish(
            events::SIDECAR_CHANGED,
            json!(SidecarChanged {
                track_id: track_id.to_owned(),
                kind: wreckordbox_sidecar::stems::STEMS.name.to_owned(),
                fact_id,
                stale: stale.to_vec(),
            }),
        );
    }
}

impl Stems {
    /// Why the separation engine cannot be started, when its program is not
    /// on this computer. Looks for the file only; starts nothing.
    pub(crate) fn engine_missing(&self) -> Option<String> {
        let Some(program) = self.command.first().map(Path::new) else {
            return Some("no separation engine is configured".to_owned());
        };
        // As starting it would look: a bare name on the PATH, else the path.
        let there = if program.components().count() > 1 {
            program.is_file()
        } else {
            std::env::var_os("PATH").is_some_and(|path| {
                std::env::split_paths(&path).any(|folder| folder.join(program).is_file())
            })
        };
        (!there).then(|| {
            format!(
                "The separation engine is not installed on this computer: there is no {}. Set {SEPARATION_COMMAND_ENV} to the command that runs it.",
                program.display()
            )
        })
    }

    /// As [`fingerprint`], read now on this thread, and kept as evidence of
    /// what the file holds, so showing the track later needs no read
    /// (`audio_check`). For commands the DJ starts, with nothing held.
    pub(crate) fn fingerprint(
        &self,
        parent: &Parent,
        path: &Path,
    ) -> Result<Fingerprint, ServiceError> {
        fingerprint_with(parent, path, |path| self.audio.read_now(path))
    }

    /// The fingerprint for a question, not a recording: the one kept while
    /// the file has the size and time it had when read, else read now.
    pub(crate) fn fingerprint_or_known(
        &self,
        parent: &Parent,
        path: &Path,
    ) -> Result<Fingerprint, ServiceError> {
        fingerprint_with(parent, path, |path| self.audio.current(path))
    }
}

/// The fingerprint of a track's audio, or why its file cannot be read.
pub(crate) fn fingerprint(parent: &Parent, path: &Path) -> Result<Fingerprint, ServiceError> {
    fingerprint_with(parent, path, wreckordbox_sidecar::fingerprint_file)
}

fn fingerprint_with(
    parent: &Parent,
    path: &Path,
    read: impl FnOnce(&Path) -> Result<Fingerprint, SidecarError>,
) -> Result<Fingerprint, ServiceError> {
    if !path.is_file() {
        return Err(ServiceError::new(
            codes::TRACK_FILE_MISSING,
            format!(
                "the audio file of track {} \"{}\" is missing: there is no {}",
                parent.id,
                parent.title,
                path.display()
            ),
        ));
    }
    read(path).map_err(|e| {
        ServiceError::new(
            codes::TRACK_FILE_MISSING,
            format!(
                "the audio file of track {} \"{}\" cannot be read: {e}",
                parent.id, parent.title
            ),
        )
    })
}

pub(crate) fn sidecar_error(error: &SidecarError) -> ServiceError {
    let code = match error {
        SidecarError::StemLength { .. } => codes::STEM_LENGTH_MISMATCH,
        SidecarError::StemSet(_) | SidecarError::Audio { .. } => codes::SEPARATION_FAILED,
        // The handle's write admission (wbx-8yh): its words stand alone.
        SidecarError::Refused(why) => {
            return ServiceError::new(crate::protocol::codes::SIDECAR_ON_STICK, why.clone());
        }
        _ => codes::SIDECAR_FAILED,
    };
    let what = if code == codes::SIDECAR_FAILED {
        "the Sidecar failed"
    } else {
        "the Stems were refused"
    };
    ServiceError::new(code, format!("{what}: {error}"))
}

/// The engine as a checkout has it: the virtual environment
/// `uv sync --extra full` makes in `separation-engine/`, with the models
/// kept in the user's cache folder.
fn default_command() -> Vec<OsString> {
    let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../separation-engine");
    let models = dirs::cache_dir()
        .unwrap_or_else(|| PathBuf::from(".cache"))
        .join("wreckordbox/separation/models");
    vec![
        engine.join(".venv/bin/python").into_os_string(),
        "-m".into(),
        "stemsplitter_engine".into(),
        "--model-dir".into(),
        models.into_os_string(),
    ]
}

fn parse_command(text: &str) -> Vec<OsString> {
    let text = text.trim();
    if text.starts_with('[') {
        if let Ok(words) = serde_json::from_str::<Vec<String>>(text) {
            return words.into_iter().map(OsString::from).collect();
        }
    }
    text.split_whitespace().map(OsString::from).collect()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
