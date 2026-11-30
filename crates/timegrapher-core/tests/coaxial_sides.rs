//! A co-axial's two sides, read each with its own template (#2616).
//!
//! The watch is synthetic, 21,600 bph at 300° with a 36° lift, and its two
//! sides differ in shape as a co-axial's do: on the even side the impulse
//! is nearly as loud as the drop and 2.2 ms before it, so which of the two
//! is louder swaps from beat to beat; the odd side has a quiet impulse
//! early on. One template shared by both sides is a blend, on which some
//! even beats are timed on the impulse.

use timegrapher_core::beats::Beat;
use timegrapher_core::escapement::Escapement;
use timegrapher_core::live::{LiveAnalyzer, LiveConfig};
use timegrapher_core::stream::{analyze_samples, analyze_samples_resumed, BeatLog, StreamConfig};
use timegrapher_core::synth::{generate, SynthConfig};

/// Beats more than 1 ms off the running median of the ±20 beats of their
/// side around them, per side (Norm's measure on #2616).
fn strays(beats: &[Beat]) -> [usize; 2] {
    let good: Vec<&Beat> = beats.iter().filter(|b| b.is_good()).collect();
    let n = good.len() as f64;
    let (sx, sy) = good
        .iter()
        .fold((0.0, 0.0), |(a, c), b| (a + b.index as f64, c + b.time));
    let (mx, my) = (sx / n, sy / n);
    let (sxy, sxx) = good.iter().fold((0.0, 0.0), |(a, c), b| {
        let dx = b.index as f64 - mx;
        (a + dx * (b.time - my), c + dx * dx)
    });
    let slope = sxy / sxx;
    let mut out = [0; 2];
    for (p, count) in out.iter_mut().enumerate() {
        let r: Vec<f64> = (good.iter())
            .filter(|b| b.index.rem_euclid(2) as usize == p)
            .map(|b| b.time - my - slope * (b.index as f64 - mx))
            .collect();
        for i in 0..r.len() {
            let mut near = r[i.saturating_sub(20)..(i + 21).min(r.len())].to_vec();
            near.sort_by(f64::total_cmp);
            let m = near[near.len() / 2];
            *count += usize::from((r[i] - m).abs() > 0.001);
        }
    }
    out
}

const BPH: u32 = 21_600;
const LIFT_DEG: f64 = 36.0;

fn sides_differ() -> (SynthConfig, Vec<f32>) {
    let mut synth = SynthConfig {
        duration_s: 120.0,
        bph: BPH,
        lift_deg: LIFT_DEG,
        seed: 3,
        impulse_at: 0.66,
        odd_impulse_at: Some(0.3),
        odd_gains: Some([0.3, 0.5, 1.0]),
        gain_jitter: 0.15,
        ..Default::default()
    };
    synth.sounds[1].gain = 0.95;
    let audio = generate(&synth, |_| 300.0, |_| 0.0);
    (synth, audio.samples)
}

fn cfg(escapement: Escapement) -> StreamConfig {
    let mut cfg = StreamConfig::default();
    cfg.analysis.bph = Some(BPH);
    cfg.analysis.amplitude.lift_deg = LIFT_DEG;
    cfg.analysis.amplitude.escapement = escapement;
    cfg
}

fn read(escapement: Escapement) -> BeatLog {
    let (synth, samples) = sides_differ();
    analyze_samples(&samples, synth.sample_rate, &cfg(escapement))
}

/// Read as a co-axial, each side is timed on one sound; read as a lever,
/// with the one shared template, as before #2616, about one even beat in
/// seven is timed on the impulse.
#[test]
fn a_co_axial_whose_sides_differ_is_timed_on_one_sound_a_side() {
    let co_axial = read(Escapement::CoAxial);
    let lever = read(Escapement::SwissLever);
    assert_eq!(co_axial.beats.len(), lever.beats.len());
    let side = co_axial.beats.len() / 2;
    assert!(
        strays(&co_axial.beats).iter().all(|&n| n * 100 <= side),
        "{:?}",
        strays(&co_axial.beats)
    );
    assert!(
        strays(&lever.beats)[0] * 10 >= side,
        "{:?}",
        strays(&lever.beats)
    );
}

