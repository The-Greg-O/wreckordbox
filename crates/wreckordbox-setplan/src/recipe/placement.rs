use super::Check;
use serde::{Deserialize, Serialize};
use toml::Spanned;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub track: String,
    pub position: Option<usize>,
    pub at: Option<f64>,
    pub clock: Option<String>,
}

pub(crate) fn duration(text: &str) -> Option<u32> {
    let parts: Vec<_> = text.split(':').collect();
    if parts.len() != 3
        || parts[0].is_empty()
        || parts[1].len() != 2
        || parts[2].len() != 2
        || parts.iter().any(|p| !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let h = parts[0].parse::<u32>().ok()?;
    let m = parts[1].parse::<u32>().ok()?;
    let s = parts[2].parse::<u32>().ok()?;
    (m < 60 && s < 60).then_some(())?;
    h.checked_mul(3600)?.checked_add(m * 60 + s)
}

impl Pin {
    pub(crate) fn seconds(&self) -> Option<u32> {
        self.clock.as_deref().and_then(duration)
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub(crate) fn slot(&self, tracks: usize) -> Option<usize> {
        self.position.or_else(|| {
            self.at
                .map(|at| (at * tracks.saturating_sub(1) as f64).round() as usize + 1)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub name: String,
    pub from: f64,
    pub to: f64,
    pub playlist: Option<String>,
    pub genre: Option<String>,
    #[serde(default)]
    pub my_tags: Vec<String>,
    #[serde(default, deserialize_with = "energy")]
    pub energy: Option<String>,
    /// The Library's track selector resolves the section before sequencing.
    #[serde(skip)]
    pub members: std::collections::BTreeSet<String>,
}

fn energy<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Energy {
        Exact(u8),
        Range(String),
    }
    let text = match Energy::deserialize(input)? {
        Energy::Exact(n) => n.to_string(),
        Energy::Range(s) => s,
    };
    Ok(Some(text))
}

impl Section {
    #[must_use]
    pub fn covers(&self, at: f64) -> bool {
        at >= self.from && (at < self.to || self.to >= 1.0)
    }
}

impl Check<'_> {
    pub(super) fn sections(&mut self, raw: Vec<Spanned<Section>>) -> Vec<Section> {
        let mut sections: Vec<Section> = Vec::new();
        for item in raw {
            let s = item.get_ref();
            if s.name.trim().is_empty()
                || !(0.0..=1.0).contains(&s.from)
                || !(0.0..=1.0).contains(&s.to)
                || s.from >= s.to
            {
                self.at(
                    &item,
                    "a section needs a name and a span 0 <= from < to <= 1".into(),
                );
            }
            if let Some(other) = sections.iter().find(|q| s.from < q.to && q.from < s.to) {
                self.at(
                    &item,
                    format!("sections {:?} and {:?} overlap", other.name, s.name),
                );
            }
            sections.push(item.into_inner());
        }
        sections
    }

    pub(super) fn pins(&mut self, raw: &[Spanned<Pin>], count: Option<usize>) -> Vec<Pin> {
        let mut pins: Vec<Pin> = Vec::new();
        for item in raw {
            let p = item.get_ref();
            let location = usize::from(p.position.is_some())
                + usize::from(p.at.is_some())
                + usize::from(p.clock.is_some());
            if p.track.trim().is_empty()
                || location != 1
                || p.position == Some(0)
                || p.position.zip(count).is_some_and(|(n, k)| n > k)
                || p.at.is_some_and(|at| !(0.0..=1.0).contains(&at))
                || (p.clock.is_some() && p.seconds().is_none())
            {
                self.at(item,format!("pin {:?} needs a track and one placement: position within the set, at from 0 to 1, or clock H:MM:SS",p.track));
                continue;
            }
            if let Some(other) = pins.iter().find(|q| {
                q.track == p.track
                    || q.seconds().zip(p.seconds()).is_some_and(|(a, b)| a == b)
                    || count
                        .and_then(|n| q.slot(n).zip(p.slot(n)))
                        .is_some_and(|(a, b)| a == b)
            }) {
                self.at(
                    item,
                    format!("pins {:?} and {:?} collide", other.track, p.track),
                );
            }
            pins.push(p.clone());
        }
        pins
    }
}
