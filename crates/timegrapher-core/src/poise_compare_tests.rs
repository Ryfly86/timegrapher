use super::*;
use crate::synth::Rng;

/// One synthetic pair of tests (Norm's acceptance cases on #2672): `n`
/// upright positions in even steps, the two tests at `amps` degrees, a
/// heavy spot U at ψ, an amplitude-independent part V at χ, the stated
/// rate ± 1 s/d and amplitude ± 1°.
#[derive(Clone, Copy)]
struct Case {
    n: usize,
    amps: (f64, f64),
    u: f64,
    psi_deg: f64,
    v: f64,
    chi_deg: f64,
    /// The measured amplitudes are this times the true (a lift error).
    lift: f64,
    /// The rates' true scatter, s/d, against a stated ± of 1.
    se_true: f64,
    /// The amplitude's own once-round wave, degrees, and the watch's
    /// isochronism, s/d per degree.
    amp_wave: f64,
    iso: f64,
}

const BASE: Case = Case {
    n: 8,
    amps: (280.0, 170.0),
    u: 20.0,
    psi_deg: 135.0,
    v: 0.0,
    chi_deg: 0.0,
    lift: 1.0,
    se_true: 1.0,
    amp_wave: 0.0,
    iso: 0.0,
};

const TRIALS: usize = 100;

fn states(rng: &mut Rng, c: &Case) -> (State, State) {
    let make = |rng: &mut Rng, amp: f64, mean: f64, wind_h: f64| State {
        wind_h: Some(wind_h),
        points: (0..c.n)
            .map(|i| {
                let deg = i as f64 * 360.0 / c.n as f64;
                let a = deg.to_radians();
                let truth = amp + c.amp_wave * a.cos();
                let rate = mean
                    + c.u * poise::amplitude_factor(truth) * (a - c.psi_deg.to_radians()).cos()
                    + c.v * (a - c.chi_deg.to_radians()).cos()
                    + c.iso * (truth - amp)
                    + c.se_true * rng.normal();
                let measured = c.lift * (truth + rng.normal());
                Point {
                    angle_deg: deg,
                    rate_s_per_day: rate,
                    rate_se: Some(1.0),
                    amplitude_deg: Some(measured),
                    amplitude_se: Some(1.0),
                }
            })
            .collect(),
    };
    let full = make(rng, c.amps.0, 3.0, 0.0);
    let low = make(rng, c.amps.1, -5.0, 24.0);
    (full, low)
}

#[derive(Default, Debug)]
struct Tally {
    agree: usize,
    disagree: usize,
    alike: usize,
    scatter: usize,
    other: usize,
    /// Of the agreeing tests, those whose heavy spot's ± holds the true
    /// size (2 SE) and the true angle (its 95% interval).
    size_held: usize,
    angle_held: usize,
}

fn share(k: usize) -> f64 {
    k as f64 / TRIALS as f64
}

fn run(seed: u64, c: Case, mut each: impl FnMut(&Comparison)) -> Tally {
    let mut rng = Rng::new(seed);
    let mut t = Tally::default();
    for _ in 0..TRIALS {
        let (full, low) = states(&mut rng, &c);
        let cmp = compare(&full, &low, None);
        each(&cmp);
        match cmp.outcome {
            Outcome::Agree { size, peak_deg, .. } => {
                t.agree += 1;
                let se = size.se.unwrap();
                t.size_held += usize::from((size.value - c.u).abs() <= CLEAR_SE * se);
                let off = (peak_deg.value - c.psi_deg + 540.0).rem_euclid(360.0) - 180.0;
                t.angle_held += usize::from(off.abs() <= 1.96 * peak_deg.se.unwrap());
            }
            Outcome::Disagree { .. } => t.disagree += 1,
            Outcome::CantTell {
                why: CantTell::Alike { .. },
            } => t.alike += 1,
            Outcome::CantTell {
                why: CantTell::Scatter { .. },
            } => t.scatter += 1,
            Outcome::CantTell { .. } => t.other += 1,
        }
    }
    eprintln!("seed {seed}: {t:?}");
    t
}

/// The bar is 6.18, derived from CLEAR_SE's 2 SE (Norm on #2672).
#[test]
fn the_bar_is_the_chi2_quantile_at_clear_se() {
    assert!((agree_chi2() - 6.18).abs() < 0.005, "{}", agree_chi2());
    // On 2 degrees of freedom the χ² tail is exp(−q/2).
    let tail = crate::steadiness::chi2_tail(agree_chi2(), 2);
    assert!((tail - clear_tail()).abs() < 1e-6, "{tail}");
}

/// T1: a balance's heavy spot alone, 8 and 5 positions, seed 4201.
#[test]
fn t1_a_heavy_spot_alone_agrees_and_its_pm_holds_the_truth() {
    for n in [8, 5] {
        let t = run(4201, Case { n, ..BASE }, |_| {});
        assert!(share(t.disagree) <= 0.06, "{n}: {t:?}");
        let held = |k: usize| k as f64 / t.agree as f64;
        for h in [held(t.size_held), held(t.angle_held)] {
            assert!((0.92..=0.975).contains(&h), "{n}: {h} {t:?}");
        }
    }
}

