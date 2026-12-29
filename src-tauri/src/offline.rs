//! Offline copies in the window (`wreckordbox_offline`): the commands that
//! make, refresh and remove them, the workers that copy, the background
//! look for stale copies and for tracks to keep offline, and the seam every
//! reader of audio goes through ([`readable`]).
//!
//! - **Reading.** A deck load, the preview, the waveform, a loop export and
//!   analysis open [`readable`]'s file: the copy when there is a good one
//!   (answered from the manifest and the local disk, never the original's
//!   mount), else the file the track names. Writing to the file and showing
//!   it in the file manager keep the original.
//! - **Copying.** Two workers take the queue in turn, each copy under the
//!   Stick guard for the offline folder (a folder chosen on a Stick is
//!   refused while that Stick is protected). Progress reaches the window as
//!   [`OFFLINE_CHANGED`], at most four times a second for each track.
//! - **Stale.** Each copy's original is compared with what was copied at
//!   Library open and every ten minutes, each mount given a few seconds
//!   through the bounded probe. A change is flagged, not refreshed. A file
//!   wreckordbox itself writes ([`original_rewritten`]) has its copy made
//!   again instead.
//! - **Keep every track offline.** With the DJ's setting on, every track
//!   whose original is remote and has no copy is queued at Library open and
//!   once a minute after (so tracks added are taken up within the minute);
//!   stale copies are left flagged.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{Emitter as _, Manager as _, State};
use wreckordbox_offline::{Settings, State as OfflineState, Store};

use crate::commands::blocking;
use crate::error::{AppError, AppResult, ErrorKind};
use crate::state::AppState;

/// The window's event for a change of any track's offline copy:
/// [`OfflineChangedDto`].
pub const OFFLINE_CHANGED: &str = "offline:changed";

/// Copies made at once.
const WORKERS: usize = 2;

/// How long each mount has to answer for a look at stale copies.
const STALE_BUDGET: Duration = Duration::from_secs(4);

/// How often every copy's original is looked at.
const STALE_EVERY: Duration = Duration::from_secs(600);

/// How often the keep-every-track setting looks for tracks without a copy.
const KEEP_ALL_EVERY: Duration = Duration::from_secs(60);

/// The least time between two progress events for one track.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// One track's offline state, for the list.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineTrackDto {
    pub id: String,
    pub state: OfflineState,
    /// How far its copy has got, 0 to 1, while it is copying.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
}

/// The offline folder and what it holds: Preferences and the status line.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineStatusDto {
    /// Offline copies can be made: there is a data folder.
    pub available: bool,
    pub folder: String,
    pub default_folder: String,
    /// The DJ chose the folder.
    pub custom_folder: bool,
    pub keep_all: bool,
    pub count: usize,
    pub bytes: u64,
    /// Copies being made or waiting to be.
    pub copying: usize,
    /// The last copy that failed, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// [`OFFLINE_CHANGED`]'s payload.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineChangedDto {
    pub tracks: Vec<OfflineTrackDto>,
    pub status: OfflineStatusDto,
}

/// What a request to make or refresh copies did.
#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineQueuedDto {
    /// Queued to be copied.
    pub queued: usize,
    /// On a disk of this machine: nothing to copy.
    pub local: usize,
    /// Had a copy already, or were already queued.
    pub already: usize,
}

/// One copy to make.
struct Job {
    original: String,
    ids: Vec<String>,
    /// Queued by the keep-every-track setting: dropped when it is turned off.
    background: bool,
}

type Emit = Arc<dyn Fn(OfflineChangedDto) + Send + Sync>;

struct Copier {
    queue: Mutex<VecDeque<Job>>,
    ready: Condvar,
    /// Originals whose copy is to stop.
    cancelled: Mutex<HashSet<String>>,
    started: OnceLock<()>,
    app: OnceLock<(Arc<AppState>, Emit)>,
    last_error: Mutex<Option<String>>,
}

fn copier() -> &'static Copier {
    static COPIER: OnceLock<Copier> = OnceLock::new();
    COPIER.get_or_init(|| Copier {
        queue: Mutex::new(VecDeque::new()),
        ready: Condvar::new(),
        cancelled: Mutex::new(HashSet::new()),
        started: OnceLock::new(),
        app: OnceLock::new(),
        last_error: Mutex::new(None),
    })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn store() -> AppResult<&'static Store> {
    wreckordbox_offline::shared().ok_or_else(|| {
        AppError::new(
            ErrorKind::NotFound,
            "Offline copies need wreckordbox's data folder, and there is none.",
        )
    })
}

