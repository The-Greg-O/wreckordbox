//! CLI sandbox integration tests for `wreckordbox lookup fetch` and
//! `wreckordbox lyrics fetch` (ADR 0009) against local fake HTTP servers.
//! No test touches the real network; every artist, title and lyric is invented.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use crate::common;

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use common::Sandbox;
use lofty::config::WriteOptions;
use lofty::id3::v2::{Frame, Id3v2Tag, UnsynchronizedTextFrame};
use lofty::prelude::TagExt;
use lofty::TextEncoding;
use rbl_db::write::TrackField;
use serde_json::{json, Value};

struct FakeServer {
    base_url: String,
    hits: Arc<AtomicUsize>,
}

impl FakeServer {
    fn start(
        max_requests: usize,
        handler: impl Fn(&str, &str, &HashMap<String, String>) -> (u16, Value) + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        let handler = Arc::new(handler);

        thread::spawn(move || {
            for _ in 0..max_requests {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let (method, target, headers) = read_request(&mut stream);
                hits_clone.fetch_add(1, Ordering::SeqCst);
                let (status, body_val) = handler(&method, &target, &headers);
                let body = body_val.to_string();
                let reason = match status {
                    200 => "OK",
                    404 => "Not Found",
                    429 => "Too Many Requests",
                    503 => "Service Unavailable",
                    _ => "Error",
                };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            hits,
        }
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

fn read_request(stream: &mut std::net::TcpStream) -> (String, String, HashMap<String, String>) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            header_end = buf.len();
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or_default();
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default().to_owned();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    (method, target, headers)
}

fn run_with_env(sandbox: &Sandbox, envs: &[(&str, &str)], args: &[&str]) -> common::Run {
    let mut cmd = sandbox.command();
    for &(k, v) in envs {
        cmd.env(k, v);
    }
    cmd.args(args);
    let output = cmd.output().unwrap();
    common::Run {
        status: output.status,
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

fn make_track(sandbox: &Sandbox, name: &str, artist: &str, title: &str, secs: u32) -> String {
    let id = sandbox.import_track(name, secs);
    sandbox.edit(|writer| {
        writer.set_field(&id, TrackField::Artist, artist).unwrap();
        writer.set_field(&id, TrackField::Title, title).unwrap();
    });
    id
}

fn files_under(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(files_under(&path));
        } else if path.is_file() && !path.to_string_lossy().ends_with("-shm") {
            out.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    out
}

#[test]
fn lookup_fetch_returns_candidates_for_lookup_check_supports_check_flag_and_records_nothing() {
    let sandbox = Sandbox::new();
    let id = make_track(
        &sandbox,
        "harbour_lantern.wav",
        "Kessler & Vane",
        "Harbour Lantern",
        312,
    );

    let mb_server = FakeServer::start(4, |_method, _target, _headers| {
        (
            200,
            json!({
                "recordings": [{
                    "id": "mb-rec-1234",
                    "title": "Harbour Lantern",
                    "length": 312_000,
                    "artist-credit": [
                        {"name": "Kessler", "joinphrase": " & "},
                        {"name": "Vane", "joinphrase": ""}
                    ],
                    "isrcs": ["TEST02600042"],
                    "releases": [{
                        "title": "Lowfield EP",
                        "status": "Official",
                        "date": "2024-05-10",
                        "label-info": [{
                            "catalog-number": "LWF-007",
                            "label": {"name": "Lowfield Records"}
                        }]
                    }],
                    "genres": [{"name": "Tech House", "count": 3}]
                }]
            }),
        )
    });

    let discogs_server = FakeServer::start(4, |_method, _target, _headers| {
        (
            200,
            json!({
                "results": [{
                    "id": 778899,
                    "title": "Kessler & Vane - Harbour Lantern",
                    "year": "2024",
                    "label": ["Lowfield Records"],
                    "catno": "LWF-007",
                    "genre": ["Electronic"],
                    "style": ["Tech House"],
                    "uri": "/release/778899-Kessler-Vane-Harbour-Lantern"
                }]
            }),
        )
    });

    // Warm up service, then snapshot files: `lookup fetch` must write nothing.
    let warm = sandbox.cli(&["--json", "tracks", "show", &id]);
    assert!(warm.status.success(), "{}", warm.stderr);
    assert!(!sandbox.sidecar_dir().join("sidecar.db").exists());
    let before = files_under(sandbox.path());

    let envs = [
        ("WRECKORDBOX_MUSICBRAINZ_CONTACT", "builder@example.test"),
        ("WRECKORDBOX_DISCOGS_TOKEN", "fake-discogs-token-99999"),
        (
            "WRECKORDBOX_LOOKUP_MUSICBRAINZ_URL",
            mb_server.base_url.as_str(),
        ),
        (
            "WRECKORDBOX_LOOKUP_DISCOGS_URL",
            discogs_server.base_url.as_str(),
        ),
    ];

    // Fetch from all sources: AcoustID is not configured, while MusicBrainz and Discogs succeed.
    let res = run_with_env(&sandbox, &envs, &["--json", "lookup", "fetch", &id]);
    assert!(res.status.success(), "stderr: {}", res.stderr);
    let body = res.json();
    assert_eq!(body["track"], id);
    let sources = body["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 3);
    assert_eq!(sources[0]["source"], "musicbrainz");
    assert_eq!(sources[0]["status"], "ok");
    assert_eq!(sources[1]["source"], "discogs");
    assert_eq!(sources[1]["status"], "ok");
    assert_eq!(sources[2]["source"], "acoustid");
    assert_eq!(sources[2]["status"], "not_configured");

    let candidates = body["candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 2);
    let mb_cand = &candidates[0];
    assert_eq!(mb_cand["source"], "musicbrainz");
    assert_eq!(
        mb_cand["address"],
        format!("{}/recording/mb-rec-1234", mb_server.base_url)
    );
    assert!(mb_cand["check"].is_null());

    // Fetch with `--check` shows dry-run verdicts beside candidates and still writes nothing.
    let checked_res = run_with_env(
        &sandbox,
        &envs,
        &[
            "--json",
            "lookup",
            "fetch",
            &id,
            "--source",
            "musicbrainz",
            "--check",
        ],
    );
    assert!(
        checked_res.status.success(),
        "stderr: {}",
        checked_res.stderr
    );
    let checked_body = checked_res.json();
    let row = &checked_body["candidates"][0];
    assert_eq!(row["check"]["verdict"], "accepted", "{row}");
    assert_eq!(row["check"]["dry_run"], true);
    assert!(row["check"]["decision"].is_null());

    // Nothing was written anywhere by either fetch call.
    assert!(!sandbox.sidecar_dir().join("sidecar.db").exists());
    assert_eq!(before, files_under(sandbox.path()));

    // Handing the fetched candidate straight to `lookup check` works seamlessly.
    let cand_json = mb_cand["candidate"].to_string();
    let addr = mb_cand["address"].as_str().unwrap();
    let date = mb_cand["date"].as_str().unwrap();
    let accepted = sandbox.cli(&[
        "--json",
        "lookup",
        "check",
        &id,
        "--candidate",
        &cand_json,
        "--address",
        addr,
        "--date",
        date,
    ]);
    assert!(accepted.status.success(), "stderr: {}", accepted.stderr);
    let accepted_json = accepted.json();
    assert_eq!(accepted_json["verdict"], "accepted", "{accepted_json}");

    // Unknown source / lrclib is refused cleanly.
    let bad = run_with_env(
        &sandbox,
        &envs,
        &["--json", "lookup", "fetch", &id, "--source", "lrclib"],
    );
    assert!(!bad.status.success());
    assert_eq!(bad.error_json()["error"]["code"], "bad_request");
}

#[test]
fn lyrics_fetch_records_provenance_in_run_and_never_outputs_lyric_text() {
    let sandbox = Sandbox::new();
    let synced_id = make_track(&sandbox, "synced.wav", "Kessler", "Copper Quay", 200);
    let plain_id = make_track(&sandbox, "plain.wav", "Vane", "Velvet Ridge", 210);
    let inst_id = make_track(&sandbox, "inst.wav", "Lark", "Quiet Pulse", 180);
    let ambig_id = make_track(&sandbox, "ambig.wav", "Mira", "Twin Signal", 220);
    let miss_id = make_track(&sandbox, "miss.wav", "Ode", "Far Horizon", 240);

    let secret_words = [
        "Copper", "lanterns", "quay", "Silver", "harbour", "Velvet", "thunder", "ridge", "stone",
        "alpha", "bravo",
    ];

    let lrclib_server = FakeServer::start(30, |_method, target, _headers| {
        if target.contains("Copper") {
            (
                200,
                json!([{
                    "id": 1001,
                    "trackName": "Copper Quay",
                    "artistName": "Kessler",
                    "duration": 200,
                    "instrumental": false,
                    "plainLyrics": "Copper lanterns drift along the quay\nSilver harbour wakes at dawn",
                    "syncedLyrics": "[00:04.50]Copper lanterns drift along the quay\n[00:09.00]Silver harbour wakes at dawn"
                }]),
            )
        } else if target.contains("Velvet") {
            (
                200,
                json!([{
                    "id": 1002,
                    "trackName": "Velvet Ridge",
                    "artistName": "Vane",
                    "duration": 211,
                    "instrumental": false,
                    "plainLyrics": "Velvet thunder rolls across the ridge\nSilent river meets the stone",
                    "syncedLyrics": null
                }]),
            )
        } else if target.contains("Quiet") {
            (
                200,
                json!([{
                    "id": 1003,
                    "trackName": "Quiet Pulse",
                    "artistName": "Lark",
                    "duration": 180,
                    "instrumental": true,
                    "plainLyrics": null,
                    "syncedLyrics": null
                }]),
            )
        } else if target.contains("Twin") {
            (
                200,
                json!([
                    {
                        "id": 1004,
                        "trackName": "Twin Signal",
                        "artistName": "Mira",
                        "duration": 220,
                        "instrumental": false,
                        "plainLyrics": "First alpha invented stanza"
                    },
                    {
                        "id": 1005,
                        "trackName": "Twin Signal",
                        "artistName": "Mira",
                        "duration": 221,
                        "instrumental": false,
                        "plainLyrics": "Second bravo contrasting stanza"
                    }
                ]),
            )
        } else {
            // Duration too far off -> not_found
            (
                200,
                json!([{
                    "id": 1006,
                    "trackName": "Far Horizon",
                    "artistName": "Ode",
                    "duration": 290,
                    "instrumental": false,
                    "plainLyrics": "Should not match because duration is 50 seconds off"
                }]),
            )
        }
    });

    let envs = [(
        "WRECKORDBOX_LOOKUP_LRCLIB_URL",
        lrclib_server.base_url.as_str(),
    )];

    // 1. Dry run (JSON + text): reports statuses, records nothing, NEVER prints lyric text.
    let dry = run_with_env(
        &sandbox,
        &envs,
        &[
            "--json",
            "lyrics",
            "fetch",
            "--dry-run",
            &synced_id,
            &plain_id,
            &inst_id,
            &ambig_id,
            &miss_id,
        ],
    );
    assert!(dry.status.success(), "stderr: {}", dry.stderr);
    for word in &secret_words {
        // Ignore words that are part of track titles ("Copper", "Velvet") only when checking
        // the lyrics-specific words ("lanterns", "harbour", "thunder", "stone", "alpha", "bravo").
        if !["Copper", "Velvet", "quay", "ridge"].contains(word) {
            assert!(
                !dry.stdout.contains(word) && !dry.stderr.contains(word),
                "lyric word {word:?} leaked in dry-run JSON: {}",
                dry.stdout
            );
        }
    }
    let dry_json = dry.json();
    assert_eq!(dry_json["dry_run"], true);
    assert!(dry_json["run"].is_null());
    assert_eq!(dry_json["found"], 2);
    assert_eq!(dry_json["instrumental"], 1);
    assert_eq!(dry_json["ambiguous"], 1);
    assert_eq!(dry_json["not_found"], 1);
    assert!(
        !sandbox.sidecar_dir().exists(),
        "dry run must make no Sidecar"
    );

    let dry_text = run_with_env(
        &sandbox,
        &envs,
        &["lyrics", "fetch", "--dry-run", &synced_id, &plain_id],
    );
    assert!(dry_text.status.success(), "stderr: {}", dry_text.stderr);
    for word in ["lanterns", "harbour", "thunder", "stone"] {
        assert!(
            !dry_text.stdout.contains(word) && !dry_text.stderr.contains(word),
            "lyric word {word:?} leaked in dry-run text: {}",
            dry_text.stdout
        );
    }

    // 2. Real fetch with `--source agent:librarian`: records in ONE Run, never outputs lyric text.
    let fetched = run_with_env(
        &sandbox,
        &envs,
        &[
            "--json",
            "lyrics",
            "fetch",
            &synced_id,
            &plain_id,
            &inst_id,
            &ambig_id,
            &miss_id,
            "--source",
            "agent:librarian",
        ],
    );
    assert!(fetched.status.success(), "stderr: {}", fetched.stderr);
    for word in ["lanterns", "harbour", "thunder", "stone", "alpha", "bravo"] {
        assert!(
            !fetched.stdout.contains(word) && !fetched.stderr.contains(word),
            "lyric word {word:?} leaked in fetch JSON: {}",
            fetched.stdout
        );
    }
    let report = fetched.json();
    assert_eq!(report["dry_run"], false);
    assert_eq!(report["found"], 2);
    assert_eq!(report["instrumental"], 1);
    assert_eq!(report["ambiguous"], 1);
    assert_eq!(report["not_found"], 1);
    let run_id = report["run"]["id"].as_i64().unwrap();
    assert!(
        report["run"]["finished_at"].is_i64(),
        "auto-created Run should be finished"
    );
    assert_eq!(report["run"]["source"]["kind"], "agent");
    assert_eq!(report["run"]["source"]["name"], "librarian");

    let tracks = report["tracks"].as_array().unwrap();
    assert_eq!(tracks[0]["status"], "found");
    assert_eq!(tracks[0]["synced"], true);
    assert_eq!(tracks[0]["line_count"], 2);
    assert_eq!(
        tracks[0]["address"],
        format!("{}/api/get/1001", lrclib_server.base_url)
    );
    assert!(tracks[0]["fact"].is_i64());

    assert_eq!(tracks[1]["status"], "found");
    assert_eq!(tracks[1]["synced"], false);
    assert_eq!(tracks[1]["line_count"], 2);
    assert!(tracks[1]["fact"].is_i64());

    assert_eq!(tracks[2]["status"], "instrumental");
    assert!(tracks[2]["fact"].is_i64());

    assert_eq!(tracks[3]["status"], "ambiguous");
    assert!(tracks[3]["fact"].is_null());

    assert_eq!(tracks[4]["status"], "not_found");
    assert!(tracks[4]["fact"].is_null());

    // 3. Verify stored records and provenance via `lyrics show` & `lyrics search`.
    let shown_synced = sandbox
        .cli(&["--json", "lyrics", "show", &synced_id])
        .json();
    assert_eq!(shown_synced["status"], "lyrics");
    assert_eq!(shown_synced["standing"]["run"], run_id);
    assert_eq!(shown_synced["standing"]["source"]["kind"], "web");
    assert_eq!(
        shown_synced["standing"]["source"]["name"],
        format!("{}/api/get/1001", lrclib_server.base_url)
    );
    assert_eq!(shown_synced["standing"]["value"]["origin"], "supplied");
    assert_eq!(shown_synced["standing"]["value"]["synced"], true);
    assert_eq!(
        shown_synced["standing"]["value"]["lines"][0],
        json!({"at_ms": 4500, "text": "Copper lanterns drift along the quay"})
    );

    let shown_inst = sandbox.cli(&["--json", "lyrics", "show", &inst_id]).json();
    assert_eq!(shown_inst["status"], "instrumental");
    assert_eq!(shown_inst["standing"]["source"]["kind"], "web");

    let shown_ambig = sandbox.cli(&["--json", "lyrics", "show", &ambig_id]).json();
    assert_eq!(shown_ambig["status"], "unknown");

    let search = sandbox
        .cli(&["--json", "lyrics", "search", "lanterns", "harbour"])
        .json();
    assert_eq!(search["hits"].as_array().unwrap().len(), 1);
    assert_eq!(search["hits"][0]["track"]["id"], synced_id);
}

#[test]
fn lyrics_fetch_protects_dj_and_embedded_records_unless_replace_and_uses_open_run() {
    let sandbox = Sandbox::new();
    let dj_id = make_track(&sandbox, "dj_lyrics.wav", "Kessler", "DJ Kept", 180);

    // Build a WAV with embedded USLT lyrics and import it.
    let embedded_id = make_track(&sandbox, "embedded_song.wav", "Vane", "Embedded Song", 180);
    let fresh_id = make_track(&sandbox, "fresh.wav", "Lark", "Fresh Song", 190);
    let embedded_show = sandbox
        .cli(&["--json", "tracks", "show", &embedded_id])
        .json();
    let embedded_path = PathBuf::from(embedded_show["location"].as_str().unwrap());
    let mut tag = Id3v2Tag::new();
    tag.insert(Frame::UnsynchronizedText(UnsynchronizedTextFrame::new(
        TextEncoding::UTF8,
        *b"eng",
        String::new(),
        "Embedded original words".to_owned(),
    )));
    tag.save_to_path(&embedded_path, WriteOptions::default())
        .unwrap();
    let embedded_duration = embedded_show["duration_seconds"].as_u64().unwrap();

    // Record DJ-supplied lyrics on `dj_id` and import embedded lyrics on `embedded_id`.
    let mut child = sandbox
        .command()
        .args(["--json", "lyrics", "set", &dj_id, "--source", "dj"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"DJ hand-typed lyrics")
        .unwrap();
    assert!(child.wait_with_output().unwrap().status.success());

    let imp = sandbox.cli(&[
        "--json",
        "lyrics",
        "import-embedded",
        "--tracks",
        &embedded_id,
        "--source",
        "agent:importer",
    ]);
    assert!(imp.status.success(), "{}", imp.stderr);

    let lrclib_server = FakeServer::start(10, move |_method, target, _headers| {
        if target.contains("Fresh") {
            (
                200,
                json!([{
                    "id": 2001,
                    "trackName": "Fresh Song",
                    "artistName": "Lark",
                    "duration": 190,
                    "instrumental": false,
                    "plainLyrics": "Brand new fetched words"
                }]),
            )
        } else {
            (
                200,
                json!([{
                    "id": 2002,
                    "trackName": "Embedded Song",
                    "artistName": "Vane",
                    "duration": embedded_duration,
                    "instrumental": false,
                    "plainLyrics": "Replacement words from lrclib"
                }]),
            )
        }
    });

    // Open a Run explicitly and pass `--run`.
    let open_run = sandbox
        .cli(&[
            "--json",
            "runs",
            "start",
            "--source",
            "agent:batch",
            "--description",
            "Batch lyrics pass",
        ])
        .json()["id"]
        .as_i64()
        .unwrap();

    let envs = [(
        "WRECKORDBOX_LOOKUP_LRCLIB_URL",
        lrclib_server.base_url.as_str(),
    )];
    let run_str = open_run.to_string();
    let res = run_with_env(
        &sandbox,
        &envs,
        &[
            "--json",
            "lyrics",
            "fetch",
            &dj_id,
            &embedded_id,
            &fresh_id,
            "--run",
            &run_str,
        ],
    );
    assert!(res.status.success(), "stderr: {}", res.stderr);
    let report = res.json();
    assert_eq!(report["skipped"], 2);
    assert_eq!(report["found"], 1);
    assert_eq!(report["tracks"][0]["status"], "skipped");
    assert_eq!(report["tracks"][1]["status"], "skipped");
    assert_eq!(report["tracks"][2]["status"], "found");
    // Only the fresh track hit LRCLIB; skipped tracks made zero HTTP requests.
    assert_eq!(lrclib_server.hits(), 1);
    // The caller's Run remains open.
    assert!(report["run"]["finished_at"].is_null());
    assert_eq!(report["run"]["id"], open_run);

    // With `--replace`, the embedded track IS fetched and its standing record updates.
    let replaced = run_with_env(
        &sandbox,
        &envs,
        &[
            "--json",
            "lyrics",
            "fetch",
            &embedded_id,
            "--replace",
            "--source",
            "agent:batch",
        ],
    );
    assert!(replaced.status.success(), "stderr: {}", replaced.stderr);
    assert_eq!(replaced.json()["found"], 1);
    let shown = sandbox
        .cli(&["--json", "lyrics", "show", &embedded_id])
        .json();
    assert_eq!(shown["standing"]["source"]["kind"], "web");
    assert_eq!(
        shown["standing"]["value"]["text"],
        "Replacement words from lrclib"
    );
}
