//! Iterating on a draft: refilling a span from the pool, suggestions for a
//! position, pins said in the DJ's terms and put back, and the problems
//! list. Pure: made-up tracks, no Library, no Sidecar, no clock.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use wreckordbox_setplan::sequence::{
    hold_pins, plan, refill, refill_span, rescore, resequence, suggest, Candidate,
};
use wreckordbox_setplan::{Camelot, Recipe};

fn recipe(text: &str) -> Recipe {
    Recipe::parse(text).unwrap_or_else(|p| panic!("{p:?}"))
}

fn track(id: u32, seconds: u32, bpm: f64, key: &str) -> Candidate {
    Candidate {
        artist: format!("Artist {id}"),
        duration_seconds: seconds,
        id: id.to_string(),
        title: format!("Track {id}"),
        bpm: Some(bpm),
        key: Camelot::parse(key),
        intensity: Some(0.5),
        energy: None,
        situations: None,
        genres: None,
        added: None,
    }
}

fn ids(tracks: &[Candidate]) -> Vec<&str> {
    tracks.iter().map(|t| t.id.as_str()).collect()
}

/// Six tracks in a draft and six more in the pool, all within one key move.
fn draft_and_pool() -> (Vec<Candidate>, Vec<Candidate>) {
    let keys = ["8A", "9A", "8A", "9A", "8A", "9A"];
    let draft: Vec<Candidate> = (0..6)
        .map(|i| track(i + 1, 300, 124.0, keys[i as usize]))
        .collect();
    let mut pool = draft.clone();
    pool.extend((0..6).map(|i| track(i + 11, 300, 124.0, keys[i as usize])));
    (draft, pool)
}

const LIMITS: &str = "version = 1\ntracks = 6\n[tempo]\nmax_change = 3\n[key]\nmax_moves = 1\n";

#[test]
fn a_refill_brings_other_tracks_into_the_span_and_leaves_the_rest() {
    let (draft, pool) = draft_and_pool();
    let recipe = recipe(LIMITS);
    let filled = refill(&recipe, &draft, &pool, 3, 5, None, &[]).unwrap();
    assert_eq!(
        filled.order[..3],
        ids(&draft)[..3],
        "outside the span stays"
    );
    assert_eq!(filled.left, ["4", "5", "6"]);
    assert_eq!(filled.joined.len(), 3);
    for id in &filled.joined {
        assert!(
            id.parse::<u32>().unwrap() > 10,
            "{id} came from the pool, not from the draft"
        );
        assert!(!ids(&draft).contains(&id.as_str()));
    }
    let by_id = |id: &String| pool.iter().find(|c| &c.id == id).unwrap().clone();
    let after: Vec<Candidate> = filled.order.iter().map(by_id).collect();
    assert_eq!(
        rescore(&recipe, &after, None).problems.count,
        0,
        "the fill keeps the Recipe's limits, into and out of the span"
    );
    let again = refill(&recipe, &draft, &pool, 3, 5, None, &[]).unwrap();
    assert_eq!(filled, again, "deterministic");
}

#[test]
fn a_refill_keeps_a_pin_inside_the_span_and_says_when_the_pool_is_spent() {
    let (draft, pool) = draft_and_pool();
    let pinned = recipe(&format!("{LIMITS}[[pin]]\ntrack = '5'\nposition = 5\n"));
    let filled = refill(&pinned, &draft, &pool, 3, 5, None, &[]).unwrap();
    assert_eq!(filled.order[4], "5", "the pinned track stays in its place");
    assert_eq!(filled.left, ["4", "6"]);
    let why = refill(&recipe(LIMITS), &draft, &draft, 3, 5, None, &[]).unwrap_err();
    assert!(
        why.contains("3 positions") && why.contains("0 other usable tracks"),
        "{why}"
    );
}

#[test]
fn suggestions_rank_the_fitting_tracks_first_and_say_what_each_breaks() {
    let (draft, mut pool) = draft_and_pool();
    // One that clashes in key with both neighbours, one far too fast.
    pool.push(track(21, 300, 124.0, "2A"));
    pool.push(track(22, 300, 150.0, "9A"));
    let recipe = recipe(LIMITS);
    let answer = suggest(&recipe, &draft, &pool, 3, 20, None, &[]).unwrap();
    assert_eq!(answer.position, 4);
    assert_eq!(answer.current.id, "4");
    assert_eq!(answer.considered, 8);
    let first = &answer.suggestions[0];
    assert!(first.fits && first.new_problems.is_empty(), "{first:?}");
    assert_eq!(first.from_previous.as_ref().unwrap().track, "3");
    assert_eq!(first.to_next.as_ref().unwrap().track, "5");
    assert!(first.from_previous.as_ref().unwrap().breaks.is_empty());
    let clash = answer.suggestions.iter().find(|s| s.id == "21").unwrap();
    assert!(!clash.fits);
    assert!(
        clash.from_previous.as_ref().unwrap().breaks[0].contains("key.max_moves"),
        "{clash:?}"
    );
    assert!(
        clash.new_problems.iter().any(|p| p.contains("3 \u{2192} 4")
            && p.contains("\"Track 3\" into \"Track 21\"")
            && p.contains("key.max_moves 1")),
        "{:?}",
        clash.new_problems
    );
    let fast = answer.suggestions.iter().find(|s| s.id == "22").unwrap();
    assert!(fast
        .new_problems
        .iter()
        .any(|p| p.contains("tempo.max_change")));
    let fitting = answer.suggestions.iter().filter(|s| s.fits).count();
    assert!(
        answer.suggestions[..fitting].iter().all(|s| s.fits),
        "every fitting track is listed before one that breaks a limit"
    );
    assert_eq!(
        suggest(&recipe, &draft, &pool, 3, 2, None, &[])
            .unwrap()
            .suggestions
            .len(),
        2
    );
}

