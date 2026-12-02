//! The agent guide's version, its "What changed" list and its content
//! cannot drift apart: a changed guide does not ship without a new entry.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use wreckordbox_guide::{
    body_hash, changes, recorded_hash, version, Ask, AGENT, BUDGET, SET_PLANNING,
};

#[test]
fn the_guide_has_a_version_and_a_list_of_what_changed_newest_first() {
    let listed = changes();
    assert!(
        !listed.is_empty(),
        "docs/agents/guide.md has no `## What changed` entries"
    );
    assert_eq!(version(), listed[0].version);
    for pair in listed.windows(2) {
        assert!(
            pair[0].version > pair[1].version,
            "entries are newest first: {} is above {}",
            pair[0].version,
            pair[1].version
        );
        assert!(
            pair[0].date >= pair[1].date,
            "{} is dated before {}",
            pair[0].version,
            pair[1].version
        );
    }
    for change in &listed {
        assert!(
            !change.summary.is_empty(),
            "version {} says nothing",
            change.version
        );
        assert_eq!(
            change.date.len(),
            10,
            "version {}: a date is YYYY-MM-DD",
            change.version
        );
    }
}

#[test]
fn the_newest_entry_names_sections_that_are_in_the_guide() {
    let newest = &changes()[0];
    assert!(
        !newest.sections.is_empty(),
        "version {} names no sections",
        newest.version
    );
    for id in &newest.sections {
        let found = AGENT.find(id).unwrap_or_else(|near| {
            panic!(
                "version {} names section `{id}`, which is not in the guide (near: {near:?})",
                newest.version
            )
        });
        assert_eq!(&found.id, id, "name a section by its exact id");
    }
}

/// When this fails the guide's content changed. Add an entry to the top of
/// `## What changed` in `docs/agents/guide.md` with the next version, the
/// date, what changed and the ids of the sections it touches, and set the
/// `<!-- guide-content: ... -->` line under the list to the hash printed
/// here.
#[test]
fn a_changed_guide_cannot_ship_without_a_new_entry() {
    assert_eq!(
        recorded_hash().as_deref(),
        Some(body_hash().as_str()),
        "docs/agents/guide.md changed since version {} was recorded. Add a `## What changed` entry \
         (version {}, today's date, the sections touched) and set the line under the list to \
         `<!-- guide-content: {} -->`",
        version(),
        version() + 1,
        body_hash(),
    );
}

