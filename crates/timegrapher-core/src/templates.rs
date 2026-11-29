//! The beat templates a read is tracked on ([`detect_for`]): one shared
//! by both sides, and on a co-axial one for each side as well (#2616).
//!
//! A Swiss lever's two sides share one shape: the same balance swings the
//! same arc each way through the same lever, so one template, the median of
//! both sides' beats, matches either. A co-axial's sides differ by design:
//! one side takes its impulse straight from the escape wheel, the other
//! through the lever. A template shared by both is then a blend, and one
//! side's sounds can line up with the other side's part of it; on an Omega
//! 3861 about a quarter of the Tick's beats were timed on a sound 2.2 ms
//! before the rest. So on a co-axial each side is also given a template of
//! its own, cut from that side's beats where the shared one is built
//! ([`side_templates`]). In each block, the
//! side's drop is where its own template puts it ([`onto_own_side`]), in
//! place of `onto_the_drop`'s re-pick by loudness ([`crate::beats`]), so a
//! block never decides again which sound is a side's drop. Only a beat on
//! another sound of its side is moved onto the drop, keeping its own
//! deviation; a beat whose whole sound is early or late (a real excursion,
//! a jump) is left as found. A lever is read with the shared template
//! alone, exactly as before.

use crate::beats::{
    detect_after, detect_after_at, drop_match, drop_offset, lined_as_a_watch, median_template,
    median_window, side_line, side_sounds, track_peaks, Beat, DROP_BLOCK_S, DROP_SNAP_S,
    DROP_SUM_SNR, PASS1_GATE_S, PRE_S, SIDE_SOUND_GAP_S,
};
use crate::dsp::{correlate, parabolic};
use crate::escapement::Escapement;

/// The two sides' templates, by the parity of the beat index in the read
/// they were cut from: `[even, odd]`. A later read numbers its beats
/// afresh, so which template goes with which of its sides is found again
/// in each block ([`onto_own_side`]).
pub type Sides = [Vec<f32>; 2];

/// How far from a block's line of a side's beats its own template may put
/// the side's drop, seconds ([`onto_own_side`]): the 3861's
/// Tick and Tock lay 2.2 and 3.4 ms from their stray sound, and a beat's
/// sounds are a few ms apart. It bounds where the drop is looked for, not
/// how far a beat moves: only a beat on another sound of its side moves,
/// onto the drop.
pub const SIDE_REACH_S: f64 = 0.005;

/// The fewest good beats of a side to cut its template from.
const SIDE_TEMPLATE_MIN: usize = 5;

/// The most beats of a side a template is cut from, spread through the
/// sound, in pass 1 and for a side's own template alike.
const SIDE_TEMPLATE_MAX: usize = 1000;

/// The templates a read's beats are tracked on: the one both sides
/// share, and on a co-axial each side's own ([`side_templates`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    pub shared: Vec<f32>,
    pub sides: Option<Sides>,
}

/// A template both sides share, with none of their own.
impl From<Vec<f32>> for Template {
    fn from(shared: Vec<f32>) -> Self {
        Template {
            shared,
            sides: None,
        }
    }
}

impl Template {
    /// The beats of `env` tracked on these templates
    /// ([`crate::beats::detect_after_at`]).
    pub fn detect_after_at(
        &self,
        env: &[f32],
        fs: f64,
        bph: u32,
        level: Option<f32>,
        off: f64,
    ) -> (Vec<Beat>, Option<f32>) {
        detect_after_at(env, fs, bph, &self.shared, self.sides.as_ref(), level, off)
    }
}

/// What [`detect_for`] finds: the beats, the templates they were tracked
/// on, and the level to carry on to the sound after ([`detect_after`]).
#[derive(Debug, Clone)]
pub struct Detected {
    pub beats: Vec<Beat>,
    pub template: Template,
    pub level: Option<f32>,
}

