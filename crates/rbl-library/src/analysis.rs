//! Analysing a track and keeping the result, for any holder of the core.
//!
//! [`analyse_file_with`] is the one decode both front ends analyse through,
//! so a track analysed from the command line has the grid, key and
//! waveforms the window would have given it.
//! [`LibraryCore::keep_analysis`] keeps a result as the window's
//! `analyse_track` does (`src-tauri/src/analysis.rs`): the three analysis
//! files journalled and published first, then the row that names them.
//!
//! Decoding holds no lock: compute with [`analyse`], then keep the result.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rbl_analysis::{Analysis, AnalysisOptions, AnalysisPreset};
use rbl_anlz::RekordboxWaves;
use rbl_audio::AudioError;
use rbl_db::DbError;
use serde::{Deserialize, Serialize};

use crate::{History, Host, LibraryCore};

/// How much of a file is held in memory for analysis, in seconds.
///
/// Tempo and key are global properties and three minutes settle them, so
/// thirty minutes is plenty for both and stops a two-hour mix from becoming
/// a gigabyte of samples. The grid and the waveforms still have to reach
/// the end of the track, as rekordbox's do (a CDJ draws nothing past where
/// they stop), so the rest of a longer file is decoded too, but streamed.
pub const DECODE_CAP_SECS: f64 = 1800.0;

/// How near an existing memory cue has to be to the first beat to count as
/// one already there: re-analysing with the same settings places the first
/// beat on the same millisecond, so this only absorbs rounding.
pub const FIRST_BEAT_CUE_TOLERANCE_MS: u32 = 5;

/// How often a watcher of an analysis is shown the waveform so far.
const DRAWING_INTERVAL: Duration = Duration::from_millis(50);

/// Where the window leaves the DJ's analysis preferences for the clients
/// that have no window, in the shared state folder.
pub const SETTINGS_FILE: &str = "analysis-settings.json";

/// Which analyser: the window's Preferences > Analysis mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// One constant tempo for the whole track.
    Rekordbox,
    /// Follows tempo changes.
    #[default]
    Rbxport,
}

/// How a key analysis finds is named in the Library.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyNotation {
    /// `Am`.
    #[default]
    Classic,
    /// `8A`.
    Alphanumeric,
}

/// The DJ's analysis preferences. The defaults are the window's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    default,
    rename_all(serialize = "snake_case", deserialize = "snake_case")
)]
pub struct Settings {
    pub mode: Mode,
    pub min_bpm: f64,
    pub max_bpm: f64,
    /// Analyse the key too. Off keeps the key a track already has.
    pub detect_key: bool,
    pub key_notation: KeyNotation,
    /// Add a memory cue on the first beat, unless one is there.
    pub first_beat_cue: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            min_bpm: 70.0,
            max_bpm: 180.0,
            detect_key: true,
            key_notation: KeyNotation::default(),
            first_beat_cue: false,
        }
    }
}

impl Settings {
    /// What the window last stored in `state_dir`; `None` when it stored
    /// nothing, or nothing that can be used.
    #[must_use]
    pub fn stored(state_dir: &Path) -> Option<Self> {
        let bytes = std::fs::read(state_dir.join(SETTINGS_FILE)).ok()?;
        let settings: Self = serde_json::from_slice(&bytes)
            .inspect_err(
                |error| tracing::warn!(%error, "the stored analysis settings are not readable"),
            )
            .ok()?;
        settings.options().ok()?;
        Some(settings)
    }

    /// Stores these for [`Self::stored`].
    pub fn store(&self, state_dir: &Path) -> std::io::Result<()> {
        rbl_core::durable::create_dir_all(state_dir)?;
        rbl_core::durable::write(
            &state_dir.join(SETTINGS_FILE),
            &serde_json::to_vec_pretty(self)?,
        )
    }

    /// These as the analyser takes them, or why they cannot be used.
    pub fn options(&self) -> Result<AnalysisOptions, &'static str> {
        let preset = match self.mode {
            Mode::Rekordbox => AnalysisPreset::Rekordbox,
            Mode::Rbxport => AnalysisPreset::Rbxport,
        };
        options(preset, self.min_bpm, self.max_bpm, true)
    }
}

