//! A real client conversation with `wreckordbox-mcp` over stdio, against a
//! Library service on a fixture Library: the server is a thin client of
//! that service, as the `wreckordbox` command is.
//!
//! The service is started on demand by the `wreckordbox` binary beside this
//! one, which must be built first (`cargo build -p wreckordbox`, through the
//! machine's queue); tests never start a nested Cargo build.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use rbl_db::fixture::{self, Shape};
use rbl_db::LibraryLocation;
use serde_json::{json, Value};
use wreckordbox_service::{Client, Config};

/// A fixture Library in a temporary folder, its state and runtime folders.
struct Sandbox {
    dir: tempfile::TempDir,
    location: LibraryLocation,
}

impl Sandbox {
    fn new() -> Self {
        Self::with_shape(Shape::default())
    }

    fn with_shape(shape: Shape) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        std::fs::create_dir_all(&library).unwrap();
        let location = fixture::build(&library, shape).unwrap();
        fixture::write_options_json(
            &dir.path().join("options.json"),
            location.master_db.to_str().unwrap(),
            &location.passphrase,
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("home")).unwrap();
        let sandbox = Self { dir, location };
        sandbox.protect(false);
        sandbox
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn protect(&self, on: bool) {
        wreckordbox_service::protection::store(&self.path("state"), on).unwrap();
    }

    fn config(&self) -> Config {
        Config {
            runtime_dir: self.path("run"),
            idle_exit: None,
            recovery_dir: self.path("state"),
        }
    }

    /// Another client of the same service, as the window or the CLI is.
    fn client(&self) -> Client {
        Client::connect(&self.config().socket_path(&self.location)).unwrap()
    }

    /// The MCP server, with the environment a test's `wreckordbox` gets.
    fn server(&self) -> Server {
        self.server_with(&[])
    }

    /// The same, with more environment.
    fn server_with(&self, env: &[(&str, &str)]) -> Server {
        let program = PathBuf::from(env!("CARGO_BIN_EXE_wreckordbox-mcp"));
        let cli = program.with_file_name("wreckordbox");
        assert!(
            cli.exists(),
            "{} is not built: run `cargo build -p wreckordbox` first",
            cli.display()
        );
        let mut child = Command::new(program)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.path("home"))
            .env("RBXPORT_TEST", "1")
            .env("RBXPORT_STATE_DIR", self.path("state"))
            .env("RBXPORT_OPTIONS", self.path("options.json"))
            .env("RBXPORT_TEST_FIXTURE", self.path("library"))
            .env("WRECKORDBOX_RUNTIME_DIR", self.path("run"))
            .env("WRECKORDBOX_SIDECAR_DIR", self.path("sidecar"))
            .env("WRECKORDBOX_IDLE_EXIT_SECS", "5")
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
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

/// One MCP client conversation.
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

    /// Sends a request and answers the response with its id.
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let line = self
                .lines
                .recv_timeout(Duration::from_secs(60))
                .unwrap_or_else(|_| panic!("no answer to {method}"));
            let message: Value =
                serde_json::from_str(&line).unwrap_or_else(|e| panic!("not JSON ({e}): {line}"));
            assert_eq!(message["jsonrpc"], "2.0", "{message}");
            if message["id"] == json!(id) {
                return message;
            }
        }
    }

    /// `initialize` and the `initialized` notification.
    fn start(&mut self) -> Value {
        let answer = self.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test-agent", "version": "1"}
            }),
        );
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        answer
    }

    /// `tools/call`, answering its result (a tool error is a result too).
    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let answer = self.request("tools/call", json!({"name": tool, "arguments": arguments}));
        assert!(answer.get("error").is_none(), "{tool}: {answer}");
        answer["result"].clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Ok(mut client) = Client::connect(&self.socket) {
            let _ = client.stop();
        }
    }
}

/// The JSON a successful tool call answered.
fn structured(result: &Value) -> &Value {
    assert_eq!(result["isError"], false, "{result}");
    let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text, result["structuredContent"], "{result}");
    &result["structuredContent"]
}

/// The service error a failed tool call answered.
fn refused(result: &Value) -> Value {
    assert_eq!(result["isError"], true, "{result}");
    let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    text["error"].clone()
}

fn rating_of(client: &mut Client, id: &str) -> u64 {
    let track: Value = client.call("tracks.get", json!({"id": id})).unwrap();
    track["rating"].as_u64().unwrap()
}

fn tool_names(server: &mut Server) -> Vec<String> {
    let listed = server.request("tools/list", json!({}));
    listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn initialize_names_the_server_and_offers_tools() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    let answer = server.start();
    let result = &answer["result"];
    assert_eq!(result["serverInfo"]["name"], "wreckordbox-mcp", "{answer}");
    assert_eq!(result["protocolVersion"], "2025-06-18", "{answer}");
    assert!(result["capabilities"]["tools"].is_object(), "{answer}");
}

#[test]
fn tools_are_named_and_marked_as_reads_or_changes_and_leave_out_the_djs_decisions() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let listed = server.request("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert!(tools.len() > 20, "{listed}");
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        let read_only = tool["annotations"]["readOnlyHint"].as_bool().unwrap();
        let description = tool["description"].as_str().unwrap();
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        if name.starts_with("read_") {
            assert!(read_only, "{tool}");
            assert!(description.starts_with("Read only."), "{tool}");
            for argument in ["dry_run", "max", "selection"] {
                assert!(
                    tool["inputSchema"]["properties"].get(argument).is_none(),
                    "{tool}"
                );
            }
            assert!(!description.contains("Whole-Library selections"), "{tool}");
        } else {
            assert!(name.starts_with("change_"), "{tool}");
            assert!(!read_only, "{tool}");
            assert!(description.starts_with("Changes "), "{tool}");
        }
    }
    let names = tool_names(&mut server);
    for wanted in [
        "read_tracks_query",
        "read_stick_load_preview",
        "read_rebuild_from_stick",
        "change_rebuild_from_stick",
        "change_track_rating",
        "change_run_start",
        "change_record_facts",
        "read_protection",
        "change_protection_on",
        "change_protection_off",
    ] {
        assert!(
            names.iter().any(|n| n == wanted),
            "{wanted} not in {names:?}"
        );
    }
    // Other DJ-only decisions remain unavailable as tools.
    for forbidden in [
        "unlock",
        "acknowledge",
        "accept",
        "reject",
        "reopen",
        "discard",
        "restore",
    ] {
        assert!(
            !names
                .iter()
                .any(|n| n.starts_with("change_") && n.contains(forbidden)),
            "a DJ-only command is a tool ({forbidden}): {names:?}"
        );
    }
}

/// An assistant can say how long it will wait for the audio to be
/// compared, and is told whether it was (wbx-2ce).
#[test]
fn the_tools_that_read_measurements_take_a_wait_and_say_whether_the_audio_was_compared() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let result = server.call("read_intensity", json!({"id": "10000", "wait_ms": 0}));
    let shown = structured(&result);
    assert!(shown["audio"].is_string(), "{result}");
    let result = server.call(
        "read_standing_fact",
        json!({"id": "10000", "kind": "intensity", "wait_ms": 0}),
    );
    let stands = structured(&result);
    assert!(stands["audio"].is_string(), "{result}");
}

#[test]
fn a_read_tool_answers_what_the_service_answers() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let result = server.call(
        "read_tracks_query",
        json!({"bpm": "128..128.05", "limit": 2}),
    );
    let page = structured(&result);
    assert_eq!(page["total"], 6, "{page}");
    assert_eq!(page["tracks"][0]["id"], "10000", "{page}");
    assert_eq!(page["next_offset"], 2, "{page}");
}

#[test]
fn a_change_is_seen_by_another_client_and_recorded_in_the_agents_run() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    // The first call starts the service; then a second client listens.
    structured(&server.call("read_status", json!({})));
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();
    assert_eq!(rating_of(&mut watcher, "10001"), 0);

    let run = structured(&server.call(
        "change_run_start",
        json!({"description": "Rate the warm-up selection"}),
    ))
    .clone();
    assert_eq!(
        run["source"],
        json!({"kind": "agent", "name": "test-agent"}),
        "{run}"
    );
    let run_id = run["id"].as_i64().unwrap();
    let rated = structured(&server.call(
        "change_track_rating",
        json!({"id": "10001", "rating": 4, "run": run_id}),
    ))
    .clone();
    assert_eq!(rated["previous_rating"], 0, "{rated}");
    assert_eq!(rated["run"]["id"], run_id, "{rated}");

    let event = watcher
        .next_event(Duration::from_secs(10))
        .unwrap()
        .expect("the second client is told the Library changed");
    assert_eq!(event.event, "library_changed", "{event:?}");
    assert_eq!(rating_of(&mut watcher, "10001"), 4);

    // In the Ledger, by the agent, with the value before and after.
    let shown: Value = watcher.call("runs.show", json!({"id": run_id})).unwrap();
    let values = &shown["entries"][0]["values"][0];
    assert_eq!(values["before"], 0, "{shown}");
    assert_eq!(values["after"], 4, "{shown}");
    assert_eq!(
        shown["entries"][0]["source"]["name"], "test-agent",
        "{shown}"
    );
}

#[test]
fn a_change_without_a_run_is_the_agents_own_run_never_the_djs() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let rated =
        structured(&server.call("change_track_rating", json!({"id": "10002", "rating": 2})))
            .clone();
    assert_eq!(
        rated["run"]["source"],
        json!({"kind": "agent", "name": "test-agent"}),
        "{rated}"
    );

    let error = refused(&server.call(
        "change_track_rating",
        json!({"id": "10002", "rating": 5, "source": "dj"}),
    ));
    assert_eq!(error["code"], "invalid_source", "{error}");
    assert_eq!(rating_of(&mut sandbox.client(), "10002"), 2);
}

#[test]
fn a_change_under_library_protection_is_refused_and_changes_nothing() {
    let sandbox = Sandbox::new();
    sandbox.protect(true);
    let mut server = sandbox.server();
    server.start();
    let error = refused(&server.call("change_track_rating", json!({"id": "10003", "rating": 5})));
    assert_eq!(error["code"], "library_protected", "{error}");
    // An agent is told whose decision the switch is, never to turn it.
    assert_eq!(
        error["message"],
        "Library Protection is on. Turning it off is the DJ's decision: ask him to turn it off in Preferences, then try again.",
        "{error}"
    );
    let error = refused(&server.call(
        "change_mytag_assign",
        json!({"id": fixture::MY_TAG_PEAK, "tracks": ["10003"]}),
    ));
    assert_eq!(error["code"], "library_protected", "{error}");
    let mut client = sandbox.client();
    assert_eq!(rating_of(&mut client, "10003"), 0);
    let tags: Value = client
        .call("mytags.of_track", json!({"id": "10003"}))
        .unwrap();
    assert_eq!(tags["my_tags"], json!([]), "{tags}");
    // A read is never refused.
    structured(&server.call("read_protection", json!({})));
}

#[test]
fn a_sidecar_change_takes_the_agent_as_its_source() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let recorded = structured(&server.call(
        "change_record_facts",
        json!({"facts": [{"track": "10004", "kind": "mood", "value": ["Dark"]}], "confidence": 0.7}),
    ))
    .clone();
    assert_eq!(
        recorded["facts"][0]["source"]["name"], "test-agent",
        "{recorded}"
    );
    let shown = structured(&server.call("read_track_facts", json!({"id": "10004"}))).clone();
    assert_eq!(shown["facts"][0]["value"], json!(["Dark"]), "{shown}");
}

#[test]
fn an_agent_hands_in_lyrics_from_the_web_and_finds_the_track_by_its_words() {
    // Synthetic lyrics, written for this test.
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let set = structured(&server.call(
        "change_lyrics_set",
        json!({"id": "10004", "text": "Kites above the quarry\nwind in the wires",
               "address": "https://lyrics.example.test/7", "date": "2026-11-15"}),
    ))
    .clone();
    assert_eq!(set["run"]["source"]["name"], "test-agent", "{set}");
    assert_eq!(
        set["fact"]["source"],
        json!({"kind": "web", "name": "https://lyrics.example.test/7"})
    );
    let found =
        structured(&server.call("read_lyrics_search", json!({"text": "quarry wires"}))).clone();
    assert_eq!(found["hits"][0]["track"]["id"], "10004", "{found}");
    let shown = structured(&server.call("read_lyrics", json!({"id": "10004"}))).clone();
    assert_eq!(shown["status"], "lyrics");
    let listed = structured(&server.call("read_lyrics_list", json!({"status": "lyrics"}))).clone();
    assert_eq!(listed["total"], 1, "{listed}");
    // Without a date the address is refused, and nothing is recorded.
    let error = refused(&server.call(
        "change_lyrics_set",
        json!({"id": "10005", "text": "words", "address": "https://lyrics.example.test/8"}),
    ));
    assert_eq!(error["code"], "invalid_lyrics");
    let still = structured(&server.call("read_lyrics", json!({"id": "10005"}))).clone();
    assert_eq!(still["status"], "unknown");
}