/// Tracks of different lengths, so a start can be moved by a choice.
fn timed_pool() -> Vec<Candidate> {
    let lengths = [300, 300, 300, 300, 300, 300, 240, 250, 260, 330, 345, 360];
    lengths
        .iter()
        .zip(1..)
        .map(|(&seconds, id)| track(id, seconds, 124.0, "8A"))
        .collect()
}

#[test]
fn a_build_says_where_each_pin_was_asked_and_where_it_landed() {
    let pool = timed_pool();
    let recipe = recipe(
        "version = 1\nlength = '0:27:30'\nstart_clock = '19:00'\n[tempo]\n[[pin]]\ntrack = '2'\nclock = '0:18:00'\n[[pin]]\ntrack = '1'\nposition = 1\n",
    );
    let built = plan(&recipe, &pool).unwrap_or_else(|u| panic!("{}", u.message));
    assert_eq!(built.pins.len(), 2);
    let clock = &built.pins[0];
    assert_eq!(clock.track, "2");
    assert_eq!(clock.asked, "7:18 pm");
    assert_eq!(clock.asked_seconds, Some(1080.0));
    let off = clock.off_seconds.unwrap();
    assert!(
        off.abs() <= 60.0,
        "a clock pin is brought within a minute when the pool allows: {} s off, {:?}",
        off,
        ids_of(&built)
    );
    assert!(!clock.off);
    assert!(
        clock
            .sentence
            .starts_with("Pin \"Track 2\": asked 7:18 pm, starts 7:1"),
        "{}",
        clock.sentence
    );
    assert_eq!(
        built.pins[1].sentence,
        "Pin \"Track 1\": asked position 1, is at position 1"
    );
    assert_eq!(built.problems.count, 0, "{:?}", built.problems);
    let again = plan(&recipe, &pool).unwrap();
    assert_eq!(
        serde_json::to_string(&built).unwrap(),
        serde_json::to_string(&again).unwrap()
    );
}

fn ids_of(plan: &wreckordbox_setplan::Plan) -> Vec<String> {
    plan.tracks.iter().map(|t| t.id.clone()).collect()
}

#[test]
fn a_pin_no_choice_can_bring_within_a_minute_is_a_problem_in_the_djs_terms() {
    // Every track is five minutes: starts fall every 4:30, never near 8:00.
    let pool: Vec<Candidate> = (1..=6).map(|id| track(id, 300, 124.0, "8A")).collect();
    let recipe = recipe(
        "version = 1\ntracks = 5\nstart_clock = '19:00'\n[tempo]\n[[pin]]\ntrack = '2'\nclock = '0:07:00'\n",
    );
    let built = plan(&recipe, &pool).unwrap_or_else(|u| panic!("{}", u.message));
    let pin = &built.pins[0];
    assert!(pin.off);
    assert_eq!(
        pin.sentence,
        "Pin \"Track 2\": asked 7:07 pm, starts 7:09 pm (2 min late)"
    );
    assert_eq!(
        built.problems.sentences,
        std::slice::from_ref(&pin.sentence)
    );
    assert_eq!(built.problems.count, 1);
    assert!(built.violations.contains(&pin.sentence));
}

