//! Building a Set plan from a Recipe (wbx-39), through the real CLI against
//! a service on a fixture Library, with a second client watching.
use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::Sandbox;
use serde_json::Value;

fn ok(sandbox: &Sandbox, args: &[&str]) -> Value {
    let run = sandbox.cli(args);
    assert!(run.status.success(), "{args:?}: {}", run.stderr);
    run.json()
}

fn recipe(sandbox: &Sandbox, name: &str, text: &str) -> PathBuf {
    let path = sandbox.path().join("recipes").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

fn build(sandbox: &Sandbox, file: &Path, pool: &[&str]) -> common::Run {
    let mut args = vec!["--json", "set-plan", "build", file.to_str().unwrap()];
    args.extend_from_slice(pool);
    sandbox.cli(&args)
}

/// Every table of the Library with its definition and row count, and the
/// bytes of `master.db`.
fn library_state(sandbox: &Sandbox) -> (Vec<(String, String, i64)>, Vec<u8>) {
    let mut shape = Vec::new();
    sandbox.edit(|writer| {
        let db = writer.library().connection();
        let mut tables = db
            .prepare("SELECT name, coalesce(sql, '') FROM sqlite_master ORDER BY name")
            .unwrap();
        let named: Vec<(String, String)> = tables
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for (name, sql) in named {
            let rows = if sql.starts_with("CREATE TABLE") {
                db.query_row(&format!("SELECT count(*) FROM \"{name}\""), [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap()
            } else {
                0
            };
            shape.push((name, sql, rows));
        }
    });
    (shape, std::fs::read(sandbox.master_db()).unwrap())
}

fn stop_service(sandbox: &Sandbox) {
    if let Ok(mut client) =
        wreckordbox_service::Client::connect(&sandbox.config().socket_path(sandbox.location()))
    {
        let pid = client.status().unwrap().pid;
        let _ = client.stop();
        let gone = Instant::now() + Duration::from_secs(10);
        while common::alive(u64::from(pid)) && Instant::now() < gone {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Moves on the Camelot wheel, worked out here from the key's text.
fn moves(a: &str, b: &str) -> u32 {
    let split = |k: &str| {
        let (n, letter) = k.split_at(k.len() - 1);
        (n.parse::<i32>().unwrap(), letter.to_owned())
    };
    let ((na, la), (nb, lb)) = (split(a), split(b));
    let apart = (na - nb).unsigned_abs();
    apart.min(12 - apart) + u32::from(la != lb)
}

const KEYS: [&str; 8] = ["8A", "9A", "8B", "7A", "9B", "10A", "8A", "9A"];

/// Eight fixture tracks with keys; the fourth is the only opener.
fn keyed(sandbox: &Sandbox) -> Vec<String> {
    for (i, key) in KEYS.iter().enumerate() {
        sandbox.describe_track(i, &format!("Keyed {i}"), "", key, 3);
    }
    (0..KEYS.len()).map(rbl_db::fixture::track_id).collect()
}

const JOURNEY: &str = r#"version = 1
name = "Warm room"
tracks = 6

[tempo]
max_change = 2

[key]
max_moves = 1

[situations]
place = [{ situation = "opener", from = 0, to = 0, require = true }]
"#;

#[test]
fn a_set_plan_is_built_the_same_twice_kept_in_the_sidecar_and_the_library_is_unchanged() {
    let sandbox = Sandbox::new();
    let ids = keyed(&sandbox);
    let before = library_state(&sandbox);
    ok(
        &sandbox,
        &[
            "--json",
            "facts",
            "record",
            &ids[3],
            "situation",
            "opener",
            "--source",
            "dj",
        ],
    );
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();
    let file = recipe(&sandbox, "warm.toml", JOURNEY);
    let pool: Vec<&str> = ids.iter().map(String::as_str).collect();

    let first = build(&sandbox, &file, &pool);
    assert!(first.status.success(), "{}", first.stderr);
    let first = first.json();
    let again = build(&sandbox, &file, &pool).json();
    assert_eq!(first["built"], true);
    assert_eq!(
        first["set_plan"]["plan"].to_string(),
        again["set_plan"]["plan"].to_string(),
        "the same Recipe, pool and Facts give the same plan"
    );
    assert_ne!(
        first["set_plan"]["id"], again["set_plan"]["id"],
        "each build is kept"
    );

    let plan = &first["set_plan"]["plan"];
    let tracks = plan["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 6);
    assert_eq!(
        tracks[0]["id"],
        ids[3].as_str(),
        "the required opener opens"
    );
    for pair in tracks.windows(2) {
        let (a, b) = (
            pair[0]["key"].as_str().unwrap(),
            pair[1]["key"].as_str().unwrap(),
        );
        assert!(moves(a, b) <= 1, "{a} -> {b} breaks the key limit");
        let (ta, tb) = (
            pair[0]["bpm"].as_f64().unwrap(),
            pair[1]["bpm"].as_f64().unwrap(),
        );
        assert!((tb - ta).abs() / ta * 100.0 <= 2.0, "{ta} -> {tb}");
    }
    let transitions = plan["transitions"].as_array().unwrap();
    assert_eq!(transitions.len(), 5);
    for t in transitions {
        let criteria: Vec<&str> = t["criteria"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["criterion"].as_str().unwrap())
            .collect();
        assert_eq!(criteria, ["key", "tempo", "situations"], "{t}");
        let sum: f64 = t["criteria"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["score"].as_f64().unwrap())
            .sum();
        assert!((sum - t["score"].as_f64().unwrap()).abs() < 1e-3);
        // The key reason names the two keys and the move (wbx-b59).
        let key_of = |position: &Value| {
            tracks[usize::try_from(position.as_u64().unwrap() - 1).unwrap()]["key"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let named = format!("{} to {}, ", key_of(&t["from"]), key_of(&t["to"]));
        assert!(
            t["criteria"][0]["reason"]
                .as_str()
                .unwrap()
                .starts_with(&named),
            "{t}"
        );
        assert!(
            t["criteria"][1]["reason"].as_str().unwrap().contains("BPM"),
            "{t}"
        );
    }
    assert_eq!(
        first["set_plan"]["recipe"], JOURNEY,
        "the Recipe's text is kept as read"
    );
    assert_eq!(first["set_plan"]["pool"].as_array().unwrap().len(), 8);
    assert!(first["set_plan"]["run"].as_i64().unwrap() > 0);

    // Kept: shown and listed, newest first.
    let id = first["set_plan"]["id"].as_i64().unwrap().to_string();
    let shown = ok(&sandbox, &["--json", "set-plan", "show", &id]);
    assert_eq!(shown["plan"], first["set_plan"]["plan"]);
    let listed = ok(&sandbox, &["--json", "set-plan", "list"]);
    let listed: Vec<i64> = listed["set_plans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_i64().unwrap())
        .collect();
    assert_eq!(
        listed,
        [
            again["set_plan"]["id"].as_i64().unwrap(),
            first["set_plan"]["id"].as_i64().unwrap()
        ]
    );
    let text = sandbox.cli(&["set-plan", "show", &id]);
    assert!(
        text.stdout.contains("Warm room") && text.stdout.contains(&ids[3]),
        "{}",
        text.stdout
    );

    // The watcher heard of each plan; nothing about the Library.
    let mut heard = Vec::new();
    let until = Instant::now() + Duration::from_secs(5);
    while heard.len() < 2 && Instant::now() < until {
        if let Ok(Some(event)) = watcher.next_event(Duration::from_millis(200)) {
            assert_ne!(event.event, "library_changed", "{event:?}");
            if event.event == "set_plan_built" {
                heard.push(event.data["id"].clone());
            }
        }
    }
    assert_eq!(
        heard,
        [
            first["set_plan"]["id"].clone(),
            again["set_plan"]["id"].clone()
        ]
    );

    drop(watcher);
    stop_service(&sandbox);
    assert!(
        library_state(&sandbox) == before,
        "building a Set plan changed the Library"
    );
}

#[test]
fn an_unsatisfiable_recipe_names_the_criterion_in_the_way_and_keeps_nothing() {
    let sandbox = Sandbox::new();
    let ids = keyed(&sandbox);
    let file = recipe(
        &sandbox,
        "same-key.toml",
        "version = 1\ntracks = 4\n[tempo]\nmax_change = 2\n[key]\nmax_moves = 0\n",
    );
    let pool: Vec<&str> = ids.iter().map(String::as_str).collect();
    let refused = build(&sandbox, &file, &pool);
    assert!(!refused.status.success(), "no four tracks share a key");
    let answer = refused.json();
    assert_eq!(answer["built"], false);
    assert_eq!(answer["set_plan"], Value::Null);
    assert_eq!(answer["unsatisfiable"]["criterion"], "key_moves");
    assert_eq!(
        answer["unsatisfiable"]["in_the_way"],
        serde_json::json!(["key_moves"])
    );
    let message = answer["unsatisfiable"]["message"].as_str().unwrap();
    assert!(message.contains("key.max_moves 0"), "{message}");
    let text = sandbox.cli(&[
        "set-plan",
        "build",
        file.to_str().unwrap(),
        &ids[0],
        &ids[1],
        &ids[2],
        &ids[3],
        &ids[4],
    ]);
    assert!(!text.status.success());
    assert!(
        text.stderr.contains("key.max_moves") || text.stdout.contains("key.max_moves"),
        "{}{}",
        text.stdout,
        text.stderr
    );

    // Too few tracks for the Recipe is the pool's own criterion.
    let small = build(&sandbox, &file, &pool[..2]).json();
    assert_eq!(small["unsatisfiable"]["criterion"], "tracks");

    let listed = ok(&sandbox, &["--json", "set-plan", "list"]);
    assert_eq!(
        listed["set_plans"],
        serde_json::json!([]),
        "nothing was kept"
    );
}

#[test]
fn a_recipe_with_mistakes_is_reported_by_line_and_never_built() {
    let sandbox = Sandbox::new();
    let ids = keyed(&sandbox);
    let file = recipe(
        &sandbox,
        "bad.toml",
        "version = 1\ntracks = 4\n\n[key]\nmax_moves = 12\n\n[tempo]\nmax_chnge = 3\n",
    );
    let checked = sandbox.cli(&["--json", "set-plan", "check", file.to_str().unwrap()]);
    assert!(!checked.status.success());
    let checked = checked.json();
    assert_eq!(checked["valid"], false);
    let problems = checked["problems"].as_array().unwrap();
    assert_eq!(problems[0]["line"], 8, "{problems:?}");
    assert!(problems[0]["message"]
        .as_str()
        .unwrap()
        .contains("max_chnge"));

    let refused = build(&sandbox, &file, &[&ids[0], &ids[1]]);
    assert!(!refused.status.success());
    let error = refused.error_json()["error"].clone();
    assert_eq!(error["code"], "recipe_invalid", "{error}");
    assert!(
        error["message"].as_str().unwrap().contains("line 8"),
        "{error}"
    );

    // A Situation the Tag schema does not have is a mistake too.
    std::fs::create_dir_all(sandbox.sidecar_dir()).unwrap();
    std::fs::write(
        sandbox.sidecar_dir().join("tag-schema.toml"),
        "version = 1\n\n[dimensions.situation]\nterms = [\n  { id = \"opener\", name = \"Opener\" },\n  { id = \"closer\", name = \"Closer\" },\n]\n",
    )
    .unwrap();
    let file = recipe(
        &sandbox,
        "peak.toml",
        "version = 1\ntracks = 3\n[situations]\nplace = [\n  { situation = \"opener\", from = 0, to = 0 },\n  { situation = \"peak_time\", from = 0.5, to = 1 },\n]\n",
    );
    let checked = sandbox
        .cli(&["--json", "set-plan", "check", file.to_str().unwrap()])
        .json();
    assert_eq!(checked["valid"], false);
    let problem = &checked["problems"][0];
    assert_eq!(problem["line"], 6, "{checked}");
    assert!(
        problem["message"].as_str().unwrap().contains("peak_time"),
        "{checked}"
    );
    assert!(
        problem["message"].as_str().unwrap().contains("closer"),
        "names what there is: {checked}"
    );

    let good = recipe(&sandbox, "fine.toml", JOURNEY);
    let checked = ok(
        &sandbox,
        &["--json", "set-plan", "check", good.to_str().unwrap()],
    );
    assert_eq!(checked["valid"], true);
    let listed = ok(&sandbox, &["--json", "set-plan", "list"]);
    assert_eq!(listed["set_plans"], serde_json::json!([]));
}

/// A mono 16-bit 44.1 kHz WAV file of `seconds` of audio: a quiet low hum,
/// or a loud one with a hit every eighth of a second.
fn write_wav(path: &Path, seconds: u32, loud: bool) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let rate = 44_100_u32;
    let frames = rate * seconds;
    let mut data = Vec::with_capacity(frames as usize * 2);
    for n in 0..frames {
        let t = f64::from(n) / f64::from(rate);
        let hum = (t * 110.0 * std::f64::consts::TAU).sin();
        let sample = if loud {
            let hit = if n % (rate / 8) < 400 { 0.6 } else { 0.0 };
            0.35 * hum + hit * (t * 3_000.0 * std::f64::consts::TAU).sin()
        } else {
            0.003 * hum
        };
        data.extend_from_slice(&((sample * 32_767.0) as i16).to_le_bytes());
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    std::fs::write(path, out).unwrap();
}

#[test]
fn tracks_with_no_intensity_or_key_are_named_and_the_plan_follows_the_shape() {
    let sandbox = Sandbox::new();
    let quiet = sandbox.path().join("audio/quiet.wav");
    let loud = sandbox.path().join("audio/loud.wav");
    write_wav(&quiet, 6, false);
    write_wav(&loud, 6, true);
    let (mut quiet_id, mut loud_id) = (String::new(), String::new());
    sandbox.edit(|writer| {
        quiet_id = writer.import_file(&quiet).unwrap();
        loud_id = writer.import_file(&loud).unwrap();
    });
    let unmeasured = rbl_db::fixture::track_id(0);
    ok(
        &sandbox,
        &["--json", "intensity", "measure", &loud_id, &quiet_id],
    );

    let file = recipe(
        &sandbox,
        "rise.toml",
        "version = 1\nname = \"Rise\"\ntracks = 2\n[intensity]\nversion = 3\nshape = [{ at = 0, intensity = 0.1 }, { at = 1, intensity = 0.9 }]\n",
    );
    let built = build(&sandbox, &file, &[&loud_id, &unmeasured, &quiet_id]);
    assert!(built.status.success(), "{}", built.stderr);
    let plan = &built.json()["set_plan"]["plan"];
    let order: Vec<&str> = plan["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        order,
        [quiet_id.as_str(), loud_id.as_str()],
        "quiet first, rising"
    );
    assert_eq!(plan["left_out"].as_array().unwrap().len(), 1, "{plan}");
    let left = &plan["left_out"][0];
    assert_eq!(left["id"], unmeasured.as_str());
    assert_eq!(left["lacks"], serde_json::json!(["intensity"]));
    assert!(
        left["message"].as_str().unwrap().contains("never measured"),
        "{left}"
    );
    assert_eq!(plan["pool"], 3);
    assert_eq!(plan["usable"], 2);

    // Under a key limit, tracks with no key (these imports have none) are
    // left out by name, and the plan cannot be built from what remains.
    let keyed = recipe(
        &sandbox,
        "keyed.toml",
        "version = 1\ntracks = 2\n[key]\nmax_moves = 1\n",
    );
    let refused = build(&sandbox, &keyed, &[&loud_id, &quiet_id]).json();
    assert_eq!(refused["unsatisfiable"]["criterion"], "tracks");
    let lacks: Vec<&Value> = refused["unsatisfiable"]["left_out"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["lacks"])
        .collect();
    assert_eq!(
        lacks,
        [&serde_json::json!(["key"]), &serde_json::json!(["key"])]
    );
}

#[test]
fn a_pool_from_a_playlist_and_an_unknown_track_is_refused() {
    let sandbox = Sandbox::new();
    let ids = keyed(&sandbox);
    let playlist = sandbox.create_playlist("Candidates", &[0, 1, 2, 3, 4, 5, 6, 7]);
    let file = recipe(&sandbox, "loose.toml", "version = 1\ntracks = 3\n[key]\n");
    let built = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "build",
            file.to_str().unwrap(),
            "--playlist",
            &playlist,
        ],
    );
    assert_eq!(built["set_plan"]["pool"].as_array().unwrap().len(), 8);
    assert_eq!(
        built["set_plan"]["plan"]["tracks"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    let refused = build(&sandbox, &file, &[&ids[0], "99999"]);
    assert!(!refused.status.success());
    assert_eq!(refused.error_json()["error"]["code"], "track_not_found");
    let none = sandbox.cli(&["--json", "set-plan", "build", file.to_str().unwrap()]);
    assert!(!none.status.success(), "a pool must be named");
}

/// A Recipe as one was written before Recipes said which Intensity method
/// version their numbers are for: version 2's compressed scale.
const UNMARKED: &str = "version = 1\nname = \"Old numbers\"\ntracks = 2\n[intensity]\nshape = [{ at = 0, intensity = 0.70 }, { at = 1, intensity = 0.87 }]\nmax_step = 0.2\n";

/// Imports a quiet and a loud track and measures both; their identifiers.
fn quiet_and_loud(sandbox: &Sandbox) -> (String, String) {
    let quiet = sandbox.path().join("audio/quiet.wav");
    let loud = sandbox.path().join("audio/loud.wav");
    write_wav(&quiet, 6, false);
    write_wav(&loud, 6, true);
    let (mut quiet_id, mut loud_id) = (String::new(), String::new());
    sandbox.edit(|writer| {
        quiet_id = writer.import_file(&quiet).unwrap();
        loud_id = writer.import_file(&loud).unwrap();
    });
    ok(
        sandbox,
        &["--json", "intensity", "measure", &loud_id, &quiet_id],
    );
    (quiet_id, loud_id)
}

#[test]
fn a_recipe_whose_intensity_numbers_are_not_marked_for_this_version_is_refused_with_how_to_convert_them(
) {
    let sandbox = Sandbox::new();
    let (quiet, loud) = quiet_and_loud(&sandbox);
    let old = recipe(&sandbox, "old.toml", UNMARKED);
    let old_path = old.to_str().unwrap();

    // `check` fails and says, in words, what to do.
    let checked = sandbox.cli(&["set-plan", "check", old_path]);
    assert!(!checked.status.success(), "{}", checked.stdout);
    let said = format!("{}{}", checked.stdout, checked.stderr);
    for needle in [
        "line 4",
        "version 2 or earlier",
        "this build measures version 3",
        "0.70, 0.75, 0.79, 0.83 and 0.87 are version 3's 0.41, 0.50, 0.61, 0.74 and 0.85",
        "max_step of 0.2 becomes about 0.5",
        "`version = 3` under [intensity]",
    ] {
        assert!(said.contains(needle), "{needle:?} in {said}");
    }
    let checked = sandbox.cli(&["--json", "set-plan", "check", old_path]);
    assert_eq!(checked.json()["valid"], false);

    // `build` refuses: no plan is built from numbers read on the wrong scale.
    let refused = build(&sandbox, &old, &[&quiet, &loud]);
    assert!(!refused.status.success());
    let error = &refused.error_json()["error"];
    assert_eq!(error["code"], "recipe_invalid");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("0.41, 0.50, 0.61, 0.74 and 0.85"),
        "{error}"
    );
    // Marked for the older version: refused the same way, on the marker.
    let marked_old = recipe(
        &sandbox,
        "marked-old.toml",
        &UNMARKED.replace("[intensity]\n", "[intensity]\nversion = 2\n"),
    );
    let refused = build(&sandbox, &marked_old, &[&quiet, &loud]);
    assert!(!refused.status.success());
    assert!(
        refused.error_json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("written for method version 2"),
        "{}",
        refused.stderr
    );
    let listed = ok(&sandbox, &["--json", "set-plan", "list"]);
    assert_eq!(listed["set_plans"], serde_json::json!([]), "nothing kept");

    // Converted and marked, it builds, and the plan says which version its
    // Intensity values are of.
    let converted = recipe(
        &sandbox,
        "converted.toml",
        "version = 1\nname = \"New numbers\"\ntracks = 2\n[intensity]\nversion = 3\nshape = [{ at = 0, intensity = 0.41 }, { at = 1, intensity = 0.85 }]\n",
    );
    let built = build(&sandbox, &converted, &[&quiet, &loud]);
    assert!(built.status.success(), "{}", built.stderr);
    let kept = built.json();
    assert_eq!(kept["set_plan"]["plan"]["intensity_version"], 3, "{kept}");
    let id = kept["set_plan"]["id"].to_string();
    let shown = sandbox.cli(&["set-plan", "show", &id]);
    assert!(
        shown
            .stdout
            .contains("Intensity values are of method version 3."),
        "{}",
        shown.stdout
    );
    // A Recipe with no Intensity shape needs no marker and plans on none.
    let plain = recipe(&sandbox, "plain.toml", "version = 1\ntracks = 2\n[tempo]\n");
    let built = build(&sandbox, &plain, &[&quiet, &loud]);
    assert!(built.status.success(), "{}", built.stderr);
    assert_eq!(
        built.json()["set_plan"]["plan"]["intensity_version"],
        Value::Null
    );
}

#[test]
fn a_pool_track_measured_by_an_older_version_is_named_as_waiting_and_never_used() {
    use wreckordbox_sidecar::{Fingerprint, Kind, NewFact, Sidecar, Source, SourceKind};

    let sandbox = Sandbox::new();
    let (quiet, loud) = quiet_and_loud(&sandbox);
    let waiting_file = sandbox.path().join("audio/waiting.wav");
    write_wav(&waiting_file, 7, true);
    let mut waiting = String::new();
    stop_service(&sandbox);
    sandbox.edit(|writer| waiting = writer.import_file(&waiting_file).unwrap());
    let measured = ok(&sandbox, &["--json", "intensity", "measure", &waiting]);
    let fingerprint = measured["tracks"][0]["fingerprint"]
        .as_str()
        .unwrap()
        .to_owned();
    stop_service(&sandbox);
    // As a Library measured by method version 2 holds it: the track's
    // Measurement of this audio is version 2's, high on that scale.
    {
        let sidecar = Sidecar::open(&sandbox.sidecar_dir()).unwrap();
        let source = Source::new(SourceKind::Tool, "wreckordbox-intensity");
        let run = sidecar
            .begin_run(&source, "Measured by an earlier build")
            .unwrap();
        sidecar
            .record(&NewFact {
                track_id: &waiting,
                fingerprint: Some(&Fingerprint::from_stored(fingerprint)),
                kind: Kind::measurement("intensity"),
                value: serde_json::json!({
                    "method": { "name": "wreckordbox-intensity", "version": 2 },
                    "summary": { "intensity": 0.86, "low": 0.7, "high": 0.9 }
                }),
                source: &source,
                confidence: 1.0,
                run,
            })
            .unwrap();
        sidecar.finish_run(run, "done").unwrap();
    }

    let rise = recipe(
        &sandbox,
        "rise.toml",
        "version = 1\nname = \"Rise\"\ntracks = 2\n[intensity]\nversion = 3\nshape = [{ at = 0, intensity = 0.1 }, { at = 1, intensity = 0.9 }]\n",
    );
    let built = build(&sandbox, &rise, &[&loud, &waiting, &quiet]);
    assert!(built.status.success(), "{}", built.stderr);
    let answer = built.json();
    assert_eq!(
        answer["waiting_remeasure"],
        serde_json::json!([waiting]),
        "{answer}"
    );
    let plan = &answer["set_plan"]["plan"];
    // Its 0.86 was never read beside version 3's numbers.
    let used: Vec<&str> = plan["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(used, [quiet.as_str(), loud.as_str()]);
    let left = &plan["left_out"][0];
    assert_eq!(left["id"], waiting.as_str());
    let why = left["message"].as_str().unwrap();
    assert!(
        why.contains("waiting to be measured again")
            && why.contains("method version 2")
            && why.contains(&format!("wreckordbox intensity measure {waiting}")),
        "{why}"
    );
    // In words, with the count.
    let text = sandbox.cli(&[
        "set-plan",
        "build",
        rise.to_str().unwrap(),
        &loud,
        &waiting,
        &quiet,
    ]);
    assert!(text.status.success(), "{}", text.stderr);
    assert!(
        text.stdout
            .contains("1 track of the pool is waiting to be measured again")
            && text
                .stdout
                .contains(&format!("wreckordbox intensity measure {waiting}")),
        "{}",
        text.stdout
    );

    // Measured again, it is used and nothing is waiting.
    let again = ok(&sandbox, &["--json", "intensity", "measure", &waiting]);
    assert_eq!(again["remeasured"], 1, "{again}");
    assert_eq!(again["tracks"][0]["replaced_version"], 2);
    let three = recipe(
        &sandbox,
        "three.toml",
        "version = 1\ntracks = 3\n[intensity]\nversion = 3\nshape = [{ at = 0, intensity = 0.1 }, { at = 1, intensity = 0.9 }]\n",
    );
    let built = build(&sandbox, &three, &[&loud, &waiting, &quiet]);
    assert!(built.status.success(), "{}", built.stderr);
    let answer = built.json();
    assert_eq!(answer["waiting_remeasure"], Value::Null, "{answer}");
    assert_eq!(answer["set_plan"]["plan"]["usable"], 3);
}

#[test]
fn a_set_plan_built_under_version_2_keeps_its_values_and_says_which_version_it_was_built_with() {
    use wreckordbox_sidecar::set_plans::NewSetPlan;
    use wreckordbox_sidecar::{Sidecar, Source, SourceKind};

    let sandbox = Sandbox::new();
    let ids = keyed(&sandbox);
    // A plan as a build before this one kept it: an unmarked Recipe, and a
    // plan with version 2's numbers and no word of the version.
    let plan = serde_json::json!({
        "recipe": "Old numbers",
        "tracks": [
            {"position": 1, "id": ids[0], "title": "Keyed 0", "at": 0.0, "bpm": 124.0, "key": "8A",
             "intensity": 0.71, "target_intensity": 0.7, "situations": [], "genres": []},
            {"position": 2, "id": ids[1], "title": "Keyed 1", "at": 1.0, "bpm": 125.0, "key": "9A",
             "intensity": 0.86, "target_intensity": 0.87, "situations": [], "genres": []},
        ],
        "opening": [{"criterion": "intensity", "score": 0.99,
                     "reason": "Intensity 0.71 where the shape wants 0.70"}],
        "transitions": [{"from": 1, "to": 2, "from_track": ids[0], "to_track": ids[1], "score": 0.97, "mix_out_seconds": 15, "mix_in_seconds": 4,
                         "criteria": [{"criterion": "intensity", "score": 0.97,
                                       "reason": "Intensity 0.86 where the shape wants 0.87, a step of +0.15"}]}],
        "score": 1.96,
        "pool": 2,
        "usable": 2,
        "left_out": [],
        "recency_as_of": null,
    });
    {
        let sidecar = Sidecar::open(&sandbox.sidecar_dir()).unwrap();
        sidecar
            .record_set_plan(&NewSetPlan {
                source: &Source::new(SourceKind::Dj, "dj"),
                description: "Build a Set plan from the Recipe \"Old numbers\"",
                name: "Old numbers",
                recipe: UNMARKED,
                recipe_file: None,
                pool: &[ids[0].clone(), ids[1].clone()],
                plan: &plan.to_string(),
                outcome: "built a Set plan of 2 tracks, score 1.96",
            })
            .unwrap();
    }

    let listed = ok(&sandbox, &["--json", "set-plan", "list"]);
    let id = listed["set_plans"][0]["id"].to_string();
    // The stored values are shown as they were, not converted or dropped.
    let shown = ok(&sandbox, &["--json", "set-plan", "show", &id]);
    assert_eq!(shown["plan"]["tracks"][1]["start_seconds"], 11.0);
    assert_eq!(shown["plan"]["tracks"][0]["intensity"], 0.71);
    assert_eq!(shown["plan"]["tracks"][1]["target_intensity"], 0.87);
    assert!(shown["plan"]["intensity_version"].is_null(), "{shown}");
    let text = sandbox.cli(&["set-plan", "show", &id, "--full"]);
    assert!(text.status.success(), "{}", text.stderr);
    assert!(
        text.stdout
            .contains("Built with Intensity method version 2 or earlier")
            && text.stdout.contains("not comparable")
            && text
                .stdout
                .contains("Intensity 0.71 where the shape wants 0.70"),
        "{}",
        text.stdout
    );

    let retained = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "edit",
            &id,
            "--move",
            "1",
            "1",
            "--dry-run",
        ],
    );
    assert_eq!(retained["plan"]["tracks"][1]["start_seconds"], 11.0);
    let reversed = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "edit",
            &id,
            "--reverse",
            "1..2",
            "--dry-run",
        ],
    );
    assert_eq!(reversed["plan"]["tracks"][0]["intensity"], 0.86);
    assert!(reversed["plan"]["intensity_version"].is_null());

    // Its Recipe is read as written when asked as a stored one (the window
    // does, to show the plan), and refused as one to build from.
    let mut client =
        wreckordbox_service::Client::connect(&sandbox.config().socket_path(sandbox.location()))
            .unwrap();
    let stored: Value = client
        .call(
            "setplans.check",
            serde_json::json!({"recipe": UNMARKED, "stored": true}),
        )
        .unwrap();
    assert_eq!(stored["valid"], true, "{stored}");
    assert!(stored["recipe"]["intensity"]["version"].is_null());
    assert_eq!(stored["recipe"]["intensity"]["max_step"], 0.2);
    let fresh: Value = client
        .call("setplans.check", serde_json::json!({"recipe": UNMARKED}))
        .unwrap();
    assert_eq!(fresh["valid"], false, "{fresh}");
}

#[test]
fn rename_and_preview_delete_then_remove_a_kept_plan() {
    let sandbox = Sandbox::new();
    let ids = keyed(&sandbox);
    let file = recipe(&sandbox, "draft.toml", "version = 1\ntracks = 2\n[key]\n");
    let kept = build(&sandbox, &file, &[&ids[0], &ids[1]]).json();
    let id = kept["set_plan"]["id"].to_string();
    let rename = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "rename",
            &id,
            "Late lights",
            "--source",
            "agent:fixture",
        ],
    );
    assert_eq!(rename["name"], "Late lights");
    let preview = ok(
        &sandbox,
        &["--json", "set-plan", "delete", &id, "--dry-run"],
    );
    assert_eq!(preview["tracks"], 2);
    assert!(preview["run"].is_null());
    assert_eq!(
        ok(&sandbox, &["--json", "set-plan", "show", &id])["name"],
        "Late lights"
    );
    let removed = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "delete",
            &id,
            "--source",
            "agent:fixture",
        ],
    );
    assert_eq!(removed["name"], "Late lights");
    assert!(removed["run"].as_i64().unwrap() > rename["run"].as_i64().unwrap());
    assert!(ok(&sandbox, &["--json", "set-plan", "list"])["set_plans"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn edit_operations_are_ordered_rescored_and_undoable() {
    let sandbox = Sandbox::new();
    let ids = keyed(&sandbox);
    let file = recipe(
        &sandbox,
        "edit.toml",
        "version = 1\ntracks = 3\n[key]\nmax_moves = 1\n",
    );
    let kept = build(&sandbox, &file, &[&ids[0], &ids[1], &ids[2]]).json();
    let id = kept["set_plan"]["id"].to_string();
    let before = &kept["set_plan"]["plan"];
    let original: Vec<&str> = before["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    let mut args = vec![
        "--json",
        "set-plan",
        "edit",
        &id,
        "--reverse",
        "1..3",
        "--move",
        "3",
        "2",
        "--swap",
        "2",
        "3",
        "--remove",
        "1",
        "--insert",
        &ids[5],
        "2",
        "--replace",
        "3",
        &ids[4],
        "--resequence",
        "1..3",
        "--source",
        "agent:fixture",
    ];
    args.push("--dry-run");
    let preview = ok(&sandbox, &args);
    assert_eq!(
        ok(&sandbox, &["--json", "set-plan", "show", &id])["plan"],
        *before
    );
    args.pop();
    let edit = ok(&sandbox, &args);
    assert_eq!(edit["plan"], preview["plan"]);
    let new: Vec<&str> = edit["plan"]["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(new, [original[1], ids[5].as_str(), ids[4].as_str()]);
    assert!(edit["plan"]["violations"]
        .to_string()
        .contains("key.max_moves"));
    assert_eq!(edit["plan"]["transitions"][0]["to_track"], ids[5]);
    let undo = ok(&sandbox, &["--json", "set-plan", "edit", &id, "--undo"]);
    assert_eq!(undo["plan"], *before);
}

#[test]
fn a_clock_pin_outside_the_pool_meets_two_playlist_sections() {
    let sandbox = Sandbox::new();
    let first = sandbox.create_playlist("Brass", &[0, 1]);
    let last = sandbox.create_playlist("Indigo", &[2, 3]);
    let ids = (0..4).map(rbl_db::fixture::track_id).collect::<Vec<_>>();
    let text=format!("version=1\nlength='0:18:30'\nstart_clock='19:00'\n[[pin]]\ntrack='{}'\nclock='0:09:00'\n[[section]]\nname='Opening'\nfrom=0.0\nto=0.5\nplaylist='{first}'\n[[section]]\nname='After sunset'\nfrom=0.5\nto=1.0\nplaylist='{last}'",ids[2]);
    let file = recipe(&sandbox, "sunset.toml", &text);
    let answer = build(&sandbox, &file, &[&ids[0], &ids[1], &ids[3]]).json();
    let plan = &answer["set_plan"]["plan"];
    assert_eq!(plan["tracks"][2]["id"], ids[2], "{answer}");
    assert_eq!(plan["tracks"][2]["section"], "After sunset");
    assert_eq!(plan["tracks"][2]["wall_clock"], "7:09 pm");
    assert_eq!(plan["running_seconds"], 1110.0);
    let id = answer["set_plan"]["id"].to_string();
    let saved = ok(&sandbox, &["--json", "set-plan", "to-playlist", &id]);
    let mut client = sandbox.client();
    let view: Value = client
        .call(
            "setplans.playlist",
            serde_json::json!({"playlist":saved["playlist"]}),
        )
        .unwrap();
    assert_eq!(view["recipe"], text);
    assert_eq!(view["criteria"]["section"][1]["name"], "After sunset");
    assert_eq!(view["plan"]["tracks"], plan["tracks"]);
}

#[test]
fn compact_answers_list_tracks_and_clocks_and_full_keeps_reasons() {
    let sandbox = Sandbox::new();
    let file = recipe(
        &sandbox,
        "clock.toml",
        "version = 1\ntracks = 30\n[tempo]\n",
    );
    let compact = sandbox.cli(&["set-plan", "build", file.to_str().unwrap(), "--all"]);
    assert!(compact.status.success(), "{}", compact.stderr);
    assert!(
        compact.stdout.contains("Running time")
            && compact.stdout.contains("Artist")
            && compact.stdout.len() < 4000,
        "{}",
        compact.stdout
    );
    assert!(!compact.stdout.contains("transition score"));
    let full = sandbox.cli(&["set-plan", "show", "1", "--full"]);
    assert!(full.status.success() && full.stdout.contains("transition score"));
}

#[test]
fn playlist_round_trip_preserves_order_provenance_and_protection() {
    let sandbox = Sandbox::new();
    let playlist = sandbox.create_playlist("Amber", [2, 0, 3].as_slice());
    let draft = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "from-playlist",
            &playlist,
            "--name",
            "Afterlight",
            "--source",
            "agent:fixture",
        ],
    );
    let id = draft["id"].to_string();
    let order: Vec<_> = draft["plan"]["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(order, [2, 0, 3].map(rbl_db::fixture::track_id));
    ok(&sandbox, &["--json", "protection", "on"]);
    let refused = sandbox.cli(&["--json", "set-plan", "to-playlist", &id]);
    assert_eq!(refused.error_json()["error"]["code"], "library_protected");
    ok(&sandbox, &["--json", "protection", "off"]);
    let made = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "to-playlist",
            &id,
            "--name",
            "Satellites",
            "--source",
            "agent:fixture",
        ],
    );
    let other = made["playlist"].as_str().unwrap();
    let shown = ok(&sandbox, &["--json", "playlists", "tracks", other]);
    assert_eq!(shown["set_plan"]["id"], draft["id"]);
    let mut client =
        wreckordbox_service::Client::connect(&sandbox.config().socket_path(sandbox.location()))
            .unwrap();
    let listed: Value = client.call("setplans.list", serde_json::json!({})).unwrap();
    assert_eq!(listed["linked_playlists"][0]["playlist_id"], other);
    assert_eq!(listed["linked_playlists"][0]["plan_id"], draft["id"]);
    let window_order = serde_json::json!({
        "id": draft["id"], "expected_run": draft["run"],
        "order": [order[2], order[0], order[1]], "source": {"kind":"dj","name":"dj"}
    });
    ok(&sandbox, &["--json", "protection", "on"]);
    let edited: Value = client.call("setplans.edit", window_order.clone()).unwrap();
    assert_eq!(edited["plan"]["tracks"][0]["id"], order[2]);
    assert!(client.call::<Value>("setplans.edit", window_order).is_err());
    ok(&sandbox, &["--json", "set-plan", "edit", &id, "--undo"]);
    ok(&sandbox, &["--json", "protection", "off"]);
    let view: Value = client
        .call("setplans.playlist", serde_json::json!({"playlist":other}))
        .unwrap();
    assert_eq!(view["plan"]["tracks"], draft["plan"]["tracks"]);
    ok(
        &sandbox,
        &[
            "--json", "set-plan", "edit", &id, "--remove", "1", "--insert", &order[2], "2",
        ],
    );
    let preview = ok(
        &sandbox,
        &[
            "--json",
            "set-plan",
            "to-playlist",
            &id,
            "--replace",
            other,
            "--dry-run",
        ],
    );
    assert_eq!(preview["leaves"], serde_json::json!([order[0]]));
    assert_eq!(preview["joins"], serde_json::json!([order[2]]));
    let changed = ok(
        &sandbox,
        &["--json", "set-plan", "to-playlist", &id, "--replace", other],
    );
    assert!(changed["run"].is_object());
    let runs = ok(&sandbox, &["--json", "runs", "list", "--limit", "1"]);
    assert_eq!(
        runs["runs"][0]["description"],
        format!("Replace playlist {other} with Set plan {id}")
    );
    let changed = ok(&sandbox, &["--json", "playlists", "tracks", other]);
    assert_eq!(changed["tracks"][1]["id"], order[2]);
    assert_eq!(changed["tracks"][2]["id"], order[2]);
}
