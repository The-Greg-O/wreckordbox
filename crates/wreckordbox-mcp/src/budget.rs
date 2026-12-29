//! No read tool answers more than one answer's worth unless asked.
//!
//! A read whose answer is longer than [`budget`] characters has its longest
//! list cut to fit, and says so in `truncated`: which list, how many of how
//! many rows are shown, and how to go on (`skip`) or get everything
//! (`full: true`). A long text with no list to cut is cut itself. The tools
//! with pages and compact rows of their own (the track reads) stay within
//! the budget by their defaults; this is the net under every other read.

use serde_json::{json, Map, Value};

/// The most characters a read answers by default.
pub const BUDGET: usize = 20_000;

/// Lowers the budget, for tests of the cut.
const BUDGET_ENV: &str = "WRECKORDBOX_MCP_ANSWER_CHARS";

fn budget() -> usize {
    std::env::var(BUDGET_ENV)
        .ok()
        .and_then(|text| text.parse().ok())
        .filter(|n| *n >= 200)
        .unwrap_or(BUDGET)
}

/// What the caller asked of the cut: `full` and `skip`, taken out of the
/// tool's arguments (the service knows neither).
#[derive(Debug, Clone, Copy, Default)]
pub struct Asked {
    pub full: bool,
    pub skip: usize,
}

impl Asked {
    /// Takes `skip`, and `full` when the tool has no `full` of its own.
    pub fn take(arguments: &mut Map<String, Value>, own_full: bool) -> Self {
        let full = if own_full {
            arguments
                .get("full")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        } else {
            arguments
                .remove("full")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        };
        let skip = arguments
            .remove("skip")
            .and_then(|v| v.as_u64())
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0);
        Self { full, skip }
    }
}

fn size(value: &Value) -> usize {
    value.to_string().len()
}

/// The path and size of the list in `value` that is longest as text, not
/// deeper than three levels.
fn longest_list(
    value: &Value,
    path: &mut Vec<String>,
    depth: usize,
    best: &mut (usize, Vec<String>),
) {
    match value {
        Value::Array(rows) if rows.len() > 1 => {
            let chars = size(value);
            if chars > best.0 {
                *best = (chars, path.clone());
            }
        }
        Value::Object(fields) if depth < 3 => {
            for (name, field) in fields {
                path.push(name.clone());
                longest_list(field, path, depth + 1, best);
                path.pop();
            }
        }
        _ => {}
    }
}

fn at_path<'a>(value: &'a mut Value, path: &[String]) -> Option<&'a mut Value> {
    path.iter().try_fold(value, |at, name| at.get_mut(name))
}

/// The longest text in `value` (top two levels), to cut when no list can be.
fn longest_text(value: &Value) -> Option<(Vec<String>, usize)> {
    let mut best: Option<(Vec<String>, usize)> = None;
    let mut see = |path: Vec<String>, field: &Value| {
        if let Value::String(text) = field {
            if best.as_ref().is_none_or(|(_, len)| text.len() > *len) {
                best = Some((path, text.len()));
            }
        }
    };
    if let Value::Object(fields) = value {
        for (name, field) in fields {
            see(vec![name.clone()], field);
            if let Value::Object(inner) = field {
                for (inner_name, inner_field) in inner {
                    see(vec![name.clone(), inner_name.clone()], inner_field);
                }
            }
        }
    }
    best
}