/// The analyser's options for a preset searched between two tempos.
pub fn options(
    preset: AnalysisPreset,
    min_bpm: f64,
    max_bpm: f64,
    high_precision: bool,
) -> Result<AnalysisOptions, &'static str> {
    if !min_bpm.is_finite()
        || !max_bpm.is_finite()
        || min_bpm < 40.0
        || max_bpm > 300.0
        || min_bpm >= max_bpm
    {
        return Err("Choose a valid BPM range between 40 and 300.");
    }
    let mut options = preset.options();
    options.tempo.min_bpm = min_bpm;
    options.tempo.max_bpm = max_bpm;
    options.tempo.placement = if high_precision {
        rbl_analysis::tempo::Placement::Attack
    } else {
        rbl_analysis::tempo::Placement::Envelope
    };
    Ok(options)
}

/// Where an analysis shows its waveform as the file decodes, for a deck that
/// has the track loaded.
pub struct Drawing<'a> {
    /// Called with each snapshot: the waveform so far, over the whole track.
    pub publish: &'a dyn Fn(rbl_analysis::waveform::Waveform),
    /// The track's length as the library has it, for a file whose container
    /// does not say how long it is.
    pub length_secs: Option<f64>,
}

/// One file analysed, nothing of it kept yet.
pub struct Analysed {
    pub analysis: Analysis,
    pub waves: RekordboxWaves,
    /// The whole file's length.
    pub duration_secs: f64,
}

/// Decodes and analyses the file at `path`. Holds no lock and writes
/// nothing. Blocking, for seconds.
pub fn analyse(path: &Path, options: &AnalysisOptions) -> Result<Analysed, AudioError> {
    let (analysis, waves, duration_secs) = analyse_file_with(
        path,
        DECODE_CAP_SECS,
        None,
        |error| error,
        &|samples, rate, _complete| Ok(rbl_analysis::analyse_with(samples, rate, *options)),
    )?;
    Ok(Analysed {
        analysis,
        waves,
        duration_secs,
    })
}

