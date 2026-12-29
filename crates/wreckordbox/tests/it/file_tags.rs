//! `wreckordbox tracks file-tags` against a Library service on a throwaway
//! Library: tagged MP3 (with Beatport UFID/WOAF/WXXX, APIC artwork, TDOR vs
//! TDRL, filename prefix), tagged AIFF (ID3v2), tagged FLAC (Vorbis comments +
//! Bandcamp URL), tagged M4A (MP4 atoms), untagged WAV, batch calls with
//! per-track errors, and `--summary-only`.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::path::{Path, PathBuf};

use crate::common::Sandbox;
use lofty::config::WriteOptions;
use lofty::id3::v2::{
    AttachedPictureFrame, CommentFrame, ExtendedTextFrame, ExtendedUrlFrame, Frame, FrameId,
    Id3v2Tag, TextInformationFrame, UniqueFileIdentifierFrame, UrlLinkFrame,
};
use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst};
use lofty::ogg::VorbisComments;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::TagExt;
use lofty::TextEncoding;
use serde_json::Value;

#[allow(clippy::duplicate_mod)]
#[path = "../../../wreckordbox-sidecar/tests/fingerprint_support/mod.rs"]
mod fixture;

fn ok(sandbox: &Sandbox, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    let run = sandbox.cli(&all);
    assert!(run.status.success(), "{args:?}: {}", run.stderr);
    run.json()
}

fn refused(sandbox: &Sandbox, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    let run = sandbox.cli(&all);
    assert!(
        !run.status.success(),
        "{args:?} should fail: {}",
        run.stdout
    );
    run.error_json()["error"].clone()
}

