//! A copy of the Library at the Library core (wbx-689): Library Protection
//! is per Library (off on a new copy, on for the rekordbox Library, never
//! carried from one to the other), and nothing outside the copy is written
//! while its rules hold: a key written into audio files is refused there,
//! and allowed once the DJ made the copy their Library and on the rekordbox
//! Library. A relocate changes only the copy's own database. Throwaway
//! fixture Libraries, no window.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::sync::atomic::AtomicBool;

use rbl_db::library_copy::{self, make_copy, refused_outside};
use rbl_db::LibraryLocation;
use rbl_library::history::{LibraryEdit, TRACK_EDIT};
use rbl_library::{protection, History, LibraryCore, NoHost, Touched, KEY_TAG_WRITE};

fn load(core: &LibraryCore, location: &LibraryLocation) {
    let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
    let (library, _) = rbl_index::load(&db).unwrap();
    core.set_library(
        &NoHost,
        library,
        false,
        db.schema().db_version,
        0,
        location.clone(),
    );
}

/// The rekordbox Library in `root/real`, and a copy of it made as the
/// window makes one: its Library Protection recorded off before it is
/// published.
fn real_and_copy(root: &Path) -> (LibraryLocation, LibraryLocation) {
    let real =
        rbl_db::fixture::build(&root.join("real"), rbl_db::fixture::Shape::default()).unwrap();
    let copy = make_copy(
        &real,
        &root.join("data"),
        &AtomicBool::new(false),
        |_| {},
        |folder| {
            protection::store(folder, false)
                .map(drop)
                .map_err(rbl_db::DbError::from)
        },
    )
    .unwrap();
    (real, copy)
}

fn rate(core: &LibraryCore, track: &str, stars: u8) -> Result<(), rbl_db::DbError> {
    core.recorded_edit(
        &NoHost,
        Touched::Metadata(vec![track.to_owned()]),
        TRACK_EDIT,
        |w| {
            let (_, recorded) = w.set_rating_with_undo(track, stars)?;
            Ok(((), LibraryEdit::Track(vec![recorded])))
        },
    )
    .map(|_| ())
}

#[test]
fn protection_is_off_on_a_new_copy_on_for_the_real_library_and_never_carried_between_them() {
    let root = tempfile::tempdir().unwrap();
    let (real, copy) = real_and_copy(root.path());
    let state = root.path().join("state");
    let track = rbl_db::fixture::track_id(1);

    let core = LibraryCore::new(&state);
    load(&core, &copy);
    assert!(
        !core.protection().protect_library,
        "a new copy opens unprotected"
    );
    rate(&core, &track, 3).unwrap();

    // The rekordbox Library, never recorded: on by default. (Switching to
    // it turns it on whatever it was: the window's `choose`, tested there.)
    let real_core = LibraryCore::new(&state);
    load(&real_core, &real);
    assert!(real_core.protection().protect_library);
    assert!(matches!(rate(&real_core, &track, 5), Err(e) if protection::refused(&e)));

    // Turning the rekordbox Library's off leaves the copy's alone, and back.
    real_core.set_protection(false).unwrap();
    core.set_protection(true).unwrap();
    assert!(!real_core.protection().protect_library);
    assert!(core.protection().protect_library);
    assert!(!protection::read(&state).protect_library);
    assert!(protection::read(copy.master_db.parent().unwrap()).protect_library);

    // One core moving from the copy to the rekordbox Library follows it,
    // and its watchers hear the rekordbox Library's state.
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = heard.clone();
    core.watch_protection(move |state| {
        kept.lock().unwrap().push(state.protect_library);
        true
    });
    load(&core, &real);
    assert!(!core.protection().protect_library);
    assert_eq!(heard.lock().unwrap().as_slice(), [false]);
}

#[test]
fn a_key_tag_write_is_refused_on_a_copy_and_allowed_once_made_mine_and_on_the_real_library() {
    let root = tempfile::tempdir().unwrap();
    let (real, copy) = real_and_copy(root.path());
    let core = LibraryCore::new(root.path().join("state"));

    load(&core, &copy);
    let refused = core.refuse_outside(KEY_TAG_WRITE).unwrap_err();
    assert!(refused_outside(&refused), "{refused}");
    assert!(
        refused.to_string().contains("copy of your Library"),
        "{refused}"
    );
    // The copy's own database is still written.
    rate(&core, &rbl_db::fixture::track_id(2), 4).unwrap();

    library_copy::make_mine(&copy, "dj").unwrap();
    core.refuse_outside(KEY_TAG_WRITE).unwrap();
    let marker = library_copy::marker(&copy).unwrap().unwrap();
    assert_eq!(marker.made_mine.unwrap().source, "dj");
    assert_eq!(marker.copied_from, real.master_db);

    load(&core, &real);
    core.refuse_outside(KEY_TAG_WRITE).unwrap();
}