#[test]
fn an_unknown_tool_or_method_is_a_protocol_error() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let answer = server.request(
        "tools/call",
        json!({"name": "stick_unlock", "arguments": {}}),
    );
    assert_eq!(answer["error"]["code"], -32602, "{answer}");
    let answer = server.request("resources/list", json!({}));
    assert_eq!(answer["error"]["code"], -32601, "{answer}");
}

#[test]
fn every_tool_is_named_in_the_agent_guide() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let guide = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/agents/guide.md"),
    )
    .unwrap();
    let missing: Vec<String> = tool_names(&mut server)
        .into_iter()
        .filter(|name| !guide.contains(&format!("`{name}`")))
        .collect();
    assert!(
        missing.is_empty(),
        "docs/agents/guide.md does not name: {missing:?}"
    );
}

#[test]
fn a_nested_argument_the_schema_does_not_advertise_is_refused_so_a_fact_is_never_the_djs() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    // The reviewer's call: a DJ source smuggled inside one Fact.
    let error = refused(&server.call(
        "change_record_facts",
        json!({"facts":[{"track":"10001","kind":"energy","value":3,"source":{"kind":"dj","name":"dj"}}]}),
    ));
    assert_eq!(error["code"], "bad_request", "{error}");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("facts[0].source"),
        "{error}"
    );
    // A wrong type deep inside is refused the same way, before the service.
    let error = refused(&server.call(
        "read_tracks_query",
        json!({"my_tag_picks": [{"category": "Situation", "tags": "Peak", "any": false}]}),
    ));
    assert_eq!(error["code"], "bad_request", "{error}");
    let shown = structured(&server.call("read_track_facts", json!({"id": "10001"}))).clone();
    assert_eq!(shown["facts"], json!([]), "{shown}");
}

#[test]
fn a_change_never_joins_the_djs_run_so_it_never_inherits_the_djs_attribution() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    structured(&server.call("read_status", json!({})));
    let mut dj = sandbox.client();
    let run: Value = dj
        .call(
            "runs.start",
            json!({"source": {"kind": "dj"}, "description": "The DJ's own work"}),
        )
        .unwrap();
    let run = run["id"].as_i64().unwrap();
    for (tool, arguments) in [
        (
            "change_record_facts",
            json!({"facts": [{"track": "10001", "kind": "energy", "value": 3}], "run": run}),
        ),
        (
            "change_track_rating",
            json!({"id": "10001", "rating": 5, "run": run}),
        ),
        (
            "change_track_rating",
            json!({"id": "10001", "rating": 5, "run": run, "source": "agent:test-agent"}),
        ),
    ] {
        let error = refused(&server.call(tool, arguments));
        assert_eq!(error["code"], "invalid_source", "{tool}: {error}");
    }
    let mut client = sandbox.client();
    assert_eq!(rating_of(&mut client, "10001"), 0);
    let facts: Value = client
        .call("facts.of_track", json!({"id": "10001"}))
        .unwrap();
    assert_eq!(facts["facts"], json!([]), "{facts}");
}

#[test]
fn a_decision_asked_without_a_run_or_source_is_the_agents() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let asked = structured(&server.call(
        "change_decision_create",
        json!({"question_type": "yes_no", "question": "Is it a dub?", "track": "10001"}),
    ))
    .clone();
    // The asker is the source of the Run the Decision was asked in.
    let run = asked["run"].as_i64().expect("asked in a Run");
    let shown = structured(&server.call("read_run", json!({"id": run}))).clone();
    assert_eq!(
        shown["run"]["source"],
        json!({"kind": "agent", "name": "test-agent"}),
        "{shown}"
    );
}

#[test]
fn unwind_tools_preview_and_apply_the_same_service_operation() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let changed = server.call("change_track_rating", json!({"id":"10003","rating":4}));
    let original = structured(&changed)["run"]["id"].clone();
    let plan = server.call("read_run_unwind", json!({"id":original}));
    assert_eq!(structured(&plan)["entries"][0]["status"], "will_reverse");
    assert_eq!(rating_of(&mut sandbox.client(), "10003"), 4);
    let applied = server.call("change_run_unwind", json!({"id":original}));
    assert_eq!(structured(&applied)["reversed"], 1);
    assert_eq!(structured(&applied)["entries"][0]["status"], "reversed");
    assert_eq!(structured(&applied)["affected_count"], 1);
    assert_eq!(structured(&applied)["count_is_upper_bound"], false);
    assert!(structured(&applied)["summary"]
        .as_str()
        .unwrap()
        .contains("Put back"));
    assert_eq!(structured(&applied)["run"]["source"]["kind"], "agent");
    assert_eq!(rating_of(&mut sandbox.client(), "10003"), 0);
    assert_eq!(
        structured(&server.call("change_run_unwind", json!({"id":original})))["reversed"],
        0
    );
}

#[test]
fn a_playlist_is_made_with_tracks_filled_and_arranged_through_the_tools_as_the_agents() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let folder = structured(&server.call("change_playlist_create_folder", json!({"name": "Gigs"})))
        ["playlist"]
        .as_str()
        .unwrap()
        .to_owned();
    let made = structured(&server.call(
        "change_playlist_create",
        json!({"name": "Warm-up", "parent": folder, "tracks": ["10003", "10001"]}),
    ))
    .clone();
    assert_eq!(
        made["run"]["source"],
        json!({"kind": "agent", "name": "test-agent"}),
        "{made}"
    );
    let playlist = made["playlist"].as_str().unwrap().to_owned();
    structured(&server.call(
        "change_playlist_add_tracks",
        json!({"playlist": playlist, "tracks": ["10002"], "at": 1}),
    ));
    structured(&server.call(
        "change_playlist_rename",
        json!({"playlist": playlist, "name": "Opening"}),
    ));
    let moved =
        structured(&server.call("change_playlist_move", json!({"playlist": playlist}))).clone();
    assert_eq!(moved["parent"], "root", "{moved}");
    assert_eq!(moved["name"], "Opening", "{moved}");

    let listed =
        structured(&server.call("read_playlist_tracks", json!({"id": playlist, "limit": 10})))
            .clone();
    let ids: Vec<&str> = listed["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|track| track["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["10002", "10003", "10001"], "{listed}");

    // Under Library Protection, nothing more is made.
    structured(&server.call("change_protection_on", json!({})));
    let error = refused(&server.call("change_playlist_create", json!({"name": "Late"})));
    assert_eq!(error["code"], "library_protected", "{error}");
}