/// Find every beat ([`crate::beats::detect`]) of a take read for
/// `escapement`: on a co-axial the last pass is read again with each
/// side's own template ([`side_templates`]), cut from its beats.
pub fn detect_for(env: &[f32], fs: f64, bph: u32, escapement: Escapement) -> Detected {
    let done = |beats, shared, level| Detected {
        beats,
        template: Template {
            shared,
            sides: None,
        },
        level,
    };

    let beat = 3600.0 / bph as f64;
    // Pass 1: maxima, used only to build the template.
    let (coarse, _) = track_peaks(env, fs, beat, Some(PASS1_GATE_S), None);
    let mut sample = Vec::new();
    let heard_any = coarse.iter().any(|c| c.1 > 0.0);
    for side in 0..2 {
        // A maximum of nothing is no beat: in digital silence pass 1 still
        // follows the beat, and a template built on its picks there would
        // be a template of silence (#782). Sound that is all silence keeps
        // every pick, as there is nothing else to build one from.
        let times: Vec<f64> = coarse
            .iter()
            .skip(side)
            .step_by(2)
            .filter(|c| c.1 > 0.0 || !heard_any)
            .map(|c| c.0)
            .collect();
        sample.extend(on_the_drop(env, fs, times));
    }
    // Sound too short for a beat's window has no template, so no beats:
    // an empty template, never one of NaN (#1210).
    let Some(template) = median_template(env, fs, &sample) else {
        return done(Vec::new(), Vec::new(), None);
    };
    let (beats, level) = detect_after(env, fs, bph, &template, None);
    // Pass 2 lines the beats up more closely than the maxima did, so a
    // template rebuilt from its beats is sharper for the final pass.
    let good: Vec<f64> = beats
        .iter()
        .filter(|b| b.is_good())
        .map(|b| b.time)
        .collect();
    let step = (good.len() / 2000).max(1);
    let sample: Vec<f64> = good.into_iter().step_by(step).collect();
    if sample.len() < 10 {
        return done(beats, template, level);
    }
    let Some(template) = median_template(env, fs, &sample) else {
        return done(beats, template, level);
    };
    let (beats, level) = detect_after(env, fs, bph, &template, None);
    let sides = escapement
        .is_co_axial()
        .then(|| side_templates(env, fs, &beats));
    let Some(sides) = sides.flatten() else {
        return done(beats, template, level);
    };
    let (beats, level) = detect_after_at(env, fs, bph, &template, Some(&sides), None, 0.0);
    Detected {
        beats,
        template: Template {
            shared: template,
            sides: Some(sides),
        },
        level,
    }
}

/// A side's beat times `times`, at most [`SIDE_TEMPLATE_MAX`] of them
/// spread through the sound, each moved onto the side's drop: where
/// [`drop_offset`] finds it on the median of their windows, as wide before
/// as after. Fewer than 3 are left where they are.
fn on_the_drop(env: &[f32], fs: f64, times: Vec<f64>) -> Vec<f64> {
    let step = (times.len() / SIDE_TEMPLATE_MAX).max(1);
    let times: Vec<f64> = times.into_iter().step_by(step).collect();
    let origin = (PRE_S * fs).round() as usize;
    let drop = if times.len() >= 3 {
        median_window(env, fs, &times, PRE_S, PRE_S)
            .and_then(|wide| drop_offset(&wide, fs, origin))
            .unwrap_or(0.0)
    } else {
        0.0
    };
    times.iter().map(|t| t + drop).collect()
}

/// Each side's template ([`median_template`]), cut from the good beats of
/// `beats` on that side where they were timed. They are not moved onto a
/// drop first, as pass 1's are: with the shared template's beats moved by
/// [`drop_offset`] of the side's own median window, some takes' sides were
/// timed on a sound other than the drop the shared template puts them on
/// (#2616). The side's drop is found from its own shape in each block
/// instead ([`onto_own_side`]). None where a side has fewer than
/// [`SIDE_TEMPLATE_MIN`] good beats, or its windows don't fit in the sound.
pub fn side_templates(env: &[f32], fs: f64, beats: &[Beat]) -> Option<Sides> {
    let side = |p: i64| {
        let times: Vec<f64> = (beats.iter())
            .filter(|b| b.is_good() && b.index.rem_euclid(2) == p)
            .map(|b| b.time)
            .collect();
        (times.len() >= SIDE_TEMPLATE_MIN)
            .then(|| median_template(env, fs, &times))
            .flatten()
    };
    Some([side(0)?, side(1)?])
}

/// The match of `env` with template `t`, made zero-mean and of unit size,
/// so that two templates' matches can be added up together.
fn unit_match(env: &[f32], t: &[f32]) -> Vec<f32> {
    let mean = t.iter().sum::<f32>() / t.len().max(1) as f32;
    let zm: Vec<f32> = t.iter().map(|v| v - mean).collect();
    let size = zm.iter().map(|v| v * v).sum::<f32>().sqrt();
    let size = size.max(f32::MIN_POSITIVE);
    let zm: Vec<f32> = zm.iter().map(|v| v / size).collect();
    correlate(env, &zm)
}