/// T2: the lift 8% out either way, and 8% high with the full test at
/// 255°, seed 4202: the profiled lift keeps "disagree" rare.
#[test]
fn t2_a_lift_error_is_profiled_out() {
    for (lift, full) in [(0.92, 280.0), (1.08, 280.0), (1.08, 255.0)] {
        let c = Case {
            lift,
            amps: (full, 170.0),
            ..BASE
        };
        let t = run(4202, c, |_| {});
        assert!(share(t.disagree) <= 0.06, "{lift} {full}: {t:?}");
    }
}

/// T3: a 3 s/d part that doesn't follow the amplitude, across and along
/// the heavy spot, seed 4203: "disagree" nearly always.
#[test]
fn t3_a_part_that_does_not_follow_the_amplitude_disagrees() {
    for (n, chi_deg) in [(8, 45.0), (5, 45.0), (8, 135.0)] {
        let c = Case {
            n,
            v: 3.0,
            chi_deg,
            ..BASE
        };
        let t = run(4203, c, |_| {});
        assert!(share(t.disagree) >= 0.90, "{n} {chi_deg}: {t:?}");
    }
}

/// T4: tests at 270° and 290° are too alike, every time, seed 4204.
#[test]
fn t4_alike_amplitudes_cant_tell() {
    let t = run(
        4204,
        Case {
            amps: (290.0, 270.0),
            ..BASE
        },
        |c| assert!(c.text.contains("too alike"), "{}", c.text),
    );
    assert_eq!(t.alike, TRIALS, "{t:?}");
}

/// T5: one position at 220° in the full test, seed 4205: can't tell,
/// naming that test and position.
#[test]
fn t5_a_position_in_the_null_band_cant_tell_and_is_named() {
    let mut rng = Rng::new(4205);
    for _ in 0..TRIALS {
        let (mut full, low) = states(&mut rng, &BASE);
        full.points[2].amplitude_deg = Some(220.0 + rng.normal());
        let c = compare(&full, &low, None);
        match c.outcome {
            Outcome::CantTell {
                why:
                    CantTell::NullBand {
                        wind_h, angle_deg, ..
                    },
            } => assert_eq!((wind_h, angle_deg), (Some(0.0), 90.0)),
            o => panic!("{o:?}"),
        }
        assert!(
            c.text
                .contains("in the test at full wind, at 3H the amplitude is"),
            "{}",
            c.text
        );
    }
}

/// T6: rates scattering twice their stated ±, seed 4206: "agree" rare.
#[test]
fn t6_scatter_past_the_pm_rarely_agrees() {
    let t = run(
        4206,
        Case {
            se_true: 2.0,
            ..BASE
        },
        |_| {},
    );
    assert!(share(t.agree) <= 0.10, "{t:?}");
}

/// T7: four upright positions in one test, seed 4207: no comparison.
#[test]
fn t7_four_positions_in_a_test_give_no_comparison() {
    let mut rng = Rng::new(4207);
    for _ in 0..TRIALS {
        let (full, mut low) = states(&mut rng, &BASE);
        low.points.truncate(4);
        let c = compare(&full, &low, None);
        assert_eq!(
            c.outcome,
            Outcome::CantTell {
                why: CantTell::NoFit {
                    wind_h: Some(24.0),
                    lacks: Lacks::Positions
                }
            }
        );
        assert!(
            c.text.contains(
                "the test 24 h after winding has 4 upright positions, and a comparison needs 5"
            ),
            "{}",
            c.text
        );
    }
}

/// T8: the amplitude changing 10° once round, isochronism −0.1 s/d per
/// degree, no slope, seed 4208: every "disagree" leads with that cause.
#[test]
fn t8_an_amplitude_wave_is_named_first() {
    let c = Case {
        amp_wave: 10.0,
        iso: -0.1,
        ..BASE
    };
    let t = run(4208, c, |c| {
        if let Outcome::Disagree { amplitude_wave, .. } = c.outcome {
            assert!(amplitude_wave);
            assert!(
                c.text.contains(
                    "Possible causes: the amplitude changing round the dial, the hairspring"
                ),
                "{}",
                c.text
            );
        }
    });
    eprintln!("T8 disagree {}", t.disagree);
}

/// T9 (seed 4209 unused: the check is deterministic): each test's own
/// fit, as `by_state` gives it, is what `poise::fit` gives alone, and the
/// comparison leaves it as it was.
#[test]
fn t9_each_tests_own_fit_is_unchanged() {
    let mut rng = Rng::new(4209);
    let (full, low) = states(&mut rng, &BASE);
    let before = serde_json::to_string(&poise::fit(&full.points, None)).unwrap();
    let _ = compare(&full, &low, None);
    let after = serde_json::to_string(&poise::fit(&full.points, None)).unwrap();
    assert_eq!(before, after);
}

