#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::assert_is_empty
)]

use super::*;

struct World {
    _dir: tempfile::TempDir,
    data: PathBuf,
    /// Stands in for the remote mount.
    drive: PathBuf,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let drive = dir.path().join("drive");
    std::fs::create_dir_all(drive.join("DJ")).unwrap();
    World {
        data,
        drive,
        _dir: dir,
    }
}

impl World {
    fn original(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.drive.join("DJ").join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }
}

fn copy(store: &Store, original: &str) -> Entry {
    store.copy(original, &mut |_, _| true).unwrap()
}

#[test]
fn a_copy_is_resolved_in_place_of_its_original_and_keeps_its_name_and_time() {
    let world = world();
    let store = Store::open(&world.data);
    let original = world.original("Song One.mp3", b"audio bytes");
    assert_eq!(store.resolve(&original), None);
    assert!(store.queue(&original));
    assert_eq!(store.state(&original), State::Copying);

    let entry = copy(&store, &original);
    let resolved = store.resolve(&original).unwrap();
    assert!(resolved.starts_with(world.data.join(FOLDER)));
    assert_eq!(resolved.file_name().unwrap(), "Song One.mp3");
    assert_eq!(std::fs::read(&resolved).unwrap(), b"audio bytes");
    assert_eq!(
        std::fs::metadata(&resolved).unwrap().modified().unwrap(),
        std::fs::metadata(&original).unwrap().modified().unwrap(),
        "the copy carries the original's modification time"
    );
    assert_eq!(entry.size, 11);
    assert_eq!(store.state(&original), State::Offline);
    assert_eq!(
        store.usage(),
        Usage {
            count: 1,
            bytes: 11
        }
    );
    assert_eq!(readable_with(&store, Path::new(&original)), resolved);
}

fn readable_with(store: &Store, original: &Path) -> PathBuf {
    store
        .resolve_path(original)
        .unwrap_or_else(|| original.to_owned())
}

/// The review's rule: a track with a good copy is read with its mount
/// gone. The original's folder vanishing stands in for a mount that does
/// not answer; resolving never looks there.
#[test]
fn a_copy_resolves_without_its_original_being_there() {
    let world = world();
    let store = Store::open(&world.data);
    let original = world.original("a.flac", b"flac");
    copy(&store, &original);
    std::fs::remove_dir_all(&world.drive).unwrap();
    assert!(store.resolve(&original).is_some());
    // And a fresh process, reading the manifest, says the same.
    store.flush().unwrap();
    let other = Store::open(&world.data);
    assert!(other.resolve(&original).is_some());
}

#[test]
fn another_process_sees_the_manifest_and_settings_this_one_writes() {
    let world = world();
    let window = Store::open(&world.data);
    let service = Store::open(&world.data);
    let original = world.original("b.mp3", b"bee");
    assert_eq!(service.resolve(&original), None);
    copy(&window, &original);
    window.flush().unwrap();
    assert!(service.resolve(&original).is_some());

    let chosen = world.data.join("elsewhere");
    window
        .set_settings(&Settings {
            folder: Some(chosen.clone()),
            keep_all: true,
        })
        .unwrap();
    assert_eq!(service.folder(), chosen);
    assert!(service.settings().keep_all);
    assert_eq!(
        service.resolve(&original),
        None,
        "the new folder holds no copies yet"
    );
    window.set_settings(&Settings::default()).unwrap();
    assert!(
        service.resolve(&original).is_some(),
        "back in the default folder"
    );
}

#[test]
fn a_relative_folder_is_refused() {
    let world = world();
    let store = Store::open(&world.data);
    assert!(store
        .set_settings(&Settings {
            folder: Some(PathBuf::from("rel/dir")),
            keep_all: false
        })
        .is_err());
}

#[test]
fn removing_a_copy_removes_its_file_and_its_record() {
    let world = world();
    let store = Store::open(&world.data);
    let original = world.original("c.mp3", b"sea");
    copy(&store, &original);
    let resolved = store.resolve(&original).unwrap();
    assert!(store.remove(&original).unwrap());
    assert!(!resolved.exists());
    assert!(!resolved.parent().unwrap().exists());
    assert_eq!(store.resolve(&original), None);
    assert!(!store.remove(&original).unwrap());
    assert_eq!(Store::open(&world.data).resolve(&original), None);
}

#[test]
fn a_copy_whose_file_is_gone_or_short_is_no_copy() {
    let world = world();
    let store = Store::open(&world.data);
    let original = world.original("d.mp3", b"dee dee");
    copy(&store, &original);
    let resolved = store.resolve(&original).unwrap();
    std::fs::write(&resolved, b"de").unwrap();
    assert_eq!(store.resolve(&original), None);
    std::fs::remove_file(&resolved).unwrap();
    assert_eq!(store.resolve(&original), None);
}

#[test]
fn a_cancelled_copy_leaves_nothing_and_the_old_copy_stands() {
    let world = world();
    let store = Store::open(&world.data);
    let original = world.original("e.mp3", b"first");
    copy(&store, &original);
    std::fs::write(&original, b"second take").unwrap();
    let outcome = store.copy(&original, &mut |done, _| done == 0);
    assert!(matches!(outcome, Err(CopyError::Cancelled)), "{outcome:?}");
    let resolved = store.resolve(&original).unwrap();
    assert_eq!(std::fs::read(&resolved).unwrap(), b"first");
    let leftovers: Vec<_> = std::fs::read_dir(resolved.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "{leftovers:?}");
    assert_ne!(store.state(&original), State::Copying);
}