/// Decodes and analyses a whole file, holding at most `head_secs` of it.
///
/// The tempo, key and level come from the first `head_secs`. A file longer
/// than that is decoded on to its end without being kept: its waveform is
/// built from every sample, start to finish, and the grid is carried on at
/// the head's last tempo, so both reach the end of the track the way
/// rekordbox's do [OBS: a 40.8-minute rekordbox export has `PWV5`/`PWV7`
/// for all 2,447.9 s and its last beat at 2,447.5 s]. Before this the
/// waveform and grid stopped at the half hour (#156).
///
/// With `drawing`, every sample also goes through a waveform builder from
/// the start, and a snapshot of it is published as the file decodes, laid
/// out over the length the container declares (or the library's, when it
/// does not): the waveform fills in from the left. That is a second
/// waveform pass, about a fifth of the analysis, so only a deck that is
/// watching asks for it.
///
/// rekordbox's own colour and 3-band waveforms are drawn from every frame
/// of the file, in stereo, as the decode goes.
///
/// `run` is given the head's samples, their rate and whether they are the
/// whole file; `undecodable` makes the caller's error of a decode's.
///
/// Resolves to the analysis, those waveforms and the file's length in seconds.
pub fn analyse_file_with<E>(
    path: &Path,
    head_secs: f64,
    drawing: Option<&Drawing<'_>>,
    undecodable: impl Fn(AudioError) -> E,
    run: &impl Fn(&[f32], u32, bool) -> Result<Analysis, E>,
) -> Result<(Analysis, RekordboxWaves, f64), E> {
    let mut stream = rbl_audio::MonoStream::open(path).map_err(&undecodable)?;
    let mut creator = rbl_analysis::wave_creator::WaveCreator::new(stream.sample_rate());
    if let Some(frames) = stream.expected_frames() {
        creator.reserve(frames);
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a positive number of seconds at an audio rate"
    )]
    let cap = (head_secs.max(0.0) * f64::from(stream.sample_rate())) as usize;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a positive number of seconds at an audio rate"
    )]
    let expected = stream
        .expected_frames()
        .and_then(|frames| usize::try_from(frames).ok())
        .or_else(|| {
            drawing?
                .length_secs
                .map(|secs| (secs * f64::from(stream.sample_rate())) as usize)
        })
        .unwrap_or(0);
    let mut head: Vec<f32> = Vec::with_capacity(cap.min(1 << 24));
    // The whole file's waveform, which begins with the head: built past the
    // head, or from the first sample for a drawing.
    let mut builder: Option<rbl_analysis::waveform::Builder> = None;
    // How much of the head the builder has been given.
    let mut fed = 0;
    let mut past_head = false;
    let mut shown = std::time::Instant::now();
    while let Some((chunk, frames)) = stream.next_frames() {
        creator.push(frames);
        if past_head {
            if let Some(builder) = builder.as_mut() {
                builder.push(chunk);
            }
        } else {
            head.extend_from_slice(chunk);
            if drawing.is_some() || head.len() > cap {
                let builder = builder.get_or_insert_with(|| {
                    rbl_analysis::waveform::Builder::new(stream.sample_rate())
                });
                builder.push(&head[fed..]);
                fed = head.len();
            }
            if head.len() > cap {
                head.truncate(cap);
                head.shrink_to_fit();
                past_head = true;
            }
        }
        if let (Some(drawing), Some(builder)) = (drawing, builder.as_ref()) {
            if shown.elapsed() >= DRAWING_INTERVAL {
                (drawing.publish)(builder.snapshot(expected));
                shown = std::time::Instant::now();
            }
        }
    }
    // All of it, while the tempo, key and phrases are worked out.
    if let (Some(drawing), Some(builder)) = (drawing, builder.as_ref()) {
        (drawing.publish)(builder.snapshot(builder.samples()));
    }
    if head.is_empty() {
        return Err(undecodable(AudioError::Unsupported(
            "decoded no samples".into(),
        )));
    }
    let rate = stream.sample_rate();
    let audio = rbl_audio::Audio {
        samples: head,
        sample_rate: rate,
        source_channels: stream.source_channels(),
    };
    let mut analysis = run(&audio.samples, rate, !past_head)?;
    let waves = rekordbox_waves(creator.finish());
    let Some(builder) = builder.filter(|_| past_head) else {
        return Ok((analysis, waves, audio.duration_secs()));
    };
    #[allow(
        clippy::cast_precision_loss,
        reason = "a sample count well inside f64's exact range"
    )]
    let duration_secs = builder.samples() as f64 / f64::from(rate.max(1));
    analysis.peak = analysis.peak.max(builder.peak());
    analysis.tempo.extend_to(duration_secs);
    analysis.waveform = builder.finish();
    Ok((analysis, waves, duration_secs))
}

/// The analyser's waveforms as the file author takes them: the same payloads.
fn rekordbox_waves(waves: rbl_analysis::wave_creator::Waves) -> RekordboxWaves {
    RekordboxWaves {
        pwav: waves.pwav,
        pwv2: waves.pwv2,
        pwvc: waves.pwvc,
        pwv3: waves.pwv3,
        pwv4: waves.pwv4,
        pwv5: waves.pwv5,
        pwv6: waves.pwv6,
        pwv7: waves.pwv7,
    }
}

/// What a track's row says of its analysis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// BPM x100, as rekordbox stores it; 0 for none.
    pub bpm_x100: u32,
    /// Empty for none.
    pub key: String,
    /// Share-relative; empty for none.
    pub analysis_path: String,
}

/// What [`LibraryCore::keep_analysis`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub before: Row,
    pub after: Row,
    pub beats: usize,
    pub duration_sec: u32,
    /// Where a memory cue was added on the first beat, when one was.
    pub first_beat_cue_ms: Option<u32>,
    /// Whether the cover handed over was filled in.
    pub artwork_filled: bool,
    /// What could not be done after the analysis was saved.
    pub warnings: Vec<String>,
}

/// Why a track's analysis may not be replaced.
pub const LOCKED: &str = "This track's analysis is locked. Unlock it to analyze.";