/// Live times a co-axial's beats as its saved read does: once live has
/// built its template again from the first chunk (#1327), each of its
/// beats lies as near a saved beat as on the same sound read as a lever,
/// and its sides are timed on one sound each too.
#[test]
fn live_times_a_co_axial_as_its_saved_read_does() {
    let (synth, samples) = sides_differ();
    let fs = synth.sample_rate as f64;
    let gap = |escapement| {
        let c = cfg(escapement);
        let log = analyze_samples(&samples, synth.sample_rate, &c);
        let mut l = LiveAnalyzer::new(
            synth.sample_rate,
            LiveConfig {
                analysis: c.analysis.clone(),
                ..Default::default()
            },
        );
        for x in samples.chunks(4800) {
            l.push(x);
        }
        let from = l.template_switch_s().expect("built again") + 1.0;
        let to = samples.len() as f64 / fs - 3.0;
        let live: Vec<Beat> = (l.beats().iter())
            .filter(|b| b.time > from && b.time < to)
            .copied()
            .collect();
        assert!(live.len() > 300, "{escapement:?}: {} beats", live.len());
        let worst = (live.iter())
            .map(|b| {
                (log.beats.iter())
                    .map(|x| (x.time - b.time).abs())
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0.0, f64::max);
        (worst, strays(l.beats()))
    };
    let (lever, _) = gap(Escapement::SwissLever);
    let (co_axial, live_strays) = gap(Escapement::CoAxial);
    assert!(lever < 1e-5, "{lever}");
    assert!(co_axial <= lever, "co-axial {co_axial} s, lever {lever} s");
    assert!(live_strays.iter().all(|&n| n <= 3), "{live_strays:?}");
}

/// A co-axial's read resumed from the last read's state, as live reads
/// what it has heard (#2261), is a full read's log to the bit, before the
/// first chunk is whole, across its end and past two chunks.
#[test]
fn a_resumed_co_axial_read_is_a_full_reads_to_the_bit() {
    let (synth, samples) = sides_differ();
    let fs = synth.sample_rate;
    let c = cfg(Escapement::CoAxial);
    let mut from = None;
    for s in [30.0, 47.5, 48.0, 48.5, 70.0, 94.0, 94.5, 110.0] {
        let x = &samples[..((s * fs as f64) as usize).min(samples.len())];
        let (log, next) = analyze_samples_resumed(x, fs, &c, from.take());
        let full = analyze_samples(x, fs, &c);
        assert!(!full.beats.is_empty(), "to {s} s");
        assert!(
            format!("{log:?}") == format!("{full:?}"),
            "to {s} s: the resumed log differs"
        );
        from = next;
    }
}

/// Each beat of `log` matched to the beat of `of` nearest in time: the
/// time it lies later by.
fn later_than(log: &BeatLog, of: &BeatLog) -> Vec<(Beat, f64)> {
    (log.beats.iter())
        .map(|b| {
            let x = (of.beats.iter())
                .min_by(|x, y| (x.time - b.time).abs().total_cmp(&(y.time - b.time).abs()))
                .expect("beats");
            (*b, b.time - x.time)
        })
        .collect()
}

/// The sound with the samples from `from` to `to` played `by` samples
/// late: a beat heard late or, to the end, a jump.
fn played_late(samples: &[f32], from: usize, to: usize, by: usize) -> Vec<f32> {
    let mut x = samples.to_vec();
    for i in (from..to.min(x.len())).rev() {
        x[i] = samples[i - by];
    }
    x
}

/// A beat whose whole sound is heard 1.5 ms late, one a side, is read 1.5
/// ms late on a co-axial as on a lever: its own templates time a side's
/// beats on its drop, and leave a real excursion as found (Trevor on
/// #2616).
#[test]
fn an_excursion_reads_on_a_co_axial_as_on_a_lever() {
    let (synth, samples) = sides_differ();
    let fs = synth.sample_rate as f64;
    let by = (0.0015 * fs).round() as usize;
    let c = cfg(Escapement::CoAxial);
    let clean = analyze_samples(&samples, synth.sample_rate, &c);
    let at = |t: f64| {
        *(clean.beats.iter())
            .find(|b| b.time > t && b.is_good())
            .expect("a beat")
    };
    let first = at(60.0);
    let shifted = [first, at(first.time + 0.1)];
    assert_ne!(shifted[0].index % 2, shifted[1].index % 2);
    let mut x = samples.clone();
    for b in shifted {
        let mid = (b.time * fs) as usize;
        x = played_late(
            &x,
            mid - (0.025 * fs) as usize,
            mid + (0.025 * fs) as usize,
            by,
        );
    }
    let late = |e| {
        let c = cfg(e);
        let full = analyze_samples(&samples, synth.sample_rate, &c);
        let log = analyze_samples(&x, synth.sample_rate, &c);
        later_than(&log, &full)
    };
    let (co_axial, lever) = (late(Escapement::CoAxial), late(Escapement::SwissLever));
    for b in shifted {
        let of = |l: &[(Beat, f64)]| {
            (l.iter())
                .min_by(|x, y| {
                    (x.0.time - b.time)
                        .abs()
                        .total_cmp(&(y.0.time - b.time).abs())
                })
                .expect("beat")
                .1
        };
        let (co, le) = (of(&co_axial), of(&lever));
        assert!((co - 0.0015).abs() < 1e-4, "beat {}: {co} s late", b.index);
        if b.index % 2 == 1 {
            assert!(
                (co - le).abs() < 1e-4,
                "beat {}: {co} s, lever {le} s",
                b.index
            );
        }
    }
    let others = (co_axial.iter())
        .filter(|(b, _)| shifted.iter().all(|s| (s.time - b.time).abs() > 0.1))
        .map(|(_, d)| d.abs())
        .fold(0.0, f64::max);
    assert!(others < 5e-5, "{others} s");
}

/// A watch that jumps 2 ms late is read on a co-axial, as on a lever, 2 ms
/// late from the jump on: its beats are moved onto its drop as before the
/// jump, not back onto where the jump left them.
#[test]
fn a_jump_reads_on_a_co_axial_as_on_a_lever() {
    let (synth, samples) = sides_differ();
    let fs = synth.sample_rate as f64;
    let c = cfg(Escapement::CoAxial);
    let clean = analyze_samples(&samples, synth.sample_rate, &c);
    let after = *(clean.beats.iter())
        .find(|b| b.time > 61.0)
        .expect("a beat");
    let from = ((after.time - 0.04) * fs) as usize;
    let x = played_late(&samples, from, samples.len(), (0.002 * fs).round() as usize);
    let late = |e| {
        let c = cfg(e);
        let full = analyze_samples(&samples, synth.sample_rate, &c);
        let log = analyze_samples(&x, synth.sample_rate, &c);
        later_than(&log, &full)
    };
    let (co_axial, lever) = (late(Escapement::CoAxial), late(Escapement::SwissLever));
    let off = |l: &[(Beat, f64)], odd_only: bool| {
        (l.iter())
            .filter(|(b, _)| b.time > after.time && b.time < 117.0)
            .filter(|(b, _)| !odd_only || b.index % 2 == 1)
            .map(|(_, d)| (d - 0.002).abs())
            .fold(0.0, f64::max)
    };
    assert!(off(&co_axial, false) < 1e-4, "{} s", off(&co_axial, false));
    assert!(off(&lever, true) < 1e-4, "{} s", off(&lever, true));
}

/// Live times a co-axial on its sides' own templates from when it locks
/// on, before it has heard enough to build its template again from the
/// first chunk (#1327): its lock-on template carries them too.
#[test]
fn live_locks_on_to_a_co_axial_with_its_own_sides() {
    let (synth, samples) = sides_differ();
    let c = cfg(Escapement::CoAxial);
    let log = analyze_samples(&samples, synth.sample_rate, &c);
    let mut l = LiveAnalyzer::new(
        synth.sample_rate,
        LiveConfig {
            analysis: c.analysis.clone(),
            ..Default::default()
        },
    );
    let to = 30.0;
    for x in samples[..(to * synth.sample_rate as f64) as usize].chunks(4800) {
        l.push(x);
    }
    assert!(l.template_switch_s().is_none());
    let early: Vec<Beat> = (l.beats().iter())
        .filter(|b| b.time > 5.0 && b.time < to - 3.0)
        .copied()
        .collect();
    assert!(early.len() > 100, "{} beats", early.len());
    let far = (early.iter())
        .filter(|b| {
            (log.beats.iter())
                .map(|x| (x.time - b.time).abs())
                .fold(f64::INFINITY, f64::min)
                > 0.001
        })
        .count();
    assert!(far * 100 <= early.len(), "{far} of {}", early.len());
}

/// A co-axial whose even side has a loud sound 1.2 ms before its drop,
/// the drop standing at 0.6 of it, that sound ringing on for `decay_s`
/// (#2641): long enough, and the envelope never dips below half the drop's
/// height between the two; short, and it dips clear.
fn loud_before_the_drop(decay_s: f64) -> (SynthConfig, BeatLog) {
    // At 300° and a 36° lift the unlock comes 6.37 ms before the drop at
    // 21,600 bph, so the impulse 1.2 ms before it sits 0.81 of the way.
    let to_drop_s = 1.0 / 3.0 / std::f64::consts::PI * (LIFT_DEG / 600.0).asin();
    let mut synth = SynthConfig {
        duration_s: 60.0,
        bph: BPH,
        lift_deg: LIFT_DEG,
        seed: 5,
        impulse_at: 1.0 - 0.0012 / to_drop_s,
        odd_impulse_at: Some(0.3),
        odd_gains: Some([0.3, 0.3, 1.0]),
        gain_jitter: 0.05,
        ..Default::default()
    };
    synth.sounds[1].gain = 1.0;
    synth.sounds[1].decay_s = decay_s;
    synth.sounds[2].gain = 0.6;
    let audio = generate(&synth, |_| 300.0, |_| 0.0);
    let log = analyze_samples(&audio.samples, synth.sample_rate, &cfg(Escapement::CoAxial));
    (synth, log)
}

#[test]
#[ignore]
fn probe_loud_before_the_drop() {
    for decay in [0.0015, 0.0002] {
        let (_, log) = loud_before_the_drop(decay);
        for w in log.amplitude_windows.iter().take(6) {
            println!(
                "decay {decay}: even {:?} {:?} {:?} na {:?} culled {:?} | odd {:?} {:?}",
                w.even_deg, w.even_unlock_ms, w.even_drop_ms, w.not_apart(), w.culled(), w.odd_deg, w.odd_drop_ms
            );
        }
    }
}
