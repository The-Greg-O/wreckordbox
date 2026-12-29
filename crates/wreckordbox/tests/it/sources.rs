//! Integration tests for `wreckordbox sources list` and `wreckordbox sources env`.
//!
//! Runs the real `wreckordbox` binary with no Library configured at all, proving
//! both commands work offline from the per-user Sources file alone.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

fn run_cli(config_dir: &Path, args: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_wreckordbox"))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("RBXPORT_TEST", "1")
        .env("WRECKORDBOX_CONFIG_DIR", config_dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn sources_list_shows_which_fields_are_set_and_never_prints_values() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("cfg");
    let file = config.join(wreckordbox_sources::FILE_NAME);
    let secret = "secret-discogs-token-987654321";

    // Empty store: everything reported as not set, no Library needed.
    let (ok, stdout, stderr) = run_cli(&config, &["--json", "sources", "list"]);
    assert!(ok, "{stderr}");
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(json["allow_cli_read"], false);
    assert_eq!(json["sources"].as_array().unwrap().len(), 3);
    assert!(json["sources"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["fields"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["set"] == false)));

    // Store Discogs token and MusicBrainz contact.
    wreckordbox_sources::save_source(
        &file,
        "discogs",
        &BTreeMap::from([("token".into(), secret.into())]),
    )
    .unwrap();
    wreckordbox_sources::save_source(
        &file,
        "musicbrainz",
        &BTreeMap::from([("contact".into(), "dj@example.test".into())]),
    )
    .unwrap();

    // JSON list reports set=true and never includes the secret value.
    let (ok, stdout, stderr) = run_cli(&config, &["--json", "sources", "list"]);
    assert!(ok, "{stderr}");
    assert!(!stdout.contains(secret), "secret leaked in JSON: {stdout}");
    assert!(
        !stdout.contains("dj@example.test"),
        "contact leaked in JSON: {stdout}"
    );
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let discogs = json["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "discogs")
        .unwrap();
    assert_eq!(discogs["fields"][0]["set"], true);
    assert_eq!(discogs["fields"][0]["env"], "WRECKORDBOX_DISCOGS_TOKEN");

    // Text list also never includes any secret value.
    let (ok, stdout, stderr) = run_cli(&config, &["sources", "list"]);
    assert!(ok, "{stderr}");
    assert!(!stdout.contains(secret), "secret leaked in text: {stdout}");
    assert!(
        !stdout.contains("dj@example.test"),
        "contact leaked in text: {stdout}"
    );
    assert!(stdout.contains("Discogs"), "{stdout}");
    assert!(
        stdout.contains("WRECKORDBOX_DISCOGS_TOKEN): set"),
        "{stdout}"
    );
}

#[test]
fn sources_env_refuses_when_cli_switch_is_off_and_prints_exports_when_on() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("cfg");
    let file = config.join(wreckordbox_sources::FILE_NAME);
    let token = "discogs-tok'en-$(safe)-1234";

    wreckordbox_sources::save_source(
        &file,
        "discogs",
        &BTreeMap::from([("token".into(), token.into())]),
    )
    .unwrap();
    wreckordbox_sources::save_source(
        &file,
        "acoustid",
        &BTreeMap::from([
            ("application_key".into(), "app-key-5555".into()),
            ("user_key".into(), "usr-key-6666".into()),
        ]),
    )
    .unwrap();

    // Switch off by default: refuses and explains why (text and JSON).
    let (ok, stdout, stderr) = run_cli(&config, &["sources", "env"]);
    assert!(!ok, "must refuse when switch is off");
    assert!(stdout.is_empty(), "must print nothing to stdout: {stdout}");
    assert!(!stderr.contains(token), "must not leak token: {stderr}");
    assert!(
        stderr.contains("Let command-line tools read these keys")
            && stderr.contains("Preferences > Sources"),
        "refusal must explain why and where the switch is: {stderr}"
    );

    let (ok, stdout, stderr) = run_cli(&config, &["--json", "sources", "env"]);
    assert!(!ok);
    assert!(stdout.is_empty());
    let err: serde_json::Value = serde_json::from_str(&stderr).unwrap();
    assert_eq!(err["error"]["code"], "sources_cli_disabled");
    assert!(err["error"]["message"]
        .as_str()
        .unwrap()
        .contains("Let command-line tools read these keys"));

    // Turn on CLI read: prints shell-safe export lines and works with `--json`.
    wreckordbox_sources::set_allow_cli_read(&file, true).unwrap();

    let (ok, stdout, stderr) = run_cli(&config, &["sources", "env"]);
    assert!(ok, "{stderr}");
    assert!(
        stdout.contains("export WRECKORDBOX_ACOUSTID_KEY='app-key-5555'\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains("export WRECKORDBOX_ACOUSTID_USER_KEY='usr-key-6666'\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains("export WRECKORDBOX_DISCOGS_TOKEN='discogs-tok'\\''en-$(safe)-1234'\n"),
        "{stdout}"
    );

    // Evaluating the output in a real POSIX shell reproduces exact values safely.
    let eval_out = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!(
            "{stdout}\nprintf '%s|%s|%s' \"$WRECKORDBOX_ACOUSTID_KEY\" \"$WRECKORDBOX_ACOUSTID_USER_KEY\" \"$WRECKORDBOX_DISCOGS_TOKEN\""
        ))
        .output()
        .unwrap();
    assert!(eval_out.status.success());
    assert_eq!(
        String::from_utf8(eval_out.stdout).unwrap(),
        format!("app-key-5555|usr-key-6666|{token}")
    );

    // JSON form returns the env map.
    let (ok, stdout, stderr) = run_cli(&config, &["--json", "sources", "env"]);
    assert!(ok, "{stderr}");
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(json["env"]["WRECKORDBOX_DISCOGS_TOKEN"], token);
    assert_eq!(json["env"]["WRECKORDBOX_ACOUSTID_KEY"], "app-key-5555");
    assert_eq!(json["env"]["WRECKORDBOX_ACOUSTID_USER_KEY"], "usr-key-6666");
}

#[test]
fn sources_commands_report_corrupt_file_without_leaking_contents() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("cfg");
    std::fs::create_dir_all(&config).unwrap();
    let secret = "CORRUPT_FILE_SECRET_112233";
    std::fs::write(
        config.join(wreckordbox_sources::FILE_NAME),
        format!("{{\"version\": 1, \"token\": \"{secret}\" BROKEN"),
    )
    .unwrap();

    for sub in ["list", "env"] {
        let (ok, stdout, stderr) = run_cli(&config, &["--json", "sources", sub]);
        assert!(!ok);
        assert!(stdout.is_empty());
        assert!(!stderr.contains(secret), "{stderr}");
        let err: serde_json::Value = serde_json::from_str(&stderr).unwrap();
        assert_eq!(err["error"]["code"], "sources_corrupt");
    }
}
