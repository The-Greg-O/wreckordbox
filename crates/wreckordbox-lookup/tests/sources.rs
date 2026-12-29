//! Integration tests for every lookup source in `wreckordbox-lookup` against
//! a local fake HTTP server on `127.0.0.1:0`. No test ever touches the real
//! network, and every artist, title, label and lyric line is invented.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use wreckordbox_lookup::config::{
    LookupConfig, RateLimits, SourceCredentials, SourceUrls, ACOUSTID_KEY_ENV, DISCOGS_TOKEN_ENV,
    LRCLIB_URL_ENV, MUSICBRAINZ_CONTACT_ENV, TEST_MODE_ENV,
};
use wreckordbox_lookup::lrclib::{select_best, LrclibEntry, LrclibQuery, LrclibSelection};
use wreckordbox_lookup::{LookupClient, LookupError, MetadataSource, TrackQuery};

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    target: String,
    headers: HashMap<String, String>,
    body: String,
}

#[derive(Debug, Clone)]
struct FakeResponse {
    status: u16,
    reason: &'static str,
    headers: Vec<(&'static str, String)>,
    body: String,
}

impl FakeResponse {
    fn ok_json(value: &serde_json::Value) -> Self {
        Self {
            status: 200,
            reason: "OK",
            headers: vec![("Content-Type", "application/json".to_owned())],
            body: value.to_string(),
        }
    }

    fn status(status: u16, reason: &'static str, body: &str) -> Self {
        Self {
            status,
            reason,
            headers: vec![("Content-Type", "application/json".to_owned())],
            body: body.to_owned(),
        }
    }

    fn with_header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }
}

struct FakeServer {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
}

impl FakeServer {
    fn start(responses: Vec<FakeResponse>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let req_clone = Arc::clone(&requests);

        thread::spawn(move || loop {
            let next_resp = {
                let mut q = queue.lock().unwrap();
                q.pop_front()
            };
            let Some(resp) = next_resp else {
                break;
            };
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let req = read_http_request(&mut stream);
            req_clone.lock().unwrap().push(req);

            let mut wire = format!(
                "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                resp.status,
                resp.reason,
                resp.body.len()
            );
            for (k, v) in &resp.headers {
                wire.push_str(&format!("{k}: {v}\r\n"));
            }
            wire.push_str("\r\n");
            wire.push_str(&resp.body);
            let _ = stream.write_all(wire.as_bytes());
            let _ = stream.flush();
        });

        Self {
            base_url: format!("http://{addr}"),
            requests,
        }
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().unwrap().clone()
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> RecordedRequest {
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
    let content_length: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body_bytes = buf[header_end..].to_vec();
    while body_bytes.len() < content_length {
        let n = stream.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break;
        }
        body_bytes.extend_from_slice(&chunk[..n]);
    }
    body_bytes.truncate(content_length);
    RecordedRequest {
        method,
        target,
        headers,
        body: String::from_utf8_lossy(&body_bytes).to_string(),
    }
}

fn closed_port_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

fn base_config() -> LookupConfig {
    LookupConfig {
        credentials: SourceCredentials {
            musicbrainz_contact: Some("test-contact@example.test".to_owned()),
            discogs_token: Some("fake-discogs-token-12345".to_owned()),
            acoustid_key: Some("fake-acoustid-key-67890".to_owned()),
            acoustid_user_key: Some("fake-acoustid-user-11111".to_owned()),
        },
        urls: SourceUrls {
            lrclib: None,
            musicbrainz: None,
            discogs: None,
            acoustid: None,
        },
        rate_limits: RateLimits::none(),
        connect_timeout: Duration::from_secs(2),
        request_timeout: Duration::from_secs(2),
        fpcalc: PathBuf::from("/nonexistent/fpcalc"),
        app_version: "0.1.0".to_owned(),
    }
}

fn sample_query() -> TrackQuery {
    TrackQuery {
        artist: "Kessler & Vane".to_owned(),
        title: "Harbour Lantern".to_owned(),
        album: "Lowfield EP".to_owned(),
        duration_seconds: Some(312),
        audio_path: None,
    }
}

#[test]
fn musicbrainz_found_headers_and_fields() {
    let server = FakeServer::start(vec![FakeResponse::ok_json(&json!({
        "recordings": [{
            "id": "11111111-2222-3333-4444-555555555555",
            "title": "Harbour Lantern",
            "length": 312_400,
            "artist-credit": [
                {"name": "Kessler", "joinphrase": " & "},
                {"name": "Vane", "joinphrase": ""}
            ],
            "isrcs": ["TEST02600001"],
            "releases": [{
                "title": "Lowfield EP",
                "status": "Official",
                "date": "2024-05-10",
                "label-info": [{
                    "catalog-number": "LWF-007",
                    "label": {"name": "Lowfield Records"}
                }]
            }],
            "genres": [{"name": "Tech House", "count": 4}],
            "tags": [{"name": "electronic", "count": 2}, {"name": "tech house", "count": 1}]
        }]
    }))]);

    let mut cfg = base_config();
    cfg.urls.musicbrainz = Some(server.base_url.clone());
    let client = LookupClient::new(cfg).unwrap();

    let found = client
        .fetch_source(MetadataSource::Musicbrainz, &sample_query(), "2026-11-28")
        .unwrap();
    assert_eq!(found.len(), 1);
    let item = &found[0];
    assert_eq!(item.source, "musicbrainz");
    assert_eq!(
        item.address,
        format!(
            "{}/recording/11111111-2222-3333-4444-555555555555",
            server.base_url
        )
    );
    assert_eq!(item.date, "2026-11-28");
    assert_eq!(item.candidate["artist"], "Kessler & Vane");
    assert_eq!(item.candidate["title"], "Harbour Lantern");
    assert_eq!(item.candidate["duration"], json!(312.0));
    assert_eq!(item.candidate["release"], "Lowfield EP");
    assert_eq!(item.candidate["label"], "Lowfield Records");
    assert_eq!(item.candidate["catalog_number"], "LWF-007");
    assert_eq!(item.candidate["release_date"], "2024-05-10");
    assert_eq!(item.candidate["isrc"], "TEST02600001");
    assert_eq!(item.candidate["genre"], json!(["Tech House", "electronic"]));

    let reqs = server.requests();
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].target.starts_with("/ws/2/recording?"));
    assert_eq!(
        reqs[0].headers.get("user-agent").map(String::as_str),
        Some("wreckordbox/0.1.0 (test-contact@example.test)")
    );
}

