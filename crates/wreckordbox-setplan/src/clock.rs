//! The Set view clock. Unknown durations take the mean known duration or five minutes.
use serde_json::Value;

pub struct Timeline {
    pub starts: Vec<f64>,
    pub total: f64,
    pub estimated: bool,
}

#[must_use]
pub fn timeline(durations: &[u32], transitions: &[Value], overlap: u32) -> Timeline {
    let known: Vec<_> = durations.iter().copied().filter(|n| *n > 0).collect();
    let count = u32::try_from(known.len()).unwrap_or(u32::MAX);
    let fallback = if count == 0 {
        300.0
    } else {
        known.iter().copied().map(f64::from).sum::<f64>() / f64::from(count)
    };
    let duration = |n: u32| if n == 0 { fallback } else { f64::from(n) };
    let mut starts = Vec::with_capacity(durations.len());
    let mut start = 0.0;
    let mut seam = 0.0;
    let overlap = f64::from(overlap.min(180));
    for (i, &len) in durations.iter().enumerate() {
        starts.push(start);
        let a = duration(len);
        if let Some(&next) = durations.get(i + 1) {
            let b = duration(next);
            let mix_out = transitions
                .get(i)
                .and_then(|t| t["mix_out_seconds"].as_f64());
            let mix_in = transitions
                .get(i)
                .and_then(|t| t["mix_in_seconds"].as_f64());
            let assumed = overlap.min((a * 0.45).floor());
            if mix_out.is_some() || mix_in.is_some() {
                seam =
                    (start + mix_out.unwrap_or(a - assumed).clamp(0.0, a)).max(seam + a.min(1.0));
                start = seam - mix_in.unwrap_or_default().clamp(0.0, b);
            } else {
                let ov = assumed.min((b * 0.45).floor());
                start += a - ov;
                seam = (start + ov / 2.0).max(seam + a.min(1.0));
            }
        }
    }
    Timeline {
        starts,
        total: durations
            .last()
            .map_or(0.0, |n| (start + duration(*n)).max(1.0)),
        estimated: known.len() != durations.len(),
    }
}