/// The file a reader of `track`'s audio opens, given the path its id names:
/// its offline copy when it has a good one, else what
/// [`crate::device_library::openable`] gives. Never asks the original's
/// mount about a track with a copy.
pub(crate) fn readable(state: &AppState, track: &str, path: PathBuf) -> PathBuf {
    if let Some(copy) = wreckordbox_offline::shared().and_then(|store| store.resolve_path(&path)) {
        return copy;
    }
    crate::device_library::openable(state, track, path)
}

/// [`readable`] for a path alone (analysis, which has no device track).
pub(crate) fn readable_path(path: &Path) -> PathBuf {
    wreckordbox_offline::shared()
        .and_then(|store| store.resolve_path(path))
        .unwrap_or_else(|| path.to_owned())
}

/// Each row's offline state, for the list: hash lookups, and a walk of a
/// folder not seen since the mount table was last read. `None` when offline
/// copies are not available, or the track's file is on a local disk.
pub(crate) fn row_states(paths: &[&str]) -> Vec<Option<OfflineState>> {
    let Some(store) = wreckordbox_offline::shared() else {
        return vec![None; paths.len()];
    };
    store
        .states(paths)
        .into_iter()
        .map(|state| (state != OfflineState::Local).then_some(state))
        .collect()
}

fn status_of(store: &Store) -> OfflineStatusDto {
    let settings = store.settings();
    let usage = store.usage();
    OfflineStatusDto {
        available: true,
        folder: store.folder().to_string_lossy().into_owned(),
        default_folder: store.default_folder().to_string_lossy().into_owned(),
        custom_folder: settings.folder.is_some(),
        keep_all: settings.keep_all,
        count: usage.count,
        bytes: usage.bytes,
        copying: store.copying_count(),
        last_error: lock(&copier().last_error).clone(),
    }
}

fn status() -> OfflineStatusDto {
    wreckordbox_offline::shared().map_or_else(
        || OfflineStatusDto {
            available: false,
            folder: String::new(),
            default_folder: String::new(),
            custom_folder: false,
            keep_all: false,
            count: 0,
            bytes: 0,
            copying: 0,
            last_error: None,
        },
        status_of,
    )
}

fn announce(tracks: Vec<OfflineTrackDto>) {
    if let Some((_, emit)) = copier().app.get() {
        emit(OfflineChangedDto {
            tracks,
            status: status(),
        });
    }
}

fn announce_state(store: &Store, original: &str, ids: &[String], progress: Option<f32>) {
    let state = store.state(original);
    announce(
        ids.iter()
            .map(|id| OfflineTrackDto {
                id: id.clone(),
                state,
                progress,
            })
            .collect(),
    );
}

/// The ids of the Library's tracks whose file is each of `originals`.
fn ids_of(state: &AppState, originals: &HashSet<&str>) -> HashMap<String, Vec<String>> {
    let mut found: HashMap<String, Vec<String>> = HashMap::new();
    let Ok(library) = state.library() else {
        return found;
    };
    for row in 0..library.len() {
        let path = library.folder_path.get(row);
        if originals.contains(path) {
            found
                .entry(path.to_owned())
                .or_default()
                .push(library.ids.get(row).copied().unwrap_or(0).to_string());
        }
    }
    found
}

/// Puts jobs on the queue, starting the workers the first time.
fn enqueue(jobs: Vec<Job>) {
    if jobs.is_empty() {
        return;
    }
    let copier = copier();
    copier.started.get_or_init(|| {
        for n in 0..WORKERS {
            let _ = std::thread::Builder::new()
                .name(format!("offline-copy-{n}"))
                .spawn(work);
        }
    });
    lock(&copier.queue).extend(jobs);
    copier.ready.notify_all();
}