#[test]
fn musicbrainz_not_configured_not_found_rate_limited_and_unreachable() {
    // Not configured (no contact string)
    let mut cfg = base_config();
    cfg.credentials.musicbrainz_contact = None;
    let client = LookupClient::new(cfg).unwrap();
    let err = client
        .fetch_source(MetadataSource::Musicbrainz, &sample_query(), "2026-11-28")
        .unwrap_err();
    assert!(matches!(err, LookupError::NotConfigured { .. }), "{err}");

    // Not found
    let server = FakeServer::start(vec![
        FakeResponse::ok_json(&json!({"recordings": []})),
        // Asked again by first artist and bare title before answering not found.
        FakeResponse::ok_json(&json!({"recordings": []})),
        FakeResponse::status(503, "Service Unavailable", "{}").with_header("Retry-After", "2"),
    ]);
    let mut cfg = base_config();
    cfg.urls.musicbrainz = Some(server.base_url.clone());
    let client = LookupClient::new(cfg).unwrap();
    let err = client
        .fetch_source(MetadataSource::Musicbrainz, &sample_query(), "2026-11-28")
        .unwrap_err();
    assert!(matches!(err, LookupError::NotFound { .. }), "{err}");

    // Rate limited via HTTP 503
    let err = client
        .fetch_source(MetadataSource::Musicbrainz, &sample_query(), "2026-11-28")
        .unwrap_err();
    assert!(
        matches!(
            err,
            LookupError::RateLimited {
                retry_after_secs: Some(2),
                ..
            }
        ),
        "{err}"
    );

    // Unreachable
    let mut cfg = base_config();
    cfg.urls.musicbrainz = Some(closed_port_url());
    let client = LookupClient::new(cfg).unwrap();
    let err = client
        .fetch_source(MetadataSource::Musicbrainz, &sample_query(), "2026-11-28")
        .unwrap_err();
    assert!(matches!(err, LookupError::Unreachable { .. }), "{err}");
}

