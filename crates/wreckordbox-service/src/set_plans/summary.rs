//! Shared compact presentation of a kept Set plan for the CLI and MCP.
use serde_json::Value;
use std::fmt::Write as _;
use wreckordbox_setplan::clock::timeline;

fn time(seconds: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = seconds.max(0.0).floor() as u64;
    format!("{}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60)
}

fn format_start(kept: &Value, seconds: f64) -> String {
    let elapsed = time(seconds);
    wreckordbox_setplan::clock::wall_time(kept["plan"]["start_clock"].as_str(), seconds)
        .map_or_else(|| elapsed.clone(), |wall| format!("{elapsed} {wall}"))
}

fn cell(value: &Value) -> String {
    match value {
        Value::String(s) if !s.is_empty() => s.replace(['\n', '\r', '\t'], " "),
        Value::Number(n) => n.to_string(),
        _ => "–".into(),
    }
}

#[must_use]
pub fn compact(kept: &Value) -> String {
    let plan = &kept["plan"];
    let tracks = plan["tracks"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let transitions = plan["transitions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let durations: Vec<_> = tracks
        .iter()
        .map(|t| {
            t["duration_seconds"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or_default()
        })
        .collect();
    let clock = timeline(
        &durations,
        transitions,
        plan["overlap_seconds"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(30),
    );
    let mut out = format!(
        "Set plan {} · {}\n#  Start  ID  Title  Artist  BPM  Key  Energy  Intensity",
        kept["id"],
        cell(&kept["name"])
    );
    for (i, t) in tracks.iter().enumerate() {
        let _ = write!(
            out,
            "\n{}  {}  {}  {}  {}  {}  {}  {}  {}",
            i + 1,
            format_start(kept, clock.starts[i]),
            cell(&t["id"]),
            cell(&t["title"]),
            cell(&t["artist"]),
            cell(&t["bpm"]),
            cell(&t["key"]),
            cell(&t["energy"]),
            cell(
                t["intensity"]
                    .as_f64()
                    .map_or(&t["measured_intensity"], |_| &t["intensity"])
            )
        );
    }
    let violations: Vec<_> = plan["violations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut reported = std::collections::BTreeSet::new();
    for t in transitions {
        let mut rough: Vec<_> = t["rough"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if rough.is_empty() && plan.get("running_seconds").is_none() {
            rough = t["criteria"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|c| {
                    matches!(c["criterion"].as_str(), Some("key" | "tempo"))
                        && c["score"].as_f64().is_some_and(|s| s <= 0.0)
                })
                .filter_map(|c| c["reason"].as_str())
                .collect();
        }
        let position = format!("Position {} ", t["to"]);
        for &why in &violations {
            if why.starts_with(&position) {
                rough.push(why);
                reported.insert(why);
            }
        }
        if !rough.is_empty() {
            let _ = write!(out, "\n{}→{}  {}", t["from"], t["to"], rough.join(", "));
        }
    }
    for why in violations.into_iter().filter(|why| !reported.contains(why)) {
        let _ = write!(out, "\n{why}");
    }
    if let Some(v) = plan["intensity_version"].as_u64() {
        let _ = write!(out, "\nIntensity values are of method version {v}.");
    } else if tracks.iter().any(|t| t["intensity"].is_number()) {
        out.push_str("\nBuilt with Intensity method version 2 or earlier. Its values are not comparable with later versions.");
    }
    let estimate = if clock.estimated { " (estimated)" } else { "" };
    let _ = write!(
        out,
        "\n{} tracks · Running time {}{estimate} · score {}",
        tracks.len(),
        format_start(kept, clock.total),
        plan["score"]
    );
    out
}
