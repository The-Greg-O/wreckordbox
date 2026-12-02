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
    let mut out = String::new();
    for note in kept["notes"].as_array().into_iter().flatten() {
        let _ = writeln!(out, "{}", note.as_str().unwrap_or_default());
    }
    // A playlist read in Set view is headed as the playlist it is.
    let (what, id) = if kept["playlist"].is_string() {
        ("Playlist", &kept["playlist"])
    } else {
        ("Set plan", &kept["id"])
    };
    let _ = write!(
        out,
        "{what} {} · {}\n#  Start  ID  Title  Artist  BPM  Key  Energy  Intensity",
        cell(id),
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
    let texts = |value: &Value| -> Vec<String> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    };
    // One list, the same the window counts: the plan's problems as plain
    // sentences. A plan kept before it had them lists its violations.
    let problems = if plan["problems"]["sentences"].is_array() {
        texts(&plan["problems"]["sentences"])
    } else {
        texts(&plan["violations"])
    };
    for t in transitions {
        let mut rough = texts(&t["rough"]);
        if rough.is_empty() && plan.get("running_seconds").is_none() {
            rough = t["criteria"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|c| {
                    matches!(c["criterion"].as_str(), Some("key" | "tempo"))
                        && c["score"].as_f64().is_some_and(|s| s <= 0.0)
                })
                .filter_map(|c| c["reason"].as_str().map(str::to_owned))
                .collect();
        }
        if !rough.is_empty() {
            let _ = write!(out, "\n{}\u{2192}{}  rough: {}", t["from"], t["to"], rough.join(", "));
        }
    }
    for pin in plan["pins"].as_array().into_iter().flatten() {
        if pin["off"] != true {
            let _ = write!(out, "\n{}", pin["sentence"].as_str().unwrap_or_default());
        }
    }
    if !problems.is_empty() {
        let _ = write!(
            out,
            "\n{} {}:",
            problems.len(),
            if problems.len() == 1 { "problem" } else { "problems" }
        );
        for sentence in &problems {
            let _ = write!(out, "\n  {sentence}");
        }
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
    if let Some(mean) = plan["mean_transition_score"].as_f64() {
        let _ = write!(out, " · mean per transition {mean:.2}");
    }
    out
}