#[test]
fn an_edit_that_moves_a_pinned_track_says_so_and_hold_pins_puts_it_back() {
    let pool = timed_pool();
    let recipe = recipe(
        "version = 1\ntracks = 6\nstart_clock = '19:00'\n[tempo]\n[[pin]]\ntrack = '4'\nclock = '0:13:30'\n",
    );
    let mut order: Vec<Candidate> = pool[..6].to_vec();
    let kept = rescore(&recipe, &order, None);
    assert_eq!(kept.problems.count, 0, "track 4 starts at 13:30");
    // The DJ swaps a long track in ahead of the pin.
    order[1] = pool[11].clone();
    order.swap(3, 5);
    let edited = rescore(&recipe, &order, None);
    let pin = &edited.pins[0];
    assert!(pin.off);
    assert_eq!(
        pin.sentence,
        "Pin \"Track 4\": asked 7:13 pm, starts 7:23 pm (10 min late)"
    );
    assert!(edited.problems.sentences.contains(&pin.sentence));
    let held = hold_pins(&recipe, &order);
    let by_id = |id: &String| order.iter().find(|c| &c.id == id).unwrap().clone();
    let back: Vec<Candidate> = held.iter().map(by_id).collect();
    let after = rescore(&recipe, &back, None);
    assert!(
        after.pins[0].off_seconds.unwrap().abs() <= 60.0,
        "{}",
        after.pins[0].sentence
    );
    let mut moved = held.clone();
    moved.retain(|id| id != "4");
    let mut others = ids(&order);
    others.retain(|id| *id != "4");
    assert_eq!(moved, others, "only the pinned track moved");
}

#[test]
fn problems_are_plain_sentences_and_one_tempo_figure_is_used_throughout() {
    let recipe = recipe(
        "version = 1\nlength = '0:30:00'\n[tempo]\nmax_change = 4\n[key]\nmax_moves = 2\n[[section]]\nname = 'Golden hour'\nfrom = 0.0\nto = 0.6\ngenre = 'house'\n",
    );
    let mut recipe = recipe;
    recipe.section[0].members = ["1".to_owned()].into_iter().collect();
    let order = vec![
        track(1, 300, 152.0, "8A"),
        track(2, 300, 120.0, "2A"),
        track(3, 300, 120.0, "2A"),
    ];
    let plan = rescore(&recipe, &order, None);
    let said = &plan.problems.sentences;
    assert_eq!(plan.problems.count, said.len());
    assert_eq!(plan.problems.count, plan.violations.len());
    assert!(
        said.contains(
            &"The set runs 14 min; the Recipe asks for 30 min (16 min short).".to_owned()
        ),
        "{said:?}"
    );
    assert!(
        said.contains(
            &"Position 2, \"Track 2\": not one of the tracks the section \"Golden hour\" selects."
                .to_owned()
        ),
        "{said:?}"
    );
    assert!(
        said.contains(&"1 \u{2192} 2, \"Track 1\" into \"Track 2\": breaks the key limit (key.max_moves 2): 8A to 2A, tritone.".to_owned()),
        "{said:?}"
    );
    assert!(
        said.contains(&"1 \u{2192} 2, \"Track 1\" into \"Track 2\": breaks the tempo limit (tempo.max_change 4%): 152.00 to 120.00 BPM, -26.7%.".to_owned()),
        "{said:?}"
    );
    let first = &plan.transitions[0];
    assert!(
        first.rough.contains(&"tempo -26.7%".to_owned()),
        "the rough note and the tempo reason give one figure: {:?}",
        first.rough
    );
}

#[test]
fn a_resequence_with_nothing_better_returns_the_same_order() {
    let (draft, _) = draft_and_pool();
    let recipe = recipe(LIMITS);
    let best = resequence(&recipe, &draft, 0, 5, None).unwrap();
    let by_id = |id: &String| draft.iter().find(|c| &c.id == id).unwrap().clone();
    let ordered: Vec<Candidate> = best.iter().map(by_id).collect();
    assert_eq!(
        resequence(&recipe, &ordered, 0, 5, None).unwrap(),
        best,
        "the service says so in words when the order comes back unchanged"
    );
}

#[test]
fn refill_of_a_timed_recipe_fits_the_end_with_fewer_longer_tracks() {
    let (draft, mut pool) = draft_and_pool();
    for t in &mut pool[6..] {
        t.duration_seconds = 435;
    }
    let timed = recipe("version = 1\nlength = '0:27:30'\n[tempo]");
    let filled = refill(&timed, &draft, &pool, 3, 5, None, &[]).unwrap();
    assert_eq!(filled.left, ["4", "5", "6"]);
    assert_eq!(filled.joined.len(), 2);
    assert_eq!(filled.order[..3], ids(&draft)[..3]);
    let fixed = refill_span(&timed, &draft, &pool, 3..=5, None, &[], None).unwrap();
    assert_eq!(fixed.joined.len(), fixed.left.len());
}

#[test]
fn hold_pins_puts_every_position_pin_in_its_place_whatever_order_they_are_named_in() {
    let pool = timed_pool();
    let order: Vec<Candidate> = pool[..4].to_vec();
    let id = |n: usize| order[n].id.clone();
    for (first, second) in [((3, 2), (0, 3)), ((0, 3), (3, 2))] {
        let recipe = recipe(&format!(
            "version = 1\ntracks = 4\n[tempo]\n[[pin]]\ntrack = '{}'\nposition = {}\n[[pin]]\ntrack = '{}'\nposition = {}\n",
            id(first.0), first.1, id(second.0), second.1
        ));
        let held = hold_pins(&recipe, &order);
        assert_eq!(held, vec![id(1), id(3), id(0), id(2)]);
    }
}