#[test]
fn a_relocate_on_a_copy_changes_only_the_copys_database() {
    let root = tempfile::tempdir().unwrap();
    let (real, copy) = real_and_copy(root.path());
    let music = root.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    let audio = music.join("found again.wav");
    std::fs::write(&audio, b"RIFF....WAVE").unwrap();
    let before = std::fs::metadata(&audio).unwrap().modified().unwrap();

    let core = LibraryCore::new(root.path().join("state"));
    load(&core, &copy);
    let track = rbl_db::fixture::track_id(3);
    core.edit(
        &NoHost,
        History::Outside,
        Touched::Metadata(vec![track.clone()]),
        |w| w.relocate(&track, &audio),
    )
    .unwrap();

    let path_in = |location: &LibraryLocation| -> String {
        let db = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadOnly).unwrap();
        db.connection()
            .query_row(
                "SELECT FolderPath FROM djmdContent WHERE ID = ?1",
                [&track],
                |row| row.get(0),
            )
            .unwrap()
    };
    assert_eq!(path_in(&copy), audio.to_string_lossy());
    assert_ne!(
        path_in(&real),
        audio.to_string_lossy(),
        "the rekordbox Library is untouched"
    );
    assert_eq!(std::fs::read(&audio).unwrap(), b"RIFF....WAVE");
    assert_eq!(
        std::fs::metadata(&audio).unwrap().modified().unwrap(),
        before
    );
    assert_eq!(
        std::fs::read_dir(&music).unwrap().count(),
        1,
        "nothing was made beside the audio"
    );
}

/// "Open my real Library (protected)" in the same window: the switch turns
/// the rekordbox Library's protection on in the file, outside the core, and
/// then the Library loads in the same folder the core already followed.
/// The core and its watchers must hear the new state, not keep the old.
#[test]
fn a_load_after_protection_was_turned_on_outside_the_core_tells_watchers() {
    let root = tempfile::tempdir().unwrap();
    let (real, _copy) = real_and_copy(root.path());
    let state = root.path().join("state");
    protection::store(&state, false).unwrap();

    let core = LibraryCore::new(&state);
    assert!(!core.protection().protect_library);
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = heard.clone();
    core.watch_protection(move |state| {
        kept.lock()
            .unwrap()
            .push((state.protect_library, state.revision));
        true
    });

    // The window's `protect_real`, then the load.
    let turned = protection::store(&state, true).unwrap();
    load(&core, &real);
    assert!(core.protection().protect_library);
    assert_eq!(
        heard.lock().unwrap().as_slice(),
        [(true, turned.revision)],
        "watchers are told once"
    );

    // Loading again with nothing changed tells nobody.
    load(&core, &real);
    assert_eq!(heard.lock().unwrap().len(), 1);
}

/// The core follows a Library's protection folder before it is loaded
/// (the window hosts the service first): a turn then is kept in the copy's
/// folder, never in the shared state folder of the rekordbox Library.
#[test]
fn following_the_copy_before_it_is_loaded_keeps_turns_in_the_copys_folder() {
    let root = tempfile::tempdir().unwrap();
    let (_real, copy) = real_and_copy(root.path());
    let state = root.path().join("state");
    let core = LibraryCore::new(&state);
    core.follow_protection(&copy);
    assert_eq!(core.protection_dir(), copy.master_db.parent().unwrap());
    assert!(!core.protection().protect_library, "the copy's own state");
    core.set_protection(true).unwrap();
    assert!(
        !protection::file(&state).exists(),
        "nothing in the shared state folder"
    );
    assert!(protection::read(copy.master_db.parent().unwrap()).protect_library);
}

/// A rekordbox Library opened where it is, and a copy of it, show the date
/// rekordbox stored for each track, in either form it is found in, and not
/// the day it was opened or copied.
#[test]
fn a_rekordbox_library_opened_or_copied_keeps_each_tracks_date_added() {
    let root = tempfile::tempdir().unwrap();
    let real = rbl_db::fixture::build(&root.path().join("real"), rbl_db::fixture::Shape::default())
        .unwrap();
    let stored = [
        (rbl_db::fixture::track_id(1), "2016-02-29"),
        (
            rbl_db::fixture::track_id(2),
            "2023-08-06 10:00:00.000 +00:00",
        ),
    ];
    {
        let db = rbl_db::Library::open(real.clone(), rbl_db::OpenMode::ReadWrite).unwrap();
        for (track, date) in &stored {
            db.connection()
                .execute(
                    "UPDATE djmdContent SET StockDate = ?1, DateCreated = '2001-01-01' WHERE ID = ?2",
                    [*date, track.as_str()],
                )
                .unwrap();
        }
    }
    let copy = make_copy(
        &real,
        &root.path().join("data"),
        &AtomicBool::new(false),
        |_| {},
        |_| Ok(()),
    )
    .unwrap();
    for location in [&real, &copy] {
        let core = LibraryCore::new(root.path().join("state"));
        load(&core, location);
        let index = core.library().unwrap();
        for (track, date) in &stored {
            let row = index.row_of(track).unwrap() as usize;
            assert_eq!(index.date_added.get(row), *date);
        }
    }
}