/// One worker: takes jobs until the process ends.
fn work() {
    let copier = copier();
    loop {
        let job = {
            let mut queue = lock(&copier.queue);
            loop {
                if let Some(job) = queue.pop_front() {
                    break job;
                }
                if let Some(store) = wreckordbox_offline::shared() {
                    let _ = store.flush();
                }
                queue = copier
                    .ready
                    .wait_timeout(queue, Duration::from_secs(5))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        };
        copy_one(&job);
    }
}

fn copy_one(job: &Job) {
    let Some(store) = wreckordbox_offline::shared() else {
        return;
    };
    let copier = copier();
    if lock(&copier.cancelled).remove(&job.original) {
        store.unqueue(&job.original);
        announce_state(store, &job.original, &job.ids, None);
        return;
    }
    // A folder on a protected Stick is refused, as any write there is.
    let guard = copier
        .app
        .get()
        .map(|(state, _)| crate::stick_guard::enter(state.backup_dir(), &store.folder()));
    if let Some(Err(refused)) = guard {
        store.unqueue(&job.original);
        *lock(&copier.last_error) = Some(refused.message.clone());
        announce_state(store, &job.original, &job.ids, None);
        return;
    }
    announce_state(store, &job.original, &job.ids, Some(0.0));
    let mut last = Instant::now();
    let outcome = store.copy(&job.original, &mut |done, total| {
        if lock(&copier.cancelled).contains(&job.original) {
            return false;
        }
        if last.elapsed() >= PROGRESS_EVERY {
            last = Instant::now();
            #[allow(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                reason = "a fraction for a progress bar"
            )]
            let fraction = if total == 0 {
                1.0
            } else {
                (done as f64 / total as f64) as f32
            };
            announce(
                job.ids
                    .iter()
                    .map(|id| OfflineTrackDto {
                        id: id.clone(),
                        state: OfflineState::Copying,
                        progress: Some(fraction),
                    })
                    .collect(),
            );
        }
        true
    });
    lock(&copier.cancelled).remove(&job.original);
    drop(guard);
    match outcome {
        Ok(_) => {
            tracing::info!(original = %job.original, "offline copy made");
        }
        Err(wreckordbox_offline::CopyError::Cancelled) => {}
        Err(error) => {
            tracing::warn!(original = %job.original, error = %error, "offline copy failed");
            let name = Path::new(&job.original).file_name().map_or_else(
                || job.original.clone(),
                |name| name.to_string_lossy().into_owned(),
            );
            *lock(&copier.last_error) = Some(format!("{name}: {error}"));
        }
    }
    announce_state(store, &job.original, &job.ids, None);
}

/// wreckordbox wrote into `original` (a key written into its tags): its
/// copy, if it has one, is made again rather than flagged stale.
pub(crate) fn original_rewritten(original: &Path) {
    let Some(store) = wreckordbox_offline::shared() else {
        return;
    };
    let Some(text) = original.to_str() else {
        return;
    };
    if !store.rewritten(text) || !store.queue(text) {
        return;
    }
    let ids = copier()
        .app
        .get()
        .and_then(|(state, _)| ids_of(state, &HashSet::from([text])).remove(text))
        .unwrap_or_default();
    enqueue(vec![Job {
        original: text.to_owned(),
        ids,
        background: false,
    }]);
}

/// The Library's tracks by their file, for `tracks` (ids).
fn originals_of(state: &AppState, tracks: &[String]) -> AppResult<Vec<(String, Vec<String>)>> {
    let library = state.library()?;
    let mut by_path: Vec<(String, Vec<String>)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for id in tracks {
        let Some(path) = library.audio_path_of(id).filter(|path| !path.is_empty()) else {
            continue;
        };
        if let Some(&index) = at.get(path) {
            if let Some((_, ids)) = by_path.get_mut(index) {
                ids.push(id.clone());
            }
        } else {
            at.insert(path.to_owned(), by_path.len());
            by_path.push((path.to_owned(), vec![id.clone()]));
        }
    }
    Ok(by_path)
}

fn queue_copies(state: &AppState, tracks: &[String], refresh: bool) -> AppResult<OfflineQueuedDto> {
    let store = store()?;
    let mut done = OfflineQueuedDto::default();
    let mut jobs = Vec::new();
    for (original, ids) in originals_of(state, tracks)? {
        let has = store.has_copy(&original);
        if !has && !store.is_remote(&original) {
            done.local += ids.len();
            continue;
        }
        if (has && !refresh) || !store.queue(&original) {
            done.already += ids.len();
            continue;
        }
        done.queued += ids.len();
        jobs.push(Job {
            original,
            ids,
            background: false,
        });
    }
    let announced: Vec<OfflineTrackDto> = jobs
        .iter()
        .flat_map(|job| {
            job.ids.iter().map(|id| OfflineTrackDto {
                id: id.clone(),
                state: OfflineState::Copying,
                progress: None,
            })
        })
        .collect();
    enqueue(jobs);
    announce(announced);
    Ok(done)
}

/// Make available offline: queues a copy of each track whose original is
/// on a remote mount and has none.
#[tauri::command]
pub async fn offline_make(
    state: State<'_, Arc<AppState>>,
    tracks: Vec<String>,
) -> AppResult<OfflineQueuedDto> {
    let state = Arc::clone(&state);
    blocking("offline_make", move || {
        // Copies go to the offline folder: refused at once on a protected Stick.
        let _access = crate::stick_guard::enter(state.backup_dir(), &store()?.folder())?;
        queue_copies(&state, &tracks, false)
    })
    .await
}

