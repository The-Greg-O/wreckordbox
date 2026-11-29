//! MCP integration tests for `read_lookup_fetch` and `change_lyrics_fetch`
//! (ADR 0009) against local fake HTTP servers. No test touches the real
//! network; every artist, title and lyric is invented.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use rbl_db::fixture::{self, Shape};
use rbl_db::write::{TrackField, Writer};
use rbl_db::LibraryLocation;
use serde_json::{json, Value};
use wreckordbox_service::{Client, Config};

struct FakeServer {
    base_url: String,
}

impl FakeServer {
    fn start(
        max_requests: usize,
        handler: impl Fn(&str, &str, &HashMap<String, String>) -> (u16, Value) + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = Arc::new(handler);

        thread::spawn(move || {
            for _ in 0..max_requests {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let (method, target, headers) = read_request(&mut stream);
                let (status, body_val) = handler(&method, &target, &headers);
                let body = body_val.to_string();
                let reason = if status == 200 { "OK" } else { "Error" };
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
        }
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

struct Sandbox {
    dir: tempfile::TempDir,
    location: LibraryLocation,
}

impl Sandbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        std::fs::create_dir_all(&library).unwrap();
        let location = fixture::build(&library, Shape::default()).unwrap();
        fixture::write_options_json(
            &dir.path().join("options.json"),
            location.master_db.to_str().unwrap(),
            &location.passphrase,
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("home")).unwrap();
        let sandbox = Self { dir, location };
        wreckordbox_service::protection::store(&sandbox.path("state"), false).unwrap();
        sandbox
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn edit(&self, change: impl FnOnce(&mut Writer)) {
        let mut writer = Writer::open(self.location.clone(), self.path("backups")).unwrap();
        writer.disable_automatic_backups();
        change(&mut writer);
    }

    fn config(&self) -> Config {
        Config {
            runtime_dir: self.path("run"),
            idle_exit: None,
            recovery_dir: self.path("state"),
        }
    }

    fn server(&self, extra_env: &[(&str, &str)]) -> Server {
        let program = PathBuf::from(env!("CARGO_BIN_EXE_wreckordbox-mcp"));
        let cli = program.with_file_name("wreckordbox");
        assert!(
            cli.exists(),
            "{} is not built: run `cargo build -p wreckordbox` first",
            cli.display()
        );
        let mut cmd = Command::new(program);
        cmd.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.path("home"))
            .env("RBXPORT_TEST", "1")
            .env("RBXPORT_STATE_DIR", self.path("state"))
            .env("RBXPORT_OPTIONS", self.path("options.json"))
            .env("RBXPORT_TEST_FIXTURE", self.path("library"))
            .env("WRECKORDBOX_RUNTIME_DIR", self.path("run"))
            .env("WRECKORDBOX_SIDECAR_DIR", self.path("sidecar"))
            .env("WRECKORDBOX_IDLE_EXIT_SECS", "5");
        for &(k, v) in extra_env {
            cmd.env(k, v);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (send, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in stdout.lines() {
                let Ok(line) = line else { break };
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Server {
            child,
            stdin,
            lines,
            next_id: 1,
            socket: self.config().socket_path(&self.location),
        }
    }
}

struct Server {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    next_id: i64,
    socket: PathBuf,
}

impl Server {
    fn send(&mut self, message: &Value) {
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let line = self
                .lines
                .recv_timeout(Duration::from_secs(60))
                .unwrap_or_else(|_| panic!("no answer to {method}"));
            let message: Value = serde_json::from_str(&line).unwrap();
            if message["id"] == json!(id) {
                return message;
            }
        }
    }

    fn start(&mut self) {
        let _ = self.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "mcp-fetch-test", "version": "1"}
            }),
        );
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    }