#[test]
fn a_set_plan_is_built_through_tools_as_the_agents_own_and_read_back() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let checked = structured(&server.call(
        "read_set_plan_check",
        json!({"recipe": "version = 1\ntracks = 3\n[tempo]\nmax_chnge = 2\n"}),
    ))
    .clone();
    assert_eq!(checked["valid"], false, "{checked}");
    assert_eq!(checked["problems"][0]["line"], 4, "{checked}");

    let recipe = "version = 1\nname = \"Agent's warm-up\"\ntracks = 3\n[tempo]\nmax_change = 2\n";
    let preview = structured(&server.call(
        "change_set_plan_build",
        json!({"recipe":recipe, "ids":["10000","10001","10002","10003"],"dry_run":true}),
    ))
    .clone();
    assert!(preview["set_plan"]["summary"]
        .as_str()
        .unwrap()
        .contains("3 tracks"));
    assert!(preview["set_plan"]["id"].is_null() && preview["run_id"].is_null());
    assert!(
        structured(&server.call("read_set_plans", json!({})))["set_plans"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let built = structured(&server.call(
        "change_set_plan_build",
        json!({"recipe": recipe, "full":true, "ids": ["10000", "10001", "10002", "10003"]}),
    ))
    .clone();
    assert_eq!(built["built"], true, "{built}");
    let plan = &built["set_plan"];
    assert_eq!(
        plan["plan"]["tracks"].as_array().unwrap().len(),
        3,
        "{built}"
    );
    let run = structured(&server.call("read_run", json!({"id": plan["run"]}))).clone();
    assert_eq!(run["run"]["source"]["kind"], "agent", "{run}");
    assert_eq!(run["run"]["source"]["name"], "test-agent", "{run}");

    let listed = structured(&server.call("read_set_plans", json!({}))).clone();
    assert_eq!(listed["set_plans"][0]["id"], plan["id"], "{listed}");
    let shown =
        structured(&server.call("read_set_plan", json!({"id": plan["id"], "full": true}))).clone();
    assert_eq!(shown["plan"], plan["plan"]);
    let compact = server.call("read_set_plan", json!({"id":plan["id"]}));
    assert!(structured(&compact)["summary"]
        .as_str()
        .unwrap()
        .contains("Running time"));
    assert!(structured(&compact)["plan"].is_null());

    assert!(plan["plan"]["mean_transition_score"].is_number());
    let edited = server.call(
        "change_set_plan_edit",
        json!({"id": plan["id"],"full":true,"expected_run":plan["run"],"operations":[{"op":"reverse","from":1,"to":3}]}),
    );
    assert_eq!(
        structured(&edited)["plan"]["tracks"][0]["id"],
        plan["plan"]["tracks"][2]["id"]
    );
    let renamed = server.call(
        "change_set_plan_rename",
        json!({"id": plan["id"], "name": "Dusk"}),
    );
    assert_eq!(structured(&renamed)["name"], "Dusk");
    let preview = server.call(
        "change_set_plan_delete",
        json!({"id": plan["id"], "dry_run": true}),
    );
    assert!(structured(&preview)["run_id"].is_null());
    let too_many = server.call(
        "change_set_plan_to_playlist",
        json!({"id":plan["id"],"max":1}),
    );
    assert_eq!(refused(&too_many)["code"], "max_exceeded");
    let preview = server.call(
        "change_set_plan_to_playlist",
        json!({"id":plan["id"],"dry_run":true}),
    );
    assert_eq!(structured(&preview)["joins"].as_array().unwrap().len(), 3);
    assert!(structured(&preview)["run_id"].is_null());
    let saved = server.call(
        "change_set_plan_to_playlist",
        json!({"id":plan["id"],"name":"Apricot"}),
    );
    let playlist = &structured(&saved)["playlist"];
    let page = server.call("read_playlist_tracks", json!({"id":playlist,"limit":1}));
    assert!(structured(&page)["set_plan"]["recipe"].is_null());
    let page = server.call(
        "read_playlist_tracks",
        json!({"id":playlist,"limit":1,"include_recipe":true}),
    );
    assert_eq!(structured(&page)["set_plan"]["recipe"], recipe);
    let view = server.call("read_playlist_set_view", json!({"playlist":playlist}));
    assert_eq!(structured(&view)["origin"]["id"], plan["id"]);
    // The hint is a command that works: the Run's entry can be reversed.
    let run = structured(&saved)["run_id"].clone();
    assert_eq!(
        structured(&saved)["unwind"],
        format!(r#"change_run_unwind {{"id":{run}}}"#),
        "{saved}"
    );
    let way_back = server.call("read_run_unwind", json!({"id": run}));
    assert_eq!(
        structured(&way_back)["entries"][0]["status"],
        "will_reverse",
        "{way_back}"
    );
    assert!(
        structured(&view)["plan"].is_null() && structured(&view)["summary"].is_string(),
        "a playlist's Set view answers compactly unless asked in full"
    );
    assert_eq!(structured(&view)["problems"]["count"], 0);
    // Every Set plan answer is compact by default, `full` on request.
    let from = server.call(
        "change_set_plan_from_playlist",
        json!({"playlist":playlist}),
    );
    assert!(structured(&from)["plan"].is_null(), "{from}");
    assert!(structured(&from)["summary"]
        .as_str()
        .unwrap()
        .contains("Running time"));
    let full = server.call(
        "change_set_plan_from_playlist",
        json!({"playlist":playlist, "full": true}),
    );
    assert_eq!(
        structured(&full)["plan"]["tracks"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let draft = structured(&from)["id"].clone();

    // Iterating: what else could go here, do it, see the history, go back.
    let ideas = structured(&server.call(
        "read_set_plan_suggest",
        json!({"id": plan["id"], "position": 2, "count": 3}),
    ))
    .clone();
    assert_eq!(ideas["suggestions"][0]["id"], "10003", "{ideas}");
    assert!(ideas["suggestions"][0]["to_next"]["reasons"].is_array());
    let none = structured(&server.call(
        "read_set_plan_suggest",
        json!({"id": draft, "position": 2}),
    ))
    .clone();
    assert!(none["note"].as_str().unwrap().contains("wider pool"), "{none}");
    let wider = structured(&server.call(
        "read_set_plan_suggest",
        json!({"id": draft, "position": 2, "count": 2, "pool": {}}),
    ))
    .clone();
    assert_eq!(wider["suggestions"].as_array().unwrap().len(), 2, "{wider}");
    let refilled = structured(&server.call(
        "change_set_plan_edit",
        json!({"id": plan["id"], "operations": [{"op": "refill", "span": "2..2"}]}),
    ))
    .clone();
    assert!(refilled["plan"].is_null(), "{refilled}");
    assert_eq!(refilled["changes"][0]["joined"][0]["id"], "10003");
    assert!(
        refilled["notes"][0].as_str().unwrap().starts_with("Refill 2..2: out "),
        "{refilled}"
    );
    let same = structured(&server.call(
        "change_set_plan_edit",
        json!({"id": plan["id"], "dry_run": true, "operations": [{"op": "resequence", "from": 1, "to": 3}, {"op": "resequence", "from": 1, "to": 3}]}),
    ))
    .clone();
    assert!(
        same["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap().contains("changed nothing")),
        "{same}"
    );
    let history =
        structured(&server.call("read_set_plan_history", json!({"id": plan["id"]}))).clone();
    // The build, the reverse and the rename above, and the refill.
    assert_eq!(history["revisions"].as_array().unwrap().len(), 4, "{history}");
    assert_eq!(history["revisions"][3]["operation"], "create");
    assert_eq!(history["revisions"][0]["what"], "refill 2..2 (1 out, 1 in)");
    assert_eq!(history["revisions"][0]["source"], "agent:test-agent");
    let restored = structured(&server.call(
        "change_set_plan_edit",
        json!({"id": plan["id"], "full": true, "restore": history["revisions"][3]["revision"]}),
    ))
    .clone();
    assert_eq!(restored["plan"]["tracks"], plan["plan"]["tracks"]);

    let preview = structured(&server.call(
        "change_set_plan_delete",
        json!({"id": plan["id"], "dry_run": true}),
    ))
    .clone();
    assert_eq!(preview["linked_playlists"][0]["name"], "Apricot", "{preview}");
    let deleted = server.call("change_set_plan_delete", json!({"id": plan["id"]}));
    assert_eq!(structured(&deleted)["tracks"], 3);
    assert!(structured(&deleted)["message"]
        .as_str()
        .unwrap()
        .contains("cannot be undone"));
    assert!(structured(&deleted)["message"]
        .as_str()
        .unwrap()
        .contains("Its Recipe stays on the playlist \"Apricot\""));
    let listed = structured(&server.call("read_set_plans", json!({}))).clone();
    assert_eq!(listed["linked_playlists"][0]["plan_exists"], false, "{listed}");
    let unlinked = structured(&server.call(
        "change_set_plan_unlink",
        json!({"playlist": "Apricot"}),
    ))
    .clone();
    assert_eq!(unlinked["unlinked"], true, "{unlinked}");
    assert!(unlinked["unwind"].is_null());
    let listed = structured(&server.call("read_set_plans", json!({}))).clone();
    assert!(listed["linked_playlists"].as_array().unwrap().is_empty());

    // The DJ is never the source of an agent's plan.
    let refused = refused(&server.call(
        "change_set_plan_build",
        json!({"recipe": recipe, "ids": ["10000", "10001", "10002"], "source": "dj"}),
    ));
    assert_eq!(refused["code"], "invalid_source", "{refused}");
}

#[test]
fn a_lookup_is_described_checked_as_a_read_and_recorded_only_by_the_change_tool() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let described =
        structured(&server.call("read_lookup_description", json!({"id": "10004"}))).clone();
    assert_eq!(described["track"], "10004", "{described}");
    let candidate = json!({
        // The fixture's tracks may credit no artist; a candidate always does.
        "artist": match described["artist"].as_str() {
            Some("") | None => "Someone Else",
            Some(artist) => artist,
        },
        "title": described["title"],
        "duration": described["duration_seconds"],
    });
    let asked = json!({
        "id": "10004", "candidate": candidate,
        "address": "https://shop.example.test/1", "date": "2026-11-10",
    });

    let dry = structured(&server.call("read_lookup_check", asked.clone())).clone();
    assert_eq!(dry["dry_run"], true, "{dry}");
    assert_eq!(dry["decision"], Value::Null, "{dry}");
    let none = structured(&server.call(
        "read_decisions",
        json!({"topic": "lookup_match", "state": "all"}),
    ))
    .clone();
    assert_eq!(none["total"], 0, "a read records nothing: {none}");

    // The check's attribution is the service's: no source can be given.
    let mut spoofed = asked.clone();
    spoofed["source"] = json!("agent:someone-else");
    let error = refused(&server.call("change_lookup_check", spoofed));
    assert_eq!(error["code"], "bad_request", "{error}");

    let checked = structured(&server.call("change_lookup_check", asked)).clone();
    assert_eq!(checked["verdict"], dry["verdict"], "{checked}");
    assert_eq!(
        checked["decision"]["answers"][0]["decider"],
        json!({"kind": "tool", "name": "lookup-check"}),
        "{checked}"
    );
    let recorded = structured(&server.call(
        "read_decisions",
        json!({"topic": "lookup_match", "state": "all"}),
    ))
    .clone();
    assert_eq!(recorded["total"], 1, "{recorded}");
}

#[test]
fn the_set_planning_guide_is_read_without_a_service() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let tool = server.request("tools/list", json!({}))["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "read_set_planning_guide")
        .cloned()
        .expect("a read_set_planning_guide tool");
    assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool}");

    let guide = structured(&server.call("read_set_planning_guide", json!({}))).clone();

    let document = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/agents/set-planning.md"),
    )
    .unwrap();
    // The table of contents by default: the whole guide overflowed a client.
    assert!(guide.get("markdown").is_none(), "{guide}");
    assert_eq!(
        guide["contents"][0], "keys: 1. Keys",
        "{}",
        guide["contents"]
    );
    assert!(guide.to_string().len() < 20_000);
    let keys =
        structured(&server.call("read_set_planning_guide", json!({"section": "keys"}))).clone();
    assert!(
        keys["markdown"].as_str().unwrap().starts_with("## 1. Keys"),
        "{keys}"
    );
    assert!(document.contains(keys["markdown"].as_str().unwrap()));
    let whole = structured(&server.call("read_set_planning_guide", json!({"full": true}))).clone();
    assert_eq!(whole["markdown"], document);
    // Nothing was started for it: no service, no runtime folder.
    assert!(Client::connect(&server.socket).is_err());
    assert!(!sandbox.path("run").exists());
}

#[test]
fn compact_pages_fields_and_full_are_explicit() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    for tool in ["read_tracks", "read_tracks_query", "read_intake"] {
        let first = structured(&server.call(tool, json!({}))).clone();
        assert_eq!(first["limit"], 20);
        assert_eq!(first["tracks"].as_array().unwrap().len(), 20);
        assert_eq!(first["next_offset"], 20);
        let row = &first["tracks"][0];
        assert!(row.get("duration_seconds").is_some());
        assert!(row.get("energy").is_some());
        assert!(row.get("location").is_none());
        assert!(row.get("playlists").is_none());
        let second =
            structured(&server.call(tool, json!({"offset":20,"fields":["genre"]}))).clone();
        assert_ne!(row["id"], second["tracks"][0]["id"]);
        assert_eq!(first["total"], second["total"]);
        assert!(second["tracks"][0].get("genre").is_some());
        let full = structured(&server.call(tool, json!({"full":true,"limit":1}))).clone();
        assert!(full["tracks"][0].get("location").is_some());
        assert_eq!(
            refused(&server.call(tool, json!({"fields":["typo"]})))["code"],
            "bad_request"
        );
    }
}

#[test]
fn protection_off_is_explicit_and_receipts_explain_switches() {
    let sandbox = Sandbox::new();
    sandbox.protect(true);
    let mut server = sandbox.server();
    server.start();
    assert_eq!(
        structured(&server.call("read_protection", json!({})))["protect_library"],
        true
    );
    // Review 1.2: the tool is marked as one a person confirms, and it is
    // refused unless the call says the DJ asked for exactly this.
    let listed = server.request("tools/list", json!({}));
    let tool = |name: &str| {
        listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("{name}"))
            .clone()
    };
    let off_tool = tool("change_protection_off");
    assert_eq!(
        off_tool["annotations"]["destructiveHint"], true,
        "{off_tool}"
    );
    assert_eq!(off_tool["annotations"]["readOnlyHint"], false);
    assert_eq!(off_tool["inputSchema"]["required"], json!(["dj_asked"]));
    assert_eq!(
        tool("change_rebuild_from_stick")["annotations"]["destructiveHint"],
        true
    );
    assert_eq!(
        tool("change_track_rating")["annotations"]["destructiveHint"],
        false
    );
    for unasked in [json!({}), json!({"dj_asked": false})] {
        let refusal = refused(&server.call("change_protection_off", unasked.clone()));
        assert_eq!(refusal["code"], "bad_request", "{unasked}: {refusal}");
        assert_eq!(
            structured(&server.call("read_protection", json!({})))["protect_library"],
            true,
            "{unasked}: still on"
        );
    }
    assert!(sandbox
        .client()
        .call::<Value>("runs.list", json!({}))
        .unwrap()["runs"]
        .as_array()
        .unwrap()
        .is_empty());
    let off = structured(&server.call("change_protection_off", json!({"dj_asked": true}))).clone();
    assert_eq!(off["protect_library"], false);
    // The turn is in the Ledger as this agent's, saying the DJ asked; it
    // is a setting, so no unwind command is offered for it.
    let run = off["run_id"]
        .as_i64()
        .unwrap_or_else(|| panic!("the turn's Run: {off}"));
    assert!(off["unwind"].is_null(), "{off}");
    assert!(off["unwind_note"].as_str().unwrap().contains("setting"));
    let shown: Value = sandbox
        .client()
        .call("runs.show", json!({"id": run, "limit": 10}))
        .unwrap();
    assert_eq!(
        shown["run"]["source"],
        json!({"kind": "agent", "name": "test-agent"}),
        "{shown}"
    );
    let entry = &shown["entries"][0];
    assert_eq!(entry["kind"], "library_protection", "{shown}");
    assert_eq!(
        entry["payload"],
        json!({"before": true, "after": false, "dj_asked": true}),
        "{shown}"
    );
    let changed =
        structured(&server.call("change_track_rating", json!({"id":"10001","rating":3}))).clone();
    assert_eq!(
        changed["unwind"],
        format!(r#"change_run_unwind {{"id":{}}}"#, changed["run_id"])
    );
    structured(&server.call("change_protection_on", json!({})));
    assert_eq!(
        refused(&server.call("change_track_rating", json!({"id":"10001","rating":4})))["code"],
        "library_protected"
    );
}

#[test]
fn bulk_selection_requires_all_and_checks_ceiling_before_any_write() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let tool = "change_mytag_assign";
    let whole = json!({"id": fixture::MY_TAG_PEAK, "selection": {"search":""}});
    assert_eq!(
        refused(&server.call(tool, whole.clone()))["code"],
        "whole_library_refused"
    );
    let mut allowed = whole;
    allowed["all"] = json!(true);
    allowed["max"] = json!(1);
    assert_eq!(
        refused(&server.call(tool, allowed.clone()))["code"],
        "max_exceeded"
    );
    allowed["max"] = json!(10000);
    allowed["dry_run"] = json!(true);
    let preview = structured(&server.call(tool, allowed)).clone();
    assert!(preview["affected_count"].as_u64().unwrap() > 1);
    assert_eq!(
        structured(&server.call("read_track_mytags", json!({"id":"10003"})))["my_tags"],
        json!([])
    );
    let chosen = json!({"id":fixture::MY_TAG_PEAK,"tracks":["10003","10004","10003"],"max":1});
    assert_eq!(refused(&server.call(tool, chosen))["code"], "max_exceeded");
    let applied = structured(&server.call(
        tool,
        json!({"id":fixture::MY_TAG_PEAK,"tracks":["10003","10004"],"max":2}),
    ))
    .clone();
    assert_eq!(applied["affected_count"], 2);
    assert!(applied["run_id"].is_number());
    assert!(applied["unwind"]
        .as_str()
        .unwrap()
        .starts_with("change_run_unwind "));
    assert_eq!(
        refused(&server.call("change_lyrics_import_embedded", json!({"tracks":[]})))["code"],
        "whole_library_refused"
    );
}

#[test]
fn playlist_compact_pages_preserve_entry_identity_and_position() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let made = structured(&server.call(
        "change_playlist_create",
        json!({"name":"Page test", "tracks":["10003","10004","10005"]}),
    ))
    .clone();
    let playlist = made["playlist"].clone();
    let first =
        structured(&server.call("read_playlist_tracks", json!({"id":playlist,"limit":1}))).clone();
    let second = structured(&server.call(
        "read_playlist_tracks",
        json!({"id":playlist,"limit":1,"offset":first["next_offset"]}),
    ))
    .clone();
    assert_eq!(first["total"], 3);
    assert_eq!(second["tracks"][0]["position"], 2);
    assert_eq!(second["tracks"][0]["id"], "10004");
    assert!(second["tracks"][0]["entry_id"].is_string());
    assert_eq!(
        refused(&server.call("change_playlist_copy", json!({"playlist":playlist,"max":2})))["code"],
        "max_exceeded"
    );
    assert_eq!(
        structured(&server.call(
            "change_playlist_copy",
            json!({"playlist":playlist,"max":3,"dry_run":true})
        ))["affected_count"],
        3
    );
}

