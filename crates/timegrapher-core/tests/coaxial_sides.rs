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
