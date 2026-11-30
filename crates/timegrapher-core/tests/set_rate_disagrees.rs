//! A set beat rate said to disagree with the watch (Norm 73 and Norm 84
//! on #2326): `set_rate::disagrees`, the one rule. A set rate disagrees
//! where the rate guessed from the sound is neither standard rate beside
//! it (the guess is named), or where the rate read at it is beyond
//! `beats::STANDARD_REACH_S_PER_DAY` (the beat rate heard is named, to a
//! whole bph). A typed rate the watch beats at no longer disagrees.
//! Nothing is said where no watch is heard. `analyze` and live agree.

use timegrapher_core::analysis::{analyze, AnalysisConfig, Summary};
use timegrapher_core::audio::Audio;
use timegrapher_core::live::{LiveAnalyzer, LiveConfig};
use timegrapher_core::measure::Caveat;
use timegrapher_core::set_rate::{disagrees, neighbours};
use timegrapher_core::synth::{generate, SynthConfig};

/// A synthetic balance beating `bph` at 280° for 40 s, seed 1, gaining
/// `rate` s/d on it: Norm 73's sound.
fn watch(bph: u32, rate: f64) -> Audio {
    let cfg = SynthConfig {
        bph,
        rate_s_per_day: rate,
        duration_s: 40.0,
        seed: 1,
        ..Default::default()
    };
    generate(&cfg, |_| 280.0, |_| 0.0)
}

fn at(audio: &Audio, bph: u32) -> Summary {
    let cfg = AnalysisConfig {
        bph: Some(bph),
        ..Default::default()
    };
    analyze(audio, &cfg).summary
}

/// The rate named by the caveat `set_rate_disagrees`, if it is given.
fn named(caveats: &[Caveat]) -> Option<u32> {
    caveats.iter().find_map(|c| match c {
        Caveat::SetRateDisagrees { heard } => Some(*heard),
        _ => None,
    })
}

/// Every row of Norm 73's table (#2326 issuecomment-7263990951) bar the
/// 20,000 blind spot: sound bph, its rate s/d, the rate set, the rate
/// named (none where the set rate agrees), and the s/d read at the set
/// rate, which stays (Norm 73, point 4).
const ROWS: [(u32, f64, u32, Option<u32>, f64); 12] = [
    (17_570, 0.0, 17_570, None, 0.0),
    (17_600, 0.0, 17_600, None, 0.0),
    (19_000, 0.0, 19_000, None, 0.0),
    (17_570, 0.0, 18_000, Some(17_570), -2_064.0),
    (18_000, 0.0, 17_570, Some(18_000), 2_114.5),
    (21_600, 0.0, 21_000, Some(21_600), 2_468.6),
    (17_280, 0.0, 17_570, Some(17_280), -1_426.1),
    (28_800, 0.0, 17_570, Some(28_800), -1_426.1),
    (21_600, 0.0, 28_800, Some(21_600), -0.1),
    (21_600, 0.0, 18_000, Some(21_600), 0.0),
    (28_800, -2_174.0, 28_800, Some(28_075), -2_174.0),
    (21_600, 300.0, 21_600, None, 300.0),
];

#[test]
fn every_row_of_the_ruling() {
    let wrong: Vec<String> = ROWS
        .iter()
        .filter_map(|&(sound, rate, set, want, read)| {
            let s = at(&watch(sound, rate), set);
            let got = (s.bph_heard, named(&s.caveats));
            let r = s.rate_s_per_day.unwrap_or(f64::NAN);
            (got != (want, want) || (r - read).abs() > 0.06)
                .then(|| format!("{sound} at {rate} set {set}: {got:?} {r} for {want:?} {read}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The known blind spot (Norm 16, point 4): 21,600 typed as 20,000 is
/// inside the gap between its neighbours, so the guess is one of them,
/// and no watch is heard there. It reads no regular beat, no figure and
/// no `set_rate_disagrees`.
#[test]
fn a_watch_typed_inside_the_gap_reads_no_watch_only() {
    let s = at(&watch(21_600, 0.0), 20_000);
    assert!(!s.watch_heard, "{:?}", s.caveats);
    assert_eq!(s.rate_s_per_day, None);
    assert_eq!((s.bph_heard, named(&s.caveats)), (None, None));
    assert!(s
        .caveats
        .iter()
        .any(|c| matches!(c, Caveat::NoWatch { .. })));
}

/// The rule alone: the neighbours of a set rate, a standard rate its own;
/// a guess beside a typed rate agrees; the reach is 1000 s/d, inclusive;
/// nothing on Auto or with no watch heard.
#[test]
fn the_rule() {
    assert_eq!(neighbours(18_000), (Some(18_000), Some(18_000)));
    assert_eq!(neighbours(17_570), (Some(17_280), Some(18_000)));
    assert_eq!(neighbours(11_000), (None, Some(12_000)));
    assert_eq!(neighbours(80_000), (Some(72_000), None));
    let m = Some(17_570.4);
    for guess in [17_280, 18_000] {
        assert_eq!(disagrees(Some(17_570), true, guess, Some(0.0), m), None);
    }
    assert_eq!(
        disagrees(Some(17_570), true, 21_600, Some(0.0), m),
        Some(21_600)
    );
    assert_eq!(
        disagrees(Some(18_000), true, 17_280, Some(-2_064.0), m),
        Some(17_280)
    );
    assert_eq!(
        disagrees(Some(18_000), true, 18_000, Some(-2_064.0), m),
        Some(17_570)
    );
    assert_eq!(
        disagrees(Some(18_000), true, 18_000, Some(-1_000.0), m),
        None
    );
    assert_eq!(
        disagrees(Some(18_000), true, 18_000, Some(1_000.1), m),
        Some(17_570)
    );
    assert_eq!(disagrees(Some(18_000), true, 18_000, None, m), None);
    assert_eq!(disagrees(None, true, 21_600, Some(-2_064.0), m), None);
    assert_eq!(
        disagrees(Some(18_000), false, 21_600, Some(-2_064.0), m),
        None
    );
}

/// Live judges the set rate as `analyze` does, once per lock: 17,570 set
/// to 18,000 names 17570 over the whole take and over its last 10 s, and
/// 17,570 typed as 17,570 names nothing.
#[test]
fn live_agrees_with_analyze() {
    let audio = watch(17_570, 0.0);
    for (set, want) in [(18_000, Some(17_570)), (17_570, None)] {
        assert_eq!(named(&at(&audio, set).caveats), want, "analyze, set {set}");
        let mut l = LiveAnalyzer::new(
            audio.sample_rate,
            LiveConfig {
                analysis: AnalysisConfig {
                    bph: Some(set),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        for c in audio.samples.chunks(4800) {
            l.push(c);
        }
        for average_s in [40.0, 10.0] {
            let r = l.reading(average_s);
            assert!(r.watch_heard, "set {set}, {average_s} s: {:?}", r.caveats);
            assert_eq!(named(&r.caveats), want, "live, set {set}, {average_s} s");
        }
    }
}