/// Cuts `result` to the budget unless everything was asked for.
pub fn fit(result: &mut Value, asked: Asked) {
    let budget = budget();
    if asked.full || (asked.skip == 0 && size(result) <= budget) {
        return;
    }
    let mut best = (0, Vec::new());
    longest_list(result, &mut Vec::new(), 0, &mut best);
    let (list_chars, path) = best;
    if list_chars > 0 {
        let rest = size(result).saturating_sub(list_chars);
        let room = budget.saturating_sub(rest).max(budget / 4);
        if let Some(Value::Array(rows)) = at_path(result, &path) {
            let total = rows.len();
            let skip = asked.skip.min(total);
            let mut kept = Vec::new();
            let mut spent = 0;
            for row in rows.iter().skip(skip) {
                let chars = size(row) + 1;
                if spent + chars > room && !kept.is_empty() {
                    break;
                }
                spent += chars;
                kept.push(row.clone());
            }
            let shown = kept.len();
            *rows = kept;
            if skip > 0 || shown < total {
                let next = skip + shown;
                result["truncated"] = json!({
                    "list": path.join("."),
                    "total": total,
                    "skipped": skip,
                    "shown": shown,
                    "next_skip": if next < total { json!(next) } else { Value::Null },
                    "note": format!(
                        "`{}` has {total} rows; {shown} are shown from row {skip}. Ask again with \
                         `skip: {next}` for the next, narrow the question with this tool's own \
                         arguments, or pass `full: true` for everything.",
                        path.join(".")
                    ),
                });
            }
        }
    }
    // No list to cut, or what is left is still too long: cut the longest text.
    if size(result) > budget.saturating_mul(2) {
        if let Some((path, chars)) = longest_text(result) {
            let over = size(result).saturating_sub(budget);
            let keep = chars.saturating_sub(over);
            if let Some(Value::String(text)) = at_path(result, &path) {
                let mut cut = keep.min(text.len());
                while !text.is_char_boundary(cut) {
                    cut -= 1;
                }
                text.truncate(cut);
                result["truncated_text"] = json!({
                    "field": path.join("."),
                    "total_chars": chars,
                    "shown_chars": cut,
                    "note": "Cut to fit one answer: pass `full: true` for everything.",
                });
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn rows(count: usize) -> Value {
        json!({"count": count, "inner": {"rows": (0..count).map(|n| json!({"n": n, "text": "x".repeat(100)})).collect::<Vec<_>>()}})
    }

    #[test]
    fn a_short_answer_is_left_as_it_is() {
        let mut answer = rows(10);
        let before = answer.clone();
        fit(&mut answer, Asked::default());
        assert_eq!(answer, before);
    }

    #[test]
    fn a_long_list_is_cut_to_the_budget_and_says_how_to_go_on() {
        let mut answer = rows(1000);
        fit(&mut answer, Asked::default());
        assert!(size(&answer) <= BUDGET + 600, "{}", size(&answer));
        let cut = &answer["truncated"];
        assert_eq!(cut["list"], "inner.rows");
        assert_eq!(cut["total"], 1000);
        let shown = cut["shown"].as_u64().unwrap();
        assert!(shown > 100 && shown < 200, "{shown}");
        assert_eq!(cut["next_skip"], shown);
        assert_eq!(answer["inner"]["rows"][0]["n"], 0);

        let mut next = rows(1000);
        fit(
            &mut next,
            Asked {
                full: false,
                skip: usize::try_from(shown).unwrap(),
            },
        );
        assert_eq!(next["inner"]["rows"][0]["n"], shown);

        let mut last = rows(1000);
        fit(
            &mut last,
            Asked {
                full: false,
                skip: 995,
            },
        );
        assert_eq!(last["truncated"]["next_skip"], Value::Null);
        assert_eq!(last["inner"]["rows"].as_array().unwrap().len(), 5);
    }

    #[test]
    fn full_answers_everything() {
        let mut answer = rows(1000);
        fit(
            &mut answer,
            Asked {
                full: true,
                skip: 0,
            },
        );
        assert_eq!(answer["inner"]["rows"].as_array().unwrap().len(), 1000);
        assert!(answer.get("truncated").is_none());
    }

    #[test]
    fn a_long_text_with_no_list_is_cut() {
        let mut answer = json!({"lyrics": {"text": "é".repeat(60_000)}});
        fit(&mut answer, Asked::default());
        assert!(size(&answer) <= BUDGET + 400, "{}", size(&answer));
        assert_eq!(answer["truncated_text"]["field"], "lyrics.text");
    }
}