impl LibraryCore {
    /// Keeps `analysed` as `track`'s analysis: the files in the share tree,
    /// then the BPM, key, length and analysis path on its row, in one write
    /// through the single edit path; then the first-beat memory cue and the
    /// `cover`, for a track that has none. Outside the edit history, as the
    /// window's own analysis is: nothing takes it back.
    ///
    /// Refuses what [`Self::file_edit`] refuses, and a locked track, before
    /// any file is touched. `recorded` is called with the result inside the
    /// write, before the Ledger names it. The index is not read again: the
    /// caller does that once for a batch ([`Self::refresh_tracks`]).
    pub fn keep_analysis(
        &self,
        host: &dyn Host,
        track: &str,
        analysed: &Analysed,
        settings: &Settings,
        cover: Option<&Path>,
        recorded: &dyn Fn(&Kept),
    ) -> Result<Kept, DbError> {
        let _edit = self.file_edit()?;
        let location = self
            .location()
            .map_err(|e| DbError::NotInstalled(e.to_string()))?;
        crate::file_journal::recover(self.recovery_dir(), &location)?;
        // From the database, not the index: a batch keeps several before
        // the index is read again.
        let (audio, before, relative) = {
            let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly)?;
            if crate::grid_edit::locked(&db, &location, self.recovery_dir())?.contains(track) {
                return Err(DbError::WriteRefused(LOCKED.into()));
            }
            let (audio, before) = row_of(&db, track)?;
            let relative = if before.analysis_path.is_empty() {
                rbl_db::write::analysis_data_path(db.connection(), track)?
            } else {
                before.analysis_path.clone()
            };
            (audio, before, relative)
        };

        let dat = rbl_anlz::resolve(&location.share_root, &relative);
        let files: [PathBuf; 3] = [
            dat.clone(),
            rbl_anlz::sibling(&dat, "EXT"),
            rbl_anlz::sibling(&dat, "2EX"),
        ];
        let existing = files.each_ref().map(|path| rbl_anlz::Anlz::read(path).ok());
        let beats: Vec<rbl_anlz::Beat> = analysed
            .analysis
            .tempo
            .beats
            .iter()
            .map(|beat| rbl_anlz::Beat {
                beat_number: beat.beat_number,
                tempo_x100: beat.tempo_x100,
                time_ms: beat.time_ms,
            })
            .collect();
        let authored = rbl_anlz::author_with_rekordbox_waves(
            &rbl_anlz::share_tree_ppth(&audio),
            &beats,
            &analysed.waves,
            rbl_anlz::Existing {
                dat: existing[0].as_ref(),
                ext: existing[1].as_ref(),
                two_ex: existing[2].as_ref(),
            },
        );
        let found = settings
            .detect_key
            .then_some(analysed.analysis.key.as_ref())
            .flatten()
            .map(|key| match settings.key_notation {
                KeyNotation::Classic => key.name.clone(),
                KeyNotation::Alphanumeric => key.camelot(),
            });
        let bpm_x100 = whole(analysed.analysis.tempo.bpm * 100.0);
        let mut kept = Kept {
            after: Row {
                bpm_x100,
                key: found.clone().unwrap_or_else(|| before.key.clone()),
                analysis_path: relative.clone(),
            },
            before,
            beats: beats.len(),
            duration_sec: whole(analysed.duration_secs),
            first_beat_cue_ms: None,
            artwork_filled: false,
            warnings: Vec::new(),
        };