/// Refresh offline copy: copies each track's original again, replacing its
/// copy (a stale one, typically).
#[tauri::command]
pub async fn offline_refresh(
    state: State<'_, Arc<AppState>>,
    tracks: Vec<String>,
) -> AppResult<OfflineQueuedDto> {
    let state = Arc::clone(&state);
    blocking("offline_refresh", move || {
        // Copies go to the offline folder: refused at once on a protected Stick.
        let _access = crate::stick_guard::enter(state.backup_dir(), &store()?.folder())?;
        queue_copies(&state, &tracks, true)
    })
    .await
}

/// Remove offline copy: each track's copy is removed (or stopped, while it
/// is being made); the track is read from its original again.
#[tauri::command]
pub async fn offline_remove(
    state: State<'_, Arc<AppState>>,
    tracks: Vec<String>,
) -> AppResult<usize> {
    let state = Arc::clone(&state);
    blocking("offline_remove", move || {
        let store = store()?;
        // Removed from the offline folder, which may be on a Stick.
        let _access = crate::stick_guard::enter(state.backup_dir(), &store.folder())?;
        let mut removed = 0;
        let mut announced = Vec::new();
        for (original, ids) in originals_of(&state, &tracks)? {
            if store.state(&original) == OfflineState::Copying {
                lock(&copier().cancelled).insert(original.clone());
            }
            let gone = store.remove(&original).map_err(|e| {
                AppError::new(
                    ErrorKind::ReadOnly,
                    "The offline copy could not be removed.",
                )
                .with_detail(e.to_string())
            })?;
            if gone {
                removed += ids.len();
            }
            let now = store.state(&original);
            announced.extend(ids.into_iter().map(|id| OfflineTrackDto {
                id,
                state: now,
                progress: None,
            }));
        }
        announce(announced);
        Ok(removed)
    })
    .await
}

/// The offline folder and what it holds.
#[tauri::command]
pub async fn offline_status() -> AppResult<OfflineStatusDto> {
    blocking("offline_status", || Ok(status())).await
}

/// Preferences › Offline copies: the folder (`None` for the default) and
/// whether every remote track is kept offline. Copies already made stay in
/// the folder they were made in; a new folder starts empty.
#[tauri::command]
pub async fn offline_set_settings(
    state: State<'_, Arc<AppState>>,
    folder: Option<String>,
    keep_all: bool,
) -> AppResult<OfflineStatusDto> {
    let state = Arc::clone(&state);
    blocking("offline_set_settings", move || {
        let store = store()?;
        let folder = folder
            .filter(|folder| !folder.trim().is_empty())
            .map(PathBuf::from);
        if let Some(chosen) = &folder {
            if !chosen.is_absolute() {
                return Err(AppError::new(
                    ErrorKind::Malformed,
                    "Choose a whole folder path for offline copies.",
                ));
            }
            // Never a folder on a protected Stick.
            drop(crate::stick_guard::enter(state.backup_dir(), chosen)?);
        }
        let was = store.settings();
        store
            .set_settings(&Settings {
                folder: folder.clone(),
                keep_all,
            })
            .map_err(|e| {
                AppError::new(
                    ErrorKind::ReadOnly,
                    "The offline settings could not be saved.",
                )
                .with_detail(e.to_string())
            })?;
        if was.keep_all && !keep_all {
            drop_background();
        }
        if keep_all && (!was.keep_all || was.folder != folder) {
            let state = Arc::clone(&state);
            std::thread::spawn(move || keep_all_scan(&state));
        }
        announce(Vec::new());
        Ok(status())
    })
    .await
}

/// Takes the keep-every-track jobs that have not started off the queue.
fn drop_background() {
    let Some(store) = wreckordbox_offline::shared() else {
        return;
    };
    let dropped: Vec<Job> = {
        let mut queue = lock(&copier().queue);
        let (dropped, kept): (Vec<Job>, Vec<Job>) = queue.drain(..).partition(|job| job.background);
        queue.extend(kept);
        dropped
    };
    let mut announced = Vec::new();
    for job in dropped {
        store.unqueue(&job.original);
        let now = store.state(&job.original);
        announced.extend(job.ids.into_iter().map(|id| OfflineTrackDto {
            id,
            state: now,
            progress: None,
        }));
    }
    announce(announced);
}

