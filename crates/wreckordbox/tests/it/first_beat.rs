//! First-beat measurement, proposal, listing, acceptance, refusals and
//! rejection/reopen through the real `wreckordbox` CLI against a service on a
//! fixture Library.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::path::Path;

use crate::common::Sandbox;
use serde_json::{json, Value};

use super::review::{ok, refused};

const SAMPLE_RATE: u32 = 44_100;
const BPM: f64 = 125.0;
const FIRST_GRID_BEAT_S: f64 = 0.350;
const DURATION_S: f64 = 16.0;

/// Synthesizes a 16-bit PCM mono WAV with silence, a quiet upper-band riser,
/// and full-level 4-on-the-floor kicks starting at beat `kick_start_beat`
/// (0-indexed into the grid starting at `FIRST_GRID_BEAT_S`).
fn write_shifted_house_wav(path: &Path, kick_start_beat: usize) {
    let total = (DURATION_S * f64::from(SAMPLE_RATE)) as usize;
    let mut pcm = vec![0.0_f32; total];
    let period = 60.0 / BPM;
    let first_kick_s = FIRST_GRID_BEAT_S + kick_start_beat as f64 * period;

    // Quiet upper-band riser from 0.80 s to first_kick_s (no low-end kick).
    let riser_start = (0.80 * f64::from(SAMPLE_RATE)) as usize;
    let riser_end = ((first_kick_s * f64::from(SAMPLE_RATE)) as usize).min(total);
    for (i, sample) in pcm[riser_start..riser_end].iter_mut().enumerate() {
        let t = i as f64 / f64::from(SAMPLE_RATE);
        let frac = i as f64 / (riser_end - riser_start).max(1) as f64;
        let freq = 600.0 + 1800.0 * frac;
        *sample += (0.06 * frac * (2.0 * std::f64::consts::PI * freq * t).sin()) as f32;
    }

    // Full-level low-frequency kicks + light off-beat hi-hats from first_kick_s on.
    let mut beat_idx = kick_start_beat;
    loop {
        let beat_s = FIRST_GRID_BEAT_S + beat_idx as f64 * period;
        if beat_s >= DURATION_S - 0.15 {
            break;
        }
        let start = (beat_s * f64::from(SAMPLE_RATE)) as usize;
        let kick_len = (0.14 * f64::from(SAMPLE_RATE)) as usize;
        for k in 0..kick_len {
            let pos = start + k;
            if pos >= total {
                break;
            }
            let t = k as f64 / f64::from(SAMPLE_RATE);
            let env = (-t / 0.045).exp();
            let phase =
                2.0 * std::f64::consts::PI * (55.0 * t + 75.0 * 0.02 * (1.0 - (-t / 0.02).exp()));
            pcm[pos] += (0.85 * env * phase.sin()) as f32;
        }
        // Light upper-band off-beat hat halfway between kicks.
        let hat_start = ((beat_s + period * 0.5) * f64::from(SAMPLE_RATE)) as usize;
        let hat_len = (0.04 * f64::from(SAMPLE_RATE)) as usize;
        for k in 0..hat_len {
            let pos = hat_start + k;
            if pos >= total {
                break;
            }
            let t = k as f64 / f64::from(SAMPLE_RATE);
            let env = (-t / 0.012).exp();
            pcm[pos] += (0.14 * env * (2.0 * std::f64::consts::PI * 3200.0 * t).sin()) as f32;
        }
        beat_idx += 1;
    }

    write_mono_wav_16bit(path, SAMPLE_RATE, &pcm);
}

