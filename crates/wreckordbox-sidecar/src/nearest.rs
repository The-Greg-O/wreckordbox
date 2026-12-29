//! The valid values nearest to one that is not valid: what a refusal
//! offers as "did you mean".
//!
//! Made for the Tag schema's terms, whose identifiers carry their parent
//! ("house-deep"): a term given without its parent ("deep"), in another
//! case ("House-Deep") or with a slip of the keyboard ("house-dep") is
//! answered with the terms it may have meant, best first.

/// How many values are offered at most.
pub const MOST: usize = 5;

/// Lower-case, every run of characters that are not letters or digits one
/// hyphen, none at either end.
fn key(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// How many single-character edits turn `a` into `b`.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { before } else { before + 1 };
            before = row[j + 1];
            row[j + 1] = cost.min(row[j] + 1).min(before + 1);
        }
    }
    row[b.len()]
}

/// How near `choice` is to what was `given`: lower is nearer; `None` when
/// it is not near at all.
fn rank(given: &str, choice: &str) -> Option<usize> {
    if given.is_empty() {
        return None;
    }
    if choice == given {
        // The same but for case or punctuation.
        return Some(0);
    }
    if choice.ends_with(&format!("-{given}")) {
        // The term without its parent.
        return Some(1);
    }
    if choice.split('-').any(|part| part == given) || choice.starts_with(&format!("{given}-")) {
        return Some(2);
    }
    let slips = distance(given, choice);
    let allowed = match given.chars().count() {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    };
    if slips <= allowed {
        return Some(2 + slips);
    }
    // A slip in the last part, the parent left out as well.
    let last = choice.rsplit('-').next().unwrap_or(choice);
    if last != choice && distance(given, last) <= allowed.min(1) && allowed > 0 {
        return Some(5);
    }
    (given.chars().count() >= 4 && choice.contains(given)).then_some(6)
}

/// The `choices` nearest to `given`, best first, at most [`MOST`]; empty
/// when none is near.
#[must_use]
pub fn nearest<'a>(given: &str, choices: &'a [String]) -> Vec<&'a str> {
    let given = key(given);
    let mut ranked: Vec<(usize, usize, &str)> = choices
        .iter()
        .enumerate()
        .filter_map(|(at, choice)| rank(&given, &key(choice)).map(|r| (r, at, choice.as_str())))
        .collect();
    ranked.sort_unstable();
    ranked.into_iter().take(MOST).map(|(_, _, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::nearest;

    fn terms() -> Vec<String> {
        [
            "house",
            "house-deep",
            "house-acid",
            "techno",
            "techno-deep",
            "techno-hypnotic",
            "breaks",
        ]
        .iter()
        .map(|term| (*term).to_owned())
        .collect()
    }

    #[test]
    fn a_term_without_its_parent_is_answered_with_the_terms_of_that_name() {
        assert_eq!(nearest("deep", &terms()), ["house-deep", "techno-deep"]);
        assert_eq!(nearest("Deep", &terms()), ["house-deep", "techno-deep"]);
    }

    #[test]
    fn case_punctuation_and_a_slip_are_near_and_another_word_is_not() {
        assert_eq!(nearest("House Deep", &terms()), ["house-deep"]);
        assert_eq!(nearest("hypnotc", &terms()), ["techno-hypnotic"]);
        assert_eq!(nearest("tecno", &terms())[0], "techno");
        assert_eq!(nearest("garage", &terms()), [] as [&str; 0]);
        assert_eq!(nearest("", &terms()), [] as [&str; 0]);
    }
}