        let [dat, ext, two_ex] = files;
        let journal = crate::file_journal::FileJournal::prepare(
            self.recovery_dir(),
            &location,
            track,
            bpm_x100,
            Some(relative.clone()),
            true,
            &[
                (dat, authored.dat),
                (ext, authored.ext),
                (two_ex, authored.two_ex),
            ],
        )?;
        if let Err(error) = journal.publish() {
            journal.rollback()?;
            return Err(error);
        }
        let first_beat = settings
            .first_beat_cue
            .then(|| beats.first().map(|beat| beat.time_ms))
            .flatten();
        let written = self.write_then(
            host,
            History::Outside,
            |writer| {
                // A new or sparsely imported Library may not name this key yet.
                if let Some(key) = &found {
                    writer.ensure_detected_key(key)?;
                }
                writer.set_analysis(
                    track,
                    &rbl_db::write::AnalysisWrite {
                        bpm_x100,
                        key: found.as_deref(),
                        analysis_path: &relative,
                        length_sec: Some(kept.duration_sec),
                    },
                )?;
                // The analysis stands from here: what fails after it is
                // said, never turned into a failure of the whole.
                if let Some(at) = first_beat {
                    match first_beat_cue(writer, track, at) {
                        Ok(added) => kept.first_beat_cue_ms = added.then_some(at),
                        Err(error) => kept.warnings.push(format!(
                            "The analysis was saved, but the first-beat memory cue could not be added: {error}"
                        )),
                    }
                }
                if let Some(cover) = cover {
                    match fill_cover(writer, track, cover) {
                        Ok(filled) => kept.artwork_filled = filled,
                        Err(error) => kept.warnings.push(format!(
                            "The analysis was saved, but the cover could not be added: {error}"
                        )),
                    }
                }
                recorded(&kept);
                Ok(())
            },
            |_, ()| Ok(()),
        );
        if let Err(error) = written {
            journal.reconcile(&location)?;
            return Err(error);
        }
        journal.commit()?;
        Ok(kept)
    }

    /// The tracks whose analysis is locked, by rekordbox's own mark or the
    /// window's grid editor.
    pub fn locked_analyses(&self) -> Result<std::collections::BTreeSet<String>, DbError> {
        let location = self
            .location()
            .map_err(|e| DbError::NotInstalled(e.to_string()))?;
        let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly)?;
        crate::grid_edit::locked(&db, &location, self.recovery_dir())
    }

    /// Reads the tracks again after writes that did not: publishes the new
    /// index and answers the change to tell clients about.
    pub fn refresh_tracks(&self, host: &dyn Host) -> Result<crate::Change, DbError> {
        let _gate = self.edit_gate().lock();
        let db = self.open_read_only()?;
        let generation = self.refresh_after_edit(host, &db, crate::Touched::Tracks)?;
        Ok(crate::Change {
            kind: crate::Touched::Tracks.change_kind(),
            generation,
        })
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped into 0..=u32::MAX first"
)]
fn whole(value: f64) -> u32 {
    value.round().clamp(0.0, f64::from(u32::MAX)) as u32
}

/// The track's audio path as the Library stores it, and its analysis row.
fn row_of(db: &rbl_db::Library, track: &str) -> Result<(String, Row), DbError> {
    use rusqlite::OptionalExtension as _;
    db.connection()
        .query_row(
            "SELECT COALESCE(c.FolderPath, ''), COALESCE(c.BPM, 0), COALESCE(k.ScaleName, ''), \
             COALESCE(c.AnalysisDataPath, '') FROM djmdContent c LEFT JOIN djmdKey k ON k.ID = c.KeyID \
             WHERE c.ID = ?1 AND c.rb_local_deleted = 0",
            [track],
            |r| {
                Ok((
                    r.get(0)?,
                    Row {
                        bpm_x100: r.get(1)?,
                        key: r.get(2)?,
                        analysis_path: r.get(3)?,
                    },
                ))
            },
        )
        .optional()?
        .ok_or_else(|| DbError::WriteRefused(format!("Track {track} is not in the Library.")))
}

/// Adds a memory cue at `at` unless a memory cue (or loop) starts there.
fn first_beat_cue(
    writer: &mut rbl_db::write::Writer,
    track: &str,
    at: u32,
) -> Result<bool, DbError> {
    let there: bool = writer.library().connection().query_row(
        "SELECT EXISTS(SELECT 1 FROM djmdCue WHERE ContentID = ?1 AND Kind IN (0, 4) \
         AND COALESCE(rb_local_deleted, 0) = 0 AND ABS(InMsec - ?2) <= ?3)",
        rusqlite::params![track, at, FIRST_BEAT_CUE_TOLERANCE_MS],
        |r| r.get(0),
    )?;
    if !there {
        writer.add_cue(track, rbl_index::Cue::MEMORY, at)?;
    }
    Ok(!there)
}

/// Gives the track the cover staged at `cover`, unless it has one now.
fn fill_cover(
    writer: &mut rbl_db::write::Writer,
    track: &str,
    cover: &Path,
) -> Result<bool, DbError> {
    let empty: bool = writer.library().connection().query_row(
        "SELECT COALESCE(ImagePath, '') = '' FROM djmdContent WHERE ID = ?1",
        [track],
        |r| r.get(0),
    )?;
    if empty {
        writer.set_artwork_with_undo(track, Some(cover))?;
    }
    Ok(empty)
}