/// Each beat on another sound of its side put on the side's drop, as its
/// own side's template places it (#2616): `onto_the_drop` with the drop
/// picked by the side's own template, not by loudness.
///
/// `template` is the shared template the beats were tracked on. The beats
/// are taken in blocks of [`DROP_BLOCK_S`] on the take's own clock (the
/// sound starts `off` seconds into the take), as `onto_the_drop` takes
/// them, so a saved read and live, which cut the sound into reads
/// differently, decide alike. In each block the two templates go with the
/// block's two sides in whichever pairing their matches at the beats, as
/// the beats lie, add up higher: a later read numbers its beats afresh.
/// Each side's beats in the block are then put on its drop
/// ([`onto_own_drop`]).
pub fn onto_own_side(
    env: &[f32],
    fs: f64,
    template: &[f32],
    sides: &Sides,
    beats: &mut [Beat],
    off: f64,
) {
    if beats.is_empty() {
        return;
    }
    let Some((drop, lead)) = drop_match(env, fs, template) else {
        return;
    };
    let own = [unit_match(env, &sides[0]), unit_match(env, &sides[1])];
    let at = Samples::new(fs, own[0].len(), drop.len(), lead);
    let block = |t: f64| ((t + off) / DROP_BLOCK_S).floor() as i64;
    let mut start = 0;
    while start < beats.len() {
        let k = block(beats[start].time);
        let end = start
            + beats[start..]
                .iter()
                .take_while(|b| block(b.time) == k)
                .count();
        let run = &mut beats[start..end];
        start = end;
        // Which template goes with which side in this block.
        let mut sum = [[0f64; 2]; 2];
        for b in run.iter() {
            if let Some(c) = at.own(b.time) {
                let p = b.index.rem_euclid(2) as usize;
                for (v, m) in sum[p].iter_mut().zip(&own) {
                    *v += f64::from(m[c]);
                }
            }
        }
        let straight = sum[0][0] + sum[1][1] >= sum[0][1] + sum[1][0];
        for p in 0..2 {
            let m = &own[if straight { p } else { 1 - p }];
            onto_own_drop(&at, &drop, m, run, p as i64);
        }
    }
}

/// Where beat times lie on the matches of a sound at `fs`: its matches
/// with whole templates, `len` samples long, and its match with the
/// shared template's drop alone, `drop_len` long, which starts `lead`
/// samples before the drop ([`drop_match`]).
struct Samples {
    fs: f64,
    len: usize,
    drop_len: usize,
    lead: f64,
    /// [`SIDE_REACH_S`], [`DROP_SNAP_S`], [`PRE_S`] and half
    /// [`SIDE_SOUND_GAP_S`] in samples, as `onto_the_drop` takes them.
    reach: usize,
    snap: usize,
    span: usize,
    half: usize,
}

impl Samples {
    fn new(fs: f64, len: usize, drop_len: usize, lead: f64) -> Self {
        Samples {
            fs,
            len,
            drop_len,
            lead,
            reach: (SIDE_REACH_S * fs).round() as usize,
            snap: (DROP_SNAP_S * fs).round() as usize,
            span: (PRE_S * fs).round() as usize,
            half: (SIDE_SOUND_GAP_S * fs / 2.0) as usize,
        }
    }

    /// The sample a beat at time `t` lies on in a whole template's match,
    /// if inside it.
    fn own(&self, t: f64) -> Option<usize> {
        let i = (t * self.fs - PRE_S * self.fs).round();
        (i >= 1.0 && (i as usize) + 1 < self.len).then_some(i as usize)
    }

    /// The sample a beat at time `t` lies on in the drop's match, if
    /// [`PRE_S`] either side of it lies in the match, as `onto_the_drop`
    /// asks.
    fn drop(&self, t: f64) -> Option<usize> {
        let c = (t * self.fs - self.lead).round();
        (c >= (self.span + 1) as f64 && (c as usize) + self.span + 1 < self.drop_len)
            .then_some(c as usize)
    }
}

/// The highest peak of `corr` within `w` of sample `c`.
fn peak_near(corr: &[f32], c: usize, w: usize) -> Option<usize> {
    (c.saturating_sub(w).max(1)..(c + w + 1).min(corr.len() - 1))
        .filter(|&j| corr[j] >= corr[j - 1] && corr[j] > corr[j + 1])
        .max_by(|&x, &y| corr[x].total_cmp(&corr[y]))
}