#[test]
fn discogs_found_not_configured_not_found_rate_limited_and_unreachable() {
    let server = FakeServer::start(vec![
        FakeResponse::ok_json(&json!({
            "results": [{
                "id": 987654,
                "title": "Kessler & Vane - Harbour Lantern",
                "year": "2024",
                "label": ["Lowfield Records"],
                "catno": "LWF-007",
                "genre": ["Electronic"],
                "style": ["Tech House", "Deep House"],
                "uri": "/release/987654-Kessler-Vane-Harbour-Lantern"
            }]
        })),
        // The release's own track list, asked for its track length.
        FakeResponse::ok_json(&json!({
            "id": 987654,
            "tracklist": [
                {"position": "A1", "title": "Quiet Pier", "duration": "4:40"},
                {"position": "A2", "title": "Harbour Lantern (Original Mix)", "duration": "5:12"}
            ]
        })),
        FakeResponse::ok_json(&json!({"results": []})),
        // Asked again by first artist and bare title before answering not found.
        FakeResponse::ok_json(&json!({"results": []})),
        FakeResponse::status(429, "Too Many Requests", "{}").with_header("Retry-After", "10"),
        FakeResponse::status(401, "Unauthorized", "{}"),
    ]);

    let mut cfg = base_config();
    cfg.urls.discogs = Some(server.base_url.clone());
    let client = LookupClient::new(cfg).unwrap();

    // Found
    let found = client
        .fetch_source(MetadataSource::Discogs, &sample_query(), "2026-11-28")
        .unwrap();
    assert_eq!(found.len(), 1);
    let item = &found[0];
    assert_eq!(item.source, "discogs");
    assert_eq!(
        item.address,
        format!(
            "{}/release/987654-Kessler-Vane-Harbour-Lantern",
            server.base_url
        )
    );
    assert_eq!(item.candidate["artist"], "Kessler & Vane");
    assert_eq!(item.candidate["title"], "Harbour Lantern (Original Mix)");
    assert_eq!(item.candidate["duration"], 312);
    assert_eq!(item.candidate["track_position"], "A2");
    assert_eq!(item.candidate["label"], "Lowfield Records");
    assert_eq!(item.candidate["catalog_number"], "LWF-007");
    assert_eq!(item.candidate["release_date"], "2024");
    assert_eq!(item.candidate["genre"], json!(["Electronic"]));
    assert_eq!(
        item.candidate["styles"],
        json!(["Tech House", "Deep House"])
    );

    // Not found
    let err = client
        .fetch_source(MetadataSource::Discogs, &sample_query(), "2026-11-28")
        .unwrap_err();
    assert!(matches!(err, LookupError::NotFound { .. }), "{err}");

    // Rate limited
    let err = client
        .fetch_source(MetadataSource::Discogs, &sample_query(), "2026-11-28")
        .unwrap_err();
    assert!(
        matches!(
            err,
            LookupError::RateLimited {
                retry_after_secs: Some(10),
                ..
            }
        ),
        "{err}"
    );

    // Rejected credentials: must not leak token
    let err = client
        .fetch_source(MetadataSource::Discogs, &sample_query(), "2026-11-28")
        .unwrap_err();
    assert!(matches!(err, LookupError::Unreachable { .. }), "{err}");
    assert!(!err.to_string().contains("fake-discogs-token-12345"));

    // Verify headers sent
    let reqs = server.requests();
    assert_eq!(
        reqs[0].headers.get("authorization").map(String::as_str),
        Some("Discogs token=fake-discogs-token-12345")
    );
    assert!(reqs[0]
        .headers
        .get("user-agent")
        .unwrap()
        .starts_with("wreckordbox/0.1.0"));

    // Not configured
    let mut cfg = base_config();
    cfg.credentials.discogs_token = None;
    let client = LookupClient::new(cfg).unwrap();
    let err = client
        .fetch_source(MetadataSource::Discogs, &sample_query(), "2026-11-28")
        .unwrap_err();
    assert!(matches!(err, LookupError::NotConfigured { .. }), "{err}");
}

