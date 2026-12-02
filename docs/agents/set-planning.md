# Set planning: a guide for agents

Read this before you write a Recipe or build a Set plan. It gives the
musical and arithmetic basis of harmonic mixing, tempo and energy flow, and
how each maps onto the Recipe that `wreckordbox set-plan build` reads. Terms
are as in the project's glossary: Recipe, Set plan, Situation, Intensity,
Energy. Print this guide with `wreckordbox set-plan guide` (`--json` gives
it in sections), or call the MCP tool `read_set_planning_guide`; neither
needs the service or reads the Library.

Every table and number below is recomputed by a test
(`crates/wreckordbox-setplan/tests/guide.rs`) from pitch-class sets, equal
temperament and this app's own key arithmetic and scoring, so the document
cannot drift from the arithmetic. Each statement is marked by kind:
**derived** (acoustics, equal temperament, set arithmetic: checkable),
**convention** (DJ practice or one vendor's guidance, attributed by name),
or **unverified** (not checked). Everything here is a default the DJ
overrides.

## 1. Keys

### Equal temperament and the circle of fifths (derived)

Pitch classes are numbered C=0, C#/Db=1, D=2, Eb=3, E=4, F=5, F#/Gb=6,
G=7, Ab=8, A=9, Bb=10, B=11, with arithmetic mod 12. In twelve-tone equal
temperament a semitone is the frequency ratio 2^(1/12) (about 1.059463),
100 cents; s semitones are 2^(s/12).

The pure fifth is 3:2 (1200 x log2(1.5) = 701.96 cents); the tempered fifth
of 7 semitones is 2^(7/12) = 1.498307, 700 cents, 1.96 cents flat. Tempered
thirds are much further from pure: the major third is 13.69 cents sharp of
5:4 and the minor third 15.64 cents flat of 6:5.

Because 7 and 12 are coprime, repeatedly adding 7 (a fifth) visits all
twelve pitch classes before returning: the circle of fifths. And
7 x 7 = 49 = 1 mod 12, so 7 is its own inverse mod 12.

A major scale on tonic p is p + {0, 2, 4, 5, 7, 9, 11}: seven consecutive
places on the circle of fifths, p + 7j for j = -1..5. Moving the tonic a
fifth up shifts that window by one place: six tones stay, the fourth
degree rises a semitone (C major to G major: F becomes F#). So keys a
fifth apart share six of seven tones. In general two scales of the same
mode d places apart on the circle share max(2, 7 - d) tones (two 7-tone
sets out of 12 always share at least 7 + 7 - 12 = 2):

<!-- table: shared-by-distance -->
| Places apart on the circle (d) | Shared scale tones |
|---|---|
| 0 | 7 |
| 1 | 6 |
| 2 | 5 |
| 3 | 4 |
| 4 | 3 |
| 5 | 2 |
| 6 | 2 |

### Relative and parallel keys (derived)

- The natural minor scale on p is p + {0, 2, 3, 5, 7, 8, 10}: the same seven
  tones as the major scale on p + 3, its **relative major** (A minor and C
  major). They share 7 of 7 scale tones and 2 of 3 tonic-triad tones
  (A minor {A, C, E}, C major {C, E, G}). A minor track that raises its
  seventh (harmonic minor, G# in A minor) shares 6 of 7 with the relative
  major and clashes with its fifth (G).
- The **parallel** major and minor share the tonic: natural scales share 4
  of 7 tones ({0, 2, 5, 7} above the tonic; 5 of 7 against harmonic minor,
  6 of 7 against ascending melodic minor) and 2 of 3 tonic-triad tones
  (root and fifth). The parallel major's scale lies 3 places clockwise of
  the minor's on the circle.

Standard references for these facts: Kostka and Payne, *Tonal Harmony*;
Aldwell and Schachter, *Harmony and Voice Leading* (print, not opened for
this guide).

### The Camelot wheel and Open Key

The Camelot wheel numbers the circle of fifths like a clock: 1 to 12, one
fifth up per step; `A` is the minor ring, `B` the major ring, `nA` the
relative minor of `nB`, anchored at 8A = A minor and 8B = C major
(**convention**: devised by Mark Davis and popularised by Mixed In Key; see
References). Open Key (beaTunes, used by Traktor) is the same clock turned
so that 1m = A minor and 1d = C major. With p the tonic's pitch class:

- Camelot k to tonic: minor p = (7k + 1) mod 12; major p = (7k + 4) mod 12.
- Tonic to Camelot: minor k = ((7p + 4) mod 12) + 1; major k = ((7p + 7) mod 12) + 1.
- Camelot to Open Key: o = ((k + 4) mod 12) + 1 (A to m, B to d); back:
  k = ((o + 6) mod 12) + 1.
- Transposing a key up s semitones moves it +7s mod 12 on the wheel, same
  ring; a wheel step of +k transposes by 7k mod 12 semitones.

<!-- table: camelot -->
| Camelot | Minor key | Tonic | rekordbox | Open Key | Camelot | Major key | Tonic | rekordbox | Open Key |
|---|---|---|---|---|---|---|---|---|---|
| 1A | G#m / Abm | 8 | Abm | 6m | 1B | B / Cb | 11 | B | 6d |
| 2A | D#m / Ebm | 3 | Ebm | 7m | 2B | F# / Gb | 6 | F# | 7d |
| 3A | Bbm / A#m | 10 | Bbm | 8m | 3B | Db / C# | 1 | Db | 8d |
| 4A | Fm | 5 | Fm | 9m | 4B | Ab / G# | 8 | Ab | 9d |
| 5A | Cm | 0 | Cm | 10m | 5B | Eb / D# | 3 | Eb | 10d |
| 6A | Gm | 7 | Gm | 11m | 6B | Bb / A# | 10 | Bb | 11d |
| 7A | Dm | 2 | Dm | 12m | 7B | F | 5 | F | 12d |
| 8A | Am | 9 | Am | 1m | 8B | C | 0 | C | 1d |
| 9A | Em | 4 | Em | 2m | 9B | G | 7 | G | 2d |
| 10A | Bm | 11 | Bm | 3m | 10B | D | 2 | D | 3d |
| 11A | F#m / Gbm | 6 | F#m | 4m | 11B | A | 9 | A | 4d |
| 12A | C#m / Dbm | 1 | Dbm | 5m | 12B | E | 4 | E | 5d |

The rekordbox column is the Classic spelling this app shows and stores
(`rbl-index` `key.rs`); it was not checked against rekordbox itself. The
app reads all the spellings in the table, Camelot codes and Open Key.

### Moves between keys

For keys (k1, ring1) to (k2, ring2): the clockwise step is
(k2 - k1) mod 12, the tonic shift is (p2 - p1) mod 12 semitones up. "Cost"
is what this app charges for the move (`Camelot::step_to`: directed, by the
clockwise step and the two rings), and "Key score" its contribution at
weight 1, 1 - cost / 6. Shared tones and triad tones are derived; names,
uses and the costs are **convention** (Mixed In Key unless marked; the
consonant/clashing diagonal split is Mixed In Key's *Beyond Beatmatching*,
ch. 8, as reported by the research review, and agrees with the triad
count). The costs follow the triad count and the review's grading: the
parallel key keeps the root and fifth and costs 2, the tritone ring flip
keeps nothing and costs 6, like the tritone.

<!-- table: moves -->
| Move | From | To | Arithmetic | Tonic up | Shared tones | Triad tones | Cost | Key score | Use |
|---|---|---|---|---|---|---|---|---|---|
| Same key | 8A | 8A | k | 0 | 7 | 3 | 0 | 1 | long blends |
| +1, fifth up | 8A | 9A | k + 1 | 7 | 6 | 1 | 1 | 0.8333 | long blends |
| -1, fifth down | 8A | 7A | k - 1 | 5 | 6 | 1 | 1 | 0.8333 | long blends |
| Relative major | 8A | 8B | k, ring | 3 | 7 | 2 | 1 | 0.8333 | long blends; brighter |
| Relative minor | 8B | 8A | k, ring | 9 | 7 | 2 | 1 | 0.8333 | long blends; darker |
| Consonant diagonal | 8A | 7B | k - 1, ring | 8 | 6 | 2 | 1.5 | 0.75 | medium blends |
| Consonant diagonal | 8B | 9A | k + 1, ring | 4 | 6 | 2 | 1.5 | 0.75 | medium blends |
| Clashing diagonal | 8A | 9B | k + 1, ring | 10 | 6 | 0 | 3 | 0.5 | drums only, or a cut |
| Clashing diagonal | 8B | 7A | k - 1, ring | 2 | 6 | 0 | 3 | 0.5 | drums only, or a cut |
| +2, "Energy Boost" | 8A | 10A | k + 2 | 2 | 5 | 0 | 2 | 0.6667 | short blends, drops |
| -2, whole tone down | 8A | 6A | k - 2 | 10 | 5 | 0 | 2 | 0.6667 | short blends; a release |
| Parallel major | 8A | 11B | k + 3, ring | 0 | 4 | 2 | 2 | 0.6667 | breakdown to drop |
| Parallel minor | 8B | 5A | k - 3, ring | 0 | 4 | 2 | 2 | 0.6667 | breakdown to drop |
| Tritone ring flip | 8A | 5B | k - 3, ring | 6 | 4 | 0 | 6 | 0 | avoid |
| -3, "Pay Attention" | 8A | 5A | k - 3 | 3 | 4 | 1 | 3 | 0.5 | short blends, cuts |
| +3 | 8A | 11A | k + 3 | 9 | 4 | 1 | 3 | 0.5 | short blends, cuts |
| +4, major third | 8A | 12A | k + 4 | 4 | 3 | 1 | 4 | 0.3333 | cuts |
| -4 | 8A | 4A | k - 4 | 8 | 3 | 1 | 4 | 0.3333 | cuts |
| +7, semitone up ("Jaws Mix") | 8A | 3A | k + 7 | 1 | 2 | 0 | 5 | 0.1667 | cuts only |
| -7, semitone down | 8A | 1A | k - 7 | 11 | 2 | 0 | 5 | 0.1667 | cuts only |
| +6, tritone | 8A | 2A | k + 6 | 6 | 2 | 0 | 6 | 0 | hard cuts only |

Notes:

- Same key, +1, -1 and A/B with the same number are Mixed In Key's basic
  compatible moves. +2 is two fifths up, a whole tone (A minor to B minor).
  +7 is +7 x 7 = 49 = 1 semitone; Mixed In Key also writes it as -5 and
  calls it the Jaws Mix (**convention**).
- The two diagonals share six scale tones each. The consonant one (8A to
  7B, 8B to 9A) keeps two tonic-triad tones (a third-related tonic); the
  clashing one (8A to 9B, 8B to 7A) keeps none, and a harmonic-minor
  leading tone clashes by a semitone with the major key's tonic.
- Parallel major and minor share the bass root and fifth; do not layer
  the two different thirds. The other A/B flip at three places (8A to 5B)
  puts the roots a tritone apart.
- Shared tones are a proxy. Unpitched intros and outros mix in any key; a
  low cut on one deck at the phrase boundary removes most low-end
  clashing; two lead vocals clash even in one key (**convention**).

## 2. Tempo

### Percent, ratio and BPM (derived)

A change from x to y BPM is (y - x) / x x 100 percent of the outgoing
tempo; one BPM is 100 / x percent (0.83% at 120, 0.78% at 128). Perception
and time-stretching both follow the ratio y / x, so a fixed BPM step is a
different change at different tempos:

<!-- table: bpm-steps -->
| From | To | Change (%) | Semitones without key lock | Cents |
|---|---|---|---|---|
| 70 | 74 | 5.714 | 0.962 | 96.2 |
| 100 | 104 | 4 | 0.679 | 67.9 |
| 125 | 129 | 3.2 | 0.5453 | 54.5 |
| 140 | 144 | 2.857 | 0.4877 | 48.8 |
| 174 | 178 | 2.299 | 0.3935 | 39.3 |

Percent of the outgoing tempo is not symmetric: 120 to 125 is +4.167%,
125 to 120 is -4.000%, though both are the same stretch (|ln(125/120)| =
0.0408). The fader setting the incoming track needs to meet the outgoing
one is x / y - 1: from 120 to 126 BPM the change is +5.00% of the outgoing
tempo, but the incoming track is played at -4.76%. This app measures a
change symmetrically, as the larger tempo over the smaller less 1: 120 to
125 and 125 to 120 are both 4.17%.

### Pitch without key lock (derived)

Without key lock, a player changes tempo by playing faster, so every
frequency scales by 1 + p / 100 and pitch moves by
semitones = 12 x log2(1 + p / 100); inversely p = 100 x (2^(s/12) - 1).

<!-- table: tempo-pitch -->
| Tempo change (%) | Up: semitones | Up: cents | Down: semitones | Down: cents |
|---|---|---|---|---|
| 1 | 0.1723 | 17.2 | -0.174 | -17.4 |
| 2 | 0.3428 | 34.3 | -0.3498 | -35 |
| 3 | 0.5117 | 51.2 | -0.5273 | -52.7 |
| 4 | 0.679 | 67.9 | -0.7067 | -70.7 |
| 5 | 0.8447 | 84.5 | -0.888 | -88.8 |
| 6 | 1.0088 | 100.9 | -1.0712 | -107.1 |
| 7 | 1.1713 | 117.1 | -1.2564 | -125.6 |
| 8 | 1.3324 | 133.2 | -1.4435 | -144.4 |

One semitone up is +5.9463% (2^(1/12) - 1); one semitone down is -5.6126%
(2^(-1/12) - 1). Half a semitone (50 cents) is +2.9302% or -2.8468%; two
semitones are +12.2462% or -10.9101%.

**The effective key after a tempo change.** If track A (at BPM a) and
track B (at BPM b) are beatmatched without key lock, B sounds
12 x log2(a / b) semitones higher relative to A, whichever deck moves. Write
that as n + e, n the nearest whole number of semitones, e the rest:

- n moves B's effective key 7n mod 12 places on the wheel, same ring. A
  track at 120 BPM in 1A played at 127.1 BPM (+5.92%) rises 0.9952
  semitones and sounds in 8A, 0.48 cents flat: a match with an 8A track at
  127.1. The same tempo change on an 8A track makes it 3A, a semitone clash.
- e is a detuning between keys. At |e| from 0.25 to 0.5 semitones (tempo
  changes from about 1.45% to 4.43%) neither key fits: two 8A tracks at 125
  and 129 BPM are 54.5 cents apart, and their bass at 110 Hz beats at 3.5 Hz,
  at 440 Hz at 14.1 Hz.

As a working rule, a tempo change of up to about 1.5% (26 cents) leaves the
labelled key usable without key lock (**convention**; the threshold is a
judgement, not a measurement). A Recipe for a DJ who plays without key lock
says `key.key_lock = false`: the sequencer then shifts each incoming key by
the whole semitones of the change before scoring the move, and
`key.max_detune = 25` (cents) refuses what is left beyond that rule.

**Key lock.** Pioneer DJ's Master Tempo, Serato's and Engine DJ's Key
Lock, Traktor's Key Lock keep pitch while changing tempo by
time-stretching. Its artefacts (softened or doubled transients, a watery or
metallic top, smeared sub-bass) grow with the stretch (derived in kind; how
much at a given setting depends on the algorithm and is **unverified** for
any player). Ranges DJs describe (**convention**, as gathered by the
research review): up to 1% many play without key lock (17 cents); up to 3
to 4% key lock is transparent for long blends; 4 to 6% works for shorter
blends; beyond 8 to 10% artefacts are plain. Pioneer players offer fader
ranges of 6, 10 and 16 percent and a wide range (**unverified** per model).

### Half and double time, and drift (derived, then convention)

A track at 70 BPM sits on a 140 BPM grid at double time with no stretch
and no pitch change; so does 87 against 174. The tempo distance folded by
octaves is min over k in {-1, 0, 1} of |2^k y - x| / x. Bridges such as 70 to
140 (halftime to dubstep) and 85 to 170 (hip-hop to drum and bass) are
common (**convention**, Mixed In Key's *Power Block Mixing*).

Per transition, 1.5 to 3% is commonly preferred for long blends and 4 to
6% is a practical ceiling with key lock; over a one-hour club slot a drift
of some 3 to 8 BPM upwards is typical (**convention**, from the research
review's sources; **unverified** here). A per-transition limit does not
bound the drift: m percent per step over n tracks allows up to
(1 + m / 100)^(n - 1) - 1, which is +80.1% for 4% over 16 tracks and
+16.1% for 1%. In a Recipe, `tempo.fold = true` measures by the folded
distance, and `tempo.min_bpm` / `tempo.max_bpm` bound the whole set.

## 3. Energy and Intensity

- **Energy** is the DJ's own 1 to 5 judgement, stored as the track's star
  rating. It is not measured; use it to choose the pool (`set-plan build
  ... --energy 3..5`), or let it stand in for a track with no Intensity
  (`intensity.missing = "energy"`, as (Energy - 1) / 4: 1 star 0, 3 stars
  0.5, 5 stars 1). Mixed In Key's own
  Energy Level runs 1 to 10 and is a different, measured scale
  (**convention**).
- **Intensity** is this app's measurement (0 to 1) of how hard a track hits
  and how that changes over its length (`wreckordbox intensity measure`).
  Method version 3 weighs how loud the master is (0.30), how sharply things
  strike in the mids (0.30), in the kick (0.15) and in the bright end
  (0.15), and the tempo (0.10), on one fixed scale. The Recipe works on the
  track's summary Intensity: **the track at its hardest**, the 90th
  percentile of its curve, so a long breakdown does not lower it.

What the version 3 scale looks like in a house and techno Library:

| Library rank | 5% | 25% | 50% | 75% | 95% |
|---|---|---|---|---|---|
| Intensity | 0.26 | 0.46 | 0.59 | 0.73 | 0.85 |

Against the DJ's Energy the medians are about 0.36 (2 stars), 0.59 (3),
0.75 (4) and 0.90 (5), close to the stand-in (Energy - 1) / 4, with
neighbouring levels overlapping. So a shape value means roughly: 0.3 to 0.45
a warm-up track, 0.5 to 0.65 the middle of the Library, 0.7 to 0.8 a
peak-time track, above 0.85 the hardest twentieth.

**The version marker.** These numbers are version 3's. Method version 2
packed the same Library between 0.63 and 0.87, so a Recipe says which
version its Intensity numbers are written for: `version = 3` under
`[intensity]`. A Recipe with no marker, or an older one, is refused by
`set-plan check` and `set-plan build`. To convert a version 2 shape, at the
same Library rank 0.70, 0.75, 0.79, 0.83 and 0.87 become 0.41, 0.50, 0.61,
0.74 and 0.85, and a `max_step` grows about 2.5 times (0.2 becomes about
0.5); then check the result against the pool's values, because the two
versions also rank tracks differently. A pool track still measured by
version 2 is left out as "waiting to be measured again" until
`intensity measure` has measured it again.

Why summary Intensity can disagree with the DJ's Energy:

- Loudness follows mastering: a decibel of master level moves a mid-scale
  Intensity about 0.04, so a modern brickwalled master reads harder than a
  dynamic older one, though the DJ gains them to the same level.
- A slow or half-time track reads lower: 10% of the measure is tempo
  against 128 BPM (a grid under 90 BPM counts double).
- Melodic tracks with soft attacks read lower than the floor may feel them.
- Groove, vocals, familiarity and genre are not measured.

The scale is absolute, but pools differ; read a pool's spread
(`intensity list --track ...`) before choosing shape values, and pull the
shape into the range the pool covers.

### Set shapes as Intensity curves

The Recipe's shape is points `{ at, intensity }`, `at` from 0 (first
track) to 1 (last), joined by straight lines and flat outside the first
and last points. Position i (from 0) of n tracks is at i / (n - 1). These
arcs are **convention** (gathered by the research review from Brewster and
Broughton, *How to DJ Right*; Mixed In Key; Golden and Etro, *The Time Line
of a Dance Floor*):

| Shape | Use | Points (at, intensity) |
|---|---|---|
| Warm-up | opening 60 to 90 minutes | (0, 0.32), (0.45, 0.44), (0.8, 0.55), (1, 0.6) |
| Build to peak | a 60 to 90 minute showcase | (0, 0.45), (0.35, 0.62), (0.5, 0.56), (0.82, 0.86), (1, 0.78) |
| Peak-time hour | main slot | (0, 0.7), (0.3, 0.84), (0.5, 0.68), (0.8, 0.88), (1, 0.78) |
| Closing | after the peak | (0, 0.74), (0.25, 0.78), (0.65, 0.58), (0.9, 0.42), (1, 0.34) |
| Waves | a long resident set | (0, 0.4), (0.22, 0.68), (0.32, 0.52), (0.6, 0.8), (0.7, 0.62), (0.9, 0.87), (1, 0.55) |

The points are written for Intensity method version 3 (a Recipe using them
carries `version = 3`). On that scale a warm-up runs from the Library's
calmer quarter to its middle and stays below the next DJ; a peak hour sits
in the top quarter and breathes once, down to the middle, before its climax;
waves give dancers rests so each peak feels higher.

### Step size between neighbours (derived)

On a segment from (at1, i1) to (at2, i2), neighbouring targets differ by
|i2 - i1| / (at2 - at1) / (n - 1). If `intensity.max_step` is below the
steepest segment's step, the shape cannot be followed and the plan lags
behind it; leave slack for a pool that does not have the exact values
(the research review suggests 0.05 to 0.10, **convention**). Steps between
neighbours that DJs describe (**convention**, on a scale where a Library's
middle half spans about 0.27, as version 3's does): up to about 0.06 to 0.12
feels seamless; +0.10 to +0.18 is a deliberate lift; -0.12 to -0.22 a
breather after a climax; beyond 0.25 to 0.30 a change of regime for a cut
or a breakdown. Two tracks at the same Library rank are rarely closer than
a few hundredths, so a `max_step` under about 0.1 leaves few plans.

### Key moves and perceived energy (convention)

Raising the tonal centre (+2, +7) is heard as a lift and lowering it (-2,
-7) as a release; minor to major brightens, major to minor darkens. Mixed
In Key pairs energy boosts with rising Energy and suggests one every 20 to
30 minutes, and cautions that a key change alone does not guarantee a rise
in energy (as reported by the research review). This app costs +2 and -2
alike against `key.max_moves`, but in the score an energy boost where the
Recipe's Intensity shape rises, or a wind-down where it falls, costs half a
move less, and half a move more against the shape (section 4).

## 4. How this app sequences: the Recipe and the scores

### The Recipe

A Recipe is a TOML file, `version = 1`. A section left out is a criterion
not used: it neither scores nor limits. Unknown keys are refused. Check one
with `wreckordbox set-plan check RECIPE`: every mistake is listed with its
line.

| Field | Meaning | Hard limit? |
|---|---|---|
| `version` | 1 | |
| `name` | for the DJ | |
| `tracks` | how many tracks the plan holds, 2 to 200. Choose either this or `length` | yes |
| `length` | Requested Running time as H:MM:SS, within half the final track’s duration | yes |
| `overlap_seconds`, `start_clock` | Assumed overlap (default 30 seconds) and optional 24-hour start label (HH:MM) | |
| `[[pin]]` | Track ID with one of `position`, `at`, or running `clock` | yes |
| `[[section]]` | Named `from`/`to` span with playlist, genre, My Tag or Energy selectors | yes |
| `intensity.version` | the Intensity method version the section's numbers are written for: `3`. Required with the section; a Recipe without it, or with an older one, is refused with how to convert (section 3) | |
| `intensity.shape` | the curve of section 3 | |
| `intensity.max_step` | most Intensity change between neighbours, above 0, at most 1 | yes |
| `intensity.missing` | a track with no Intensity: `"leave_out"` (default), `"allow"` (unscored; cannot go with `max_step`) or `"energy"` (its Energy stands in, (Energy - 1) / 4; a track with neither is left out) | |
| `intensity.step_weight` | how much a step between neighbours that differs from the shape's own step costs, 0 or more, default 0.5 (0: the curve only) | |
| `tempo.max_change` | most tempo change in percent, the larger tempo over the smaller, above 0 | yes |
| `tempo.fold` | `true`: half and double time count as the same tempo (70 meets 140); default `false` | |
| `tempo.min_bpm`, `tempo.max_bpm` | the set's tempo range; a track outside it (folded, with `fold`) is left out and named | yes |
| `key.max_moves` | the most a move may cost (moves table), 0 to 7 | yes |
| `key.key_lock` | `true` (default): a tempo change keeps the key; `false`: the incoming key is heard shifted by the change | |
| `key.max_detune` | with `key_lock = false` only: the most detuning in cents left after the shift, above 0, at most 50 | yes |
| `key.variety` | 0 to 1, default 0: how much of the weight a same-key transition loses, so a set does not sit in one key | |
| `situations.place` | `{ situation, from, to, require }`: where a Situation belongs, as fractions; `require = true` makes every track there carry it | `require` only |
| `recency.half_life_days`, `recency.as_of` | favour recent additions; `as_of` YYYY-MM-DD, default the newest addition in the pool | |
| `genre.mix` | `"vary"` (neighbours of different genres) or `"stay"` | |
| `<section>.weight` | how much the criterion counts, 0 or more, default 1 | |

Situation names must be the Tag schema's `situation` terms when the
Library has a schema; `set-plan check` lists them when one is wrong. A
required place makes the Recipe unsatisfiable when no track of the pool
carries that Situation.

What `key.max_moves` admits, by the moves table's cost: 0 = same key only;
1 = the basic moves (+1, -1, relative), all safe for long blends; 2 adds
the consonant diagonal (1.5), +2/-2 and the parallel keys; 3 adds the
clashing diagonal and +3/-3; 4 the major thirds; 5 the semitone moves; 6
or 7 any key. A Recipe written for the old count reads the same at 0 and
1; at 2 it no longer admits the clashing diagonal, and the parallel keys
now need 2 instead of 4. Without key lock the cost is of the key as heard.

### The scores

Each transition is scored on every criterion the Recipe uses, for the
incoming track. Contributions are rounded to 4 places; a transition's score
is their sum, and the plan's score is the opening (the first track's
position criteria) plus every transition.

| Criterion | Contribution (w = the section's weight) |
|---|---|
| `intensity` | w x (1 - abs(Intensity - target)) - w x `step_weight` x abs(step - the shape's step); the first track has no step |
| `key` | w x (1 - cost / 6) x (1 - detuning cents / 50), cost from the moves table (+2 or -2 half a move less with the shape, half more against it); a same key loses w x `variety` |
| `tempo` | w x max(0, 1 - change % / S), S = `max_change`, or 8 without one; the change is the larger tempo over the smaller (folded with `fold`) |
| `situations` | +w if the track carries a Situation placed here, -w if it carries one placed elsewhere, else 0 |
| `recency` | w x 0.5 ^ (age in days / half_life_days) |
| `genre` | w if the mix is as wanted, else 0 |

A key or tempo the data does not give (a track with no key or no tempo)
scores half the weight, between a clash (0) and a match (w), and the
reason names the track: unknown is not the worst case.

<!-- table: key-score -->
| Cost | Key score at weight 1 |
|---|---|
| 0 | 1 |
| 1 | 0.8333 |
| 1.5 | 0.75 |
| 2 | 0.6667 |
| 3 | 0.5 |
| 4 | 0.3333 |
| 5 | 0.1667 |
| 6 | 0 |

Exchange rates at weight 1: a basic key move (cost 1) costs 1/6 (0.1667),
the same as an Intensity 0.1667 off its target or a tempo change of a
sixth of S (0.67% at S = 4). The sum is compensatory: a transition scoring 1, 1 and 0 (a perfect
Intensity and tempo with a tritone) totals 2.0 and beats one scoring 0.65
on all three (1.95). Only the hard limits stop a bad move; set them for
what must never happen, and use weights for preferences. The research
review suggests `intensity.weight` about 1.3 to 1.6 times `key.weight`, so a
same-key run does not override the curve, and modest recency and genre
weights (0.3 to 0.6) (**convention**, a starting point to adjust).

A build keeps all hard limits. A draft edit reports any limits the new order breaks. The search is a beam of
48 partial orders, so under very tight limits it can report a Recipe
unsatisfiable when a plan exists; loosen the limit it names. Missing data
is named: a track without Intensity (unless `missing = "allow"`, or
`"energy"` and it has an Energy rating), without tempo under a tempo limit
or range (or `max_detune`), without key under a key limit, or with a tempo
outside the range, is listed in `left_out` with what it lacks; a key or
tempo scored without data gives half the weight and says why, Intensity,
Situations, recency and genre give 0 and say why.

### Reading a transition

`set-plan show ID --json` gives `plan.transitions[]` with `score` and
`criteria[] { criterion, score, reason }`. Worked example, weights 1,
`tempo.max_change = 4`, from a track at 124 BPM in 8A with Intensity 0.60
to one at 126 BPM in 9A with Intensity 0.62, where a flat shape wants 0.60:

<!-- table: worked-transition -->
| Criterion | Arithmetic | Score |
|---|---|---|
| intensity | 1 - abs(0.62 - 0.60) - 0.5 x abs(0.02 - 0) | 0.97 |
| key | 1 - 1 / 6 | 0.8333 |
| tempo | 1 - (126 / 124 - 1) x 100 / 4 = 1 - 1.6129 / 4 | 0.5968 |
| total | | 2.4001 |

The reasons read "Intensity 0.62 where the shape wants 0.60, a step of
+0.02 from 0.60 where the shape steps +0.00", "8A to 9A, +1, a fifth up"
and "124.00 to 126.00 BPM, +1.6%". A
low criterion in a good plan is the cost of keeping another; an
unsatisfiable Recipe names the criterion in the way, the limits that alone
block it, and the position where it stopped.

### Words in answers

Every word a transition's `reason` or `rough` note, or a plan's problem,
can use. The key moves are named by direction on the Camelot wheel; their
costs are in the moves table of section 1.

<!-- table: words -->
| Word | Meaning |
|---|---|
| same key | the two tracks are in one key; cost 0 |
| +1, a fifth up | one step clockwise on the same ring (8A to 9A); cost 1 |
| -1, a fifth down | one step anticlockwise on the same ring (8A to 7A); cost 1 |
| relative major | the same number, minor to major (8A to 8B); cost 1 |
| relative minor | the same number, major to minor (8B to 8A); cost 1 |
| consonant diagonal | one step and a change of ring that keeps two triad tones (8A to 7B, 8B to 9A); cost 1.5 |
| clashing diagonal | one step and a change of ring that keeps none (8A to 9B, 8B to 7A); cost 3 |
| +2, energy boost | two steps clockwise, a whole tone up (8A to 10A); cost 2 |
| -2, wind-down | two steps anticlockwise, a whole tone down (8A to 6A); cost 2 |
| parallel major | the same root, minor to major (8A to 11B); cost 2 |
| parallel minor | the same root, major to minor (8B to 5A); cost 2 |
| +3 | three steps clockwise on the same ring; cost 3 |
| -3 | three steps anticlockwise on the same ring; cost 3 |
| +4 | four steps clockwise on the same ring; cost 4 |
| -4 | four steps anticlockwise on the same ring; cost 4 |
| +7, a semitone up | the same ring, a semitone up (8A to 3A); cost 5 |
| -7, a semitone down | the same ring, a semitone down (8A to 1A); cost 5 |
| tritone | six steps on the same ring (8A to 2A); cost 6 |
| tritone ring flip | a change of ring with the roots a tritone apart (8A to 5B); cost 6 |
| ring change | any other move that changes ring (minor to major or back) and is not one of the named ones above: two or more steps round the wheel plus the change, such as 8A to 10B. Cost: the shorter way round plus one, at most 6 |
| with the shape | a +2 or -2 move where the Intensity shape rises or falls: half a move cheaper when it goes the shape's way |
| against the shape | the same move going against the shape: half a move dearer |
| heard as | without key lock (`key_lock = false`), the incoming key after the tempo change has shifted its pitch, with the semitones and the cents left over |
| the Recipe wants variety | a same-key move marked down by `key.variety`, or a genre criterion with `mix = "vary"` |
| the shape wants, the shape steps | the Intensity the Recipe's `shape` asks for at this position, and its change from the position before |
| standing in for Intensity | under `missing = "energy"`, the DJ's Energy rating used as (Energy - 1) / 4 |
| played at half time, played at double time | under `tempo.fold`, the incoming tempo counted at half or double |
| belongs here, belongs from | a Situation the Recipe places at this position, or at another |
| rough | a transition Set view flags for the DJ's attention, with why: a key move costing more than 2 (by its name above), a tempo change of 2.5% or more (or three quarters of `tempo.max_change`, if smaller), or an Intensity step of 0.18 or more (or three quarters of `intensity.max_step`). Rough is a note, not a broken limit: a rough transition can be inside every limit |
| tempo -4.8% | the tempo change as the tempo criterion and `tempo.max_change` measure it: the larger tempo over the smaller, minus one, signed minus when the incoming track is slower. One figure everywhere: 152 to 120 BPM is -26.7% |
| breaks | a hard limit of the Recipe is exceeded by this transition; it is one of the plan's problems |
| problem | anything in `plan.problems`: a broken limit, a missed length, a track outside its section's selection or lacking what the Recipe needs, a pin off its place |
| pin, asked, starts, early, late | where a `[[pin]]` was asked and where its track starts now; a clock pin more than 30 seconds early or late is a problem |
| left out | a pool track the Recipe could not use, with what it lacks |

### Example Recipes

Save one to a file, check it, then build from a pool:

    wreckordbox set-plan check warm-up.toml
    wreckordbox set-plan build warm-up.toml --playlist "Warm-up pool" --source agent:NAME
    wreckordbox set-plan show ID --json

The Situation names are examples: use the Tag schema's terms, or leave the
section out. Adapted from the research review's examples.

A warm-up hour: 12 tracks at about 5 minutes each, a steady ramp with no
zigzag, tight tempo, basic key moves only and not all in one key, one
genre, an opener first.

```toml
version = 1
name = "Warm-up hour"
tracks = 12

[intensity]
version = 3
shape = [
  { at = 0.0, intensity = 0.32 },
  { at = 0.45, intensity = 0.44 },
  { at = 0.8, intensity = 0.55 },
  { at = 1.0, intensity = 0.6 },
]
max_step = 0.12
step_weight = 0.6
weight = 1.4

[tempo]
max_change = 2.5
weight = 1.2

[key]
max_moves = 1
variety = 0.1
weight = 1.0

[situations]
place = [{ situation = "opener", from = 0.0, to = 0.0, require = true }]
weight = 0.8

[recency]
half_life_days = 120
weight = 0.4

[genre]
mix = "stay"
weight = 0.6
```

A peak-time hour: 15 tracks at about 4 minutes, high with one breather
before the climax, +2, -2, the consonant diagonal and the parallel keys
allowed (not the clashing diagonal), half and double time folded, fresher
tracks favoured.

```toml
version = 1
name = "Peak-time hour"
tracks = 15

[intensity]
version = 3
shape = [
  { at = 0.0, intensity = 0.7 },
  { at = 0.3, intensity = 0.84 },
  { at = 0.5, intensity = 0.68 },
  { at = 0.8, intensity = 0.88 },
  { at = 1.0, intensity = 0.78 },
]
max_step = 0.22
weight = 1.5

[tempo]
max_change = 3.5
fold = true
weight = 1.0

[key]
max_moves = 2
variety = 0.15
weight = 1.0

[situations]
place = [{ situation = "peak", from = 0.2, to = 0.86 }]
weight = 1.0

[recency]
half_life_days = 60
weight = 0.6

[genre]
mix = "stay"
weight = 0.5
```

A closing set: 13 tracks at about 5.5 minutes, a short hold and then a
landing, room for a slow tempo wind-down but not below 100 BPM, the DJ's
Energy standing in for unmeasured tracks, a closer last.

```toml
version = 1
name = "Closing set"
tracks = 13

[intensity]
version = 3
shape = [
  { at = 0.0, intensity = 0.74 },
  { at = 0.25, intensity = 0.78 },
  { at = 0.65, intensity = 0.58 },
  { at = 0.9, intensity = 0.42 },
  { at = 1.0, intensity = 0.34 },
]
max_step = 0.18
missing = "energy"
weight = 1.4

[tempo]
max_change = 4.0
min_bpm = 100
weight = 0.9

[key]
max_moves = 2
weight = 1.1

[situations]
place = [
  { situation = "afterhours", from = 0.3, to = 0.92 },
  { situation = "closer", from = 1.0, to = 1.0, require = true },
]
weight = 1.2

[recency]
half_life_days = 180
weight = 0.3

[genre]
mix = "vary"
weight = 0.5
```

Each example's steepest shape segment against its `max_step` (slope in
Intensity per unit of `at`; step = slope / (tracks - 1)):

<!-- table: steepest-step -->
| Recipe | Tracks | Steepest slope | Step per track | max_step |
|---|---|---|---|---|
| Warm-up hour | 12 | 0.3143 | 0.0286 | 0.12 |
| Peak-time hour | 15 | 0.8 | 0.0571 | 0.22 |
| Closing set | 13 | 0.8 | 0.0667 | 0.18 |

The warm-up's steepest segment is 0.45 to 0.8, the peak hour's the
breather from 0.3 to 0.5, the closing set's the last, from 0.9 to 1.

For a sunset set from 7:00 to 9:30 pm, choose a track for the 8:45 sunset and draw the early and late tracks from different playlists. Here “Amber Meridian” is track `41027`. Its neighbours come from the section that covers each position. Include it in the matching section playlist.

```toml
version = 1
name = "Meridian dusk"
length = "2:30:00"
overlap_seconds = 45
start_clock = "19:00"

[[pin]]
track = "41027"
clock = "1:45:00"

[[section]]
name = "Golden hour"
from = 0.0
to = 0.65
playlist = "Copper terraces"
genre = "Progressive House"

[[section]]
name = "After sunset"
from = 0.65
to = 1.0
playlist = "Violet terraces"
genre = "Melodic House"

[intensity]
version = 3
missing = "energy"
shape = [{ at = 0.0, intensity = 0.35 }, { at = 0.70, intensity = 0.78 }, { at = 1.0, intensity = 0.52 }]

[key]
[tempo]
```

Build with `set-plan build sunset.toml --all --source agent:planner`. Check the actual sunset track start, iterate with `set-plan edit ID`, then save with `set-plan to-playlist ID`. To start from a playlist's existing order, use `set-plan from-playlist PLAYLIST [--recipe FILE]`.

A `[[section]]` names a span by `from` and `to`. The start is inclusive. The end belongs to the following span except at 1. Gaps draw from the whole pool. Within a section, `playlist`, `genre`, `my_tags` and `energy` narrow the pool together using the Library track selectors. Each placed track keeps its section name.

Set `length = "2:30:00"` instead of `tracks` to choose a count using real durations. The search accepts an order within half the final track's duration of the requested length. `overlap_seconds` defaults to 30 (range 0–180) and is capped at 45% of either neighbour. `start_clock = "19:00"` adds wall-clock labels to running times.

Use a `[[pin]]` table with `track = "107"` and exactly one of `position = 3`, `at = 0.70`, or `clock = "1:38:00"`. A fractional position rounds to the nearest slot. A clock chooses the nearest track start on the actual Running time, with ties going to the later start; a build then tries the choices of other tracks that bring that start within 30 seconds of the time, and the plan says where the pin landed (`asked 8:45 pm, starts 8:44 pm (40 s early)`), as a problem when it is more than 30 seconds off. Clock placement needs known durations. The builder includes a named pin outside the selected pool and scores its neighbours as usual.

Iterate with `set-plan edit ID --move 5 2 --reverse 3..6 --dry-run`. Positions refer to the order at that point in the command. The edited order keeps its transition scores even when you break a Recipe limit. Read `plan.problems` or the text answer. Apply without `--dry-run`, take back the latest edit with `set-plan edit ID --undo`, and go back to any earlier revision with `set-plan history ID` and `set-plan edit ID --restore REVISION`.

To change tracks rather than their order: `set-plan suggest ID POSITION` ranks the pool's other tracks for one position with what each does to its two transitions and the Recipe's limits, and `set-plan edit ID --refill FROM..TO` fills a span afresh from the pool, where `--resequence FROM..TO` only reorders the tracks already there. A timed span such as `--refill 9:00pm..end` fits the previous end. A Recipe length takes precedence. Use `--keep-count` to preserve the number of tracks. Add a pin to a draft with `--pin TRACK@8:45pm` or release it with `--unpin TRACK`. A pin says where it was asked and where it landed (`plan.pins`); when an edit moves a pinned track off its time the answer says so, and `--hold-pins` puts it back.

Use `set-plan rename ID NAME` to name a draft, and `set-plan delete ID --dry-run` to preview its removal. Omit `--dry-run` to delete it. Give `--source agent:NAME` when acting for an agent. Each change records its own Run in the Sidecar.

## 5. What the sequencer handles, and its known limits

Checked against `crates/wreckordbox-setplan` (`camelot.rs`, `sequence.rs`)
and the service's feed. The research review found six gaps between the
theory above and the sequencer (wbx-wjl confirmed them); wbx-b59 closed
most of them. New fields are optional, and a version 1 Recipe without them
reads as before, except where a default is now better (the Intensity step,
the symmetric tempo measure, the key costs and unknown data).

Now handled:

1. **The effective key without key lock.** `key.key_lock = false` shifts
   the incoming key by the rounded semitones of 12 x log2(outgoing BPM /
   incoming BPM) (7 places on the wheel each) before the move is costed,
   and the key score is scaled by 1 - cents / 50 for what is left;
   `key.max_detune` refuses a remainder above it (25 cents matches the
   1.5% working rule of section 2). A 1A track at 120 BPM after an 8A
   track at 127.1 is heard as 8A, 0.48 cents off, and scores
   1 x (1 - 0.48 / 50), about 0.99. The default (`key_lock = true`) keeps
   the stored keys.
2. **Directed, graded key moves.** Each move is costed by direction and
   ring (the moves table): the consonant diagonal 1.5 and the clashing one
   3; the parallel keys 2 and the tritone ring flip 6. Each transition's
   reason names the move ("8A to 11B, parallel major"). +2 (energy boost)
   and -2 (wind-down) both cost 2 against `max_moves`, and the score
   prefers the one going the way the Intensity shape goes.
3. **Tempo.** The change is the larger tempo over the smaller, so 120 to
   125 and 125 to 120 are both 4.17%. `tempo.fold = true` counts 85 and
   170 as one tempo (the reason says "played at double time");
   `tempo.min_bpm` and `tempo.max_bpm` bound the set and leave out, by
   name, a track outside them.
4. **The Intensity step.** The step from the previous track is scored
   against the step the shape takes (`intensity.step_weight`, default 0.5),
   so 0.5, 0.7, 0.5 round a flat 0.6 now scores 0.8 a transition against
   0.9 for a steady 0.5, 0.5, 0.5, and the sequencer avoids the zigzag.
   `intensity.missing = "energy"` lets the DJ's Energy stand in for a
   track never measured, also under `max_step`.
5. **Variety and missing data.** `key.variety` marks a same-key transition
   down by that share of the weight, so a set leaves one key when the pool
   allows (the default 0 keeps the old preference). A missing key or tempo
   scores half the weight, apart from a tritone or a jump (0), and the
   reason names the track.

Still not handled (work round them in the Recipe):

1. **Drift from the first track.** The range is absolute: there is no
   "at most m% from where the set began" yet. Workaround: set
   `tempo.min_bpm` and `tempo.max_bpm` around the tempo the set should
   start at.
2. **Intensity is one number a track,** the track at its hardest; where in
   the track that is, and the mix-in and mix-out points, are not in the
   plan. Workaround: choose shape values inside the pool's measured range;
   measure the pool first.
3. **Situations swing over 2w.** A track with no Situation recorded scores
   0, more than one known to belong elsewhere (-w), while the other
   criteria run over w. Workaround: record Situations for the pool, or
   keep their weight low.
4. **The direction of a move beyond ±2** (+7 lifts, -7 releases) and minor
   to major brightening are named in the reason but not scored by the
   shape.
5. **The design mock labels 8A to 6A "boost".** In
   `docs/design/screens/mock.html` that is -2, a whole tone down; only +2
   on the same ring is Mixed In Key's Energy Boost. The plan's key reason
   now names the move ("+2, energy boost" or "-2, wind-down"); the view
   should show that (filed for the window, wbx-76).

## 6. Limits and honesty

- **Derived**: the semitone ratio and cents, shared scale and triad
  tones, the Camelot and Open Key arithmetic, tempo to pitch, the drift
  bound, every score in section 4.
- **Convention**: which moves are compatible, what they feel like, their
  names (Mixed In Key's harmonic mixing guide, Camelot wheel and
  *Beyond Beatmatching*), set shapes, step sizes, typical tempo changes and
  key-lock ranges. Defaults, not rules.
- **Key detection is often wrong.** Detectors force every track into one
  of 24 major or minor templates. Modal club music (Phrygian, Dorian,
  Mixolydian), root-and-fifth basslines with no third, atonal drum tools,
  pitched kick sweeps, tracks that change key, loops that sit between a
  key and its relative, and recordings tuned off A = 440 Hz all mislead
  them. Published accuracies on dance music are well below certainty: the
  research review reports exact 24-key accuracies of about 67 to 72% for
  rekordbox and Mixed In Key on the GiantSteps Key set (Knees, Faraldo et
  al., ISMIR 2015) and 41 to 86% across programs in a 66-track DJ
  TechTools test (2015). At 70% per track both keys of a pair are right
  0.70 x 0.70 = 49% of the time. A fifth error turns a planned +1 into a
  real +2; a parallel error makes a same-key pair a parallel move (cost
  2) to this app. The DJ's ear and the DJ's corrections win.
- **Intensity** (method version 3) agrees with the DJ's Energy in rank about
  as far as 0.6 on a scale where 1 is always (Spearman, one Library);
  Energy 3 and Energy 4 tracks still overlap.
- These are defaults. The DJ overrides any of them.

## 7. References

Two kinds. Pages marked **opened** were fetched by the independent
research review (set-planning research, 2026-11-15), which used web
search; the URLs and figures are as it recorded them. This guide's own
author had no network: the arithmetic was derived and is recomputed by the
test, and nothing marked opened was re-opened here. Items marked
**not opened** are cited from established knowledge only.

Vendor guides and notations:

1. Mixed In Key, *Harmonic Mixing Guide* (updated September 2024): the
   1A to 12B wheel, the basic moves, Energy Levels. Opened:
   https://mixedinkey.com/harmonic-mixing-guide/
2. Mixed In Key, *The Camelot Wheel* (interactive): spellings, the basic
   and advanced moves (Energy Boost, Jaws Mix, Pay Attention, Power Block),
   the caution that a key change alone does not raise energy. Opened:
   https://mixedinkey.com/camelot-wheel/
3. Mixed In Key, *Energy Boost DJ Mixing Tutorial*: +2, one every 20 to 30
   minutes; -5 with rising Energy. Opened:
   https://mixedinkey.com/harmonic-mixing-guide/energy-boost-dj-mixing-tutorial/
4. Mixed In Key, *Jaws Mix* and *Pay Attention Mix*. Opened:
   https://mixedinkey.com/jaws-mix/ and https://mixedinkey.com/pay-attention-mix/
5. Mixed In Key, *Sorting your playlists by Energy Level* and *Power Block
   Mixing*: the 1 to 10 Energy Level, same-key blocks, 70/140 and 85/170
   bridges. Opened:
   https://mixedinkey.com/harmonic-mixing-guide/sorting-playlists-by-energy-level/
   and https://mixedinkey.com/harmonic-mixing-guide/power-block-dj-mixing-tutorial/
6. Mixed In Key (Yakov Vorobyev et al.), *Beyond Beatmatching* (online
   edition): ch. 2 (the Camelot wheel's invention by Mark Davis), ch. 8
   (consonant and clashing diagonals, +4, +7, +2, -2), ch. 10 (phrasing).
   Opened: https://mixedinkey.com/book/how-to-use-harmonic-mixing/ ,
   https://mixedinkey.com/book/use-advanced-harmonic-mixing-techniques/ ,
   https://mixedinkey.com/book/mix-a-flawless-dj-set/
7. Hendrik Schreiber (tagtraum industries), *Open Key Notation*
   (beaTunes). Opened: https://www.beatunes.com/en/open-key-notation.html

Technique and key-detection benchmarks:

8. Dan White, *Key Detection Software Comparison: 2015 Edition*, DJ
   TechTools, 16 November 2015. Opened:
   https://djtechtools.com/2015/11/16/key-detection-software-comparison-2015-edition/
9. Ean Golden and Jules Etro, *The Time Line of a Dance Floor*, DJ
   TechTools, 25 July 2010. Opened:
   https://djtechtools.com/2010/07/25/the-time-line-of-a-dance-floor/
10. P. Knees, Á. Faraldo, P. Herrera, R. Vogl, S. Böck, F. Hörschläger, M.
    Le Goff, *Two Data Sets for Tempo Estimation and Key Detection in
    Electronic Dance Music Annotated from User Corrections*, ISMIR 2015.
    Opened: https://mtg.upf.edu/system/files/publications/246_Paper.pdf
11. Á. Faraldo, *GiantSteps+ EDM Key Dataset* (Zenodo, 2017), and Faraldo,
    Jordà, Herrera, *A Multi-Profile Method for Key Estimation in EDM* (AES
    2017). Landing pages opened (https://zenodo.org/records/1095691 ,
    https://zenodo.org/records/3855499 ); full texts not opened.
12. H. Schreiber and M. Müller, *Musical Tempo and Key Estimation using
    Convolutional Neural Networks with Directional Filters*, SMC 2019.
    Opened: https://arxiv.org/abs/1903.10839

Not opened:

13. MIREX, *Audio Key Detection* evaluation (weights 1 exact, 0.5 fifth,
    0.3 relative, 0.2 parallel), as quoted in Knees et al. 2015; the wiki
    itself not opened.
14. Bill Brewster and Frank Broughton, *How to DJ Right* (Grove Press,
    2003); Stuart Soroka, *Harmonic Keys* (1986); Pioneer DJ's Master Tempo
    and fader ranges; zplane's élastique; Native Instruments' Traktor
    documentation; ITU-R BS.1770-4 (loudness; its K-weighting is pinned by
    this app's own Intensity tests).
15. Stefan Kostka and Dorothy Payne, *Tonal Harmony*; Edward Aldwell and
    Carl Schachter, *Harmony and Voice Leading* (the circle of fifths,
    scales, equal temperament).