fn write_mono_wav_16bit(path: &Path, sample_rate: u32, samples: &[f32]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let data_bytes = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1_u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let q = (clamped * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}

/// Imports a synthetic shifted house track and writes its `.DAT` beat grid
/// starting at `FIRST_GRID_BEAT_S` (so `kick_start_beat = 3` sits on bar 1 beat 4).
fn setup_shifted_track(sandbox: &Sandbox, name: &str, kick_start_beat: usize) -> (String, String) {
    let audio = sandbox.path().join("audio").join(name);
    write_shifted_house_wav(&audio, kick_start_beat);
    let mut track = String::new();
    sandbox.edit(|writer| {
        track = writer.import_file(&audio).unwrap();
    });
    let relative = format!("/PIONEER/USBANLZ/{track}/ANLZ0000.DAT");
    write_beat_grid(sandbox, &track, &relative, FIRST_GRID_BEAT_S, 0);
    (track, relative)
}

fn write_beat_grid(
    sandbox: &Sandbox,
    track: &str,
    relative: &str,
    first_beat_s: f64,
    phase_offset: u16,
) {
    let mut beats = Vec::new();
    let mut idx = 0_u16;
    loop {
        let at = first_beat_s + f64::from(idx) * 60.0 / BPM;
        if at >= DURATION_S {
            break;
        }
        beats.push(rbl_anlz::Beat {
            beat_number: (idx + phase_offset) % 4 + 1,
            tempo_x100: (BPM * 100.0).round() as u16,
            time_ms: (at * 1000.0).round() as u32,
        });
        idx += 1;
    }
    let file = rbl_anlz::resolve(&sandbox.location().share_root, relative);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let bytes = rbl_anlz::AnlzBuilder::new()
        .path("/audio/synth.wav")
        .beat_grid(&beats)
        .finish();
    std::fs::write(&file, bytes).unwrap();
    sandbox.edit(|writer| {
        writer
            .library()
            .connection()
            .execute(
                "UPDATE djmdContent SET AnalysisDataPath = ?1 WHERE ID = ?2",
                (relative, track),
            )
            .unwrap();
    });
}

fn read_beat_at(sandbox: &Sandbox, relative: &str, time_ms: u32) -> rbl_anlz::Beat {
    let file = rbl_anlz::resolve(&sandbox.location().share_root, relative);
    let bytes = std::fs::read(&file).unwrap();
    let anlz = rbl_anlz::parse(&bytes).unwrap();
    *anlz
        .beat_grid()
        .unwrap()
        .iter()
        .min_by_key(|b| b.time_ms.abs_diff(time_ms))
        .unwrap()
}

/// Reads all live cues `(kind, in_ms, out_ms)` of `track` from the fixture Library.
fn read_live_cues(sandbox: &Sandbox, track: &str) -> Vec<(i64, i64, Option<i64>)> {
    let db = rbl_db::Library::open(sandbox.location().clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    let mut stmt = db
        .connection()
        .prepare(
            "SELECT Kind, InMsec, OutMsec FROM djmdCue WHERE ContentID = ?1 AND COALESCE(rb_local_deleted, 0) = 0 ORDER BY InMsec, Kind",
        )
        .unwrap();
    stmt.query_map([track], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

/// Inserts a cue `(kind: 0 = memory, 1 = Hot A, ...)` directly into the fixture Library.
fn seed_cue(sandbox: &Sandbox, track: &str, kind: u8, position_ms: u32) {
    sandbox.edit(|writer| {
        writer.add_cue(track, kind, position_ms).unwrap();
    });
}

fn record_first_beat(sandbox: &Sandbox, track: &str, proposal: &Value, confidence: &str) -> i64 {
    let value = proposal.to_string();
    let recorded = ok(
        sandbox,
        &[
            "facts",
            "record",
            track,
            "first_beat",
            &value,
            "--source",
            "agent:first-beat",
            "--confidence",
            confidence,
        ],
    );
    recorded["facts"][0]["id"].as_i64().unwrap()
}

#[test]
fn grid_first_beat_measures_shifted_track_and_never_projects_automatically() {
    let s = Sandbox::new();
    let (track, relative) = setup_shifted_track(&s, "shifted.wav", 3);

    // JSON measurement
    let measured = ok(&s, &["grid", "first-beat", &track]);
    let entry = &measured["tracks"][0];
    assert_eq!(entry["track_id"], track, "{measured}");
    assert_eq!(entry["status"], "propose", "{measured}");
    assert_eq!(entry["measurement"]["time_ms"], 1790, "{measured}");
    assert_eq!(entry["measurement"]["grid_bar"], 1, "{measured}");
    assert_eq!(entry["measurement"]["grid_beat"], 4, "{measured}");
    assert_eq!(entry["measurement"]["shift_beats"], 3, "{measured}");
    assert_eq!(entry["measurement"]["flags"], json!([]), "{measured}");
    assert!(
        entry["measurement"]["confidence"].as_f64().unwrap() >= 0.85,
        "{measured}"
    );
    assert_eq!(entry["proposal"]["time_ms"], 1790, "{measured}");
    assert_eq!(entry["proposal"]["shift_beats"], 3, "{measured}");

    // Human-readable text mode also works
    let text = s.cli(&["grid", "first-beat", &track]);
    assert!(text.status.success(), "{}", text.stderr);
    assert!(text.stdout.contains("propose"), "{}", text.stdout);
    assert!(text.stdout.contains("shift 3"), "{}", text.stdout);

    // Record Fact with high confidence (0.99) — Projection must NEVER apply it.
    let fact_id = record_first_beat(&s, &track, &entry["proposal"], "0.99");
    let projected = ok(&s, &["project"]);
    assert_eq!(
        projected["changes"],
        json!([]),
        "first_beat must never auto-apply: {projected}"
    );
    assert_eq!(read_beat_at(&s, &relative, 1790).beat_number, 4);

    // Listed in Review with field `first_beat` and current bar position in `before`.
    let waiting = ok(&s, &["review", "waiting", "--field", "first_beat"]);
    let rows = waiting["waiting"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{waiting}");
    assert_eq!(rows[0]["fact"], fact_id);
    assert_eq!(rows[0]["field"], "first_beat");
    assert_eq!(rows[0]["before"]["grid_bar"], 1);
    assert_eq!(rows[0]["before"]["grid_beat"], 4);
    assert_eq!(rows[0]["before"]["time_ms"], 1790);
    assert_eq!(rows[0]["after"]["time_ms"], 1790);
    assert_eq!(rows[0]["after"]["shift_beats"], 3);

    // Bulk/filter accepts must NOT accept `first_beat`: only explicit Fact ID does.
    let token_all = ok(&s, &["review", "waiting"])["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let res_all = ok(
        &s,
        &[
            "review", "accept", "--all", "--token", &token_all, "--source", "dj",
        ],
    );
    assert_eq!(
        res_all["count"], 0,
        "bulk --all must not accept first_beat: {res_all}"
    );
    let token_field = waiting["token"].as_str().unwrap().to_owned();
    let err_field = refused(
        &s,
        &[
            "review",
            "accept",
            "--field",
            "first_beat",
            "--token",
            &token_field,
            "--source",
            "dj",
        ],
    );
    assert_eq!(err_field["code"], "bad_request", "{err_field}");

    // Grid is still untouched (beat at 1790 ms is still beat 4).
    assert_eq!(read_beat_at(&s, &relative, 1790).beat_number, 4);
}

#[test]
fn accept_applies_downbeat_and_refuses_when_protected_or_locked_or_changed() {
    let s = Sandbox::new();
    let (track, relative) = setup_shifted_track(&s, "accept.wav", 3);
    let measured = ok(&s, &["grid", "first-beat", &track]);
    let proposal = measured["tracks"][0]["proposal"].clone();
    let fact_id = record_first_beat(&s, &track, &proposal, "0.91");

    let token_now = || {
        ok(&s, &["review", "waiting", "--field", "first_beat"])["token"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    // 1. Refused under Library Protection.
    s.protect(true);
    let tok = token_now();
    let err = refused(
        &s,
        &[
            "review",
            "accept",
            &fact_id.to_string(),
            "--token",
            &tok,
            "--source",
            "dj",
        ],
    );
    assert_eq!(err["code"], "library_protected", "{err}");
    assert_eq!(read_beat_at(&s, &relative, 1790).beat_number, 4);
    s.protect(false);

    // 2. Refused when beat grid is locked (native Analysed bit 0x80).
    // Stop service via fresh sandbox for DB lock mutation, or mutate while idle?
    // Wait: set lock directly via SQLite on a second track before service reads,
    // or test locked on its own sandbox below! Let's accept this track cleanly here.
    let tok = token_now();
    let accepted = ok(
        &s,
        &[
            "review",
            "accept",
            &fact_id.to_string(),
            "--token",
            &tok,
            "--source",
            "dj",
        ],
    );
    assert_eq!(accepted["count"], 1, "{accepted}");
    assert!(
        accepted["undo_entry"].as_i64().is_some(),
        "single accept returns undo_entry: {accepted}"
    );
    assert_eq!(
        read_beat_at(&s, &relative, 1790).beat_number,
        1,
        "beat at 1790 ms should now be beat 1 of bar 1"
    );
    // Accepting also adds a plain memory cue (Kind 0) on the accepted beat.
    assert_eq!(
        read_live_cues(&s, &track),
        vec![(0, 1790, None)],
        "accept must add a memory cue at 1790 ms"
    );
    // Proposal is gone from Review waiting.
    let after = ok(&s, &["review", "waiting", "--field", "first_beat"]);
    assert!(after["waiting"].as_array().unwrap().is_empty(), "{after}");
}

#[test]
fn accept_refuses_when_grid_is_locked() {
    let s = Sandbox::new();
    let (track, relative) = setup_shifted_track(&s, "locked.wav", 3);
    // Lock the beat grid natively (Analysed |= 128) before starting the service.
    s.edit(|writer| {
        writer
            .library()
            .connection()
            .execute(
                "UPDATE djmdContent SET Analysed = COALESCE(Analysed, 0) | 128 WHERE ID = ?1",
                [track.as_str()],
            )
            .unwrap();
    });

    let measured = ok(&s, &["grid", "first-beat", &track]);
    let fact_id = record_first_beat(&s, &track, &measured["tracks"][0]["proposal"], "0.91");
    let tok = ok(&s, &["review", "waiting", "--field", "first_beat"])["token"]
        .as_str()
        .unwrap()
        .to_owned();

    let err = refused(
        &s,
        &[
            "review",
            "accept",
            &fact_id.to_string(),
            "--token",
            &tok,
            "--source",
            "dj",
        ],
    );
    let msg = err["message"].as_str().unwrap().to_lowercase();
    assert!(
        msg.contains("locked"),
        "expected clear locked message: {err}"
    );
    assert_eq!(read_beat_at(&s, &relative, 1790).beat_number, 4);
    assert!(
        read_live_cues(&s, &track).is_empty(),
        "locked refusal must leave neither grid edit nor memory cue"
    );
}

#[test]
fn accept_refuses_when_grid_changed_since_proposal() {
    let s = Sandbox::new();
    let (track, relative) = setup_shifted_track(&s, "changed.wav", 3);
    let measured = ok(&s, &["grid", "first-beat", &track]);
    let mut proposal = measured["tracks"][0]["proposal"].clone();
    // Simulate a proposal made against an older beat grid hash.
    proposal["grid_hash"] = json!("bg1:0000000000000000");

    let fact_id = record_first_beat(&s, &track, &proposal, "0.91");
    let tok = ok(&s, &["review", "waiting", "--field", "first_beat"])["token"]
        .as_str()
        .unwrap()
        .to_owned();

    let err = refused(
        &s,
        &[
            "review",
            "accept",
            &fact_id.to_string(),
            "--token",
            &tok,
            "--source",
            "dj",
        ],
    );
    assert_eq!(err["code"], "review_changed", "{err}");
    let msg = err["message"].as_str().unwrap().to_lowercase();
    assert!(
        msg.contains("changed"),
        "expected clear changed message: {err}"
    );
    assert_eq!(read_beat_at(&s, &relative, 1790).beat_number, 4);
}

#[test]
fn reject_and_reopen_first_beat_proposal() {
    let s = Sandbox::new();
    let (track, _relative) = setup_shifted_track(&s, "reject.wav", 3);
    let measured = ok(&s, &["grid", "first-beat", &track]);
    let fact_id = record_first_beat(&s, &track, &measured["tracks"][0]["proposal"], "0.91");

    let rejected = ok(
        &s,
        &["review", "reject", &fact_id.to_string(), "--source", "dj"],
    );
    assert_eq!(rejected["count"], 1, "{rejected}");
    assert!(
        ok(&s, &["review", "waiting", "--field", "first_beat"])["waiting"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let reopened = ok(
        &s,
        &["review", "reopen", &fact_id.to_string(), "--source", "dj"],
    );
    assert_eq!(
        reopened["reopened"].as_array().unwrap().len(),
        1,
        "{reopened}"
    );
    let back = ok(&s, &["review", "waiting", "--field", "first_beat"]);
    assert_eq!(back["waiting"].as_array().unwrap().len(), 1, "{back}");
    assert_eq!(back["waiting"][0]["fact"], fact_id);
}

#[test]
fn existing_memory_cue_at_entry_point_is_not_duplicated_and_hot_cues_stay_untouched() {
    let s = Sandbox::new();
    let (track, relative) = setup_shifted_track(&s, "existing_cue.wav", 3);
    // Existing memory cue within 20 ms of 1790 ms (at 1795 ms) + Hot Cue A at 4000 ms.
    seed_cue(&s, &track, 0, 1795);
    seed_cue(&s, &track, 1, 4000);

    let measured = ok(&s, &["grid", "first-beat", &track]);
    let fact_id = record_first_beat(&s, &track, &measured["tracks"][0]["proposal"], "0.91");
    let waiting = ok(&s, &["review", "waiting", "--field", "first_beat"]);
    assert_eq!(waiting["waiting"][0]["before"]["has_memory_cue_at"], true);
    assert_eq!(waiting["waiting"][0]["after"]["adds_memory_cue"], false);
    let tok = waiting["token"].as_str().unwrap().to_owned();

    let accepted = ok(
        &s,
        &[
            "review",
            "accept",
            &fact_id.to_string(),
            "--token",
            &tok,
            "--source",
            "dj",
        ],
    );
    assert_eq!(accepted["count"], 1, "{accepted}");
    assert!(
        accepted.get("notices").is_none(),
        "no earlier cue notice expected: {accepted}"
    );
    assert_eq!(read_beat_at(&s, &relative, 1790).beat_number, 1);
    // Still exactly the original memory cue at 1795 ms and Hot Cue A at 4000 ms.
    assert_eq!(
        read_live_cues(&s, &track),
        vec![(0, 1795, None), (1, 4000, None)]
    );
}

#[test]
fn earlier_memory_cue_is_reported_beforehand_and_removed_on_accept() {
    let s = Sandbox::new();
    let (track, relative) = setup_shifted_track(&s, "earlier_cue.wav", 3);
    // Earlier memory cue at 0:00.46 (460 ms), plus Hot Cue B at 300 ms (hot cue ignored).
    seed_cue(&s, &track, 0, 460);
    seed_cue(&s, &track, 2, 300);

    let measured = ok(&s, &["grid", "first-beat", &track]);
    let fact_id = record_first_beat(&s, &track, &measured["tracks"][0]["proposal"], "0.91");
    let waiting = ok(&s, &["review", "waiting", "--field", "first_beat"]);
    assert_eq!(
        waiting["waiting"][0]["before"]["earlier_memory_cue_ms"],
        460
    );
    assert_eq!(
        waiting["waiting"][0]["after"]["removes_memory_cues_ms"],
        json!([460])
    );
    assert_eq!(waiting["waiting"][0]["after"]["adds_memory_cue"], true);
    let tok = waiting["token"].as_str().unwrap().to_owned();

    // Accept in JSON mode and verify notices says what was removed.
    let accepted = ok(
        &s,
        &[
            "review",
            "accept",
            &fact_id.to_string(),
            "--token",
            &tok,
            "--source",
            "dj",
        ],
    );
    assert_eq!(accepted["count"], 1, "{accepted}");
    assert_eq!(
        accepted["notices"],
        json!(["removed the earlier memory cue at 0:00.46"]),
        "{accepted}"
    );
    assert_eq!(read_beat_at(&s, &relative, 1790).beat_number, 1);
    // The earlier memory cue at 460 ms is removed so the entry point is the
    // first memory cue; Hot Cue B at 300 ms is kept untouched; the new memory
    // cue is added at 1790 ms.
    assert_eq!(
        read_live_cues(&s, &track),
        vec![(2, 300, None), (0, 1790, None)]
    );
}

#[test]
fn legacy_first_beat_fact_without_phrase_fields_still_works_and_adds_memory_cue() {
    let s = Sandbox::new();
    let (track, relative) = setup_shifted_track(&s, "legacy.wav", 3);
    let measured = ok(&s, &["grid", "first-beat", &track]);
    let grid_hash = measured["tracks"][0]["grid_hash"].as_str().unwrap();

    // Legacy value recorded before candidate/agreement/agreeing_landmarks existed.
    let legacy = json!({
        "time_ms": 1790,
        "shift_beats": 3,
        "flags": [],
        "grid_hash": grid_hash,
    });
    let fact_id = record_first_beat(&s, &track, &legacy, "0.90");
    let waiting = ok(&s, &["review", "waiting", "--field", "first_beat"]);
    assert_eq!(waiting["waiting"].as_array().unwrap().len(), 1, "{waiting}");
    assert_eq!(waiting["waiting"][0]["after"]["adds_memory_cue"], true);
    let tok = waiting["token"].as_str().unwrap().to_owned();

    let accepted = ok(
        &s,
        &[
            "review",
            "accept",
            &fact_id.to_string(),
            "--token",
            &tok,
            "--source",
            "dj",
        ],
    );
    assert_eq!(accepted["count"], 1, "{accepted}");
    assert_eq!(read_beat_at(&s, &relative, 1790).beat_number, 1);
    assert_eq!(read_live_cues(&s, &track), vec![(0, 1790, None)]);

    // One single window_grid Ledger entry in the DJ's Run (grid + cue together).
    let runs = ok(&s, &["runs", "list", "--limit", "1"]);
    let run_id = runs["runs"][0]["id"].as_i64().unwrap();
    let shown = ok(&s, &["runs", "show", &run_id.to_string()]);
    let lib_entries: Vec<&Value> = shown["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["store"] == "library")
        .collect();
    assert_eq!(
        lib_entries.len(),
        1,
        "grid edit and memory cue must be ONE Ledger entry: {shown}"
    );
    assert_eq!(lib_entries[0]["kind"], "window_grid", "{shown}");
}

#[test]
fn grid_first_beat_prints_both_candidates_and_agreement_on_structured_track() {
    let s = Sandbox::new();
    // Synthesise a longer structured track (~84 s at 125 BPM = 175 beats) with
    // 1-bar bare-kick count-in (beats 3..7), then 32-beat intro (7..39),
    // build (39..71), drop (71..103), breakdown (103..135), drop 2 (135..170).
    let dur_s = 85.0_f64;
    let total = (dur_s * f64::from(SAMPLE_RATE)) as usize;
    let mut pcm = vec![0.0_f32; total];
    let period = 60.0 / BPM;
    let beats_n = ((dur_s - FIRST_GRID_BEAT_S) / period) as usize;
    let mut beats = Vec::with_capacity(beats_n);
    for idx in 0..beats_n {
        let at = FIRST_GRID_BEAT_S + idx as f64 * period;
        beats.push(rbl_anlz::Beat {
            beat_number: (idx % 4 + 1) as u16,
            tempo_x100: (BPM * 100.0).round() as u16,
            time_ms: (at * 1000.0).round() as u32,
        });
    }
    let add_k = |buf: &mut [f32], s_pos: usize, amp: f32| {
        let len = (0.14 * f64::from(SAMPLE_RATE)) as usize;
        for k in 0..len {
            let pos = s_pos + k;
            if pos >= buf.len() {
                break;
            }
            let t = k as f64 / f64::from(SAMPLE_RATE);
            let env = (-t / 0.045).exp();
            let phase =
                2.0 * std::f64::consts::PI * (55.0 * t + 75.0 * 0.02 * (1.0 - (-t / 0.02).exp()));
            buf[pos] += (f64::from(amp) * env * phase.sin()) as f32;
        }
    };
    let add_h = |buf: &mut [f32], s_pos: usize, amp: f32| {
        let len = (0.04 * f64::from(SAMPLE_RATE)) as usize;
        for k in 0..len {
            let pos = s_pos + k;
            if pos >= buf.len() {
                break;
            }
            let t = k as f64 / f64::from(SAMPLE_RATE);
            let env = (-t / 0.014).exp();
            buf[pos] +=
                (f64::from(amp) * env * (2.0 * std::f64::consts::PI * 3600.0 * t).sin()) as f32;
        }
    };
    for (idx, beat) in beats.iter().enumerate() {
        let s_s = f64::from(beat.time_ms) / 1000.0;
        let sample = (s_s * f64::from(SAMPLE_RATE)).round() as usize;
        let off = ((s_s + period * 0.5) * f64::from(SAMPLE_RATE)).round() as usize;
        if (3..7).contains(&idx) {
            // 1-bar bare-kick count-in
            add_k(&mut pcm, sample, 0.78);
        } else if (7..39).contains(&idx) {
            // Intro
            add_k(&mut pcm, sample, 0.78);
            add_h(&mut pcm, off, 0.18);
        } else if (39..71).contains(&idx) {
            // Build (kicks + hats + loud mid/high chord stabs)
            add_k(&mut pcm, sample, 0.80);
            add_h(&mut pcm, off, 0.25);
            let len = (period * 0.6 * f64::from(SAMPLE_RATE)) as usize;
            for k in 0..len {
                let pos = sample + k;
                if pos >= total {
                    break;
                }
                let t = k as f64 / f64::from(SAMPLE_RATE);
                pcm[pos] +=
                    (0.20 * (-t / 0.15).exp() * (2.0 * std::f64::consts::PI * 980.0 * t).sin())
                        as f32;
            }
        } else if (71..103).contains(&idx) || idx >= 135 {
            // Drop (full bass + bright synths + loud kick)
            add_k(&mut pcm, sample, 0.90);
            add_h(&mut pcm, off, 0.35);
            let len = (period * 0.85 * f64::from(SAMPLE_RATE)) as usize;
            for k in 0..len {
                let pos = sample + k;
                if pos >= total {
                    break;
                }
                let t = k as f64 / f64::from(SAMPLE_RATE);
                let env = (-t / 0.25).exp();
                let sig = 0.35 * (2.0 * std::f64::consts::PI * 110.0 * t).sin()
                    + 0.30 * (2.0 * std::f64::consts::PI * 440.0 * t).sin()
                    + 0.20 * (2.0 * std::f64::consts::PI * 1320.0 * t).sin()
                    + 0.15 * (2.0 * std::f64::consts::PI * 2640.0 * t).sin();
                pcm[pos] += (0.42 * env * sig) as f32;
            }
        } else if (103..135).contains(&idx) {
            // Breakdown (kickless warm pad)
            let len = (period * f64::from(SAMPLE_RATE)) as usize;
            for k in 0..len {
                let pos = sample + k;
                if pos >= total {
                    break;
                }
                let t = (pos as f64) / f64::from(SAMPLE_RATE);
                pcm[pos] += (0.28 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()) as f32;
            }
        }
    }

    let audio = s.path().join("audio/structured_count_in.wav");
    write_mono_wav_16bit(&audio, SAMPLE_RATE, &pcm);
    let mut track = String::new();
    s.edit(|writer| {
        track = writer.import_file(&audio).unwrap();
    });
    let relative = format!("/PIONEER/USBANLZ/{track}/ANLZ0000.DAT");
    let file = rbl_anlz::resolve(&s.location().share_root, &relative);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        rbl_anlz::AnlzBuilder::new()
            .path("/audio/structured_count_in.wav")
            .beat_grid(&beats)
            .finish(),
    )
    .unwrap();
    s.edit(|writer| {
        writer
            .library()
            .connection()
            .execute(
                "UPDATE djmdContent SET AnalysisDataPath = ?1 WHERE ID = ?2",
                (relative.as_str(), track.as_str()),
            )
            .unwrap();
    });

    let measured = ok(&s, &["grid", "first-beat", &track]);
    let entry = &measured["tracks"][0];
    assert_eq!(entry["status"], "propose", "{measured}");
    assert_eq!(
        entry["measurement"]["first_kick"]["beat_index"], 3,
        "{measured}"
    );
    assert_eq!(
        entry["measurement"]["phrase_anchored"]["beat_index"], 7,
        "{measured}"
    );
    assert_eq!(entry["measurement"]["agreement"], "disagree", "{measured}");
    assert_eq!(
        entry["measurement"]["chosen"], "phrase_anchored",
        "{measured}"
    );
    assert_eq!(entry["proposal"]["time_ms"], beats[7].time_ms, "{measured}");
    assert_eq!(
        entry["proposal"]["candidate"], "phrase_anchored",
        "{measured}"
    );
    assert_eq!(entry["proposal"]["agreement"], "disagree", "{measured}");
    assert!(
        entry["proposal"]["agreeing_landmarks"].as_u64().unwrap() >= 3,
        "{measured}"
    );

    // Human-readable output prints BOTH candidates, agreement, and proposal reason.
    let text = s.cli(&["grid", "first-beat", &track]);
    assert!(text.status.success(), "{}", text.stderr);
    assert!(text.stdout.contains("first kick:"), "{}", text.stdout);
    assert!(text.stdout.contains("phrase-anchored:"), "{}", text.stdout);
    assert!(
        text.stdout.contains("agreement: disagree"),
        "{}",
        text.stdout
    );
    assert!(text.stdout.contains("memory cue"), "{}", text.stdout);
    assert!(text.stdout.contains("landmarks agree"), "{}", text.stdout);
}

// A proposal that went stale is marked, and its agent can list its own
// (n-agent-fit).

#[test]
fn a_proposal_measured_against_an_edited_grid_is_marked_stale_and_listed_for_its_agent() {
    let s = Sandbox::new();
    let (track, relative) = setup_shifted_track(&s, "stale.wav", 3);
    let measured = ok(&s, &["grid", "first-beat", &track]);
    let stale_fact = record_first_beat(&s, &track, &measured["tracks"][0]["proposal"], "0.91");

    // Nothing is stale while the grids are as measured.
    let before = ok(&s, &["review", "waiting", "--field", "first_beat"]);
    assert!(before.get("stale").is_none(), "{before}");
    assert_eq!(ok(&s, &["facts", "stale"])["count"], 0);

    // The DJ edits the first track's grid (here: every beat 40 ms later).
    write_beat_grid(&s, &track, &relative, FIRST_GRID_BEAT_S + 0.040, 0);
    s.cli(&["stop"]);

    let listed = ok(&s, &["review", "waiting", "--field", "first_beat"]);
    assert_eq!(
        listed["stale"][stale_fact.to_string()],
        "grid changed since measured",
        "{listed}"
    );
    let compact = ok(&s, &["review", "waiting", "--field", "first_beat", "--compact"]);
    assert_eq!(compact["waiting"][0]["stale"], "grid changed since measured", "{compact}");
    let text = s.cli(&["review", "waiting", "--field", "first_beat"]);
    assert!(
        text.stdout
            .contains("stale: grid changed since measured; accepting it would be refused"),
        "{}",
        text.stdout
    );

    // The agent lists its own, to measure again; another source has none.
    let mine = ok(&s, &["facts", "stale", "--source", "agent:first-beat"]);
    assert_eq!(mine["count"], 1, "{mine}");
    assert_eq!(mine["stale"][0]["fact"], stale_fact);
    assert_eq!(mine["stale"][0]["track"], track.as_str());
    assert_eq!(mine["stale"][0]["field"], "first_beat");
    assert_eq!(mine["stale"][0]["why"], "grid changed since measured");
    assert_eq!(mine["stale"][0]["waiting"], true);
    assert!(mine["stale"][0]["remedy"]
        .as_str()
        .unwrap()
        .contains(&format!("grid first-beat {track}")));
    assert_eq!(ok(&s, &["facts", "stale", "--source", "agent:someone-else"])["count"], 0);
    let said = s.cli(&["facts", "stale"]);
    assert!(said.stdout.starts_with("1 stale Fact(s):"), "{}", said.stdout);

    // With the grid as it was measured again, it is no longer stale.
    write_beat_grid(&s, &track, &relative, FIRST_GRID_BEAT_S, 0);
    s.cli(&["stop"]);
    assert_eq!(ok(&s, &["facts", "stale"])["count"], 0);
    let back = ok(&s, &["review", "waiting", "--field", "first_beat", "--compact"]);
    assert_eq!(back["waiting"][0]["stale"], Value::Null, "{back}");
}

#[test]
fn a_first_beat_the_dj_rejected_is_warned_about_when_proposed_again() {
    let s = Sandbox::new();
    let (track, _relative) = setup_shifted_track(&s, "again.wav", 3);
    let measured = ok(&s, &["grid", "first-beat", &track]);
    let proposal = measured["tracks"][0]["proposal"].clone();
    let fact_id = record_first_beat(&s, &track, &proposal, "0.91");
    ok(&s, &["review", "reject", &fact_id.to_string(), "--source", "dj"]);

    let value = proposal.to_string();
    let record = ["facts", "record", &track, "first_beat", &value, "--source", "agent:first-beat", "--confidence", "0.91"];
    let mut dry = record.to_vec();
    dry.push("--dry-run");
    let preview = ok(&s, &dry);
    assert_eq!(preview["dry_run"], true);
    assert!(preview["warnings"][0]["message"]
        .as_str()
        .unwrap()
        .starts_with("previously rejected on 2"), "{preview}");
    let recorded = ok(&s, &record);
    assert_eq!(recorded["warnings"][0]["fact"], recorded["facts"][0]["id"], "{recorded}");
    assert!(ok(&s, &["review", "waiting", "--field", "first_beat"])["waiting"]
        .as_array()
        .unwrap()
        .is_empty());
}