#[cfg(unix)]
fn write_fake_fpcalc(dir: &std::path::Path, json_out: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("fake-fpcalc");
    let script = format!("#!/bin/sh\nprintf '%s\\n' '{json_out}'\n");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn acoustid_found_not_configured_unavailable_not_found_rate_limited_and_unreachable() {
    let dir = tempfile::tempdir().unwrap();
    let fake_audio = dir.path().join("harbour.wav");
    std::fs::write(&fake_audio, b"synthetic").unwrap();
    let fake_fpcalc = write_fake_fpcalc(
        dir.path(),
        r#"{"duration":312.2,"fingerprint":"AQADTESTFINGERPRINT123"}"#,
    );

    let server = FakeServer::start(vec![
        FakeResponse::ok_json(&json!({
            "status": "ok",
            "results": [{
                "id": "aaaa1111-bbbb-2222-cccc-333333333333",
                "score": 0.97,
                "recordings": [{
                    "id": "99998888-7777-6666-5555-444444444444",
                    "title": "Harbour Lantern",
                    "duration": 312,
                    "artists": [{"name": "Kessler"}, {"name": "Vane"}],
                    "releases": [{
                        "title": "Lowfield EP",
                        "date": {"year": 2024, "month": 5, "day": 10}
                    }]
                }]
            }]
        })),
        FakeResponse::ok_json(&json!({"status": "ok", "results": []})),
        FakeResponse::ok_json(&json!({
            "status": "error",
            "error": {"code": 6, "message": "rate limit exceeded"}
        })),
    ]);

    let mut query = sample_query();
    query.audio_path = Some(fake_audio.clone());

    let mut cfg = base_config();
    cfg.urls.acoustid = Some(server.base_url.clone());
    cfg.fpcalc = fake_fpcalc.clone();
    let client = LookupClient::new(cfg).unwrap();

    // Found
    let found = client
        .fetch_source(MetadataSource::Acoustid, &query, "2026-11-28")
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].source, "acoustid");
    assert_eq!(
        found[0].address,
        "https://musicbrainz.org/recording/99998888-7777-6666-5555-444444444444"
    );
    assert_eq!(found[0].candidate["artist"], "Kessler, Vane");
    assert_eq!(found[0].candidate["title"], "Harbour Lantern");
    assert_eq!(found[0].candidate["duration"], json!(312.0));
    assert_eq!(found[0].candidate["release_date"], "2024-05-10");

    // Verify POST body carries key and fingerprint (never in URL)
    let reqs = server.requests();
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].target, "/v2/lookup");
    assert!(reqs[0].body.contains("client=fake-acoustid-key-67890"));
    assert!(reqs[0].body.contains("user=fake-acoustid-user-11111"));
    assert!(reqs[0].body.contains("fingerprint=AQADTESTFINGERPRINT123"));

    // Not found
    let err = client
        .fetch_source(MetadataSource::Acoustid, &query, "2026-11-28")
        .unwrap_err();
    assert!(matches!(err, LookupError::NotFound { .. }), "{err}");

    // Rate limited via API error code 6
    let err = client
        .fetch_source(MetadataSource::Acoustid, &query, "2026-11-28")
        .unwrap_err();
    assert!(matches!(err, LookupError::RateLimited { .. }), "{err}");

    // Missing fpcalc -> Unavailable (plain message)
    let mut cfg = base_config();
    cfg.urls.acoustid = Some(server.base_url.clone());
    cfg.fpcalc = dir.path().join("definitely-missing-fpcalc");
    let client = LookupClient::new(cfg).unwrap();
    let err = client
        .fetch_source(MetadataSource::Acoustid, &query, "2026-11-28")
        .unwrap_err();
    assert!(matches!(err, LookupError::Unavailable { .. }), "{err}");
    assert!(err.to_string().contains("fpcalc"), "{err}");

    // Not configured
    let mut cfg = base_config();
    cfg.credentials.acoustid_key = None;
    let client = LookupClient::new(cfg).unwrap();
    let err = client
        .fetch_source(MetadataSource::Acoustid, &query, "2026-11-28")
        .unwrap_err();
    assert!(matches!(err, LookupError::NotConfigured { .. }), "{err}");

    // Unreachable (must never leak acoustid key)
    let mut cfg = base_config();
    cfg.urls.acoustid = Some(closed_port_url());
    cfg.fpcalc = fake_fpcalc;
    let client = LookupClient::new(cfg).unwrap();
    let err = client
        .fetch_source(MetadataSource::Acoustid, &query, "2026-11-28")
        .unwrap_err();
    assert!(matches!(err, LookupError::Unreachable { .. }), "{err}");
    assert!(!err.to_string().contains("fake-acoustid-key-67890"));
}