#[test]
fn a_bulk_count_cannot_be_used_after_another_client_changes_the_library() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    structured(&server.call("read_status", json!({})));
    let mut client = sandbox.client();
    let snapshot: Value = client.call("mcp.snapshot", json!({})).unwrap();
    structured(&server.call("change_track_rating", json!({"id":"10001","rating":2})));
    let error = client.call::<Value>("mytags.assign",json!({"id":fixture::MY_TAG_PEAK,"tracks":["10003"],"_mcp_guard":{"generation":snapshot["generation"],"max":1}})).unwrap_err();
    assert_eq!(error.code, "selection_changed");
    assert_eq!(
        structured(&server.call("read_track_mytags", json!({"id":"10003"})))["my_tags"],
        json!([])
    );
    // The request-local guard must not leak into the next request on this connection.
    let status: Value = client.call("status", json!({})).unwrap();
    assert_eq!(status["running"], true);
}

#[test]
fn unwind_ceiling_is_explicitly_conservative_and_refuses_before_changing() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let changed =
        structured(&server.call("change_track_rating", json!({"id":"10003","rating":4}))).clone();
    let run = changed["run_id"].clone();
    assert_eq!(
        refused(&server.call("change_run_unwind", json!({"id":run,"max":0})))["code"],
        "max_exceeded"
    );
    assert_eq!(rating_of(&mut sandbox.client(), "10003"), 4);
    let preview =
        structured(&server.call("change_run_unwind", json!({"id":run,"dry_run":true}))).clone();
    assert_eq!(preview["count_is_upper_bound"], true);
    let applied = structured(&server.call(
        "change_run_unwind",
        json!({"id":run,"max":preview["affected_count"]}),
    ))
    .clone();
    assert_eq!(applied["reversed"], 1);
    assert_eq!(rating_of(&mut sandbox.client(), "10003"), 0);
}

#[test]
fn review_embedded_lyrics_reads_keep_the_service_report() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    for args in [json!({}), json!({"tracks":["10001"]})] {
        let report = structured(&server.call("read_lyrics_embedded", args.clone())).clone();
        let mut native = args;
        native["dry_run"] = json!(true);
        let expected: Value = sandbox
            .client()
            .call("lyrics.import_embedded", native)
            .unwrap();
        assert_eq!(report, expected);
        assert!(report["tracks"].is_array(), "{report}");
    }
}

fn empty_rebuild(sandbox: &Sandbox) -> Value {
    let stick = sandbox.path("fixture-stick");
    let music = sandbox.path("fixture-music");
    std::fs::create_dir_all(&stick).unwrap();
    std::fs::create_dir_all(&music).unwrap();
    rbl_export::export_full(&stick, &[], &[], &[], None, None, &mut |_| {}).unwrap();
    json!({"stick":stick, "music":music})
}

#[test]
fn review_rebuild_read_keeps_the_complete_dry_run_report() {
    let sandbox = Sandbox::new();
    let args = empty_rebuild(&sandbox);
    let mut server = sandbox.server();
    server.start();
    let report = structured(&server.call("read_rebuild_from_stick", args.clone())).clone();
    let mut native = args;
    native["dry_run"] = json!(true);
    let expected: Value = sandbox
        .client()
        .call("library.rebuild_from_stick", native)
        .unwrap();
    assert_eq!(report, expected);
    for key in [
        "matched",
        "unmatched",
        "playlists",
        "my_tags",
        "values",
        "settings",
    ] {
        assert!(report.get(key).is_some(), "{key}: {report}");
    }
}

#[test]
fn review_read_tools_refuse_a_caller_supplied_write_switch() {
    let sandbox = Sandbox::new();
    let mut rebuild = empty_rebuild(&sandbox);
    rebuild["dry_run"] = json!(false);
    let before = std::fs::read(&sandbox.location.master_db).unwrap();
    let mut server = sandbox.server();
    server.start();
    for (tool, args) in [
        ("read_rebuild_from_stick", rebuild),
        (
            "read_lyrics_embedded",
            json!({"tracks":["10001"], "dry_run":false}),
        ),
        (
            "read_import",
            json!({"paths":["/nowhere-at-all/one.wav"], "dry_run":false}),
        ),
        ("read_analyze", json!({"tracks":["10001"], "dry_run":false})),
        ("read_apply", json!({"tracks":[{"id":"10001"}], "dry_run":false})),
    ] {
        assert_eq!(refused(&server.call(tool, args))["code"], "bad_request");
    }
    assert_eq!(std::fs::read(&sandbox.location.master_db).unwrap(), before);
}

#[test]
fn review_answer_receipt_does_not_borrow_the_questions_run() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let run = structured(&server.call("change_run_start", json!({"description":"Question"})))["id"]
        .clone();
    let question = structured(&server.call(
        "change_decision_create",
        json!({
            "question_type":"yes_no", "question":"Use this track?", "run":run
        }),
    ))
    .clone();
    let answer = structured(&server.call(
        "change_decision_answer",
        json!({
            "id":question["id"], "choice":"yes", "probability":0.9
        }),
    ))
    .clone();
    assert_eq!(answer["decision"]["run"], run, "{answer}");
    assert!(answer["run"].is_null(), "{answer}");
    assert!(answer["run_id"].is_null(), "{answer}");
    assert!(answer["unwind"].is_null(), "{answer}");
}

#[test]
fn review_noop_receipt_does_not_borrow_a_supplied_run() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let run = structured(&server.call("change_run_start", json!({"description":"No lyrics"})))
        ["id"]
        .clone();
    let result = structured(&server.call(
        "change_lyrics_import_embedded",
        json!({"tracks":["10001"], "run":run}),
    ))
    .clone();
    assert_eq!(result["found"], 0);
    assert!(result["run"].is_null(), "{result}");
    assert!(result["run_id"].is_null(), "{result}");
    assert!(result["unwind"].is_null(), "{result}");
}

#[test]
fn review_playlist_create_refuses_an_empty_filter_but_allows_an_empty_playlist() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    assert_eq!(
        refused(&server.call(
            "change_playlist_create",
            json!({"name":"Typo", "selection":{"genre":"Technno"}})
        ))["code"],
        "empty_selection"
    );
    structured(&server.call(
        "change_playlist_create",
        json!({"name":"Intentionally empty"}),
    ));
}

#[test]
fn review_set_plan_refuses_an_empty_filter() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    assert_eq!(
        refused(&server.call(
            "change_set_plan_build",
            json!({"recipe":"version = 1\ntracks = 3\n", "selection":{"genre":"Technno"}})
        ))["code"],
        "empty_selection"
    );
}

#[test]
fn review_compact_read_schemas_match_the_page_limits() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let listed = server.request("tools/list", json!({}));
    for name in [
        "read_tracks",
        "read_tracks_query",
        "read_playlist_tracks",
        "read_mytag_tracks",
        "read_history_tracks",
        "read_intake",
        "read_problems",
    ] {
        let tool = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap();
        let limit = &tool["inputSchema"]["properties"]["limit"];
        assert_eq!(limit["minimum"], 1, "{name}: {limit}");
        assert_eq!(limit["maximum"], 200, "{name}: {limit}");
    }
}

#[test]
fn review_unwind_counts_only_distinct_tracks_it_will_reverse() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let run =
        structured(&server.call("change_run_start", json!({"description":"Small selection"})))
            ["id"]
            .clone();
    for (id, rating) in [("10001", 2), ("10001", 3), ("10002", 4)] {
        structured(&server.call(
            "change_track_rating",
            json!({"id":id,"rating":rating,"run":run}),
        ));
    }
    structured(&server.call(
        "change_record_facts",
        json!({"facts":[
        {"track":"10001","kind":"mood","value":["Dark"]},
        {"track":"10002","kind":"energy","value":4}
    ],"run":run,"confidence":0.9}),
    ));
    structured(&server.call("change_run_finish", json!({"id":run})));
    let preview = structured(&server.call(
        "change_run_unwind",
        json!({"id":run,"max":2,"dry_run":true}),
    ))
    .clone();
    assert_eq!(preview["affected_count"], 2);
    let applied = server.call("change_run_unwind", json!({"id":run,"max":2}));
    assert_eq!(structured(&applied)["affected_count"], 2);
    assert_eq!(structured(&applied)["affected_unit"], "tracks");
    assert_eq!(rating_of(&mut sandbox.client(), "10001"), 0);
    assert_eq!(rating_of(&mut sandbox.client(), "10002"), 0);
    assert_eq!(
        structured(&server.call(
            "change_run_unwind",
            json!({"id":run,"max":0,"dry_run":true})
        ))["affected_count"],
        0
    );
}

#[test]
fn review_rebuild_count_uses_its_matches() {
    let sandbox = Sandbox::new();
    let mut args = empty_rebuild(&sandbox);
    args["max"] = json!(0);
    args["dry_run"] = json!(true);
    let mut server = sandbox.server();
    server.start();
    assert_eq!(
        structured(&server.call("change_rebuild_from_stick", args))["affected_count"],
        0
    );
}

#[test]
fn review_remaining_compact_reads_return_pages() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    structured(&server.call(
        "change_mytag_assign",
        json!({"id":fixture::MY_TAG_PEAK,"tracks":["10001","10002"]}),
    ));
    for id in ["10001", "10002"] {
        structured(&server.call("change_prep_colour", json!({"id":id,"prep_colour":"Red"})));
    }
    for (tool, mut args) in [
        (
            "read_mytag_tracks",
            json!({"id":fixture::MY_TAG_PEAK,"limit":1}),
        ),
        (
            "read_history_tracks",
            json!({"id":fixture::history_id(0),"limit":1}),
        ),
        ("read_problems", json!({"limit":1,"label":"Red"})),
    ] {
        let page = structured(&server.call(tool, args.clone())).clone();
        assert_eq!(page["limit"], 1, "{page}");
        assert_eq!(page["tracks"].as_array().unwrap().len(), 1, "{page}");
        assert_eq!(page["next_offset"], 1, "{page}");
        args["offset"] = page["next_offset"].clone();
        let next = structured(&server.call(tool, args)).clone();
        assert_ne!(page["tracks"][0]["id"], next["tracks"][0]["id"]);
        assert_eq!(page["total"], next["total"]);
        for row in page["tracks"].as_array().unwrap() {
            assert!(row.get("duration_seconds").is_some(), "{row}");
            assert!(row.get("location").is_none(), "{row}");
        }
    }
}

/// Review 2.4: the Intake colour meanings changed over MCP are in the
/// Ledger as the agent's, with what they were, in the Run answered.
#[test]
fn review_intake_colours_are_recorded_as_the_agents() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let set =
        structured(&server.call("change_intake_colours", json!({"done": 4, "problem": 8}))).clone();
    let run = set["run_id"]
        .as_i64()
        .unwrap_or_else(|| panic!("the change's Run: {set}"));
    assert!(
        set["unwind"].is_null(),
        "a setting is set again, not unwound: {set}"
    );
    assert!(set["unwind_note"].as_str().unwrap().contains("setting"));
    let shown: Value = sandbox
        .client()
        .call("runs.show", json!({"id": run, "limit": 10}))
        .unwrap();
    assert_eq!(
        shown["run"]["source"],
        json!({"kind": "agent", "name": "test-agent"}),
        "{shown}"
    );
    assert_eq!(shown["entries"][0]["kind"], "intake_settings", "{shown}");
    assert_eq!(
        shown["entries"][0]["payload"],
        json!({"before": {"done": 0, "problem": 0}, "after": {"done": 4, "problem": 8}}),
        "{shown}"
    );
    // In a Run the agent opened, it is that Run's.
    let open = structured(&server.call("change_run_start", json!({"description": "Prep"})))["id"]
        .as_i64()
        .unwrap();
    let joined = structured(&server.call(
        "change_intake_colours",
        json!({"done": 3, "problem": 6, "run": open}),
    ))
    .clone();
    assert_eq!(joined["run_id"], open, "{joined}");
}

/// A Stick holding one empty playlist, and an empty music folder: a rebuild
/// from it makes that playlist in the Library.
fn one_playlist_rebuild(sandbox: &Sandbox) -> Value {
    let stick = sandbox.path("fixture-stick");
    let music = sandbox.path("fixture-music");
    std::fs::create_dir_all(&stick).unwrap();
    std::fs::create_dir_all(&music).unwrap();
    let playlists = vec![rbl_export::SourcePlaylist {
        id: 11,
        name: "From the Stick".into(),
        ..Default::default()
    }];
    rbl_export::export_full(&stick, &[], &playlists, &[], None, None, &mut |_| {}).unwrap();
    json!({"stick":stick, "music":music})
}

