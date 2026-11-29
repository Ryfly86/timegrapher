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
//! ([`side_templates`]), and each beat is put on the sound its own side's
//! template matches best ([`onto_own_side`]). That replaces the block's
//! re-pick of the drop by loudness ([`crate::beats`]'s `onto_the_drop`),
//! so a block never decides again which sound is a side's drop. A lever
//! is read with the shared template alone, exactly as before.

use crate::beats::{
    detect_after, detect_after_at, drop_offset, median_template, median_window, side_line,
    track_peaks, Beat, DROP_BLOCK_MIN, DROP_BLOCK_S, DROP_SNAP_S, PASS1_GATE_S, PRE_S,
};
use crate::dsp::{correlate, parabolic};
use crate::escapement::Escapement;

/// The two sides' templates, by the parity of the beat index in the read
/// they were cut from: `[even, odd]`. A later read numbers its beats
/// afresh, so which template goes with which of its sides is found again
/// in each block ([`onto_own_side`]).
pub type Sides = [Vec<f32>; 2];

/// How far from where it was found a beat may be put on another sound of
/// its beat by its side's template, seconds ([`onto_own_side`]): the 3861's
/// Tick and Tock lay 2.2 and 3.4 ms from their stray sound, and a beat's
/// sounds are a few ms apart.
pub const SIDE_REACH_S: f64 = 0.005;

/// The fewest good beats of a side to cut its template from.
const SIDE_TEMPLATE_MIN: usize = 5;

/// The most beats of a side its template is cut from, spread through the
/// sound: as many as half the shared template's.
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
    let origin = (PRE_S * fs).round() as usize;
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
        let step = (times.len() / 1000).max(1);
        let times: Vec<f64> = times.into_iter().step_by(step).collect();
        let drop = if times.len() >= 3 {
            median_window(env, fs, &times, PRE_S, PRE_S)
                .and_then(|wide| drop_offset(&wide, fs, origin))
                .unwrap_or(0.0)
        } else {
            0.0
        };
        sample.extend(times.iter().map(|t| t + drop));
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

/// Each side's template ([`median_template`]), cut from the good beats of
/// `beats` on that side, as the shared template is cut from them all; none
/// where a side has fewer than [`SIDE_TEMPLATE_MIN`] good beats, or its
/// windows don't fit in the sound.
pub fn side_templates(env: &[f32], fs: f64, beats: &[Beat]) -> Option<Sides> {
    let side = |p: i64| {
        let times: Vec<f64> = (beats.iter())
            .filter(|b| b.is_good() && b.index.rem_euclid(2) == p)
            .map(|b| b.time)
            .collect();
        let step = (times.len() / SIDE_TEMPLATE_MAX).max(1);
        let times: Vec<f64> = times.into_iter().step_by(step).collect();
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

/// Each beat put on the sound its own side's template matches best.
///
/// `corr` is the match with the shared template the beats were tracked
/// on. The beats are taken in blocks of [`DROP_BLOCK_S`] on the take's own
/// clock (the sound starts `off` seconds into the take), as `onto_the_drop`
/// takes them, so a saved read and live, which cut the sound into reads
/// differently, decide alike. In each block the two templates go with the
/// block's two sides in whichever pairing their matches at the beats, as
/// the beats lie, add up higher. A side with [`DROP_BLOCK_MIN`] or more
/// beats in the block has its line through them ([`side_line`]); its
/// template's matches at the line, added up over the block's beats, peak
/// where the side's drop lies from the line, within [`SIDE_REACH_S`]. A
/// beat whose match with the shared template peaks more than
/// [`DROP_SNAP_S`] from that drop is moved to the highest peak within
/// [`DROP_SNAP_S`] of it, by the distance between the two peaks. One beat's
/// match is too noisy to tell two sounds of a side apart that its template
/// matches about as well, as on the 3861's Tick; the block's beats together
/// are not.
pub fn onto_own_side(
    env: &[f32],
    fs: f64,
    corr: &[f32],
    sides: &Sides,
    beats: &mut [Beat],
    off: f64,
) {
    if beats.is_empty() || corr.len() < 3 {
        return;
    }
    let own = [unit_match(env, &sides[0]), unit_match(env, &sides[1])];
    let pre = PRE_S * fs;
    let reach = (SIDE_REACH_S * fs).round() as i64;
    let snap = (DROP_SNAP_S * fs).round() as usize;
    let at = |t: f64| {
        let i = (t * fs - pre).round();
        (i >= 1.0 && (i as usize) + 1 < corr.len()).then_some(i as usize)
    };
    // The highest peak of `corr` within `snap` of sample `c`.
    let peak = |c: usize| {
        (c.saturating_sub(snap).max(1)..(c + snap + 1).min(corr.len() - 1))
            .filter(|&j| corr[j] >= corr[j - 1] && corr[j] > corr[j + 1])
            .max_by(|&x, &y| corr[x].total_cmp(&corr[y]))
    };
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
            if let Some(c) = at(b.time) {
                let p = b.index.rem_euclid(2) as usize;
                for (v, m) in sum[p].iter_mut().zip(&own) {
                    *v += m[c] as f64;
                }
            }
        }
        let straight = sum[0][0] + sum[1][1] >= sum[0][1] + sum[1][0];
        for p in 0..2 {
            let m = &own[if straight { p } else { 1 - p }];
            let on: Vec<(i64, f64)> = (run.iter())
                .filter(|b| b.index.rem_euclid(2) as usize == p)
                .map(|b| (b.index, b.time))
                .collect();
            if on.len() < DROP_BLOCK_MIN {
                continue;
            }
            let Some(line) = side_line(&on) else {
                continue;
            };
            let lined: Vec<usize> = on.iter().filter_map(|&(n, _)| at(line(n))).collect();
            let matched = |d: i64| -> f64 {
                (lined.iter())
                    .filter_map(|&c| m.get(usize::try_from(c as i64 + d).ok()?))
                    .map(|&v| v as f64)
                    .sum()
            };
            let Some(d) = (-reach..=reach).max_by(|&x, &y| matched(x).total_cmp(&matched(y)))
            else {
                continue;
            };
            for b in run
                .iter_mut()
                .filter(|b| b.index.rem_euclid(2) as usize == p)
            {
                let (Some(c), Some(l)) = (at(b.time), at(line(b.index))) else {
                    continue;
                };
                let Some(drop) = usize::try_from(l as i64 + d).ok() else {
                    continue;
                };
                let Some(was) = peak(c).filter(|w| w.abs_diff(drop) > snap) else {
                    continue;
                };
                if let Some(to) = peak(drop) {
                    b.time += (parabolic(corr, to) - parabolic(corr, was)) / fs;
                }
            }
        }
    }
}
