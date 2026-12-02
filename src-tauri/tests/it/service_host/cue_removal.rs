//! Cues an agent removed through the command are one step of the window's
//! history: the DJ's Undo puts them back.
use super::*;

fn cue_ids(window: &Window, track: &str) -> Vec<String> {
    window.cli(&["--json", "cues", "list", track]).json()["cues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cue| cue["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn cues_removed_from_the_command_come_back_with_the_windows_undo() {
    let window = window();
    let track = track_id(1);
    window
        .state()
        .write(|w| {
            w.add_cue(&track, 0, 1_000)?;
            w.add_cue(&track, 0, 9_000)?;
            w.add_cue(&track, 1, 17_000)?;
            Ok(())
        })
        .unwrap();
    window.load();
    window.host().unwrap();
    let before = cue_ids(&window, &track);
    assert_eq!(before.len(), 3);
    let heard = window.history.lock().unwrap().len();

    window
        .cli(&[
            "cues",
            "remove",
            &track,
            &before[0],
            &before[2],
            "--source",
            "agent:cue-tidier",
        ])
        .succeeded();

    assert_eq!(cue_ids(&window, &track), [before[1].clone()]);
    eventually("edit-history:changed", || {
        window.history.lock().unwrap().len() > heard
    });
    let offered = window.history.lock().unwrap().last().cloned().unwrap();
    assert_eq!(offered["canUndo"], true, "{offered}");
    assert_eq!(offered["undoLabel"], "Remove cues");

    window.undo().unwrap();

    let after = cue_ids(&window, &track);
    assert_eq!(after.len(), 3, "the DJ's Undo puts the removed cues back");
}
