//! Rebuilding the Library from a Stick (wbx-b1d): `wreckordbox library
//! rebuild-from-stick <STICK> --music <FOLDER> [--dry-run]`, the real binary
//! against a service on a throwaway Library.
//!
//! The Stick is a temporary folder exported by the export pipeline, as
//! rekordbox on another computer would have written it: its tracks name
//! that computer's Library, not this one, so only the music folder can say
//! which file each is. The music folder is another temporary folder of
//! silent WAV files. Nothing here touches a mounted Stick, the real Library
//! or the real music folder.

use crate::common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::Sandbox;
use serde_json::{json, Value};

/// A silent 8 kHz mono 16-bit WAV of `tenths` tenths of a second: its
/// length sets its size, which is how two files of one name differ.
fn write_wav(path: &Path, tenths: u32) {
    let rate: u32 = 8_000;
    let data_len = rate * 2 * tenths / 10;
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
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, out).unwrap();
}

/// [`write_wav`] with a RIFF INFO comment of its own, as a file tagged on
/// another computer carries one.
fn write_wav_with_comment(path: &Path, tenths: u32, comment: &str) {
    write_wav(path, tenths);
    let mut bytes = std::fs::read(path).unwrap();
    let mut text = comment.as_bytes().to_vec();
    text.push(0);
    if text.len() % 2 == 1 {
        text.push(0);
    }
    let mut info = b"INFO".to_vec();
    info.extend_from_slice(b"ICMT");
    info.extend_from_slice(&(text.len() as u32).to_le_bytes());
    info.extend_from_slice(&text);
    bytes.extend_from_slice(b"LIST");
    bytes.extend_from_slice(&(info.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&info);
    let riff = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&riff.to_le_bytes());
    std::fs::write(path, bytes).unwrap();
}

/// One track of the Stick: its title (= file stem), its length, its
/// rating, colour, comment and the Stick's tag ids.
struct StickTrack {
    title: &'static str,
    tenths: u32,
    rating: u8,
    colour: u8,
    comment: &'static str,
    tags: &'static [u64],
}

const TRACKS: [StickTrack; 8] = [
    StickTrack {
        title: "Low Sun",
        tenths: 10,
        rating: 5,
        colour: 3,
        comment: "opener",
        tags: &[21, 11],
    },
    StickTrack {
        title: "Paper",
        tenths: 12,
        rating: 3,
        colour: 0,
        comment: "",
        tags: &[23, 31],
    },
    StickTrack {
        title: "Kiln",
        tenths: 14,
        rating: 4,
        colour: 6,
        comment: "",
        tags: &[],
    },
    StickTrack {
        title: "Odd",
        tenths: 16,
        rating: 2,
        colour: 0,
        comment: "",
        tags: &[],
    },
    StickTrack {
        title: "Gone",
        tenths: 18,
        rating: 1,
        colour: 0,
        comment: "",
        tags: &[],
    },
    StickTrack {
        title: "Echo",
        tenths: 20,
        rating: 2,
        colour: 5,
        comment: "",
        tags: &[22],
    },
    StickTrack {
        title: "Lost",
        tenths: 22,
        rating: 1,
        colour: 0,
        comment: "",
        tags: &[],
    },
    StickTrack {
        title: "Night Drive Anthem (Extended Mix)",
        tenths: 24,
        rating: 4,
        colour: 0,
        comment: "",
        tags: &[],
    },
];

/// "Night Drive Anthem (Extended Mix)" is not in the music folder; another
/// mix of it is, of exactly its size, its name agreeing over 20 characters.
const WRONG_MIX: &str = "Night Drive Anthem (Club Mix).wav";

/// The comment in "Paper"'s file; the Stick's library has none for it.
const PAPER_FILE_COMMENT: &str = "a note from the other computer";

/// The Stick's MyTags, its categories in rekordbox's slots: 1 "Situation"
/// (Peak, Warm-up, Dark), as this Library's first; 2 "Vibe" (Dark) where
/// this Library has "Mood"; 3 "Mood" (Calm) where it has "Sound". So slot
/// 2 must give up "Mood" before slot 3 can take it.
const TAGS: [(u64, u32, &str, u8, u64); 7] = [
    (2, 1, "Situation", 1, 0),
    (1, 2, "Vibe", 1, 0),
    (3, 3, "Mood", 1, 0),
    (11, 1, "Dark", 0, 1),
    (21, 1, "Peak", 0, 2),
    (22, 2, "Warm-up", 0, 2),
    (31, 1, "Calm", 0, 3),
];
const SITUATION_DARK: (u64, u32, &str, u8, u64) = (23, 3, "Dark", 0, 2);

/// What one analysed Stick track's files hold: its beat grid as
/// `(beat, tempo x100, ms)`, a hot cue at `hot` ms and a memory loop from
/// `loop_in` to `loop_out` ms. Each analysed track has its own.
struct Analysis {
    beats: [(u16, u16, u32); 2],
    hot: u32,
    loop_in: u32,
    loop_out: u32,
}

/// "Low Sun" (with an `.EXT`) and "Echo" (`.DAT` only).
const LOW_SUN_ANALYSIS: Analysis = Analysis {
    beats: [(1, 12_000, 25), (2, 12_000, 525)],
    hot: 25,
    loop_in: 494,
    loop_out: 2369,
};
const ECHO_ANALYSIS: Analysis = Analysis {
    beats: [(1, 12_500, 40), (2, 12_500, 520)],
    hot: 100,
    loop_in: 800,
    loop_out: 1600,
};

/// The days the Stick says "Low Sun" and "Echo" were added.
const LOW_SUN_ADDED: &str = "2021-03-04";
const ECHO_ADDED: &str = "2022-05-06";

fn beats(analysis: &Analysis) -> Vec<rbl_anlz::Beat> {
    analysis
        .beats
        .iter()
        .map(|&(beat_number, tempo_x100, time_ms)| rbl_anlz::Beat {
            beat_number,
            tempo_x100,
            time_ms,
        })
        .collect()
}