/// With the setting on: queues every track whose original is remote and
/// has no copy.
fn keep_all_scan(state: &AppState) {
    let Some(store) = wreckordbox_offline::shared() else {
        return;
    };
    if !store.settings().keep_all {
        return;
    }
    let Ok(library) = state.library() else { return };
    let paths: Vec<&str> = (0..library.len())
        .map(|row| library.folder_path.get(row))
        .collect();
    let states = store.states(&paths);
    let mut jobs: Vec<Job> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for (row, (path, now)) in paths.iter().zip(states).enumerate() {
        if now != OfflineState::Streaming {
            continue;
        }
        let id = library.ids.get(row).copied().unwrap_or(0).to_string();
        if let Some(&index) = at.get(path) {
            if let Some(job) = jobs.get_mut(index) {
                job.ids.push(id);
            }
            continue;
        }
        if !store.queue(path) {
            continue;
        }
        at.insert(path, jobs.len());
        jobs.push(Job {
            original: (*path).to_owned(),
            ids: vec![id],
            background: true,
        });
    }
    if jobs.is_empty() {
        return;
    }
    tracing::info!(
        tracks = jobs.len(),
        "keeping every remote track offline: copies queued"
    );
    let announced: Vec<OfflineTrackDto> = jobs
        .iter()
        .flat_map(|job| {
            job.ids.iter().map(|id| OfflineTrackDto {
                id: id.clone(),
                state: OfflineState::Copying,
                progress: None,
            })
        })
        .collect();
    enqueue(jobs);
    announce(announced);
}

/// Looks at every copy's original and tells the window which changed.
fn stale_sweep(state: &AppState) {
    let Some(store) = wreckordbox_offline::shared() else {
        return;
    };
    let changed = store.check_stale(None, STALE_BUDGET);
    if changed.is_empty() {
        return;
    }
    tracing::info!(
        copies = changed.len(),
        "offline copies whose original changed"
    );
    let wanted: HashSet<&str> = changed.iter().map(String::as_str).collect();
    let ids = ids_of(state, &wanted);
    let mut announced = Vec::new();
    for original in &changed {
        let now = store.state(original);
        for id in ids.get(original).into_iter().flatten() {
            announced.push(OfflineTrackDto {
                id: id.clone(),
                state: now,
                progress: None,
            });
        }
    }
    announce(announced);
}

/// Starts the window's side: events, and the background looks once the
/// Library is loaded. Nothing runs where there is no data folder.
pub(crate) fn start<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if wreckordbox_offline::shared().is_none() {
        return;
    }
    let state = Arc::clone(app.state::<Arc<AppState>>().inner());
    let handle = app.clone();
    let emit: Emit = Arc::new(move |payload| {
        let _ = handle.emit(OFFLINE_CHANGED, payload);
    });
    let _ = copier().app.set((Arc::clone(&state), emit));
    let _ = std::thread::Builder::new()
        .name("offline-watch".into())
        .spawn(move || {
            while state.library().is_err() {
                std::thread::sleep(Duration::from_secs(2));
            }
            stale_sweep(&state);
            keep_all_scan(&state);
            let (mut stale_at, mut keep_at) = (Instant::now(), Instant::now());
            loop {
                std::thread::sleep(Duration::from_secs(5));
                if keep_at.elapsed() >= KEEP_ALL_EVERY {
                    keep_at = Instant::now();
                    keep_all_scan(&state);
                }
                if stale_at.elapsed() >= STALE_EVERY {
                    stale_at = Instant::now();
                    stale_sweep(&state);
                }
            }
        });
}

/// Looks at the originals of `tracks` now, for the DJ who wants to know
/// (and for tests): which are stale.
#[tauri::command]
pub async fn offline_check(
    state: State<'_, Arc<AppState>>,
    tracks: Vec<String>,
) -> AppResult<Vec<OfflineTrackDto>> {
    let state = Arc::clone(&state);
    blocking("offline_check", move || {
        let store = store()?;
        let originals = originals_of(&state, &tracks)?;
        let paths: Vec<String> = originals.iter().map(|(path, _)| path.clone()).collect();
        let _ = store.check_stale(Some(&paths), STALE_BUDGET);
        let mut out = Vec::new();
        for (original, ids) in originals {
            let now = store.state(&original);
            let progress = store.progress(&original);
            out.extend(ids.into_iter().map(|id| OfflineTrackDto {
                id,
                state: now,
                progress,
            }));
        }
        announce(out.clone());
        Ok(out)
    })
    .await
}
