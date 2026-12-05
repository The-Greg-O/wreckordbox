//! How alike two vectors are, and the candidates most like one.

/// The cosine of the angle between two vectors: 1 for the same direction,
/// 0 for unrelated, -1 for opposite. `None` when they are not the same
/// length, are empty, or one has no length to speak of.
#[must_use]
pub fn cosine(a: &[f32], b: &[f32]) -> Option<f64> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let (mut dot, mut aa, mut bb) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (&x, &y) in a.iter().zip(b) {
        let (x, y) = (f64::from(x), f64::from(y));
        dot += x * y;
        aa += x * x;
        bb += y * y;
    }
    let scale = (aa * bb).sqrt();
    if !scale.is_finite() || scale <= f64::MIN_POSITIVE {
        return None;
    }
    Some((dot / scale).clamp(-1.0, 1.0))
}

/// One candidate and how alike it is to what was asked about.
#[derive(Debug, Clone, PartialEq)]
pub struct Neighbour<K> {
    pub key: K,
    pub similarity: f64,
}

/// The `limit` candidates most like `query`, most alike first. Candidates
/// that cannot be compared with it ([`cosine`] answers `None`) are left
/// out; equally alike candidates keep the order they were given in.
pub fn nearest<'a, K>(
    query: &[f32],
    candidates: impl IntoIterator<Item = (K, &'a [f32])>,
    limit: usize,
) -> Vec<Neighbour<K>> {
    let mut ranked: Vec<Neighbour<K>> = candidates
        .into_iter()
        .filter_map(|(key, vector)| {
            cosine(query, vector).map(|similarity| Neighbour { key, similarity })
        })
        .collect();
    ranked.sort_by(|a, b| b.similarity.total_cmp(&a.similarity));
    ranked.truncate(limit);
    ranked
}