fn text_frame(id: &'static str, value: &str) -> Frame<'static> {
    Frame::Text(TextInformationFrame::new(
        FrameId::Valid(std::borrow::Cow::Borrowed(id)),
        TextEncoding::UTF8,
        value.to_owned(),
    ))
}

fn import_fixture(sandbox: &Sandbox, subdir: &str, filename: &str, format: &str) -> PathBuf {
    let dir = sandbox.path().join("audio").join(subdir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(filename);
    std::fs::write(&path, fixture::bytes(format)).unwrap();
    path
}

fn add_to_library(sandbox: &Sandbox, path: &Path) -> String {
    let mut id = String::new();
    sandbox.edit(|writer| id = writer.import_file(path).unwrap());
    id
}

#[test]
fn mp3_with_shop_frames_artwork_and_dates() {
    let sandbox = Sandbox::new();
    let path = import_fixture(&sandbox, "mp3-bp", "87654321_Night_Signal.mp3", "mp3-cbr");

    let mut tag = Id3v2Tag::new();
    tag.insert(text_frame("TIT2", "Night Signal (Extended Mix)"));
    tag.insert(text_frame("TPE1", "Kessler & Vane"));
    tag.insert(text_frame("TPE4", "D. Mercer"));
    tag.insert(text_frame("TALB", "Harbour Sessions EP"));
    tag.insert(text_frame("TPUB", "North Wharf Records"));
    tag.insert(text_frame("TCON", "Tech House"));
    tag.insert(text_frame("TSRC", "GBNWR2400123"));
    tag.insert(text_frame("TDOR", "2023-11-10"));
    tag.insert(text_frame("TDRL", "2024-02-01"));
    tag.insert(text_frame("TKEY", "F#m"));
    tag.insert(text_frame("TBPM", "126"));
    tag.insert(Frame::UserText(ExtendedTextFrame::new(
        TextEncoding::UTF8,
        "CATALOGNUMBER".to_owned(),
        "NWR042".to_owned(),
    )));
    tag.insert(Frame::Comment(CommentFrame::new(
        TextEncoding::UTF8,
        *b"eng",
        String::new(),
        "Purchased lossless copy".to_owned(),
    )));
    tag.insert(Frame::UniqueFileIdentifier(UniqueFileIdentifierFrame::new(
        "http://www.beatport.com".to_owned(),
        b"87654321".to_vec(),
    )));
    tag.insert(Frame::Url(UrlLinkFrame::new(
        FrameId::Valid(std::borrow::Cow::Borrowed("WOAF")),
        "https://www.beatport.com/track/night-signal-extended-mix/87654321".to_owned(),
    )));
    tag.insert(Frame::UserUrl(ExtendedUrlFrame::new(
        TextEncoding::UTF8,
        "Shop".to_owned(),
        "https://shop.example.test/release/42".to_owned(),
    )));
    let fake_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46];
    let pic = Picture::new_unchecked(
        PictureType::CoverFront,
        Some(MimeType::Jpeg),
        Some("Front".to_owned()),
        fake_jpeg,
    );
    tag.insert(Frame::Picture(AttachedPictureFrame::new(
        TextEncoding::UTF8,
        pic,
    )));
    tag.save_to_path(&path, WriteOptions::default()).unwrap();

    let id = add_to_library(&sandbox, &path);

    // JSON output includes both summary (with provenance) and raw frames.
    let res = ok(&sandbox, &["tracks", "file-tags", &id]);
    let track = &res["tracks"][0];
    assert_eq!(track["id"], id);
    assert_eq!(track["format"], "mp3");
    assert_eq!(track["read_from"], "original");
    assert!(track["error"].is_null());

    let summary = &track["summary"];
    assert_eq!(summary["title"]["value"], "Night Signal (Extended Mix)");
    assert_eq!(summary["title"]["from"], "ID3v2 TIT2");
    assert_eq!(summary["artists"]["value"][0], "Kessler & Vane");
    assert_eq!(summary["artists"]["from"], "ID3v2 TPE1");
    assert_eq!(summary["remixers"]["value"][0], "D. Mercer");
    assert_eq!(summary["remixers"]["from"], "ID3v2 TPE4");
    assert_eq!(summary["album"]["value"], "Harbour Sessions EP");
    assert_eq!(summary["label"]["value"], "North Wharf Records");
    assert_eq!(summary["label"]["from"], "ID3v2 TPUB");
    assert_eq!(summary["catalogue_number"]["value"], "NWR042");
    assert_eq!(
        summary["catalogue_number"]["from"],
        "ID3v2 TXXX (CATALOGNUMBER)"
    );
    assert_eq!(summary["genre"]["value"], "Tech House");
    assert_eq!(summary["isrc"]["value"], "GBNWR2400123");
    assert_eq!(summary["isrc"]["from"], "ID3v2 TSRC");
    assert_eq!(summary["original_release_date"]["value"], "2023-11-10");
    assert_eq!(summary["original_release_date"]["from"], "ID3v2 TDOR");
    assert_eq!(summary["release_date"]["value"], "2024-02-01");
    assert_eq!(summary["release_date"]["from"], "ID3v2 TDRL");
    assert_eq!(summary["key"]["value"], "F#m");
    assert_eq!(summary["bpm"]["value"], "126");
    assert_eq!(summary["comment"]["value"], "Purchased lossless copy");
    assert!(summary["duration_seconds"]["value"].as_f64().unwrap() > 0.0);
    assert_eq!(summary["duration_seconds"]["from"], "file properties");
    assert_eq!(summary["artwork"]["present"], true);
    assert_eq!(summary["artwork"]["count"], 1);
    assert_eq!(summary["artwork"]["from"], "ID3v2 APIC");

    // Shop IDs extracted from UFID, WOAF, and filename prefix.
    let shop_ids = summary["shop_ids"].as_array().unwrap();
    assert!(
        shop_ids.iter().any(|s| s["shop"] == "beatport"
            && s["value"] == "87654321"
            && s["from"].as_str().unwrap().contains("UFID")),
        "missing UFID shop_id: {shop_ids:?}"
    );
    assert!(
        shop_ids.iter().any(|s| s["shop"] == "beatport"
            && s["value"] == "87654321"
            && s["from"] == "ID3v2 WOAF"),
        "missing WOAF shop_id: {shop_ids:?}"
    );
    assert!(
        shop_ids.iter().any(|s| s["shop"] == "beatport"
            && s["value"] == "87654321"
            && s["from"] == "filename prefix"),
        "missing filename prefix shop_id: {shop_ids:?}"
    );

    // Raw frames present; APIC is binary summarised, never dumped.
    let raw = track["raw"].as_array().unwrap();
    assert!(!raw.is_empty());
    let apic = raw.iter().find(|f| f["id"] == "APIC").unwrap();
    assert_eq!(apic["binary"], true);
    assert!(apic["value"].as_str().unwrap().contains("10 bytes"));

    // `--summary-only` omits `raw`.
    let compact = ok(&sandbox, &["tracks", "file-tags", &id, "--summary-only"]);
    assert!(compact["tracks"][0]["raw"].is_null());
    assert_eq!(
        compact["tracks"][0]["summary"]["isrc"]["value"],
        "GBNWR2400123"
    );

    // Human-readable text output works too.
    let text_run = sandbox.cli(&["tracks", "file-tags", &id]);
    assert!(text_run.status.success(), "{}", text_run.stderr);
    assert!(text_run.stdout.contains("Night Signal (Extended Mix)"));
    assert!(text_run.stdout.contains("GBNWR2400123"));
    assert!(text_run.stdout.contains("Raw frames"));
}

#[test]
fn aiff_flac_m4a_and_untagged_wav_in_one_batch_with_errors() {
    let sandbox = Sandbox::new();

    // 1. Tagged AIFF
    let aiff_path = import_fixture(&sandbox, "aiff", "harbour.aiff", "aiff");
    let mut aiff_tag = Id3v2Tag::new();
    aiff_tag.insert(text_frame("TIT2", "Copper Tide"));
    aiff_tag.insert(text_frame("TPE1", "Sora Lind"));
    aiff_tag.insert(text_frame("TPUB", "Tidepool Audio"));
    aiff_tag.insert(text_frame("TSRC", "DE1232400001"));
    aiff_tag.insert(text_frame("TKEY", "Am"));
    aiff_tag.insert(text_frame("TBPM", "130"));
    aiff_tag
        .save_to_path(&aiff_path, WriteOptions::default())
        .unwrap();
    let aiff_id = add_to_library(&sandbox, &aiff_path);

    // 2. Tagged FLAC (Vorbis comments + Bandcamp comment URL)
    let flac_path = import_fixture(&sandbox, "flac", "lanterns.flac", "flac");
    let mut comments = VorbisComments::new();
    comments.insert("TITLE".to_owned(), "Paper Lanterns".to_owned());
    comments.push("ARTIST".to_owned(), "M. Sato".to_owned());
    comments.push("ARTIST".to_owned(), "R. Vance".to_owned());
    comments.insert("LABEL".to_owned(), "Lantern Works".to_owned());
    comments.insert("CATALOGNUMBER".to_owned(), "LW007".to_owned());
    comments.insert("GENRE".to_owned(), "Deep House".to_owned());
    comments.insert("ISRC".to_owned(), "JP9992500009".to_owned());
    comments.insert("ORIGINALDATE".to_owned(), "2022-05-01".to_owned());
    comments.insert("DATE".to_owned(), "2025-01-15".to_owned());
    comments.insert("INITIALKEY".to_owned(), "8A".to_owned());
    comments.insert("BPM".to_owned(), "122".to_owned());
    comments.insert(
        "COMMENT".to_owned(),
        "Visit https://lanternworks.bandcamp.com".to_owned(),
    );
    comments
        .save_to_path(&flac_path, WriteOptions::default())
        .unwrap();
    let flac_id = add_to_library(&sandbox, &flac_path);

    // 3. Tagged M4A (MP4 atoms)
    let m4a_path = import_fixture(&sandbox, "m4a", "signal.m4a", "m4a");
    let mut ilst = Ilst::new();
    ilst.insert(Atom::new(
        AtomIdent::Fourcc(*b"\xa9nam"),
        AtomData::UTF8("Glass River".to_owned()),
    ));
    ilst.insert(Atom::new(
        AtomIdent::Fourcc(*b"\xa9ART"),
        AtomData::UTF8("K. Novak".to_owned()),
    ));
    ilst.insert(Atom::new(
        AtomIdent::Fourcc(*b"\xa9day"),
        AtomData::UTF8("2025-06-10".to_owned()),
    ));
    ilst.insert(Atom::new(
        AtomIdent::Fourcc(*b"tmpo"),
        AtomData::UnsignedInteger(128),
    ));
    ilst.insert(Atom::new(
        AtomIdent::Freeform {
            mean: "com.apple.iTunes".into(),
            name: "ISRC".into(),
        },
        AtomData::UTF8("US9992500777".to_owned()),
    ));
    ilst.save_to_path(&m4a_path, WriteOptions::default())
        .unwrap();
    let m4a_id = add_to_library(&sandbox, &m4a_path);

    // 4. Untagged WAV
    let wav_path = import_fixture(&sandbox, "wav", "plain.wav", "wav");
    let wav_id = add_to_library(&sandbox, &wav_path);

    // 5. Track whose audio file is deleted after import
    let gone_path = import_fixture(&sandbox, "gone", "vanished.wav", "wav");
    let gone_id = add_to_library(&sandbox, &gone_path);
    std::fs::remove_file(&gone_path).unwrap();

    // Sweep all of them plus a non-existent track ID in one batch call.
    let res = ok(
        &sandbox,
        &[
            "tracks",
            "file-tags",
            &aiff_id,
            "99999999",
            &flac_id,
            &m4a_id,
            &wav_id,
            &gone_id,
        ],
    );
    let tracks = res["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 6);

    // AIFF
    assert_eq!(tracks[0]["format"], "aiff");
    assert_eq!(tracks[0]["summary"]["title"]["value"], "Copper Tide");
    assert_eq!(tracks[0]["summary"]["isrc"]["value"], "DE1232400001");
    assert_eq!(tracks[0]["summary"]["key"]["value"], "Am");

    // Missing track ID -> per-track error, doesn't fail batch
    assert_eq!(tracks[1]["id"], "99999999");
    assert_eq!(tracks[1]["error"]["code"], "track_not_found");

    // FLAC
    assert_eq!(tracks[2]["format"], "flac");
    assert_eq!(tracks[2]["summary"]["title"]["value"], "Paper Lanterns");
    assert_eq!(tracks[2]["summary"]["artists"]["value"][0], "M. Sato");
    assert_eq!(tracks[2]["summary"]["artists"]["value"][1], "R. Vance");
    assert_eq!(tracks[2]["summary"]["label"]["value"], "Lantern Works");
    assert_eq!(tracks[2]["summary"]["catalogue_number"]["value"], "LW007");
    assert_eq!(tracks[2]["summary"]["isrc"]["value"], "JP9992500009");
    assert_eq!(
        tracks[2]["summary"]["original_release_date"]["value"],
        "2022-05-01"
    );
    assert_eq!(tracks[2]["summary"]["release_date"]["value"], "2025-01-15");
    assert_eq!(tracks[2]["summary"]["key"]["value"], "8A");
    assert_eq!(tracks[2]["summary"]["bpm"]["value"], "122");
    assert_eq!(tracks[2]["summary"]["shop_ids"][0]["shop"], "bandcamp");
    assert_eq!(
        tracks[2]["summary"]["shop_ids"][0]["value"],
        "https://lanternworks.bandcamp.com"
    );

    // M4A
    assert_eq!(tracks[3]["format"], "mp4");
    assert_eq!(tracks[3]["summary"]["title"]["value"], "Glass River");
    assert_eq!(tracks[3]["summary"]["bpm"]["value"], "128");
    assert_eq!(tracks[3]["summary"]["isrc"]["value"], "US9992500777");

    // Untagged WAV
    assert_eq!(tracks[4]["format"], "wav");
    assert!(tracks[4]["error"].is_null());
    assert_eq!(tracks[4]["tag_formats"].as_array().unwrap().len(), 0);
    assert_eq!(tracks[4]["raw"].as_array().unwrap().len(), 0);
    assert_eq!(tracks[4]["summary"]["artwork"]["present"], false);
    assert!(
        tracks[4]["summary"]["duration_seconds"]["value"]
            .as_f64()
            .unwrap()
            > 0.0
    );

    // Deleted audio file -> per-track audio_missing error
    assert_eq!(tracks[5]["id"], gone_id);
    assert_eq!(tracks[5]["error"]["code"], "audio_missing");
}

#[test]
fn exceeding_max_tracks_is_refused() {
    let sandbox = Sandbox::new();
    let mut args: Vec<String> = vec!["tracks".to_owned(), "file-tags".to_owned()];
    for i in 0..51 {
        args.push(format!("{i}"));
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let err = refused(&sandbox, &refs);
    assert_eq!(err["code"], "bad_request");
}

#[test]
fn reads_offline_copy_when_original_is_removed() {
    let sandbox = Sandbox::new();
    let path = import_fixture(&sandbox, "offline-orig", "11223344_Drift.mp3", "mp3-cbr");
    let mut tag = Id3v2Tag::new();
    tag.insert(text_frame("TIT2", "Drift (Club Dub)"));
    tag.insert(text_frame("TSRC", "USOFF2600001"));
    tag.save_to_path(&path, WriteOptions::default()).unwrap();

    let id = add_to_library(&sandbox, &path);

    // Stage a valid offline copy under a dedicated WRECKORDBOX_DATA_DIR.
    let data_dir = sandbox.path().join("data");
    let copy_dir = data_dir.join("offline").join("copy1");
    std::fs::create_dir_all(&copy_dir).unwrap();
    let copy_path = copy_dir.join("11223344_Drift.mp3");
    std::fs::copy(&path, &copy_path).unwrap();
    let size = std::fs::metadata(&copy_path).unwrap().len();
    let manifest = serde_json::json!({
        "version": 1,
        "copies": {
            path.to_str().unwrap(): {
                "copy": "copy1/11223344_Drift.mp3",
                "size": size,
                "modified": 0,
                "copiedAt": 0
            }
        }
    });
    std::fs::write(
        data_dir.join("offline").join("manifest.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();

    // Remove the original so only the offline copy can answer.
    std::fs::remove_file(&path).unwrap();

    let output = sandbox
        .command()
        .env("WRECKORDBOX_DATA_DIR", &data_dir)
        .args(["--json", "tracks", "file-tags", &id])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    let track = &json["tracks"][0];
    assert!(track["error"].is_null(), "{track}");
    assert_eq!(track["read_from"], "offline_copy");
    assert_eq!(track["summary"]["title"]["value"], "Drift (Club Dub)");
    assert_eq!(track["summary"]["isrc"]["value"], "USOFF2600001");
    assert_eq!(track["summary"]["shop_ids"][0]["value"], "11223344");
}