/// Gives a Stick track analysis files: its grid, a hot cue and a memory
/// loop; the `.EXT` too when `ext`.
fn analysed(track: &mut rbl_export::SourceTrack, analysis: &Analysis, ext: bool) {
    let mut dat = rbl_anlz::write::AnlzBuilder::new();
    dat.path("/x.wav")
        .beat_grid(&beats(analysis))
        .cue_lists(false);
    track.analysis = vec![("DAT".into(), dat.finish())];
    if ext {
        let mut with_ext = rbl_anlz::write::AnlzBuilder::new();
        with_ext
            .path("/x.wav")
            .waveform_preview(b"PWV3", &[9; 30])
            .cue_lists(true);
        track.analysis.push(("EXT".into(), with_ext.finish()));
    }
    let cue = |kind: u8, time_ms: u32, loop_time_ms: Option<u32>| rbl_anlz::cues::ExportCue {
        kind,
        time_ms,
        loop_time_ms,
        color_id: 0,
        color_code: u8::from(kind != 0),
        comment: String::new(),
        active_loop: false,
        loop_numerator: 0,
        loop_denominator: 0,
    };
    track.cues = Some(vec![
        cue(1, analysis.hot, None),
        cue(0, analysis.loop_in, Some(analysis.loop_out)),
    ]);
}

struct Rig {
    sandbox: Sandbox,
    _dirs: tempfile::TempDir,
    stick: PathBuf,
    music: PathBuf,
    /// "Echo", already in the Library at its file in the music folder.
    echo: String,
}

impl Rig {
    fn new() -> Self {
        Self::with_library(|_, _| {})
    }

    /// As [`Rig::new`], with `edit` making the Library what it is before
    /// the rebuild (given the music folder), before the service starts.
    fn with_library(edit: impl FnOnce(&mut rbl_db::write::Writer, &Path)) -> Self {
        let mut sandbox = Sandbox::empty();
        let dirs = tempfile::tempdir().unwrap();
        let source = dirs.path().join("other-computer");
        let music = dirs.path().join("music");
        let stick = dirs.path().join("GIG");
        std::fs::create_dir_all(&stick).unwrap();
        std::fs::write(
            stick.join(wreckordbox_stick_protection::STAND_IN_MARKER),
            b"",
        )
        .unwrap();

        let mut tracks = Vec::new();
        for (at, t) in TRACKS.iter().enumerate() {
            // rekordbox shortened one name on the Stick.
            let stem = if t.title == "Paper" {
                "Paper (Original Mi"
            } else {
                t.title
            };
            let file = source.join(format!("{stem}.wav"));
            if t.title == "Paper" {
                // The file carries a comment the Stick's library does not.
                write_wav_with_comment(&file, t.tenths, PAPER_FILE_COMMENT);
            } else {
                write_wav(&file, t.tenths);
            }
            tracks.push(rbl_export::SourceTrack {
                id: 500 + at as u64,
                source_path: file,
                title: t.title.into(),
                artist: "Somebody".into(),
                rating: t.rating,
                color_id: t.colour,
                comment: t.comment.into(),
                bpm_x100: 12_000 + at as u32,
                duration_sec: (t.tenths / 10) as u16,
                my_tags: t.tags.to_vec(),
                ..rbl_export::SourceTrack::default()
            });
        }
        let cover = source.join("sleeve.jpg");
        std::fs::write(
            &cover,
            include_bytes!("../../../rbl-db/examples/e2e_fixture_artwork.jpg"),
        )
        .unwrap();
        tracks[0].artwork = Some(cover);
        // Analysed on the other computer: "Low Sun" with a grid, a hot cue
        // and a memory loop (`.DAT` and `.EXT`), "Echo" with a `.DAT` only.
        analysed(&mut tracks[0], &LOW_SUN_ANALYSIS, true);
        analysed(&mut tracks[5], &ECHO_ANALYSIS, false);
        // Added there long before this Library was made; "Paper" says not.
        tracks[0].date_added = LOW_SUN_ADDED.into();
        tracks[5].date_added = ECHO_ADDED.into();
        let my_tags: Vec<rbl_export::SourceMyTag> = TAGS
            .iter()
            .chain(std::iter::once(&SITUATION_DARK))
            .map(
                |&(id, seq, name, attribute, parent)| rbl_export::SourceMyTag {
                    id,
                    seq,
                    name: name.into(),
                    attribute,
                    parent,
                },
            )
            .collect();
        let playlists = vec![
            rbl_export::SourcePlaylist {
                id: 10,
                name: "Sets".into(),
                folder: true,
                ..Default::default()
            },
            // Low Sun twice: a repeated entry is kept.
            rbl_export::SourcePlaylist {
                id: 11,
                name: "Friday".into(),
                parent_id: 10,
                track_indices: vec![0, 1, 2, 0],
                ..Default::default()
            },
            // A second playlist of the same name beside it.
            rbl_export::SourcePlaylist {
                id: 13,
                name: "Friday".into(),
                parent_id: 10,
                track_indices: vec![5],
                ..Default::default()
            },
            rbl_export::SourcePlaylist {
                id: 12,
                name: "Warm Up".into(),
                track_indices: vec![5, 3, 0],
                ..Default::default()
            },
        ];
        rbl_export::export_full(
            &stick,
            &tracks,
            &playlists,
            &my_tags,
            None,
            None,
            &mut |_| {},
        )
        .unwrap();

        // The Stick's file system spells one name otherwise than its
        // library does (case here; Unicode normalisation on a real one).
        let spelled = find_file(&stick.join("Contents"), "Paper (Original Mi.wav");
        std::fs::rename(&spelled, spelled.with_file_name("PAPER (ORIGINAL MI.wav")).unwrap();

        // The music folder: the same files, except that "Paper" has its
        // whole name, "Kiln" is there twice at one size, "Odd" only at
        // another size (retagged), "Gone" not at all but another file has
        // its size, and "Lost" nothing. A macOS AppleDouble file beside
        // "Low Sun" has its size too, and is not audio.
        for t in &TRACKS {
            match t.title {
                "Lost" => {}
                "Gone" => write_wav(&music.join("Stranger.wav"), t.tenths),
                // Tagged with a comment of its own; the Stick's is empty.
                "Paper" => write_wav_with_comment(
                    &music.join("Paper (Original Mix).wav"),
                    t.tenths,
                    PAPER_FILE_COMMENT,
                ),
                "Night Drive Anthem (Extended Mix)" => write_wav(&music.join(WRONG_MIX), t.tenths),
                "Odd" => write_wav(&music.join("Odd.wav"), t.tenths + 3),
                "Kiln" => {
                    write_wav(&music.join("a/Kiln.wav"), t.tenths);
                    write_wav(&music.join("b/kiln.WAV"), t.tenths);
                }
                "Low Sun" => {
                    write_wav(&music.join("Albums/Low Sun.wav"), t.tenths);
                    write_wav(&music.join("Albums/._Low Sun.wav"), t.tenths);
                }
                _ => write_wav(&music.join(format!("{}.wav", t.title)), t.tenths),
            }
        }
        // rekordbox's four slots: Situation, Mood, Sound, Sub-genre.
        sandbox.four_categories();
        let mut echo = String::new();
        let echo_file = music.join("Echo.wav");
        sandbox.edit(|writer| {
            echo = writer.import_file(&echo_file).unwrap();
            writer.set_rating(&echo, 1).unwrap();
            writer.set_color(&echo, Some("5")).unwrap();
            edit(writer, &music);
        });
        sandbox.sticks = vec![stick.clone()];
        // The service up, so a second client can reach it.
        assert!(sandbox.cli(&["status"]).status.success());
        Self {
            sandbox,
            _dirs: dirs,
            stick,
            music,
            echo,
        }
    }