    fn call(&mut self, name: &str, arguments: Value) -> Value {
        let answer = self.request("tools/call", json!({"name": name, "arguments": arguments}));
        assert!(answer.get("error").is_none(), "{name}: {answer}");
        answer["result"].clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Ok(mut client) = Client::connect(&self.socket) {
            let _ = client.stop();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn mcp_lookup_fetch_and_lyrics_fetch_enforce_no_lyric_text_and_record_provenance() {
    let sandbox = Sandbox::new();
    let id = fixture::track_id(0);
    fixture::point_at_audio(&sandbox.location, 0, "/fake/harbour_lantern.wav", 240).unwrap();
    sandbox.edit(|writer| {
        writer
            .set_field(&id, TrackField::Artist, "Kessler")
            .unwrap();
        writer
            .set_field(&id, TrackField::Title, "Harbour Lantern")
            .unwrap();
    });

    let mb_server = FakeServer::start(4, |_method, _target, _headers| {
        (
            200,
            json!({
                "recordings": [{
                    "id": "mb-mcp-1",
                    "title": "Harbour Lantern",
                    "length": 240_000,
                    "artist-credit": [{"name": "Kessler", "joinphrase": ""}],
                    "releases": [{
                        "title": "Lowfield EP",
                        "status": "Official",
                        "date": "2024-05-10",
                        "label-info": [{"label": {"name": "Lowfield Records"}}]
                    }]
                }]
            }),
        )
    });

    let lrclib_server = FakeServer::start(4, |_method, _target, _headers| {
        (
            200,
            json!([{
                "id": 3001,
                "trackName": "Harbour Lantern",
                "artistName": "Kessler",
                "duration": 240,
                "instrumental": false,
                "plainLyrics": "Secret silver harbour line one\nSecret amber beacon line two",
                "syncedLyrics": "[00:00.50]Secret silver harbour line one\n[00:01.20]Secret amber beacon line two"
            }]),
        )
    });

    let mut server = sandbox.server(&[
        ("WRECKORDBOX_MUSICBRAINZ_CONTACT", "mcp-test@example.test"),
        (
            "WRECKORDBOX_LOOKUP_MUSICBRAINZ_URL",
            mb_server.base_url.as_str(),
        ),
        (
            "WRECKORDBOX_LOOKUP_LRCLIB_URL",
            lrclib_server.base_url.as_str(),
        ),
    ]);
    server.start();

    // 1. Verify tools/list advertises both tools with openWorldHint: true.
    let listed = server.request("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let lookup_tool = tools
        .iter()
        .find(|t| t["name"] == "read_lookup_fetch")
        .expect("read_lookup_fetch listed");
    assert_eq!(lookup_tool["annotations"]["readOnlyHint"], true);
    assert_eq!(lookup_tool["annotations"]["openWorldHint"], true);

    let lyrics_tool = tools
        .iter()
        .find(|t| t["name"] == "change_lyrics_fetch")
        .expect("change_lyrics_fetch listed");
    assert_eq!(lyrics_tool["annotations"]["readOnlyHint"], false);
    assert_eq!(lyrics_tool["annotations"]["openWorldHint"], true);

    // 2. Call read_lookup_fetch with check=true: returns candidate + dry-run verdict, writes nothing.
    let fetched = server.call(
        "read_lookup_fetch",
        json!({"id": id, "sources": ["musicbrainz", "discogs"], "check": true}),
    );
    assert_eq!(fetched["isError"], false, "{fetched}");
    let sc = &fetched["structuredContent"];
    assert_eq!(sc["sources"][0]["status"], "ok");
    assert_eq!(sc["sources"][1]["status"], "not_configured");
    assert_eq!(sc["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(sc["candidates"][0]["check"]["verdict"], "accepted");
    assert!(!sandbox.path("sidecar").exists());

    // 3. Call change_lyrics_fetch with dry_run=true, then for real.
    let dry = server.call(
        "change_lyrics_fetch",
        json!({"tracks": [id], "dry_run": true}),
    );
    assert_eq!(dry["isError"], false, "{dry}");
    let dry_str = dry.to_string();
    for forbidden in ["Secret", "silver", "amber", "beacon"] {
        assert!(
            !dry_str.contains(forbidden),
            "leaked {forbidden}: {dry_str}"
        );
    }
    assert_eq!(dry["structuredContent"]["found"], 1);
    assert!(dry["structuredContent"]["run_id"].is_null());
    assert!(!sandbox.path("sidecar").exists());

    let real = server.call("change_lyrics_fetch", json!({"tracks": [id]}));
    assert_eq!(real["isError"], false, "{real}");
    let real_str = real.to_string();
    for forbidden in ["Secret", "silver", "amber", "beacon"] {
        assert!(
            !real_str.contains(forbidden),
            "leaked {forbidden}: {real_str}"
        );
    }
    let body = &real["structuredContent"];
    assert_eq!(body["found"], 1);
    assert_eq!(body["tracks"][0]["synced"], true);
    assert_eq!(body["tracks"][0]["line_count"], 2);
    assert_eq!(
        body["tracks"][0]["address"],
        format!("{}/api/get/3001", lrclib_server.base_url)
    );
    assert!(body["run_id"].is_i64(), "{body}");
    assert!(
        body["unwind"]
            .as_str()
            .unwrap()
            .starts_with("wreckordbox runs unwind "),
        "{body}"
    );

    // 4. Confirm the lyrics WERE stored in the Sidecar with synced lines and web provenance.
    let shown = server.call("read_lyrics", json!({"id": id}));
    assert_eq!(shown["isError"], false, "{shown}");
    let standing = &shown["structuredContent"]["standing"];
    assert_eq!(standing["source"]["kind"], "web");
    assert_eq!(
        standing["source"]["name"],
        format!("{}/api/get/3001", lrclib_server.base_url)
    );
    assert_eq!(standing["value"]["synced"], true);
    assert_eq!(
        standing["value"]["lines"][0],
        json!({"at_ms": 500, "text": "Secret silver harbour line one"})
    );
}