#[test]
fn a_changed_original_is_flagged_stale_and_refreshing_clears_it() {
    let world = world();
    let store = Store::open(&world.data);
    let original = world.original("f.mp3", b"one");
    let other = world.original("g.mp3", b"two");
    copy(&store, &original);
    copy(&store, &other);
    let budget = Duration::from_secs(10);
    assert!(store.check_stale(None, budget).is_empty());

    std::fs::write(&original, b"one, longer now").unwrap();
    assert_eq!(store.check_stale(None, budget), vec![original.clone()]);
    assert_eq!(store.state(&original), State::Stale);
    assert_eq!(store.state(&other), State::Offline);
    // The stale copy is still what is read: nothing is refreshed unasked.
    assert_eq!(
        std::fs::read(store.resolve(&original).unwrap()).unwrap(),
        b"one"
    );
    assert!(store.check_stale(None, budget).is_empty(), "said once");

    copy(&store, &original);
    assert_eq!(store.state(&original), State::Offline);
    assert_eq!(
        std::fs::read(store.resolve(&original).unwrap()).unwrap(),
        b"one, longer now"
    );
}

#[test]
fn an_original_wreckordbox_rewrote_is_not_flagged_while_its_copy_is_made_again() {
    let world = world();
    let store = Store::open(&world.data);
    let original = world.original("h.mp3", b"tags v1");
    copy(&store, &original);
    std::fs::write(&original, b"tags v2!").unwrap();
    assert!(store.rewritten(&original));
    assert!(store.check_stale(None, Duration::from_secs(10)).is_empty());
    assert_eq!(store.state(&original), State::Offline);
    copy(&store, &original);
    std::fs::write(&original, b"changed elsewhere").unwrap();
    assert_eq!(store.check_stale(None, Duration::from_secs(10)).len(), 1);
    assert!(!store.rewritten(&world.original("none.mp3", b"x")));
}

#[test]
fn an_original_whose_mount_does_not_answer_keeps_its_flag_and_holds_no_asker() {
    let world = world();
    let store = Store::open(&world.data);
    let original = world.original("i.mp3", b"eye");
    copy(&store, &original);
    let asked = Instant::now();
    let changed = store.check_stale_with(None, Duration::from_millis(100), |_| {
        std::thread::sleep(Duration::from_secs(3));
        Some((0, 0))
    });
    assert!(changed.is_empty());
    assert!(
        asked.elapsed() < Duration::from_secs(2),
        "{:?}",
        asked.elapsed()
    );
    assert_eq!(store.state(&original), State::Offline);
}

#[test]
fn a_gone_original_does_not_make_its_copy_stale() {
    let world = world();
    let store = Store::open(&world.data);
    let original = world.original("j.mp3", b"jay");
    copy(&store, &original);
    std::fs::remove_file(&original).unwrap();
    assert!(store.check_stale(None, Duration::from_secs(10)).is_empty());
    assert_eq!(store.state(&original), State::Offline);
}

#[test]
fn a_local_original_is_not_applicable_and_an_empty_path_is_local() {
    let world = world();
    let store = Store::open(&world.data);
    // The test machine's temporary folder is on a local disk.
    let original = world.original("k.mp3", b"kay");
    if !treated_as_remote()
        .iter()
        .any(|dir| Path::new(&original).starts_with(dir))
    {
        assert_eq!(store.state(&original), State::Local);
    }
    assert_eq!(store.state(""), State::Local);
    assert_eq!(store.state("relative/path.mp3"), State::Local);
}

#[test]
fn two_originals_with_one_name_get_their_own_copies() {
    let world = world();
    let store = Store::open(&world.data);
    let first = world.original("same.mp3", b"first");
    std::fs::create_dir_all(world.drive.join("Other")).unwrap();
    let second_path = world.drive.join("Other/same.mp3");
    std::fs::write(&second_path, b"second").unwrap();
    let second = second_path.to_string_lossy().into_owned();
    copy(&store, &first);
    copy(&store, &second);
    assert_eq!(
        std::fs::read(store.resolve(&first).unwrap()).unwrap(),
        b"first"
    );
    assert_eq!(
        std::fs::read(store.resolve(&second).unwrap()).unwrap(),
        b"second"
    );
}

#[test]
fn the_manifest_is_written_whole_and_survives_a_reopen() {
    let world = world();
    let store = Store::open(&world.data);
    let originals: Vec<String> = (0..5)
        .map(|n| world.original(&format!("{n}.mp3"), format!("audio {n}").as_bytes()))
        .collect();
    for original in &originals {
        copy(&store, original);
    }
    store.flush().unwrap();
    let text = std::fs::read_to_string(world.data.join(FOLDER).join(MANIFEST_FILE)).unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(manifest["copies"].as_object().unwrap().len(), 5);
    let reopened = Store::open(&world.data);
    for original in &originals {
        assert!(reopened.resolve(original).is_some());
    }
    assert_eq!(reopened.usage().count, 5);
    // No partial files are left in the folder.
    for entry in std::fs::read_dir(world.data.join(FOLDER)).unwrap() {
        let entry = entry.unwrap();
        if entry.path().is_dir() {
            for inner in std::fs::read_dir(entry.path()).unwrap() {
                let name = inner.unwrap().file_name();
                assert!(!name.to_string_lossy().ends_with(".partial"), "{name:?}");
            }
        }
    }
}