/// The beats of side `p` (by index parity) in a block, `run`, put on the
/// side's drop as `onto_the_drop` puts a lever's, on the same match with
/// the shared template's drop alone (`drop`, [`drop_match`]) and with the
/// same guards, but with the drop the sound the side's own template's
/// match `m` puts it on, not the one picked by loudness.
///
/// The side's beats must lie along their line as a watch's do
/// ([`lined_as_a_watch`]). Where the side's drop lies: where `m`, added up
/// along the line, peaks within [`SIDE_REACH_S`] of it. One beat's match
/// is too noisy to tell two sounds that its template matches about as well
/// apart, as on the 3861's Tick; the block's beats together are not. The
/// side's sounds: the peaks of `drop` added up [`PRE_S`] either side of the
/// line over the beats on it ([`side_sounds`]), as in `onto_the_drop`. The
/// drop must be one of them, within [`DROP_SNAP_S`] of where `m` puts it,
/// and stand `DROP_SUM_SNR` times over the sum's median, as noise taken for
/// beats doesn't. Unlike in `onto_the_drop`, another sound may lie as near
/// the drop as twice [`DROP_SNAP_S`], with no dip between, since the own
/// template, not the sum's shape, tells which is the drop: the 3861's Tick
/// sound lay 2.2 ms before its drop, under `onto_the_drop`'s
/// [`SIDE_SOUND_GAP_S`]. A beat whose own peak lies within [`DROP_SNAP_S`]
/// of another of those sounds, and nearer it than the drop, moves by that
/// sound's distance from the drop, to the peak of `drop` there, so it keeps
/// its own deviation. Every other beat, on the drop or on no sound of the
/// side (a real excursion, the beats after a jump), is left as found.
fn onto_own_drop(at: &Samples, drop: &[f32], m: &[f32], run: &mut [Beat], p: i64) {
    let (snap, span, half) = (at.snap, at.span, at.half);
    let on: Vec<(i64, f64)> = (run.iter())
        .filter(|b| b.index.rem_euclid(2) == p)
        .map(|b| (b.index, b.time))
        .collect();
    let Some(line) = side_line(&on) else {
        return;
    };
    if !lined_as_a_watch(&on, &line) {
        return;
    }
    let lined: Vec<usize> = on.iter().filter_map(|&(n, _)| at.own(line(n))).collect();
    let matched = |d: i64| -> f64 {
        (lined.iter())
            .filter_map(|&c| m.get(usize::try_from(c as i64 + d).ok()?))
            .map(|&v| f64::from(v))
            .sum()
    };
    let r = at.reach as i64;
    let Some(d) = (-r..=r).max_by(|&x, &y| matched(x).total_cmp(&matched(y))) else {
        return;
    };
    let mut sum = vec![0f32; 2 * span + 1];
    for &(n, t) in &on {
        let (Some(c), Some(l)) = (at.drop(t), at.drop(line(n))) else {
            continue;
        };
        if peak_near(drop, c, half).is_some_and(|w| w.abs_diff(l) <= half) {
            (sum.iter_mut())
                .zip(&drop[l - span..=l + span])
                .for_each(|(v, c)| *v += c);
        }
    }
    let pick = Some((span.saturating_add_signed(d as isize), snap));
    let Some((to, others)) = side_sounds(&sum, half, 2 * snap, pick) else {
        return;
    };
    let mut level: Vec<f64> = sum.iter().map(|v| f64::from(v.abs())).collect();
    if f64::from(sum[to]) < DROP_SUM_SNR * crate::dsp::median(&mut level) {
        return;
    }
    for b in run.iter_mut().filter(|b| b.index.rem_euclid(2) == p) {
        let (Some(c), Some(l)) = (at.drop(b.time), at.drop(line(b.index))) else {
            continue;
        };
        let Some(was) = peak_near(drop, c, half) else {
            continue;
        };
        // The other sound of the side the beat is on, if any, as in
        // `onto_the_drop`.
        let near = |s: &usize| was.abs_diff(l + s - span);
        let Some(from) = (others.iter())
            .filter(|s| near(s) <= snap && near(s) < near(&to))
            .min_by_key(|s| near(s))
        else {
            continue;
        };
        let Some(now) = (was + to)
            .checked_sub(*from)
            .and_then(|e| peak_near(drop, e, snap))
        else {
            continue;
        };
        if now != was {
            b.time += (parabolic(drop, now) - parabolic(drop, was)) / at.fs;
        }
    }
}