#[test]
fn lrclib_found_synced_plain_instrumental_ambiguous_not_found_rate_limited_unreachable() {
    let server = FakeServer::start(vec![
        // 1. `/api/get` hits directly with synced lyrics
        FakeResponse::ok_json(&json!({
            "id": 42,
            "trackName": "Harbour Lantern",
            "artistName": "Kessler & Vane",
            "albumName": "Lowfield EP",
            "duration": 312,
            "instrumental": false,
            "plainLyrics": "Copper wires hum along the quay\nPaper lanterns drift to sea",
            "syncedLyrics": "[00:05.00]Copper wires hum along the quay\n[00:10.50]Paper lanterns drift to sea"
        })),
        // 2. `/api/get` returns 404, falls back to `/api/search` returning 2 conflicting matches
        FakeResponse::status(404, "Not Found", "{}"),
        FakeResponse::ok_json(&json!([
            {
                "id": 101,
                "trackName": "Harbour Lantern",
                "artistName": "Kessler & Vane",
                "duration": 312,
                "instrumental": false,
                "plainLyrics": "Version one invented words"
            },
            {
                "id": 102,
                "trackName": "Harbour Lantern",
                "artistName": "Kessler & Vane",
                "duration": 313,
                "instrumental": false,
                "plainLyrics": "Completely different invented lines"
            }
        ])),
        // 3. `/api/get` returns instrumental
        FakeResponse::ok_json(&json!({
            "id": 55,
            "trackName": "Harbour Lantern",
            "artistName": "Kessler & Vane",
            "albumName": "Lowfield EP",
            "duration": 312,
            "instrumental": true,
            "plainLyrics": null,
            "syncedLyrics": null
        })),
        // 4. Rate limited
        FakeResponse::status(429, "Too Many Requests", "{}").with_header("Retry-After", "4"),
    ]);

    let mut cfg = base_config();
    cfg.urls.lrclib = Some(server.base_url.clone());
    let client = LookupClient::new(cfg).unwrap();

    let query = LrclibQuery {
        artist: "Kessler & Vane".to_owned(),
        title: "Harbour Lantern".to_owned(),
        album: "Lowfield EP".to_owned(),
        duration_seconds: Some(312.0),
    };

    // 1. Found synced
    let (base, entries) = client.fetch_lrclib(&query).unwrap();
    let sel = select_best(
        &base,
        &entries,
        Some(312.0),
        |e| e.title() == "Harbour Lantern",
        |e| e.duration.map(|d| (d - 312.0).abs() <= 3.0),
    );
    match sel {
        LrclibSelection::Found {
            address,
            synced,
            lines,
            line_count,
            ..
        } => {
            assert_eq!(address, format!("{}/api/get/42", server.base_url));
            assert!(synced);
            assert_eq!(line_count, 2);
            assert_eq!(lines[0].at_ms, 5_000);
            assert_eq!(lines[1].at_ms, 10_500);
        }
        other => panic!("expected Found, got {other:?}"),
    }

    // 2. Fallback to /api/search -> Ambiguous
    let (base, entries) = client.fetch_lrclib(&query).unwrap();
    let sel = select_best(
        &base,
        &entries,
        Some(312.0),
        |e| e.title() == "Harbour Lantern",
        |e| e.duration.map(|d| (d - 312.0).abs() <= 3.0),
    );
    assert!(matches!(sel, LrclibSelection::Ambiguous { .. }), "{sel:?}");

    // 3. Instrumental
    let (base, entries) = client.fetch_lrclib(&query).unwrap();
    let sel = select_best(
        &base,
        &entries,
        Some(312.0),
        |e| e.title() == "Harbour Lantern",
        |e| e.duration.map(|d| (d - 312.0).abs() <= 3.0),
    );
    assert_eq!(
        sel,
        LrclibSelection::Instrumental {
            address: format!("{}/api/get/55", server.base_url)
        }
    );

    // 4. Rate limited
    let err = client.fetch_lrclib(&query).unwrap_err();
    assert!(
        matches!(
            err,
            LookupError::RateLimited {
                retry_after_secs: Some(4),
                ..
            }
        ),
        "{err}"
    );

    // 5. Unreachable
    let mut cfg = base_config();
    cfg.urls.lrclib = Some(closed_port_url());
    let client = LookupClient::new(cfg).unwrap();
    let err = client.fetch_lrclib(&query).unwrap_err();
    assert!(matches!(err, LookupError::Unreachable { .. }), "{err}");

    // 6. Missing duration -> Ambiguous (never accepts unverified duration)
    let entry = LrclibEntry {
        id: 7,
        name: None,
        track_name: Some("Harbour Lantern".to_owned()),
        artist_name: "Kessler & Vane".to_owned(),
        album_name: None,
        duration: None,
        instrumental: false,
        plain_lyrics: Some("Invented line".to_owned()),
        synced_lyrics: None,
    };
    let sel = select_best("http://example.test", &[entry], None, |_| true, |_| None);
    assert!(matches!(sel, LrclibSelection::Ambiguous { .. }), "{sel:?}");
}