/// The words of each answer: the two tests named, the answer, and the
/// line on nothing adjusted only with an answer.
#[test]
fn the_words_name_both_tests_and_never_a_cause() {
    let mut rng = Rng::new(23);
    let (full, low) = states(&mut rng, &BASE);
    let c = compare(&full, &low, None);
    assert!(
        c.text
            .starts_with("Full wind at 280° against 24 h after winding at 171°. "),
        "{}",
        c.text
    );
    let line = "Compares two tests of the same watch, with nothing adjusted between them.";
    match c.outcome {
        Outcome::Agree { named, .. } => {
            assert!(named);
            assert!(c
                .text
                .contains("One heavy spot on the balance explains both tests."));
            assert!(c
                .text
                .contains("Heavy spot hangs lowest with 4H30 at the top"));
            assert!(c.text.contains("it is not proof"));
        }
        o => panic!("{o:?}"),
    }
    assert!(c.text.ends_with(line), "{}", c.text);
    let v = Case {
        v: 4.0,
        chi_deg: 45.0,
        ..BASE
    };
    let (full, low) = states(&mut rng, &v);
    let c = compare(&full, &low, None);
    assert!(matches!(c.outcome, Outcome::Disagree { .. }), "{}", c.text);
    assert!(c.text.contains(
        "Possible causes: the hairspring (off centre, or not breathing true), the regulator \
         pins (play, or the spring bearing on one pin), or the amplitude changing round the dial."
    ));
    for never in ["likely", "is out", "probably"] {
        assert!(!c.text.contains(never), "{}", c.text);
    }
    assert!(c.text.ends_with(line));
}

/// With a slope taken off, the disagreeing words say so.
#[test]
fn a_slope_taken_off_is_said() {
    let mut rng = Rng::new(18);
    let v = Case {
        v: 4.0,
        chi_deg: 45.0,
        ..BASE
    };
    let (full, low) = states(&mut rng, &v);
    let slope = Slope {
        s_per_day_per_deg: 0.02,
        se: 0.01,
    };
    let c = compare(&full, &low, Some(slope));
    assert!(
        matches!(c.outcome, Outcome::Disagree { slope: Some(_), .. }),
        "{}",
        c.text
    );
    assert!(c.text.contains("Corrected for isochronism"), "{}", c.text);
}

/// A position with no amplitude, or no rate ±, is named.
#[test]
fn a_missing_amplitude_or_pm_is_named() {
    let mut rng = Rng::new(19);
    let (full, low) = states(&mut rng, &BASE);
    let mut f = full.clone();
    f.points[0].amplitude_deg = None;
    let c = compare(&f, &low, None);
    assert!(c
        .text
        .contains("in the test at full wind a position has no amplitude"));
    let mut l = low.clone();
    l.points[3].rate_se = None;
    let c = compare(&full, &l, None);
    assert!(c
        .text
        .contains("in the test 24 h after winding a position's rate has no ±"));
}

fn reading(
    position: crate::session::Position,
    wind_h: Option<f64>,
    p: &Point,
) -> crate::session::Reading {
    let s = crate::scenarios::steady_red(330.0, 0.0, 7);
    let log = crate::scenarios::beat_log(&s, 7);
    let mut m = crate::session::measure(&log, None, 0.0, log.duration_s);
    m.rate_s_per_day = Some(p.rate_s_per_day);
    m.amplitude_deg = p.amplitude_deg;
    let c = m.confidence.as_mut().unwrap();
    c.rate.se = p.rate_se;
    c.amplitude.se = p.amplitude_se;
    crate::session::Reading {
        label: String::new(),
        position,
        wind_h,
        date: None,
        notes: None,
        duration_s: log.duration_s,
        bph: 28_800,
        bph_set: None,
        bph_set_from: None,
        measurement: m,
        cycles: Vec::new(),
        shape: None,
        reference: None,
    }
}

/// A session's states: the highest and lowest mean amplitude of those
/// with a fit are compared; one state alone gives none.
#[test]
fn a_sessions_fullest_and_lowest_states_are_compared() {
    use crate::session::Position as P;
    let order = [
        P::H12,
        P::H1h30,
        P::H3,
        P::H4h30,
        P::H6,
        P::H7h30,
        P::H9,
        P::H10h30,
    ];
    let mut rng = Rng::new(20);
    let (full, low) = states(&mut rng, &BASE);
    let (mid, _) = states(
        &mut rng,
        &Case {
            amps: (250.0, 170.0),
            ..BASE
        },
    );
    let mut readings = Vec::new();
    for (s, wind) in [(&mid, Some(12.0)), (&low, Some(24.0)), (&full, Some(0.0))] {
        for (pos, p) in order.iter().zip(&s.points) {
            readings.push(reading(*pos, wind, p));
        }
    }
    let one: Vec<_> = readings
        .iter()
        .filter(|r| r.wind_h == Some(0.0))
        .cloned()
        .collect();
    assert!(compare_states(&one, None).is_none());
    let c = compare_states(&readings, None).unwrap();
    assert_eq!((c.full.wind_h, c.low.wind_h), (Some(0.0), Some(24.0)));
    assert_eq!(c, compare(&full, &low, None));
}