#[test]
fn no_answer_is_longer_than_the_budget_unless_everything_is_asked_for() {
    for guide in [AGENT, SET_PLANNING] {
        let contents = guide.answer(&Ask::default()).unwrap();
        assert!(
            contents.to_string().len() <= BUDGET,
            "{}: contents",
            guide.name
        );
        for section in guide.sections() {
            let ask = Ask {
                section: Some(section.id.clone()),
                ..Ask::default()
            };
            let answer = guide.answer(&ask).unwrap();
            assert_eq!(
                answer["id"],
                section.id.as_str(),
                "{}: asked by id",
                guide.name
            );
            // The JSON's own quoting of the Markdown is not the guide's length.
            assert!(
                answer["markdown"].as_str().unwrap().len() <= BUDGET,
                "{}: section {} is {} characters",
                guide.name,
                section.id,
                answer["markdown"].as_str().unwrap().len()
            );
        }
        let common = guide
            .answer(&Ask {
                search: Some("the".into()),
                limit: Some(1000),
                ..Ask::default()
            })
            .unwrap();
        let shown: usize = common["matches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["text"].as_str().unwrap().len())
            .sum();
        assert!(
            shown <= BUDGET,
            "{}: a search answered {shown} characters",
            guide.name
        );
        assert!(
            common["next_offset"].as_u64().is_some(),
            "{}: a cut search says where to go on",
            guide.name
        );
    }
}

#[test]
fn a_section_is_found_by_its_id_its_command_or_a_unique_part_and_a_miss_names_the_nearest() {
    assert_eq!(
        AGENT.find("tracks-rate").unwrap().heading,
        "`wreckordbox tracks rate`"
    );
    assert_eq!(
        AGENT.find("wreckordbox tracks rate").unwrap().id,
        "tracks-rate"
    );
    assert_eq!(AGENT.find("tracks rate").unwrap().id, "tracks-rate");
    assert_eq!(SET_PLANNING.find("keys").unwrap().heading, "1. Keys");
    let near = AGENT.find("mytags r").unwrap_err();
    assert!(near.iter().any(|id| id == "mytags-rename"), "{near:?}");
    let error = AGENT
        .answer(&Ask {
            section: Some("zzzqqq".into()),
            ..Ask::default()
        })
        .unwrap_err();
    assert!(error.contains("no section"), "{error}");
}

#[test]
fn a_long_section_answers_its_own_text_and_names_its_subsections() {
    let answer = AGENT
        .answer(&Ask {
            section: Some("command-reference".into()),
            ..Ask::default()
        })
        .unwrap();
    let subsections = answer["subsections"].as_array().unwrap();
    assert!(
        subsections
            .iter()
            .any(|s| s.as_str().unwrap().starts_with("tracks-rate:")),
        "{subsections:?}"
    );
    assert!(!answer["markdown"]
        .as_str()
        .unwrap()
        .contains("### `wreckordbox tracks rate`"));
    let whole = AGENT
        .answer(&Ask {
            section: Some("command-reference".into()),
            full: true,
            ..Ask::default()
        })
        .unwrap();
    assert!(whole["markdown"]
        .as_str()
        .unwrap()
        .contains("### `wreckordbox tracks rate`"));
}

#[test]
fn a_search_answers_the_paragraphs_with_every_word_and_their_sections() {
    let answer = AGENT
        .answer(&Ask {
            search: Some("LIBRARY protection refused".into()),
            limit: Some(3),
            ..Ask::default()
        })
        .unwrap();
    let matches = answer["matches"].as_array().unwrap();
    assert!(!matches.is_empty() && matches.len() <= 3);
    for found in matches {
        let text = found["text"].as_str().unwrap().to_lowercase();
        assert!(
            text.contains("library") && text.contains("protection") && text.contains("refused"),
            "{text}"
        );
        assert!(AGENT.find(found["section"].as_str().unwrap()).is_ok());
    }
    assert!(answer["total"].as_u64().unwrap() >= matches.len() as u64);
    let none = AGENT
        .answer(&Ask {
            search: Some("zzzqqqxxx".into()),
            ..Ask::default()
        })
        .unwrap();
    assert_eq!(none["total"], 0);
}

#[test]
fn since_a_version_answers_only_what_changed_after_it() {
    let now = version();
    let nothing = AGENT
        .answer(&Ask {
            since: Some(now),
            ..Ask::default()
        })
        .unwrap();
    assert_eq!(nothing["changes"].as_array().unwrap().len(), 0);
    assert_eq!(nothing["sections"].as_array().unwrap().len(), 0);
    let last = AGENT
        .answer(&Ask {
            since: Some(now - 1),
            ..Ask::default()
        })
        .unwrap();
    assert_eq!(last["changes"].as_array().unwrap().len(), 1);
    assert_eq!(last["changes"][0]["version"], now);
    let named: Vec<&str> = last["changes"][0]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    for section in last["sections"].as_array().unwrap() {
        assert!(section.get("markdown").is_none());
        assert!(
            named.contains(&section["id"].as_str().unwrap()),
            "{section}"
        );
    }
    let shown = last["sections"].as_array().unwrap().len()
        + last["not_shown"].as_array().map_or(0, Vec::len);
    assert_eq!(shown, named.len());
    assert!(SET_PLANNING
        .answer(&Ask {
            since: Some(0),
            ..Ask::default()
        })
        .is_err());
}