    fn rebuild(&self, extra: &[&str]) -> common::Run {
        let mut args = vec![
            "--json",
            "library",
            "rebuild-from-stick",
            self.stick.to_str().unwrap(),
            "--music",
            self.music.to_str().unwrap(),
        ];
        args.extend_from_slice(extra);
        self.sandbox.cli(&args)
    }

    fn rebuilt(&self, extra: &[&str]) -> Value {
        let run = self.rebuild(extra);
        assert!(run.status.success(), "{extra:?}: {}", run.stderr);
        run.json()
    }

    fn call(&self, command: &str, args: Value) -> Value {
        self.sandbox.client().call::<Value>(command, args).unwrap()
    }

    /// The tree as `(depth, name, kind)`.
    fn tree(&self) -> Vec<(u64, String, String)> {
        self.call("playlists.tree", json!({}))["playlists"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    p["depth"].as_u64().unwrap(),
                    p["name"].as_str().unwrap().to_owned(),
                    p["kind"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    fn playlist_id(&self, name: &str) -> String {
        let tree = self.call("playlists.tree", json!({}));
        tree["playlists"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap_or_else(|| panic!("no playlist {name}: {tree}"))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn titles_in(&self, name: &str) -> Vec<String> {
        self.titles_of(&self.playlist_id(name))
    }

    /// The tree as `(depth, name, id)`.
    fn tree_ids(&self) -> Vec<(u64, String, String)> {
        self.call("playlists.tree", json!({}))["playlists"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                (
                    p["depth"].as_u64().unwrap(),
                    p["name"].as_str().unwrap().to_owned(),
                    p["id"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    fn titles_of(&self, id: &str) -> Vec<String> {
        self.call("playlists.tracks", json!({"id": id}))["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["title"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Every track of the collection by title.
    fn collection(&self) -> BTreeMap<String, Value> {
        let list = self.call("tracks.list", json!({"limit": 100}));
        list["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                let id = t["id"].as_str().unwrap();
                let full = self.call("tracks.get", json!({"id": id}));
                (full["title"].as_str().unwrap().to_owned(), full)
            })
            .collect()
    }

    fn runs(&self) -> Vec<Value> {
        self.call("runs.list", json!({}))["runs"]
            .as_array()
            .unwrap()
            .clone()
    }
}

/// The file called `name` somewhere under `root`.
fn find_file(root: &Path, name: &str) -> PathBuf {
    snapshot(root)
        .into_keys()
        .find(|p| p.file_name().is_some_and(|n| n == name))
        .unwrap_or_else(|| panic!("no {name} under {}", root.display()))
}

/// Every file under `root` with its bytes.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.insert(path.clone(), Vec::new());
                stack.push(path);
            } else {
                out.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    out
}

/// A track's MyTags as `(category, tag)`, sorted.
fn tags_of(track: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = track["my_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["category"].as_str().unwrap().to_owned(),
                t["tag"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    out.sort();
    out
}

fn titles(list: &Value) -> Vec<String> {
    let mut out: Vec<String> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap().to_owned())
        .collect();
    out.sort();
    out
}

fn value_of<'a>(track: &'a Value, kind: &str) -> &'a Value {
    track["values"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["value"] == kind)
        .unwrap_or_else(|| panic!("no {kind} in {track}"))
}

#[test]
fn a_dry_run_lists_what_would_be_carried_and_writes_nothing_anywhere() {
    let rig = Rig::new();
    // The service is up and its Sidecar made before the baseline.
    let runs_before = rig.runs();
    let library = rig.sandbox.master_db().parent().unwrap().to_path_buf();
    let library_before = snapshot(&library);
    let sidecar_before = snapshot(&rig.sandbox.sidecar_dir());
    let stick_before = snapshot(&rig.stick);
    let music_before = snapshot(&rig.music);

    let dry = rig.rebuilt(&["--dry-run"]);

    assert_eq!(dry["dry_run"], true);
    assert_eq!(titles(&dry["matched"]), ["Echo", "Low Sun", "Paper"]);
    let unmatched: BTreeMap<String, &Value> = dry["unmatched"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["title"].as_str().unwrap().to_owned(), t))
        .collect();
    assert_eq!(
        unmatched.keys().collect::<Vec<_>>(),
        [
            "Gone",
            "Kiln",
            "Lost",
            "Night Drive Anthem (Extended Mix)",
            "Odd"
        ]
    );
    // Another mix of exactly its size, its name agreeing only in part: not
    // taken without being told to.
    let wrong = unmatched["Night Drive Anthem (Extended Mix)"];
    assert_eq!(wrong["reason"], "uncertain", "{wrong}");
    assert_eq!(
        wrong["candidates"],
        json!([rig.music.join(WRONG_MIX).to_str().unwrap()])
    );
    assert_eq!(unmatched["Lost"]["reason"], "no_file");
    assert_eq!(unmatched["Gone"]["reason"], "name_disagrees");
    assert_eq!(unmatched["Kiln"]["reason"], "ambiguous");
    assert_eq!(unmatched["Kiln"]["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(unmatched["Odd"]["reason"], "different_size");

    let low_sun = dry["matched"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "Low Sun")
        .unwrap();
    assert_eq!(
        low_sun["file"],
        rig.music.join("Albums/Low Sun.wav").to_str().unwrap()
    );
    assert_eq!(low_sun["existing"], Value::Null);
    assert_eq!(value_of(low_sun, "rating")["to"], 5);
    assert_eq!(value_of(low_sun, "rating")["outcome"], "set");
    let echo = dry["matched"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "Echo")
        .unwrap();
    assert_eq!(echo["existing"], rig.echo.as_str());
    assert_eq!(value_of(echo, "rating")["outcome"], "replaced");
    assert_eq!(value_of(echo, "rating")["from"], 1);
    assert_eq!(value_of(echo, "colour")["outcome"], "kept");
    assert_eq!(value_of(low_sun, "date_added")["outcome"], "set");
    assert_eq!(value_of(low_sun, "date_added")["to"], LOW_SUN_ADDED);
    assert_eq!(value_of(echo, "date_added")["outcome"], "replaced");
    assert_eq!(value_of(echo, "date_added")["to"], ECHO_ADDED);

    let playlists: Vec<(String, String)> = dry["playlists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["path"].as_str().unwrap().to_owned(),
                p["action"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        playlists,
        [
            ("Sets".to_owned(), "create".to_owned()),
            ("Sets/Friday".to_owned(), "create".to_owned()),
            ("Sets/Friday".to_owned(), "create".to_owned()),
            ("Warm Up".to_owned(), "create".to_owned()),
        ]
    );
    let friday = &dry["playlists"][1];
    assert_eq!(friday["tracks"], 3, "Low Sun twice");
    assert_eq!(friday["left_out"], json!(["Kiln"]));

    let categories: BTreeMap<String, &Value> = dry["my_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap().to_owned(), c))
        .collect();
    assert!(categories["Situation"]["library_category"].is_string());
    let actions: Vec<(String, String)> = categories["Situation"]["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["name"].as_str().unwrap().to_owned(),
                t["action"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        actions,
        [
            ("Peak".to_owned(), "exists".to_owned()),
            ("Warm-up".to_owned(), "exists".to_owned()),
            ("Dark".to_owned(), "create".to_owned()),
        ]
    );
    // By slot: each Stick category takes the Library's category in its
    // place, renamed when the names differ.
    let slots: Vec<(String, u64, String, bool)> = dry["my_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["name"].as_str().unwrap().to_owned(),
                c["slot"].as_u64().unwrap(),
                c["library_name"].as_str().unwrap().to_owned(),
                c["rename"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        slots,
        [
            ("Situation".to_owned(), 1, "Situation".to_owned(), false),
            ("Vibe".to_owned(), 2, "Mood".to_owned(), true),
            ("Mood".to_owned(), 3, "Sound".to_owned(), true),
        ]
    );
    assert_eq!(categories["Vibe"]["tags"][0]["action"], "create");
    assert_eq!(categories["Mood"]["tags"][0]["name"], "Calm");
    let not_carried = dry["not_carried"].to_string();
    assert!(!not_carried.contains("MyTag"), "{not_carried}");
    for word in ["cues", "grids", "history"] {
        assert!(not_carried.contains(word), "{word} in {not_carried}");
    }
    assert!(!not_carried.contains("date added"), "{not_carried}");
    let carried = &dry["values"];
    assert_eq!(carried["date_added"], 2);
    assert_eq!(carried["rating"], 3);
    assert_eq!(carried["my_tags"], 3);
    assert_eq!(carried["analysis"], 2, "Low Sun and Echo");
    assert_eq!(value_of(low_sun, "analysis")["outcome"], "set");

    assert_eq!(rig.runs(), runs_before, "a dry run takes no Run");
    assert_eq!(
        snapshot(&library),
        library_before,
        "the Library is unchanged"
    );
    assert_eq!(
        snapshot(&rig.sandbox.sidecar_dir()),
        sidecar_before,
        "the Sidecar is unchanged"
    );
    assert_eq!(snapshot(&rig.stick), stick_before, "the Stick is unchanged");
    assert_eq!(
        snapshot(&rig.music),
        music_before,
        "the music folder is unchanged"
    );
    assert_eq!(rig.collection().len(), 1);
}

#[test]
fn applying_links_the_tracks_carries_their_values_and_rebuilds_the_playlists_in_one_import_run() {
    let rig = Rig::new();
    let runs_before = rig.runs().len();
    let mut watcher = rig.sandbox.client();
    watcher.subscribe().unwrap();

    let applied = rig.rebuilt(&["--source", "agent:rebuilder"]);
    assert_eq!(applied["dry_run"], false);
    assert!(applied["generation"].is_u64(), "{applied}");

    let collection = rig.collection();
    assert_eq!(
        collection.keys().collect::<Vec<_>>(),
        ["Echo", "Low Sun", "Paper (Original Mix)"],
        "only matched tracks, Echo once"
    );
    let low_sun = &collection["Low Sun"];
    assert_eq!(
        low_sun["location"],
        rig.music.join("Albums/Low Sun.wav").to_str().unwrap(),
        "linked, not copied"
    );
    assert_eq!(low_sun["rating"], 5);
    assert_eq!(low_sun["colour_id"], 3);
    assert_eq!(low_sun["comment"], "opener");
    assert_eq!(low_sun["date_added"], LOW_SUN_ADDED, "not today");
    assert_eq!(collection["Echo"]["date_added"], ECHO_ADDED);
    assert_eq!(low_sun["bpm"], 120.0);
    assert_eq!(
        collection["Paper (Original Mix)"]["comment"], "",
        "the Stick's empty comment replaces the file's own"
    );
    assert_eq!(
        tags_of(low_sun),
        [("Situation", "Peak"), ("Vibe", "Dark")].map(|(c, t)| (c.to_owned(), t.to_owned()))
    );
    assert_eq!(
        tags_of(&collection["Paper (Original Mix)"]),
        [("Mood", "Calm"), ("Situation", "Dark")].map(|(c, t)| (c.to_owned(), t.to_owned())),
        "made in their categories"
    );
    let names: Vec<String> = rig.call("mytags.list", json!({}))["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        names,
        ["Situation", "Vibe", "Mood", "Sub-genre"],
        "renamed by slot"
    );
    let echo = &collection["Echo"];
    assert_eq!(echo["id"], rig.echo.as_str());
    assert_eq!(
        echo["rating"], 2,
        "the Stick's rating replaces the Library's"
    );
    let echo_tags: Vec<&str> = echo["my_tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["tag"].as_str().unwrap())
        .collect();
    assert_eq!(echo_tags, ["Warm-up"]);

    assert_eq!(
        rig.tree(),
        [
            (1, "Sets".to_owned(), "folder".to_owned()),
            (2, "Friday".to_owned(), "playlist".to_owned()),
            (2, "Friday".to_owned(), "playlist".to_owned()),
            (1, "Warm Up".to_owned(), "playlist".to_owned()),
        ]
    );
    let ids = rig.tree_ids();
    assert_eq!(
        rig.titles_of(&ids[1].2),
        ["Low Sun", "Paper (Original Mix)", "Low Sun"],
        "the repeated entry is kept"
    );
    assert_eq!(rig.titles_of(&ids[2].2), ["Echo"]);
    assert_eq!(rig.titles_in("Warm Up"), ["Echo", "Low Sun"]);

    // Cues, loops and the grid came with the Stick's analysis files.
    let location = rig.sandbox.location().clone();
    let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    for (title, ext, analysis) in [
        ("Low Sun", true, &LOW_SUN_ANALYSIS),
        ("Echo", false, &ECHO_ANALYSIS),
    ] {
        let id = collection[title]["id"].as_str().unwrap().to_owned();
        let mut stmt = db
            .connection()
            .prepare("SELECT InMsec, OutMsec, Kind FROM djmdCue WHERE ContentID = ?1 AND rb_local_deleted = 0 ORDER BY InMsec")
            .unwrap();
        let cues: Vec<(i64, Option<i64>, i64)> = stmt
            .query_map([&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            cues,
            [
                (i64::from(analysis.hot), None, 1),
                (
                    i64::from(analysis.loop_in),
                    Some(i64::from(analysis.loop_out)),
                    0
                )
            ],
            "{title}: its own hot cue and memory loop"
        );
        let path: String = db
            .connection()
            .query_row(
                "SELECT AnalysisDataPath FROM djmdContent WHERE ID = ?1",
                [&id],
                |r| r.get(0),
            )
            .unwrap();
        let dat_file = rbl_anlz::resolve(&location.share_root, &path);
        let dat = rbl_anlz::Anlz::read(&dat_file).unwrap();
        assert_eq!(
            dat.beat_grid().unwrap(),
            beats(analysis),
            "{title}: its own grid from the Stick"
        );
        assert_eq!(
            rbl_anlz::sibling(&dat_file, "EXT").exists(),
            ext,
            "{title}: its .EXT"
        );
        assert_eq!(collection[title]["analysed"], true, "{title}");
    }
    let echo_values = applied["matched"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "Echo")
        .unwrap();
    assert_eq!(
        value_of(echo_values, "analysis")["outcome"],
        "set",
        "Echo had none of its own"
    );

    // A backup first, named in the answer and in the Run.
    let backup = applied["large_run"]["backup"]["path"]
        .as_str()
        .unwrap_or_else(|| panic!("a backup: {applied}"))
        .to_owned();
    assert!(Path::new(&backup).exists(), "{backup}");
    assert_eq!(applied["complete"], true);

    // One Run, an import, under the caller's source.
    let runs = rig.runs();
    assert_eq!(runs.len(), runs_before + 1, "{runs:#?}");
    assert_eq!(
        runs[0]["source"],
        json!({"kind": "agent", "name": "rebuilder"})
    );
    assert!(runs[0]["changes"].as_u64().unwrap() > 0, "{:#?}", runs[0]);
    let shown = rig.call("runs.show", json!({"id": runs[0]["id"], "limit": 500}));
    assert!(
        shown.to_string().contains(&backup),
        "the Run names the backup: {shown}"
    );

    // One change for the whole rebuild.
    let first = watcher
        .next_event(Duration::from_secs(5))
        .unwrap()
        .expect("a change");
    assert_eq!(first.event, "library_changed");
    assert!(
        watcher
            .next_event(Duration::from_millis(300))
            .unwrap()
            .is_none(),
        "a single coalesced change"
    );

    // A second rebuild duplicates nothing.
    let again = rig.rebuilt(&[]);
    let actions: Vec<&str> = again["playlists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["reuse", "replace", "replace", "replace"]);
    assert_eq!(rig.collection().len(), 3);
    assert_eq!(rig.tree_ids(), ids, "the same nodes, each used once");
    assert_eq!(
        rig.titles_of(&ids[1].2),
        ["Low Sun", "Paper (Original Mix)", "Low Sun"]
    );
    assert_eq!(rig.titles_of(&ids[2].2), ["Echo"], "not the first Friday's");
}

#[test]
fn an_older_stick_library_carries_dates_and_an_earlier_date_here_is_kept() {
    let rig = Rig::with_library(|writer, music| {
        let echo = writer
            .track_id_at(&music.join("Echo.wav"))
            .unwrap()
            .unwrap();
        writer
            .set_dates_added_with_undo(&[(echo, "2017-01-02".into())])
            .unwrap();
    });
    // Only the older of the Stick's two libraries (`export.pdb`).
    std::fs::remove_file(find_file(&rig.stick, "exportLibrary.db")).unwrap();
    let applied = rig.rebuilt(&[]);
    assert_eq!(applied["format"], "device_library");
    let echo = applied["matched"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "Echo")
        .unwrap();
    assert_eq!(value_of(echo, "date_added")["outcome"], "kept");
    let collection = rig.collection();
    assert_eq!(collection["Low Sun"]["date_added"], LOW_SUN_ADDED);
    assert_eq!(collection["Echo"]["date_added"], "2017-01-02");
}

#[test]
fn under_library_protection_applying_is_refused_and_writes_nothing() {
    let rig = Rig::new();
    assert!(rig.sandbox.cli(&["protection", "on"]).status.success());
    let runs_before = rig.runs();
    let library = rig.sandbox.master_db().parent().unwrap().to_path_buf();
    let library_before = snapshot(&library);

    let run = rig.rebuild(&[]);
    assert!(!run.status.success());
    assert_eq!(
        run.error_json()["error"]["code"],
        "library_protected",
        "{}",
        run.stderr
    );

    assert_eq!(snapshot(&library), library_before);
    assert_eq!(rig.runs(), runs_before);
    assert_eq!(rig.collection().len(), 1);
    assert!(rig.tree().is_empty());
    // The dry run is a read, and still answers.
    assert_eq!(
        rig.rebuilt(&["--dry-run"])["matched"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn the_stick_is_only_read_locked_or_unlocked() {
    let rig = Rig::new();
    let before = snapshot(&rig.stick);
    rig.rebuilt(&["--dry-run"]);
    rig.rebuilt(&[]);
    assert_eq!(
        snapshot(&rig.stick),
        before,
        "locked: byte for byte as it was"
    );

    // The test plays the DJ, unlocking the Stick by name.
    let run = rig.sandbox.cli(&[
        "stick",
        "unlock",
        rig.stick.to_str().unwrap(),
        "--name",
        "GIG",
    ]);
    assert!(run.status.success(), "{}", run.stderr);
    let unlocked = snapshot(&rig.stick);
    rig.rebuilt(&["--dry-run"]);
    rig.rebuilt(&[]);
    assert_eq!(
        snapshot(&rig.stick),
        unlocked,
        "unlocked: byte for byte as it was"
    );
    assert_eq!(unlocked, before, "unlocking wrote nothing to it either");
}

#[test]
fn a_folder_that_is_not_a_stick_is_reported_and_nothing_is_written() {
    let rig = Rig::new();
    let empty = rig.sandbox.path().join("not-a-stick");
    std::fs::create_dir_all(&empty).unwrap();
    let run = rig.sandbox.cli(&[
        "--json",
        "library",
        "rebuild-from-stick",
        empty.to_str().unwrap(),
        "--music",
        rig.music.to_str().unwrap(),
    ]);
    assert!(!run.status.success());
    assert_eq!(
        run.error_json()["error"]["code"],
        "stick_unreadable",
        "{}",
        run.stderr
    );
    assert_eq!(rig.collection().len(), 1);
}

#[test]
fn a_retagged_file_is_linked_by_its_name_only_when_accepted() {
    let rig = Rig::new();
    let applied = rig.rebuilt(&["--accept-retagged"]);
    let odd = applied["matched"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "Odd")
        .unwrap_or_else(|| panic!("Odd linked: {applied}"));
    assert_eq!(odd["retagged"], true);
    assert_eq!(odd["file"], rig.music.join("Odd.wav").to_str().unwrap());
    let unmatched: Vec<&str> = applied["unmatched"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    assert!(!unmatched.contains(&"Odd"), "{unmatched:?}");
    assert!(rig.collection().contains_key("Odd"));
    assert_eq!(rig.titles_in("Warm Up"), ["Echo", "Odd", "Low Sun"]);
}

#[test]
fn an_uncertain_match_is_linked_only_when_accepted() {
    let rig = Rig::new();
    let applied = rig.rebuilt(&["--accept-uncertain"]);
    let wrong = applied["matched"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "Night Drive Anthem (Extended Mix)")
        .unwrap_or_else(|| panic!("linked when accepted: {applied}"));
    assert_eq!(wrong["uncertain"], true);
    assert_eq!(wrong["file"], rig.music.join(WRONG_MIX).to_str().unwrap());
}

#[test]
fn the_tree_takes_the_sticks_order_and_each_existing_node_is_used_once() {
    // The Library already has the Stick's nodes, in another order, and one
    // of its own: Warm Up, Mine, then Sets holding two Fridays.
    let mut before = Vec::new();
    let rig = Rig::with_library(|writer, _| {
        let warm_up = writer.create_playlist("Warm Up", "root").unwrap();
        let mine = writer.create_playlist("Mine", "root").unwrap();
        let sets = writer.create_folder("Sets", "root").unwrap();
        let first = writer.create_playlist("Friday", &sets).unwrap();
        let second = writer.create_playlist("Friday", &sets).unwrap();
        before = vec![sets, first, second, warm_up, mine];
    });
    let applied = rig.rebuilt(&[]);
    let actions: Vec<&str> = applied["playlists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["reuse", "replace", "replace", "replace"]);
    let tree = rig.tree_ids();
    assert_eq!(
        tree.iter()
            .map(|(depth, name, _)| (*depth, name.as_str()))
            .collect::<Vec<_>>(),
        [
            (1, "Sets"),
            (2, "Friday"),
            (2, "Friday"),
            (1, "Warm Up"),
            (1, "Mine")
        ],
        "the Stick's order, then the Library's own"
    );
    assert_eq!(
        tree.iter().map(|(_, _, id)| id.clone()).collect::<Vec<_>>(),
        before,
        "each existing node used once, in order"
    );
    assert_eq!(
        rig.titles_of(&before[1]),
        ["Low Sun", "Paper (Original Mix)", "Low Sun"]
    );
    assert_eq!(rig.titles_of(&before[2]), ["Echo"]);

    // Again: nothing changes.
    rig.rebuilt(&[]);
    assert_eq!(rig.tree_ids(), tree);
    assert_eq!(rig.titles_of(&before[2]), ["Echo"]);
}

#[test]
fn without_a_backup_applying_is_refused_and_writes_nothing() {
    let rig = Rig::new();
    // The DJ's backup folder is inside what a backup reads (the Sidecar):
    // no backup can be taken.
    let library = rig.sandbox.master_db().parent().unwrap().to_path_buf();
    let folder = rig.sandbox.sidecar_dir().join("backups");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        rig.sandbox.state_dir().join(rbl_backup::DESTINATION_FILE),
        serde_json::to_vec(&folder).unwrap(),
    )
    .unwrap();
    let runs_before = rig.runs();
    let library_before = snapshot(&library);

    let run = rig.rebuild(&[]);
    assert!(!run.status.success(), "{}", run.stdout);
    assert_eq!(
        run.error_json()["error"]["code"],
        "run_backup_failed",
        "{}",
        run.stderr
    );
    assert_eq!(snapshot(&library), library_before);
    assert_eq!(rig.runs(), runs_before);
    assert_eq!(rig.collection().len(), 1);
}

/// What the Library holds after a rebuild, without identifiers: each
/// track's values, cues and grid; the tree with each playlist's titles; the
/// My Tag categories with their tags.
fn digest(rig: &Rig) -> Value {
    let location = rig.sandbox.location().clone();
    let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    let mut tracks = serde_json::Map::new();
    for (title, track) in rig.collection() {
        let id = track["id"].as_str().unwrap();
        let mut stmt = db
            .connection()
            .prepare("SELECT InMsec, OutMsec, Kind FROM djmdCue WHERE ContentID = ?1 AND rb_local_deleted = 0 ORDER BY InMsec")
            .unwrap();
        let cues: Vec<(i64, Option<i64>, i64)> = stmt
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let path: Option<String> = db
            .connection()
            .query_row(
                "SELECT AnalysisDataPath FROM djmdContent WHERE ID = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        let grid = path.filter(|p| !p.is_empty()).map(|p| {
            let dat = rbl_anlz::Anlz::read(&rbl_anlz::resolve(&location.share_root, &p)).unwrap();
            format!("{:?}", dat.beat_grid())
        });
        tracks.insert(
            title,
            json!({
                "rating": track["rating"], "colour": track["colour_id"], "comment": track["comment"],
                "bpm": track["bpm"], "key": track["key"], "analysed": track["analysed"],
                "added": track["date_added"], "tags": tags_of(&track), "cues": cues, "grid": grid,
            }),
        );
    }
    let tree: Vec<Value> = rig
        .tree_ids()
        .into_iter()
        .map(|(depth, name, id)| json!([depth, name, rig.titles_of(&id)]))
        .collect();
    let tags: Vec<Value> = rig.call("mytags.list", json!({}))["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let names: Vec<&str> = c["tags"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap())
                .collect();
            json!([c["name"], names])
        })
        .collect();
    json!({"tracks": tracks, "tree": tree, "tags": tags})
}

#[test]
fn an_apply_cut_off_after_any_step_is_finished_by_running_it_again() {
    let clean = Rig::new();
    clean.rebuilt(&[]);
    let expected = digest(&clean);
    for step in [
        "temporary_names",
        "category_names",
        "tags",
        "imports",
        "analysis_files",
        "values",
        "playlists",
        "order",
    ] {
        let rig = Rig::new();
        let cut = rig.call(
            "library.rebuild_from_stick",
            json!({"stick": rig.stick, "music": rig.music, "fail_after": step}),
        );
        assert_eq!(cut["complete"], false, "{step}: {cut}");
        let incomplete = cut["incomplete"].to_string();
        assert!(
            incomplete.contains("run again") && incomplete.contains("backup"),
            "{step}: says what to do: {incomplete}"
        );
        let finished = rig.rebuilt(&[]);
        assert_eq!(finished["complete"], true, "{step}: {finished}");
        assert_eq!(
            digest(&rig),
            expected,
            "{step}: the same Library as an uncut rebuild"
        );
    }
}

#[test]
fn rebuilt_tags_reach_intake_in_stick_order_with_unused_library_tags_last() {
    let rig = Rig::with_library(|writer, _| {
        let categories = rbl_db::export_info::my_tags(writer.library().connection()).unwrap();
        let category = categories.iter().find(|row| row.attribute == 1).unwrap();
        let tag = writer.create_my_tag(&category.id).unwrap();
        writer.rename_my_tag(&tag.id, "Unused starter").unwrap();
    });
    rig.rebuilt(&[]);
    let panel = rig.call("intake.tag_panel", json!({}));
    let tags = panel["dimensions"][0]["tags"].as_array().unwrap();
    let names: Vec<_> = tags.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        &names[..3],
        &["Peak", "Warm-up", "Dark"],
        "source sequence, not alphabetic or map iteration order"
    );
    assert!(
        tags.last()
            .is_some_and(|t| t["unused"] == true && t["name"] == "Unused starter"),
        "Library-only unused vocabulary is identified"
    );
    rig.rebuilt(&[]);
    assert_eq!(
        rig.call("intake.tag_panel", json!({}))["dimensions"][0]["tags"],
        panel["dimensions"][0]["tags"]
    );
    let collection = rig.collection();
    let first = collection.values().next().unwrap()["id"].as_str().unwrap();
    let other = collection.values().last().unwrap()["id"].as_str().unwrap();
    let before = rig.call("intake.tag_panel", json!({"id": other}));
    let dimension = panel["dimensions"][0]["id"].as_str().unwrap();
    let unused = tags.last().unwrap()["id"].as_str().unwrap();
    let edit = rig.sandbox.cli(&[
        "--json", "intake", "tag", first, dimension, unused, "--source", "dj",
    ]);
    assert!(edit.status.success(), "{}", edit.stderr);
    let after = rig.call("intake.tag_panel", json!({"id": other}));
    assert_eq!(before["schema_version"], after["schema_version"]);
    assert_eq!(before["track"]["versions"], after["track"]["versions"]);
    assert_eq!(
        after["dimensions"][0]["tags"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["unused"],
        false
    );
}

/// Review 2.3: a rebuild that also puts a category's tags in the Stick's
/// order (the Library had a tag of its own there) records every result at
/// the Ledger id reserved when it was written: none is stamped
/// `order_unavailable` with an id assigned later, and there is no warning.
#[test]
fn a_rebuild_that_reorders_a_category_records_every_result_in_order() {
    let rig = Rig::with_library(|writer, _| {
        let categories = rbl_db::export_info::my_tags(writer.library().connection()).unwrap();
        for category in categories.iter().filter(|row| row.attribute == 1) {
            let tag = writer.create_my_tag(&category.id).unwrap();
            writer
                .rename_my_tag(&tag.id, &format!("Starter {}", category.id))
                .unwrap();
        }
    });
    let rebuilt = rig.rebuilt(&[]);
    assert_eq!(rebuilt["complete"], true, "{rebuilt}");
    assert!(
        rebuilt["recording_warning"].is_null(),
        "{}",
        rebuilt["recording_warning"]
    );
    let runs = rig.runs();
    assert_eq!(runs.len(), 1, "{runs:#?}");
    let shown = rig.call("runs.show", json!({"id": runs[0]["id"], "limit": 500}));
    let text = shown.to_string();
    assert!(
        text.contains("my_tag_category") && text.contains("\"order\""),
        "the rebuild reordered a category: {text}"
    );
    assert!(!text.contains("order_unavailable"), "{text}");
}

#[test]
fn review_rebuild_ceiling_counts_matches_not_unrelated_library_tracks() {
    let rig = Rig::with_library(|writer, music| {
        writer.import_file(&music.join("Stranger.wav")).unwrap();
        writer.import_file(&music.join("Odd.wav")).unwrap();
    });
    let mut client = rig.sandbox.client();
    let preview: Value = client
        .call(
            "library.rebuild_from_stick",
            json!({"stick":rig.stick,"music":rig.music,"dry_run":true}),
        )
        .unwrap();
    let count = preview["matched"].as_array().unwrap().len();
    let snapshot: Value = client.call("mcp.snapshot", json!({})).unwrap();
    let result: Value = client.call("library.rebuild_from_stick", json!({"stick":rig.stick,"music":rig.music,"_mcp_guard":{"generation":snapshot["generation"],"max":count}})).unwrap();
    assert_eq!(result["matched"].as_array().unwrap().len(), count);
}

#[test]
fn rebuild_carries_stick_artwork_into_the_library_share_tree_and_keeps_it_on_repeat() {
    let rig = Rig::new();
    let dry = rig.rebuilt(&["--dry-run"]);
    assert!(dry["matched"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["values"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["value"] == "artwork" && v["outcome"] == "set")));
    rig.rebuilt(&[]);
    let image = || {
        let db = rbl_db::Library::open(rig.sandbox.location().clone(), rbl_db::OpenMode::ReadOnly)
            .unwrap();
        db.connection()
            .query_row(
                "SELECT ImagePath FROM djmdContent WHERE Title = 'Low Sun'",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    };
    let relative = image();
    assert!(relative.starts_with("/PIONEER/Artwork/"));
    let file = rbl_anlz::resolve(&rig.sandbox.location().share_root, &relative);
    assert!(file.is_file());
    assert!(file.with_file_name("artwork_s.jpg").is_file());
    rig.rebuilt(&[]);
    assert_eq!(
        image(),
        relative,
        "repeat rebuild preserves existing artwork"
    );
}

#[test]
fn embedded_artwork_fill_is_dry_first_protected_recorded_and_never_overwrites() {
    use lofty::{
        config::WriteOptions,
        picture::{MimeType, Picture, PictureType},
        prelude::TagExt,
        tag::{Tag, TagType},
    };
    let sandbox = Sandbox::empty();
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join("embedded.wav");
    write_wav(&audio, 10);
    let mut tag = Tag::new(TagType::Id3v2);
    tag.push_picture(Picture::new_unchecked(
        PictureType::CoverFront,
        Some(MimeType::Jpeg),
        None,
        include_bytes!("../../../rbl-db/examples/e2e_fixture_artwork.jpg").to_vec(),
    ));
    tag.save_to_path(&audio, WriteOptions::default()).unwrap();
    let second_audio = dir.path().join("second.wav");
    std::fs::copy(&audio, &second_audio).unwrap();
    let mut second_id = String::new();
    let mut id = String::new();
    sandbox.edit(|w| {
        id = w.import_file(&audio).unwrap();
        second_id = w.import_file(&second_audio).unwrap();
    });
    let image = || {
        let db =
            rbl_db::Library::open(sandbox.location().clone(), rbl_db::OpenMode::ReadOnly).unwrap();
        db.connection()
            .query_row(
                "SELECT COALESCE(ImagePath, '') FROM djmdContent WHERE ID = ?1",
                [&id],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    };
    let dry = sandbox.cli(&["--json", "tracks", "artwork", "fill", &id, &second_id]);
    assert!(dry.status.success(), "{}", dry.stderr);
    assert_eq!(dry.json()["tracks"][0]["outcome"], "would_fill");
    assert!(image().is_empty());
    sandbox.protect(true);
    let refused = sandbox.cli(&[
        "--json", "tracks", "artwork", "fill", &id, &second_id, "--apply",
    ]);
    assert!(!refused.status.success());
    assert!(image().is_empty());
    sandbox.protect(false);
    let mut watcher = sandbox.client();
    watcher.subscribe().unwrap();
    let done = sandbox.cli(&[
        "--json",
        "tracks",
        "--source",
        "agent:cover-test",
        "artwork",
        "fill",
        &id,
        &second_id,
        "--apply",
    ]);
    assert!(done.status.success(), "{}", done.stderr);
    assert_eq!(done.json()["filled"], 2);
    assert!(watcher
        .next_event(Duration::from_secs(2))
        .unwrap()
        .is_some());
    let path = image();
    assert!(rbl_anlz::resolve(&sandbox.location().share_root, &path).is_file());
    let repeated = sandbox.cli(&[
        "--json", "tracks", "artwork", "fill", &id, &second_id, "--apply",
    ]);
    assert!(repeated.status.success());
    assert_eq!(repeated.json()["tracks"][0]["outcome"], "kept");
    assert_eq!(image(), path);
    let runs: Value = sandbox.client().call("runs.list", json!({})).unwrap();
    assert!(runs.to_string().contains("cover-test"), "{runs}");
    assert_eq!(
        runs["runs"].as_array().unwrap().len(),
        1,
        "one Run for the batch; dry-run and repeats record nothing"
    );
}