fn playlist_names(sandbox: &Sandbox) -> String {
    sandbox
        .client()
        .call::<Value>("playlists.tree", json!({}))
        .unwrap()
        .to_string()
}

/// Review 3.4: a rebuild over MCP answers the Run its changes are really
/// in, and a way back that works: the backup taken before it, never a
/// `runs unwind` that cannot reverse an import.
#[test]
fn review_rebuild_receipt_names_its_real_run_and_the_backup_that_puts_it_back() {
    let sandbox = Sandbox::new();
    let args = one_playlist_rebuild(&sandbox);
    let mut server = sandbox.server();
    server.start();
    // A preview writes nothing (it was overridden into a rebuild).
    let mut preview = args.clone();
    preview["dry_run"] = json!(true);
    let previewed = structured(&server.call("change_rebuild_from_stick", preview)).clone();
    assert_eq!(previewed["dry_run"], true, "{previewed}");
    assert!(!playlist_names(&sandbox).contains("From the Stick"));
    assert!(sandbox
        .client()
        .call::<Value>("runs.list", json!({}))
        .unwrap()["runs"]
        .as_array()
        .unwrap()
        .is_empty());
    let rebuilt = structured(&server.call("change_rebuild_from_stick", args)).clone();
    assert!(playlist_names(&sandbox).contains("From the Stick"));
    let runs: Value = sandbox.client().call("runs.list", json!({})).unwrap();
    let runs = runs["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1, "one import Run: {runs:#?}");
    assert_eq!(rebuilt["run_id"], runs[0]["id"], "{rebuilt}");
    assert_eq!(
        runs[0]["source"],
        json!({"kind": "agent", "name": "test-agent"})
    );
    let shown: Value = sandbox
        .client()
        .call("runs.show", json!({"id": rebuilt["run_id"], "limit": 50}))
        .unwrap();
    assert!(
        shown["entries"].to_string().contains("rebuild_from_stick"),
        "the rebuild's own entries: {shown}"
    );
    // `runs unwind` reverses none of it, so it is not what is offered.
    let plan =
        structured(&server.call("read_run_unwind", json!({"id": rebuilt["run_id"]}))).clone();
    assert!(
        !plan.to_string().contains("will_reverse"),
        "an import is not reversible: {plan}"
    );
    let backup = rebuilt["backup"].as_str().unwrap();
    assert!(std::path::Path::new(backup).is_file(), "{backup}");
    assert_eq!(
        rebuilt["unwind"],
        format!("wreckordbox backup restore '{backup}' --yes"),
        "{rebuilt}"
    );
    let note = rebuilt["unwind_note"].as_str().unwrap();
    assert!(
        note.contains("cannot reverse") && note.contains("the DJ's decision"),
        "{note}"
    );
}

/// Review 3.4: a rebuild is never joined to another Run, where its answer
/// would name one Run and its changes be in another: refused, with nothing
/// written, over MCP and by the service itself.
#[test]
fn review_rebuild_does_not_join_a_run() {
    let sandbox = Sandbox::new();
    let mut args = one_playlist_rebuild(&sandbox);
    let mut server = sandbox.server();
    server.start();
    let open = structured(&server.call("change_run_start", json!({"description": "Prep"})))["id"]
        .as_i64()
        .unwrap();
    let mut direct = sandbox.client();
    let named: wreckordbox_service::ledger::RunArg =
        serde_json::from_value(json!({"id": open})).unwrap();
    direct.in_run(Some(named));
    let answer = direct.call::<Value>("library.rebuild_from_stick", args.clone());
    assert_eq!(answer.unwrap_err().code, "bad_request");
    args["run"] = json!(open);
    let refusal = refused(&server.call("change_rebuild_from_stick", args));
    assert_eq!(refusal["code"], "bad_request", "{refusal}");
    assert!(!playlist_names(&sandbox).contains("From the Stick"));
    let shown: Value = sandbox
        .client()
        .call("runs.show", json!({"id": open, "limit": 50}))
        .unwrap();
    assert_eq!(shown["entries"], json!([]), "{shown}");
}

/// A silent WAV carrying an ID3 front cover.
fn audio_with_cover(path: &std::path::Path) {
    use lofty::{
        config::WriteOptions,
        picture::{MimeType, Picture, PictureType},
        prelude::TagExt,
        tag::{Tag, TagType},
    };
    let rate: u32 = 8_000;
    let data_len = rate * 2;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.resize(44 + data_len as usize, 0);
    std::fs::write(path, out).unwrap();
    let mut tag = Tag::new(TagType::Id3v2);
    tag.push_picture(Picture::new_unchecked(
        PictureType::CoverFront,
        Some(MimeType::Jpeg),
        None,
        include_bytes!("../../rbl-db/examples/e2e_fixture_artwork.jpg").to_vec(),
    ));
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

fn image_path(sandbox: &Sandbox, id: &str) -> String {
    let db = rbl_db::Library::open(sandbox.location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    db.connection()
        .query_row(
            "SELECT COALESCE(ImagePath, '') FROM djmdContent WHERE ID = ?1",
            [id],
            |r| r.get::<_, String>(0),
        )
        .unwrap()
}

/// Review 3.4, 2.1, 1.1: filling artwork is a tool behind the same ceiling
/// and whole-Library refusal as the other bulk writes, refused under
/// Library Protection even with nothing to fill, and its receipt's Run
/// unwinds it.
#[test]
fn review_artwork_fill_is_a_guarded_tool_whose_run_unwinds() {
    let sandbox = Sandbox::new();
    let file = sandbox.path("covered.wav");
    audio_with_cover(&file);
    let covered = {
        let mut writer =
            rbl_db::write::Writer::open(sandbox.location.clone(), sandbox.path("backups")).unwrap();
        writer.disable_automatic_backups();
        let id = writer.import_file(&file).unwrap();
        // As a track imported before its file was given a cover.
        writer
            .library()
            .connection()
            .execute("UPDATE djmdContent SET ImagePath = '' WHERE ID = ?1", [&id])
            .unwrap();
        id
    };
    assert_eq!(image_path(&sandbox, &covered), "");
    let mut server = sandbox.server();
    server.start();

    let read = structured(&server.call("read_artwork_fill", json!({"tracks": [covered]}))).clone();
    assert_eq!(read["dry_run"], true, "{read}");
    assert_eq!(read["tracks"][0]["outcome"], "would_fill", "{read}");
    assert_eq!(image_path(&sandbox, &covered), "");

    // The whole Library needs `all`; a ceiling refuses before any write.
    assert_eq!(
        refused(&server.call("change_artwork_fill", json!({})))["code"],
        "whole_library_refused"
    );
    assert_eq!(
        refused(&server.call(
            "change_artwork_fill",
            json!({"tracks": [covered, "10001"], "max": 1})
        ))["code"],
        "max_exceeded"
    );
    let preview = structured(&server.call(
        "change_artwork_fill",
        json!({"tracks": [covered], "dry_run": true}),
    ))
    .clone();
    assert_eq!(preview["affected_count"], 1, "{preview}");
    assert_eq!(image_path(&sandbox, &covered), "");

    // Library Protection refuses the write, also when nothing would be filled.
    structured(&server.call("change_protection_on", json!({})));
    for tracks in [json!([covered]), json!(["10001"])] {
        assert_eq!(
            refused(&server.call("change_artwork_fill", json!({"tracks": tracks})))["code"],
            "library_protected",
            "{tracks}"
        );
    }
    assert_eq!(image_path(&sandbox, &covered), "");
    structured(&server.call("change_protection_off", json!({"dj_asked": true})));

    let filled =
        structured(&server.call("change_artwork_fill", json!({"tracks": [covered]}))).clone();
    assert_eq!(filled["filled"], 1, "{filled}");
    assert!(image_path(&sandbox, &covered).starts_with("/PIONEER/Artwork/"));
    let run = filled["run_id"]
        .as_i64()
        .unwrap_or_else(|| panic!("the fill's Run: {filled}"));
    assert_eq!(
        filled["unwind"],
        format!(r#"change_run_unwind {{"id":{run}}}"#)
    );
    structured(&server.call("change_run_unwind", json!({"id": run})));
    assert_eq!(image_path(&sandbox, &covered), "", "unwound");
}

#[test]
fn read_tracks_file_tags_is_compact_by_default_and_supports_raw() {
    let sandbox = Sandbox::new();
    let wav = sandbox.path("mcp-tags.wav");
    audio_with_cover(&wav);
    let id = {
        let mut writer =
            rbl_db::write::Writer::open(sandbox.location.clone(), sandbox.path("backups")).unwrap();
        writer.disable_automatic_backups();
        writer.import_file(&wav).unwrap()
    };

    let mut server = sandbox.server();
    server.start();

    let compact = structured(&server.call("read_tracks_file_tags", json!({"ids": [id]}))).clone();
    assert_eq!(compact["tracks"][0]["format"], "wav", "{compact}");
    assert!(compact["tracks"][0]["raw"].is_null(), "{compact}");
    assert_eq!(compact["tracks"][0]["summary"]["artwork"]["present"], true);

    let full = structured(&server.call("read_tracks_file_tags", json!({"ids": [id], "raw": true})))
        .clone();
    assert!(full["tracks"][0]["raw"].is_array(), "{full}");
    assert!(!full["tracks"][0]["raw"].as_array().unwrap().is_empty());
}

/// The Name style check is a read; proposing its fixes records Facts as
/// the agent's, under Library Protection too, once.
#[test]
fn names_are_checked_as_a_read_and_the_fixes_proposed_as_the_agents_facts() {
    let sandbox = Sandbox::new();
    {
        use rbl_db::write::TrackField;
        let mut writer =
            rbl_db::write::Writer::open(sandbox.location.clone(), sandbox.path("backups")).unwrap();
        writer.disable_automatic_backups();
        for (id, artist) in [("10001", "ARIA VEX"), ("10002", "ARIA VEX"), ("10003", "Aria Vex")] {
            writer.set_field(id, TrackField::Artist, artist).unwrap();
        }
        writer
            .set_field("10004", TrackField::Title, "Glass Hours (extended mix)")
            .unwrap();
    }
    sandbox.protect(true);
    let mut server = sandbox.server();
    server.start();

    let checked = structured(&server.call("read_names_check", json!({"ids": ["10003", "10004"]})))
        .clone();
    assert_eq!(checked["scope"], "tracks", "{checked}");
    assert_eq!(checked["counts"]["two_spellings"], 1, "{checked}");
    assert_eq!(checked["counts"]["mix_name_case"], 1, "{checked}");
    assert_eq!(checked["proposals_total"], 2, "{checked}");

    let dry = structured(&server.call(
        "change_names_propose",
        json!({"ids": ["10003", "10004"], "dry_run": true}),
    ))
    .clone();
    assert_eq!(dry["proposed"].as_array().unwrap().len(), 2, "{dry}");
    assert!(dry["run"].is_null(), "{dry}");

    let proposed = structured(&server.call(
        "change_names_propose",
        json!({"ids": ["10003", "10004"]}),
    ))
    .clone();
    assert_eq!(proposed["proposed"].as_array().unwrap().len(), 2, "{proposed}");
    assert_eq!(
        proposed["run"]["source"],
        json!({"kind": "agent", "name": "test-agent"}),
        "{proposed}"
    );
    let waiting = structured(&server.call("read_review_waiting", json!({}))).clone();
    assert_eq!(waiting["count"], 2, "{waiting}");
    let shown = structured(&server.call("read_track", json!({"id": "10003"}))).clone();
    assert_eq!(shown["artist"], "Aria Vex", "the Library is unchanged: {shown}");

    let again = structured(&server.call("change_names_propose", json!({}))).clone();
    assert_eq!(again["proposed"], json!([]), "{again}");
    assert!(again["run"].is_null(), "{again}");
}

// What an outside agent tripped over (n-agent-fit).

#[test]
fn the_instructions_say_first_which_library_and_build_and_start_nothing() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();

    let answer = server.start();

    let instructions = answer["result"]["instructions"].as_str().unwrap();
    let lines: Vec<&str> = instructions.lines().collect();
    assert!(
        lines[0].starts_with("Library: Your Library at ")
            && lines[0].contains(sandbox.location.master_db.to_str().unwrap()),
        "{instructions}"
    );
    assert!(
        lines[1].starts_with(concat!("Build: ", env!("CARGO_PKG_VERSION"), ", built 2")),
        "{instructions}"
    );
    assert!(
        instructions.contains("no service is running for this Library"),
        "{instructions}"
    );
    assert!(instructions.contains("Guide: version "), "{instructions}");
    assert!(
        instructions.contains("Call read_status first"),
        "{instructions}"
    );
    assert!(
        instructions.contains("Never claim to be the DJ"),
        "{instructions}"
    );
    // Saying where it is started nothing.
    assert!(Client::connect(&server.socket).is_err());
    assert!(!sandbox.path("run").exists());
}

#[test]
fn the_instructions_of_a_server_on_a_running_service_say_what_the_service_says() {
    let sandbox = Sandbox::new();
    sandbox.protect(true);
    std::fs::write(
        sandbox
            .location
            .master_db
            .with_file_name("wreckordbox-copy.json"),
        r#"{"copied_from":"/elsewhere/master.db","copied_at":1}"#,
    )
    .unwrap();
    let mut first = sandbox.server();
    first.start();
    let status = structured(&first.call("read_status", json!({}))).clone();

    let mut second = sandbox.server();
    let instructions = second.start()["result"]["instructions"]
        .as_str()
        .unwrap()
        .to_owned();

    assert!(
        instructions.starts_with("Library: Copy of your Library at "),
        "{instructions}"
    );
    assert!(
        instructions.contains("This is a practice copy"),
        "{instructions}"
    );
    assert!(
        instructions.contains("Library Protection: on"),
        "{instructions}"
    );
    assert!(
        instructions.contains("Window: no window is open on this Library"),
        "{instructions}"
    );
    // `read_status` says the same, first.
    let summary = status["summary"].as_str().unwrap();
    assert!(summary.contains("read_guide") && !summary.contains("wreckordbox guide"));
    assert!(
        instructions.starts_with(summary),
        "{summary}\n---\n{instructions}"
    );
    assert_eq!(status["library"]["name"], "Copy of your Library");
    assert_eq!(status["library"]["practice_copy"], true);
    assert_eq!(status["library"]["tracks"], 40);
    assert_eq!(status["library_protection"], true);
    assert_eq!(status["hosted_by_window"], false);
    assert_eq!(status["build"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(status["guide_version"].as_u64().unwrap() >= 2);
    assert!(status["warnings"].is_array());
}

#[test]
fn the_agent_guide_is_read_in_pieces_without_a_service() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();

    let contents = structured(&server.call("read_guide", json!({}))).clone();
    assert!(
        contents.to_string().len() < 20_000,
        "{}",
        contents.to_string().len()
    );
    let version = contents["version"].as_u64().unwrap();
    assert!(
        contents["contents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l == "  tracks-rate"),
        "{contents}"
    );
    assert_eq!(contents["what_changed"][0]["version"], version);

    let section = structured(&server.call("read_guide", json!({"section": "tracks rate"}))).clone();
    assert_eq!(section["id"], "tracks-rate");
    assert!(section["markdown"]
        .as_str()
        .unwrap()
        .starts_with("### `wreckordbox tracks rate`"));

    let found = structured(&server.call(
        "read_guide",
        json!({"search": "library protection refused", "limit": 2}),
    ))
    .clone();
    assert_eq!(found["matches"].as_array().unwrap().len(), 2);
    assert!(found["next_offset"].as_u64().is_some(), "{found}");

    let since = structured(&server.call("read_guide", json!({"since": version - 1}))).clone();
    assert_eq!(since["changes"].as_array().unwrap().len(), 1);
    assert!(!since["sections"].as_array().unwrap().is_empty());

    let missing = refused(&server.call("read_guide", json!({"section": "zzzqqq"})));
    assert_eq!(missing["code"], "bad_request");
    assert!(Client::connect(&server.socket).is_err());
}

#[test]
fn a_read_longer_than_one_answer_is_cut_and_says_how_to_go_on() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server_with(&[("WRECKORDBOX_MCP_ANSWER_CHARS", "200")]);
    server.start();

    let cut = structured(&server.call("read_playlists", json!({}))).clone();
    let whole = structured(&server.call("read_playlists", json!({"full": true}))).clone();

    assert!(whole.get("truncated").is_none(), "{whole}");
    assert!(
        whole.to_string().len() > 200,
        "the fixture's playlists fit: {whole}"
    );
    let said = &cut["truncated"];
    assert!(
        said["shown"].as_u64().unwrap() < said["total"].as_u64().unwrap(),
        "{cut}"
    );
    assert!(
        cut["playlists"].as_array().unwrap().len() < whole["playlists"].as_array().unwrap().len()
    );
    let next = said["next_skip"].as_u64().unwrap();
    let more = structured(&server.call("read_playlists", json!({"skip": next}))).clone();
    assert_eq!(more["truncated"]["skipped"], next);
    // Every read without pages of its own takes the two arguments.
    let listed = server.request("tools/list", json!({}));
    for tool in listed["result"]["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        if name.starts_with("read_") {
            assert!(
                tool["inputSchema"]["properties"].get("full").is_some(),
                "{name} has no way to ask for everything"
            );
        }
    }
}

#[test]
fn a_value_the_dj_rejected_is_warned_about_before_and_after_it_is_recorded_again() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let track = structured(&server.call("read_tracks", json!({"limit": 1})))["tracks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let propose = |stars: u64, dry_run: bool| json!({"facts": [{"track": track, "kind": "energy", "value": stars}], "confidence": 0.6, "dry_run": dry_run});
    let first = structured(&server.call("change_record_facts", propose(4, false))).clone();
    assert!(first.get("warnings").is_none(), "{first}");
    // The DJ rejects it (through another client: it is not a tool).
    let fact = first["facts"][0]["id"].as_i64().unwrap();
    let _: Value = sandbox
        .client()
        .call(
            "review.reject",
            json!({"facts": [fact], "source": {"kind": "dj"}}),
        )
        .unwrap();

    let preview = structured(&server.call("change_record_facts", propose(4, true))).clone();
    assert_eq!(preview["dry_run"], true);
    let message = preview["warnings"][0]["message"].as_str().unwrap();
    assert!(
        message.starts_with("previously rejected on 2")
            && message.contains("it would be recorded but not shown"),
        "{message}"
    );
    let other = structured(&server.call("change_record_facts", propose(3, true))).clone();
    assert_eq!(other["warnings"].as_array().unwrap().len(), 0, "{other}");

    let again = structured(&server.call("change_record_facts", propose(4, false))).clone();
    assert_eq!(
        again["warnings"][0]["fact"], again["facts"][0]["id"],
        "{again}"
    );
    assert!(again["warnings"][0]["message"]
        .as_str()
        .unwrap()
        .contains(": recorded but not shown; propose a different value or ask the DJ"));

    // Nothing of this agent's is stale; the tool answers a list.
    let stale = structured(&server.call(
        "read_facts_stale",
        json!({"from": {"kind": "agent", "name": "test-agent"}}),
    ))
    .clone();
    assert_eq!(stale["count"], 0, "{stale}");
    let waiting = structured(&server.call("read_review_waiting", json!({}))).clone();
    assert!(waiting.get("stale").is_none(), "{waiting}");
}

#[test]
fn an_agent_reads_a_tracks_cues_and_removes_the_ones_the_dj_named() {
    let sandbox = Sandbox::new();
    let track = fixture::track_id(0);
    {
        // The cues are in the Library before the service reads it.
        let mut writer =
            rbl_db::write::Writer::open(sandbox.location.clone(), sandbox.path("backups")).unwrap();
        writer.disable_automatic_backups();
        writer.add_cue(&track, 0, 1_000).unwrap();
        writer.add_cue(&track, 1, 9_000).unwrap();
    }
    let mut server = sandbox.server();
    server.start();

    let listed = structured(&server.call("read_cues", json!({"track": track}))).clone();
    let cues = listed["cues"].as_array().unwrap();
    assert_eq!(cues.len(), 2, "{listed}");
    assert_eq!(cues[1]["kind"], "hot");
    let memory = cues[0]["id"].as_str().unwrap().to_owned();

    // A cue that is not this track's: refused, and nothing is removed.
    let wrong = refused(&server.call(
        "change_cues_remove",
        json!({"track": track, "cues": [memory, "no-such-cue"]}),
    ));
    assert_eq!(wrong["code"], "cue_not_found", "{wrong}");

    let removed = structured(&server.call(
        "change_cues_remove",
        json!({"track": track, "cues": [memory]}),
    ))
    .clone();
    assert_eq!(removed["removed"].as_array().unwrap().len(), 1, "{removed}");
    let left = structured(&server.call("read_cues", json!({"track": track}))).clone();
    assert_eq!(left["cues"].as_array().unwrap().len(), 1, "{left}");
    assert_eq!(left["cues"][0]["kind"], "hot");

    // The way back the answer names works, and the cue is as it was.
    let run = removed["run_id"].clone();
    assert_eq!(
        removed["unwind"],
        format!(r#"change_run_unwind {{"id":{run}}}"#)
    );
    let back = structured(&server.call("change_run_unwind", json!({"id": run}))).clone();
    assert_eq!(back["reversed"], 1, "{back}");
    let again = structured(&server.call("read_cues", json!({"track": track}))).clone();
    assert_eq!(again["cues"], listed["cues"]);
}

/// A change `runs unwind` cannot reverse says so before (the tool's
/// description, a dry run) and after (no `unwind` command, a note with what
/// a hand needs), and never names a command that would refuse.
#[test]
fn a_change_an_agent_cannot_undo_says_so_and_offers_no_unwind_command() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let tools = server.request("tools/list", json!({}));
    let described = |name: &str| -> String {
        tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("no tool {name}"))["description"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let made = structured(&server.call(
        "change_playlist_create",
        json!({"name": "Paper boats", "tracks": [fixture::track_id(1), fixture::track_id(2)]}),
    ))
    .clone();
    let playlist = made["playlist"].clone();
    // Making a playlist with its tracks can be unwound: the hint stays.
    assert_eq!(
        made["unwind"],
        format!(r#"change_run_unwind {{"id":{}}}"#, made["run_id"]),
        "{made}"
    );
    let folder =
        structured(&server.call("change_playlist_create_folder", json!({"name": "Harbour"})))
            .clone();
    let changes = [
        ("change_playlist_create_folder", folder.clone()),
        (
            "change_playlist_move",
            structured(&server.call(
                "change_playlist_move",
                json!({"playlist": playlist, "parent": folder["playlist"]}),
            ))
            .clone(),
        ),
        (
            "change_playlist_rename",
            structured(&server.call(
                "change_playlist_rename",
                json!({"playlist": playlist, "name": "Paper ships"}),
            ))
            .clone(),
        ),
        (
            "change_playlist_copy",
            structured(&server.call(
                "change_playlist_copy",
                json!({"playlist": playlist, "name": "Paper kites"}),
            ))
            .clone(),
        ),
        (
            "change_playlist_remove_tracks",
            structured(&server.call(
                "change_playlist_remove_tracks",
                json!({"playlist": playlist, "tracks": [fixture::track_id(1)]}),
            ))
            .clone(),
        ),
    ];
    for (tool, answer) in changes {
        assert!(answer["unwind"].is_null(), "{tool}: {answer}");
        let note = answer["unwind_note"].as_str().unwrap_or_default();
        assert!(
            note.starts_with("This cannot be undone by an agent") && note.contains("By hand"),
            "{tool}: {answer}"
        );
        assert!(
            described(tool).contains("This cannot be undone by an agent"),
            "{tool}"
        );
        // And the Run really cannot be reversed.
        let plan =
            structured(&server.call("read_run_unwind", json!({"id": answer["run_id"]}))).clone();
        assert_eq!(plan["reversed"], 0, "{tool}: {plan}");
    }
}

/// Stands where the service's socket is, as a window that is going away:
/// takes `connections` connections, reads each one's request and closes it
/// without answering, then is gone. Answers the commands it was sent.
fn a_service_that_goes_away(
    sandbox: &Sandbox,
    connections: usize,
) -> std::thread::JoinHandle<Vec<String>> {
    let socket = sandbox.config().socket_path(&sandbox.location);
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let mut taken = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while taken.len() < connections && std::time::Instant::now() < deadline {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    let mut line = String::new();
                    let _ = BufReader::new(&stream).read_line(&mut line);
                    let asked: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                    taken.push(asked["command"].as_str().unwrap_or("").to_owned());
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        drop(listener);
        let _ = std::fs::remove_file(&socket);
        taken
    })
}

#[test]
fn a_read_that_loses_the_service_is_asked_once_more_and_a_change_is_not() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server_with(&[("WRECKORDBOX_RETRY_WAIT_MS", "300")]);
    server.start();

    // The window goes away under a read: the read waits, asks again, and
    // is answered by the service that is there now.
    let going = a_service_that_goes_away(&sandbox, 1);
    let read = server.call("read_tracks", json!({"limit": 1}));
    assert_eq!(going.join().unwrap().len(), 1);
    assert_eq!(
        structured(&read)["tracks"].as_array().unwrap().len(),
        1,
        "{read}"
    );
    let track = structured(&read)["tracks"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let _: Value = sandbox.client().call("stop", json!({})).unwrap();
    let socket = sandbox.config().socket_path(&sandbox.location);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while socket.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }

    // A change is never sent twice: the service may have made it.
    let going = a_service_that_goes_away(&sandbox, 2);
    let change = refused(&server.call("change_track_rating", json!({"id": track, "rating": 4})));
    assert_eq!(change["code"], "service_failed", "{change}");
    assert!(
        change["message"]
            .as_str()
            .unwrap()
            .starts_with("lost the Library service"),
        "{change}"
    );
    drop(server);
    // (The second connection is this test's server stopping the service.)
    let sent = going.join().unwrap();
    assert_eq!(
        sent.iter()
            .filter(|command| *command == "tracks.rate")
            .count(),
        1,
        "{sent:?}"
    );
}

/// The audit of ticket n-agent-fit: on a Library of 5,000 tracks, with a
/// playlist of 1,000 and long histories, no read tool that can be called
/// with what a listing gives answers more than about one answer's worth
/// (20,000 characters and the note that says it was cut) unless asked.
#[test]
fn no_read_answers_more_than_one_answers_worth_on_a_large_library() {
    let sandbox = Sandbox::with_shape(Shape {
        tracks: 5_000,
        playlists: 3,
        tracks_per_playlist: 1_000,
        history_sessions: 30,
        ..Shape::default()
    });
    let mut server = sandbox.server();
    server.start();
    let listed = server.request("tools/list", json!({}));
    let playlists = structured(&server.call("read_playlists", json!({}))).to_string();
    let track = fixture::track_id(0);

    let mut sizes: Vec<(usize, String)> = Vec::new();
    for tool in listed["result"]["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        if !name.starts_with("read_") {
            continue;
        }
        let required: Vec<&str> = tool["inputSchema"]["required"]
            .as_array()
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        // What a listing gives: a track; anything else is left to the
        // tools' own tests.
        let arguments = match required.as_slice() {
            [] => json!({}),
            ["id"] if name.contains("track") || name == "read_stems" || name == "read_lyrics" => {
                json!({"id": track})
            }
            ["track"] => json!({"track": track}),
            _ => continue,
        };
        let answer = server.call(name, arguments);
        let text = answer["content"][0]["text"].as_str().unwrap_or("").len();
        sizes.push((text, name.to_owned()));
    }
    sizes.sort_unstable();
    sizes.reverse();
    assert!(playlists.len() > 100);
    assert!(sizes.len() >= 20, "{sizes:?}");
    let over: Vec<&(usize, String)> = sizes.iter().filter(|(chars, _)| *chars > 21_000).collect();
    assert!(
        over.is_empty(),
        "over one answer's worth: {over:?}\nall: {sizes:?}"
    );
}

/// Generated audio, known by construction (the Intensity crate's own).
#[path = "../../wreckordbox-intensity/tests/common/mod.rs"]
mod signals;

/// Adds a track with generated audio to the fixture Library, before any
/// service starts, and answers its identifier.
fn import_audio(sandbox: &Sandbox, name: &str, samples: &[f32]) -> String {
    let path = sandbox.path("audio").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    signals::write_wav(&path, signals::RATE, 1, samples, false);
    let mut writer =
        rbl_db::write::Writer::open(sandbox.location.clone(), sandbox.path("backups")).unwrap();
    writer.disable_automatic_backups();
    writer.import_file(&path).unwrap()
}

#[test]
fn intensity_is_measured_a_batch_at_a_time_and_found_through_the_track_query() {
    let sandbox = Sandbox::new();
    let hard = import_audio(&sandbox, "Glass Tide.wav", &signals::loud_busy(4.0));
    let soft = import_audio(&sandbox, "Low Lantern.wav", &signals::quiet_sparse(4.0));
    let between = import_audio(
        &sandbox,
        "Salt Road.wav",
        &signals::loud_busy_at(4.0, 110.0, 0.4),
    );
    // A fixture track has no audio file: it cannot be measured.
    let missing = fixture::track_id(3);
    {
        let mut writer =
            rbl_db::write::Writer::open(sandbox.location.clone(), sandbox.path("backups")).unwrap();
        writer.disable_automatic_backups();
        let playlist = writer.create_playlist("Dune Session", "root").unwrap();
        writer
            .add_tracks(
                &playlist,
                &[missing.clone(), hard.clone(), soft.clone(), between.clone()],
            )
            .unwrap();
        writer.add_cue(&hard, 0, 1_000).unwrap();
        writer.add_cue(&hard, 0, 2_000).unwrap();
        writer.add_cue(&hard, 1, 3_000).unwrap();
        writer.add_cue(&soft, 0, 1_000).unwrap();
    }
    let mut server = sandbox.server();
    server.start();

    // The first batch: two tracks tried, one cannot be measured.
    let result = server.call(
        "change_intensity_measure",
        json!({"playlist": "Dune Session", "max": 2}),
    );
    let first = structured(&result).clone();
    assert_eq!(first["total"], 4, "{first}");
    assert_eq!(first["already_measured"], 0, "{first}");
    assert_eq!(first["measured"], 1, "{first}");
    assert_eq!(first["failed"], 1, "{first}");
    assert_eq!(first["remaining"], 2, "{first}");
    assert_eq!(first["done"], false, "{first}");
    assert_eq!(first["next"], json!({"skip": 1}), "{first}");
    assert_eq!(first["tracks"][0]["status"], "failed", "{first}");
    assert!(first["tracks"][0]["error"].is_string(), "{first}");
    assert!(first["tracks"][1]["intensity"].is_number(), "{first}");
    // The Run is the agent's own; the Measurement is the tool's.
    let run = first["run"].as_i64().unwrap();
    let shown: Value = sandbox
        .client()
        .call("runs.show", json!({"id": run, "limit": 1}))
        .unwrap();
    assert_eq!(shown["run"]["source"]["kind"], "agent", "{shown}");

    // The next batch passes over the track that failed, and finishes.
    let result = server.call(
        "change_intensity_measure",
        json!({"playlist": "Dune Session", "max": 2, "skip": 1}),
    );
    let second = structured(&result).clone();
    assert_eq!(second["already_measured"], 1, "{second}");
    assert_eq!(second["measured"], 2, "{second}");
    assert_eq!(second["remaining"], 0, "{second}");
    assert_eq!(second["done"], true, "{second}");
    assert!(second.get("next").is_none(), "{second}");

    // Asked again, nothing is measured twice.
    let result = server.call(
        "change_intensity_measure",
        json!({"ids": [hard, soft, between]}),
    );
    let again = structured(&result).clone();
    assert_eq!(again["already_measured"], 3, "{again}");
    assert_eq!(again["measured"], 0, "{again}");
    assert_eq!(again["done"], true, "{again}");
    assert!(again["run"].is_null(), "{again}");

    // One track in a few numbers; the curve only when asked for.
    let result = server.call("read_intensity", json!({"id": hard}));
    let compact = structured(&result).clone();
    assert_eq!(compact["measured"], true, "{compact}");
    let hardest = compact["intensity"].as_f64().unwrap();
    assert!(compact["mean"].as_f64().unwrap() <= hardest, "{compact}");
    assert!(compact["low"].as_f64().unwrap() <= hardest, "{compact}");
    assert_eq!(compact["version"], compact["method_version"], "{compact}");
    assert!(compact["audio"].is_string(), "{compact}");
    assert!(compact.to_string().len() < 1_000, "{compact}");
    let result = server.call("read_intensity", json!({"id": hard, "curve": true}));
    let whole = structured(&result).clone();
    assert_eq!(
        whole["intensity"]["value"]["summary"]["intensity"], compact["intensity"],
        "{whole}"
    );
    assert!(
        whole["intensity"]["value"]["curve"]["intensity"].is_array(),
        "{whole}"
    );
    let result = server.call("read_intensity", json!({"id": missing, "wait_ms": 0}));
    let none = structured(&result).clone();
    assert_eq!(none["measured"], false, "{none}");
    assert!(none["intensity"].is_null(), "{none}");

    // The track query answers Intensity and the cue counts, and filters on them.
    let result = server.call(
        "read_tracks_query",
        json!({"playlist": "Dune Session", "fields": ["intensity", "memory_cues", "hot_cues"]}),
    );
    let page = structured(&result).clone();
    let row = |id: &str| {
        page["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|track| track["id"] == id)
            .unwrap_or_else(|| panic!("{id} in {page}"))
            .clone()
    };
    assert_eq!(row(&hard)["intensity"], compact["intensity"], "{page}");
    assert_eq!(row(&hard)["memory_cues"], 2, "{page}");
    assert_eq!(row(&hard)["hot_cues"], 1, "{page}");
    assert_eq!(row(&soft)["memory_cues"], 1, "{page}");
    assert!(row(&missing)["intensity"].is_null(), "{page}");
    assert!(row(&missing).get("intensity").is_some(), "{page}");
    assert!(
        row(&hard)["intensity"].as_f64() > row(&soft)["intensity"].as_f64(),
        "{page}"
    );
    let ids = |arguments: Value| -> Vec<String> {
        let mut server = sandbox.server();
        server.start();
        let result = server.call("read_tracks_query", arguments);
        structured(&result)["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|track| track["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids(json!({"memory_cues": "2.."})), vec![hard.clone()]);
    assert_eq!(
        ids(json!({"hot_cues": "1..", "limit": 200})),
        vec![hard.clone()]
    );
    assert_eq!(
        ids(json!({"playlist": "Dune Session", "intensity": "none"})),
        vec![missing.clone()]
    );
    let threshold = (row(&hard)["intensity"].as_f64().unwrap()
        + row(&soft)["intensity"].as_f64().unwrap())
        / 2.0;
    let above = ids(json!({"intensity": format!("{threshold:.3}..")}));
    assert!(above.contains(&hard) && !above.contains(&soft), "{above:?}");
    let below = ids(json!({"intensity": format!("..{threshold:.3}")}));
    assert!(below.contains(&soft) && !below.contains(&hard), "{below:?}");
}

#[test]
fn an_unknown_track_field_is_refused_with_the_valid_ones() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let error = refused(&server.call("read_tracks_query", json!({"fields": ["mytags"]})));
    assert_eq!(error["code"], "bad_request", "{error}");
    let message = error["message"].as_str().unwrap();
    for field in ["my_tags", "intensity", "memory_cues", "hot_cues", "genre"] {
        assert!(message.contains(field), "{message}");
    }
    // Intensity is the query's to answer: said, not silently left out.
    let error = refused(&server.call(
        "read_playlist_tracks",
        json!({"id": "1", "fields": ["intensity"]}),
    ));
    assert_eq!(error["code"], "bad_request", "{error}");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("read_tracks_query"),
        "{error}"
    );
}

/// The stand-in for the audio model: a graph with no weights
/// (`scripts/sound/make_test_model.py`), so nothing is fetched.
const TINY_SOUND_MODEL: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../wreckordbox-sound-model/tests/fixtures/tiny-sound-model.onnx"
);

#[test]
fn sound_profiles_are_measured_a_batch_at_a_time_and_similar_tracks_are_ranked() {
    let sandbox = Sandbox::new();
    let busy = import_audio(&sandbox, "Glass Tide.wav", &signals::loud_busy(12.0));
    let busier = import_audio(
        &sandbox,
        "Salt Road.wav",
        &signals::loud_busy_at(12.0, 110.0, 0.4),
    );
    let sparse = import_audio(&sandbox, "Low Lantern.wav", &signals::quiet_sparse(12.0));
    // A fixture track has no audio file: it cannot be measured.
    let missing = fixture::track_id(3);
    {
        let mut writer =
            rbl_db::write::Writer::open(sandbox.location.clone(), sandbox.path("backups")).unwrap();
        writer.disable_automatic_backups();
        let playlist = writer.create_playlist("Dune Session", "root").unwrap();
        writer
            .add_tracks(
                &playlist,
                &[
                    missing.clone(),
                    busy.clone(),
                    busier.clone(),
                    sparse.clone(),
                ],
            )
            .unwrap();
    }

    // With no model on this machine and no address to fetch one from, the
    // measuring is refused and says what the DJ has to settle.
    {
        let mut server = sandbox.server();
        server.start();
        let result = server.call("change_sound_measure", json!({"ids": [busy]}));
        assert_eq!(result["isError"], true, "{result}");
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("sound_model_unavailable"), "{text}");
        assert!(text.contains("WRECKORDBOX_SOUND_MODEL"), "{text}");
    }

    let mut server = sandbox.server_with(&[("WRECKORDBOX_SOUND_MODEL", TINY_SOUND_MODEL)]);
    server.start();

    // A track with no Sound profile has nothing to be compared by.
    let result = server.call("read_sound_similar", json!({"id": busy}));
    assert_eq!(result["isError"], true, "{result}");
    assert!(
        result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("sound_not_measured"),
        "{result}"
    );

    // The first batch: two tracks tried, one cannot be measured.
    let result = server.call(
        "change_sound_measure",
        json!({"playlist": "Dune Session", "max": 2}),
    );
    let first = structured(&result).clone();
    assert_eq!(first["total"], 4, "{first}");
    assert_eq!(first["already_measured"], 0, "{first}");
    assert_eq!(first["measured"], 1, "{first}");
    assert_eq!(first["failed"], 1, "{first}");
    assert_eq!(first["remaining"], 2, "{first}");
    assert_eq!(first["done"], false, "{first}");
    assert_eq!(first["next"], json!({"skip": 1}), "{first}");
    assert_eq!(first["model"], "wreckordbox-sound/tiny-test", "{first}");
    assert_eq!(first["tracks"][0]["status"], "failed", "{first}");
    assert!(first["tracks"][0]["error"].is_string(), "{first}");
    assert_eq!(first["tracks"][1]["status"], "measured", "{first}");
    assert_eq!(first["tracks"][1]["windows"], 1, "{first}");
    assert!(first["run"].is_number(), "{first}");

    // The same call again with `next` finishes it.
    let result = server.call(
        "change_sound_measure",
        json!({"playlist": "Dune Session", "max": 2, "skip": 1}),
    );
    let second = structured(&result).clone();
    assert_eq!(second["already_measured"], 1, "{second}");
    assert_eq!(second["measured"], 2, "{second}");
    assert_eq!(second["remaining"], 0, "{second}");
    assert_eq!(second["done"], true, "{second}");
    assert!(second.get("next").is_none(), "{second}");
    assert_ne!(second["run"], first["run"], "{second}");

    // Nothing is measured twice.
    let result = server.call(
        "change_sound_measure",
        json!({"ids": [busy, busier, sparse]}),
    );
    let third = structured(&result).clone();
    assert_eq!(third["already_measured"], 3, "{third}");
    assert_eq!(third["measured"], 0, "{third}");
    assert_eq!(third["done"], true, "{third}");
    assert!(third["run"].is_null(), "{third}");

    // One track's profile, in a few facts; the vectors only when asked.
    let result = server.call("read_sound", json!({"id": busy}));
    let shown = structured(&result).clone();
    assert_eq!(
        shown["sound_profile"]["model"], "wreckordbox-sound/tiny-test",
        "{shown}"
    );
    assert_eq!(shown["sound_profile"]["windows"], 1, "{shown}");
    assert!(shown["sound_profile"]["profile"].is_null(), "{shown}");
    assert_eq!(shown["needs_remeasure"], false, "{shown}");
    let result = server.call("read_sound", json!({"id": busy, "vectors": true}));
    let whole = structured(&result).clone();
    assert!(
        whole["sound_profile"]["profile"]["mean"].is_string(),
        "{whole}"
    );
    let result = server.call("read_sound", json!({"id": missing, "wait_ms": 0}));
    assert!(structured(&result)["sound_profile"].is_null(), "{result}");

    // The other measured tracks, ranked; the unmeasured one is counted.
    let result = server.call("read_sound_similar", json!({"id": busy}));
    let similar = structured(&result).clone();
    let results = similar["results"].as_array().unwrap();
    assert_eq!(results.len(), 2, "{similar}");
    assert!(
        results[0]["similarity"].as_f64() >= results[1]["similarity"].as_f64(),
        "{similar}"
    );
    assert_eq!(similar["compared"], 2, "{similar}");
    assert!(similar["unmeasured"].as_u64().unwrap() >= 1, "{similar}");
    let result = server.call("read_sound_similar", json!({"id": busy, "limit": 1}));
    assert_eq!(
        structured(&result)["results"].as_array().unwrap().len(),
        1,
        "{result}"
    );
    let result = server.call(
        "read_sound_similar",
        json!({"id": busy, "window_seconds": 3.0}),
    );
    let windowed = structured(&result).clone();
    assert_eq!(windowed["window_start_seconds"], 0.0, "{windowed}");
    assert!(
        windowed["results"][0]["window_start_seconds"].is_number(),
        "{windowed}"
    );
}

/// A second of silence with a title and an artist in its RIFF tags.
fn tagged_audio(path: &std::path::Path, title: &str, artist: &str) {
    use lofty::{
        config::WriteOptions,
        prelude::{Accessor, TagExt},
        tag::{Tag, TagType},
    };
    let rate: u32 = 8_000;
    let data_len = rate * 2;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.resize(44 + data_len as usize, 0);
    std::fs::write(path, out).unwrap();
    let mut tag = Tag::new(TagType::RiffInfo);
    tag.set_title(title.to_owned());
    tag.set_artist(artist.to_owned());
    tag.save_to_path(path, WriteOptions::default()).unwrap();
}

/// Import through the tools: the read is the dry run, the change imports as
/// the agent's own Run, is refused under Library Protection, and says that
/// an agent cannot take it back.
#[test]
fn an_agent_imports_a_downloaded_file_and_goes_on_by_its_id() {
    let sandbox = Sandbox::new();
    let file = sandbox.path("paper-lanterns.wav");
    tagged_audio(&file, "Paper Lanterns", "Quiet Harbour");
    let notes = sandbox.path("notes.txt");
    std::fs::write(&notes, b"words").unwrap();
    let paths = json!([file, notes]);
    let mut server = sandbox.server();
    server.start();
    // The first tool call is what starts the service a second client joins.
    structured(&server.call("read_status", json!({})));
    let mut client = sandbox.client();
    let total = |client: &mut Client| -> Value {
        client
            .call::<Value>("tracks.list", json!({"limit": 1}))
            .unwrap()["total"]
            .clone()
    };
    let before = total(&mut client);

    let read = structured(&server.call("read_import", json!({"paths": paths}))).clone();
    assert_eq!(read["dry_run"], true, "{read}");
    assert_eq!(read["files"][0]["outcome"], "would_import", "{read}");
    assert_eq!(read["files"][0]["title"], "Paper Lanterns", "{read}");
    assert_eq!(read["files"][1]["code"], "not_audio", "{read}");
    assert_eq!(total(&mut client), before, "a read imports nothing");

    structured(&server.call("change_protection_on", json!({})));
    assert_eq!(
        refused(&server.call("change_import", json!({"paths": paths})))["code"],
        "library_protected"
    );
    structured(&server.call("change_protection_off", json!({"dj_asked": true})));
    assert_eq!(total(&mut client), before);

    let done = structured(&server.call("change_import", json!({"paths": paths}))).clone();
    assert_eq!(done["imported"], 1, "{done}");
    assert_eq!(done["files"][0]["outcome"], "imported", "{done}");
    assert_eq!(done["files"][0]["artist"], "Quiet Harbour", "{done}");
    assert_eq!(done["files"][1]["outcome"], "skipped", "{done}");
    let id = done["files"][0]["id"].as_str().unwrap().to_owned();
    // The agent's own Run, and no command that would not work.
    let run = done["run_id"].as_i64().unwrap_or_else(|| panic!("{done}"));
    let shown: Value = client.call("runs.show", json!({"id": run})).unwrap();
    assert_eq!(shown["run"]["source"]["kind"], "agent", "{shown}");
    assert!(done["unwind"].is_null(), "{done}");
    let note = done["unwind_note"].as_str().unwrap_or_default();
    assert!(
        note.starts_with("This cannot be undone by an agent") && note.contains("tracks remove"),
        "{done}"
    );
    let plan = structured(&server.call("read_run_unwind", json!({"id": run}))).clone();
    assert_eq!(plan["reversed"], 0, "{plan}");
    // Straight on to Intake by the id.
    let track = structured(&server.call("read_track", json!({"id": id}))).clone();
    assert_eq!(track["title"], "Paper Lanterns", "{track}");

    // Again: the Library holds it, nothing changes and there is no Run.
    let again = structured(&server.call("change_import", json!({"paths": [file]}))).clone();
    assert_eq!(
        again["files"][0]["outcome"], "already_in_library",
        "{again}"
    );
    assert_eq!(again["files"][0]["id"], id.as_str(), "{again}");
    assert!(again["run_id"].is_null(), "{again}");

    // The tool that changes says beforehand that an agent cannot undo it;
    // the read does not.
    let tools = server.request("tools/list", json!({}));
    let described = |name: &str| -> String {
        tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("no tool {name}"))["description"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(described("change_import").contains("This cannot be undone by an agent"));
    assert!(!described("read_import").contains("cannot be undone"));
}

#[test]
fn an_agent_finds_the_unanalysed_track_and_analyses_it() {
    let sandbox = Sandbox::new();
    let file = sandbox.path("paper-lanterns.wav");
    tagged_audio(&file, "Paper Lanterns", "Quiet Harbour");
    let mut server = sandbox.server();
    server.start();
    let added = structured(&server.call("change_import", json!({"paths": [file]}))).clone();
    let id = added["files"][0]["id"].as_str().unwrap().to_owned();

    let read = structured(&server.call("read_analyze", json!({"unanalysed": true}))).clone();
    let waiting = |read: &Value| -> Vec<Value> {
        read["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|track| track["id"] == id.as_str())
            .cloned()
            .collect()
    };
    assert_eq!(waiting(&read)[0]["outcome"], "would_analyse", "{read}");

    let done = structured(&server.call("change_analyze", json!({"tracks": [id]}))).clone();
    assert_eq!(done["tracks"][0]["outcome"], "analysed", "{done}");
    // The agent's own Run, and no command that would not work.
    assert!(done["run_id"].is_i64(), "{done}");
    assert!(done["unwind"].is_null(), "{done}");
    let note = done["unwind_note"].as_str().unwrap_or_default();
    assert!(note.contains("does not reverse an analysis"), "{done}");

    let after = structured(&server.call("read_analyze", json!({"unanalysed": true}))).clone();
    assert!(waiting(&after).is_empty(), "{after}");
}

#[test]
fn an_agent_previews_and_applies_many_changes_and_backs_up_first() {
    let sandbox = Sandbox::new();
    let mut server = sandbox.server();
    server.start();
    let category = structured(&server.call("read_mytags", json!({})))["categories"][0].clone();
    let name = category["name"].as_str().unwrap();
    let changes = json!({
        "create_tags": [{"category": category["id"], "name": "Rooftop"}],
        "tracks": [
            {"id": "10001", "rating": 5, "add_tags": [format!("{name}/Rooftop")]},
            {"id": "10002", "add_tags": [format!("{name}/Rooftop")]},
        ],
    });

    let read = structured(&server.call("read_apply", changes.clone())).clone();
    assert_eq!(read["changed"], 2, "{read}");
    let none = structured(&server.call("read_backups", json!({}))).clone();
    assert_eq!(none["backups"], json!([]), "{none}");
    let backup = structured(&server.call("change_backup_create", json!({}))).clone();
    assert!(backup["unwind"].is_null(), "{backup}");
    let listed = structured(&server.call("read_backups", json!({}))).clone();
    assert_eq!(listed["backups"][0]["path"], backup["path"], "{listed}");

    let mut few = changes.clone();
    few["max"] = json!(1);
    assert_eq!(
        refused(&server.call("change_apply", few))["code"],
        "max_exceeded"
    );
    let done = structured(&server.call("change_apply", changes)).clone();
    assert_eq!(done["affected_count"], 2, "{done}");
    assert_eq!(done["tracks"], read["tracks"], "{done}");
    let run = done["run_id"].as_i64().unwrap();
    // The tag made stays, and that is said beside a command that works.
    let note = done["unwind_note"].as_str().unwrap();
    assert!(note.contains("reverses part"), "{note}");
    server.call("change_run_unwind", json!({"id": run}));
    let track = structured(&server.call("read_track", json!({"id": "10001"}))).clone();
    assert_ne!(track["rating"], 5, "{track}");
    assert!(!track.to_string().contains("Rooftop"), "{track}");
}

/// An import whose Ledger entry could not be written is committed all the
/// same: the answer says its recording is pending, and never offers a
/// command that would not take it back.
///
/// The failure is injected into the service, which only a `wreckordbox`
/// built with its test faults honours (`cargo test -p wreckordbox` builds
/// that one; `cargo build -p wreckordbox` does not). Without them the entry
/// is written, and what is checked is the hint alone.
#[test]
fn an_import_whose_recording_is_pending_says_so_and_offers_no_unwind() {
    let sandbox = Sandbox::new();
    let file = sandbox.path("kept.wav");
    tagged_audio(&file, "Kept", "Ada Wren");
    let mut server = sandbox.server_with(&[("WRECKORDBOX_LEDGER_FAULTS", "fail_append=1")]);
    server.start();

    let done = structured(&server.call("change_import", json!({"paths": [file]}))).clone();

    assert_eq!(done["imported"], 1, "{done}");
    assert!(done["unwind"].is_null(), "{done}");
    let note = done["unwind_note"].as_str().unwrap_or_default();
    assert!(
        note.starts_with("This cannot be undone by an agent") && note.contains("tracks remove"),
        "{done}"
    );
    let run = done["run_id"].as_i64().unwrap_or_else(|| panic!("{done}"));
    let shown: Value = sandbox
        .client()
        .call("runs.show", json!({"id": run}))
        .unwrap();
    let injected = shown["pending_recording"]["total"] == 1;
    if !injected {
        eprintln!("this wreckordbox has no test faults: the pending recording was not exercised");
    }
    assert_eq!(done["recording_pending"] == true, injected, "{done}");
    assert_eq!(
        done["warning"]
            .as_str()
            .is_some_and(|w| w.contains("Ledger")),
        injected,
        "{done}"
    );
    assert_eq!(note.contains("pending_recording"), injected, "{done}");
}