#[test]
fn missing_settings_on_one_source_does_not_block_other_sources() {
    let mb_server = FakeServer::start(vec![FakeResponse::ok_json(&json!({
        "recordings": [{
            "id": "mb-only-1",
            "title": "Harbour Lantern",
            "length": 312_000,
            "artist-credit": [{"name": "Kessler & Vane", "joinphrase": ""}]
        }]
    }))]);

    let mut cfg = base_config();
    cfg.credentials.discogs_token = None;
    cfg.credentials.acoustid_key = None;
    cfg.urls.musicbrainz = Some(mb_server.base_url);
    let client = LookupClient::new(cfg).unwrap();

    let result = client.fetch_metadata(&MetadataSource::ALL, &sample_query(), "2026-11-28");
    assert_eq!(result.candidates.len(), 1);
    assert_eq!(result.candidates[0].source, "musicbrainz");
    assert_eq!(result.sources[0].status, "ok");
    assert_eq!(result.sources[1].source, "discogs");
    assert_eq!(result.sources[1].status, "not_configured");
    assert_eq!(result.sources[2].source, "acoustid");
    assert_eq!(result.sources[2].status, "not_configured");
}

#[test]
fn per_source_rate_limit_spaces_consecutive_requests() {
    let server = FakeServer::start(vec![
        FakeResponse::ok_json(&json!({"recordings": []})),
        FakeResponse::ok_json(&json!({"recordings": []})),
    ]);
    let mut cfg = base_config();
    cfg.urls.musicbrainz = Some(server.base_url);
    cfg.rate_limits.musicbrainz = Duration::from_millis(80);
    let client = LookupClient::new(cfg).unwrap();

    let start = Instant::now();
    let _ = client.fetch_source(MetadataSource::Musicbrainz, &sample_query(), "2026-11-28");
    let _ = client.fetch_source(MetadataSource::Musicbrainz, &sample_query(), "2026-11-28");
    let elapsed = start.elapsed();
    assert!(
        elapsed >= Duration::from_millis(75),
        "rate limit should space requests by >=80ms, took {elapsed:?}"
    );
}

#[test]
fn test_mode_disables_default_internet_urls_and_redacts_secrets_in_debug() {
    let stored = BTreeMap::from([
        (
            MUSICBRAINZ_CONTACT_ENV.to_owned(),
            "stored@example.test".to_owned(),
        ),
        (
            DISCOGS_TOKEN_ENV.to_owned(),
            "secret-discogs-xyz".to_owned(),
        ),
        (
            ACOUSTID_KEY_ENV.to_owned(),
            "secret-acoustid-xyz".to_owned(),
        ),
    ]);
    let cfg = LookupConfig::from_env_and_stored(
        |name| match name {
            TEST_MODE_ENV => Some(OsString::from("1")),
            LRCLIB_URL_ENV => Some(OsString::from("http://127.0.0.1:9999")),
            _ => None,
        },
        &stored,
    );
    assert_eq!(cfg.urls.lrclib.as_deref(), Some("http://127.0.0.1:9999"));
    assert_eq!(cfg.urls.musicbrainz, None);
    assert_eq!(cfg.urls.discogs, None);
    assert_eq!(cfg.urls.acoustid, None);

    let debug_text = format!("{:?}", cfg.credentials);
    assert!(!debug_text.contains("secret-discogs-xyz"), "{debug_text}");
    assert!(!debug_text.contains("secret-acoustid-xyz"), "{debug_text}");
    assert!(!debug_text.contains("stored@example.test"), "{debug_text}");
}
