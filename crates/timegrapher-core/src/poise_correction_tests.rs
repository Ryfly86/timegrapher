use super::*;
use crate::synth::Rng;

/// One synthetic trial (Norm 79's acceptance cases on #2672): `n` upright
/// positions in even steps, the heavy spot U₀ at ψ before the trial, a
/// removal of `h` s/d at `place` on the rim, the rates' stated ± `se`
/// (their true scatter `scatter` times it) and the amplitude's ± 1°.
#[derive(Clone, Copy, Debug)]
struct Case {
    n: usize,
    /// Each test's amplitude, before and after the trial, degrees.
    amps: (f64, f64),
    u0: f64,
    psi_deg: f64,
    /// The trial: how far it moves u, s/d at a small swing, and its place.
    h: f64,
    place_deg: f64,
    /// The measured amplitudes are this times the true (a lift error).
    lift: f64,
    se: f64,
    scatter: f64,
    /// The tests' hours after full wind (the same state unless set).
    winds: (f64, f64),
    /// A later test whose true heavy spot is this share of U₀ (same angle).
    later: Option<f64>,
    /// One position's amplitude set to 220°: in which test (0 before,
    /// 1 after) and which position.
    null_at: Option<(usize, usize)>,
    /// Positions in the test after the trial, where fewer than `n`.
    after_n: Option<usize>,
}

const BASE: Case = Case {
    n: 8,
    amps: (170.0, 170.0),
    u0: 20.0,
    psi_deg: 135.0,
    h: 10.0,
    place_deg: 135.0,
    lift: 1.0,
    se: 1.0,
    scatter: 1.0,
    winds: (0.0, 0.0),
    later: None,
    null_at: None,
    after_n: None,
};

fn polar(size: f64, deg: f64) -> V2 {
    let a = deg.to_radians();
    [size * a.cos(), size * a.sin()]
}

impl Case {
    /// H, as a removal at the trial's place moves u.
    fn h_true(&self) -> V2 {
        polar(-self.h, self.place_deg)
    }

    fn u1(&self) -> V2 {
        let (u0, h) = (polar(self.u0, self.psi_deg), self.h_true());
        [u0[0] + h[0], u0[1] + h[1]]
    }

    /// The true share still needed and its angle from the trial's place.
    fn truth(&self) -> (f64, f64) {
        let u = match self.later {
            Some(s) => polar(s * self.u0, self.psi_deg),
            None => self.u1(),
        };
        let c = cdiv([-u[0], -u[1]], self.h_true());
        (c[0].hypot(c[1]), c[1].atan2(c[0]).to_degrees())
    }

    fn trial(&self) -> Trial {
        Trial {
            place_deg: self.place_deg,
            balance: Balance::Rim,
        }
    }

    fn state(&self, rng: &mut Rng, test: usize, u: V2, mean: f64) -> State {
        let amp = if test == 0 { self.amps.0 } else { self.amps.1 };
        let n = match (test, self.after_n) {
            (1, Some(m)) => m,
            _ => self.n,
        };
        let points = (0..n)
            .map(|i| {
                let deg = i as f64 * 360.0 / n as f64;
                let a = deg.to_radians();
                let truth = match self.null_at {
                    Some((t, at)) if t == test && at == i => 220.0,
                    _ => amp,
                };
                let f = poise::amplitude_factor(truth);
                let rate = mean
                    + f * (u[0] * a.cos() + u[1] * a.sin())
                    + self.scatter * self.se * rng.normal();
                Point {
                    angle_deg: deg,
                    rate_s_per_day: rate,
                    rate_se: Some(self.se),
                    amplitude_deg: Some(self.lift * (truth + rng.normal())),
                    amplitude_se: Some(1.0),
                }
            })
            .collect();
        State {
            wind_h: Some(if test == 0 {
                self.winds.0
            } else {
                self.winds.1
            }),
            points,
        }
    }

    fn run(&self, rng: &mut Rng) -> Correction {
        let before = self.state(rng, 0, polar(self.u0, self.psi_deg), 3.0);
        let after = self.state(rng, 1, self.u1(), -5.0);
        let later = self
            .later
            .map(|s| self.state(rng, 1, polar(s * self.u0, self.psi_deg), -6.0));
        correct(&before, &after, later.as_ref(), &self.trial(), None, None)
    }
}

#[derive(Default, Debug, Clone)]
struct Tally {
    tests: usize,
    shares: usize,
    done: usize,
    not_seen: usize,
    no_share: usize,
    /// Of the shares, those whose range holds the true share, and whose
    /// place's ± holds the true place.
    share_held: usize,
    place_held: usize,
    went_past: usize,
    /// Of every result, those with the wind caveat; of the shares, those
    /// whose words carry it.
    wind_caveat: usize,
    wind_words: usize,
    /// Per share: the range's ends, the place's offset from the trial,
    /// and the same seen from the back.
    lows: Vec<f64>,
    highs: Vec<f64>,
    offsets: Vec<f64>,
    back_offsets: Vec<f64>,
}

fn wrap(d: f64) -> f64 {
    (d + 180.0).rem_euclid(360.0) - 180.0
}

fn tally(seed: u64, trials: usize, c: &Case) -> Tally {
    let mut rng = Rng::new(seed);
    let (true_share, true_off) = c.truth();
    let mut t = Tally::default();
    for _ in 0..trials {
        let r = c.run(&mut rng);
        t.tests += 1;
        t.wind_caveat += usize::from(r.caveats.contains(&Caveat::WindDiffers));
        match &r.outcome {
            Outcome::Share(s) => {
                t.shares += 1;
                t.share_held += usize::from((s.low..=s.high).contains(&true_share));
                t.place_held += usize::from(wrap(s.offset_deg - true_off).abs() <= s.within_deg);
                t.went_past += usize::from(s.went_past);
                t.wind_words += usize::from(r.text.contains("same wind as the first test"));
                t.lows.push(s.low);
                t.highs.push(s.high);
                t.offsets.push(s.offset_deg);
                let back = back_view_deg(s.place_deg) - back_view_deg(c.place_deg);
                t.back_offsets.push(wrap(back));
            }
            Outcome::Done => t.done += 1,
            Outcome::NotSeen => t.not_seen += 1,
            Outcome::NoShare { .. } => t.no_share += 1,
        }
    }
    t
}

fn median(v: &[f64]) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    crate::dsp::quantile(&v, 0.5)
}

impl Tally {
    fn given(&self) -> f64 {
        self.shares as f64 / self.tests as f64
    }
    fn share_rate(&self) -> f64 {
        self.share_held as f64 / self.shares.max(1) as f64
    }
    fn place_rate(&self) -> f64 {
        self.place_held as f64 / self.shares.max(1) as f64
    }
    fn summary(&self) -> String {
        format!(
            "{} tests: share {} ({:.1}%), done {}, not seen {}, no share {}; held share {:.1}% \
             place {:.1}%; went past {}; wind caveat {}/{} words {}; median low {:.2} high {:.2} \
             offset {:.1} back {:.1}",
            self.tests,
            self.shares,
            100.0 * self.given(),
            self.done,
            self.not_seen,
            self.no_share,
            100.0 * self.share_rate(),
            100.0 * self.place_rate(),
            self.went_past,
            self.wind_caveat,
            self.tests,
            self.wind_words,
            median(&self.lows),
            median(&self.highs),
            median(&self.offsets),
            median(&self.back_offsets),
        )
    }
}

/// The 2,000-test cases of A1 to A9, each from its own seed.
const ACCEPT_TRIALS: usize = 2_000;

/// A name, a seed, the case, and the check on its tally (None when it
/// passes, else what missed).
type Check = fn(&Tally) -> Option<String>;

/// The range and the place each hold the truth in at least `bar` of the
/// shares.
fn held(t: &Tally, bar: f64) -> Option<String> {
    (t.share_rate() < bar || t.place_rate() < bar).then(|| format!("held < {bar}"))
}

fn holds(t: &Tally) -> Option<String> {
    held(t, 0.95)
}

fn accept_cases() -> Vec<(&'static str, u64, Case, Vec<Check>)> {
    let off = Case {
        place_deg: 175.0,
        ..BASE
    };
    vec![
        (
            "A1 base",
            7901,
            BASE,
            vec![holds, |t| {
                (t.given() < 0.70).then(|| "share given < 70%".into())
            }],
        ),
        (
            "A1 rate SE 0.5",
            7901,
            Case { se: 0.5, ..BASE },
            vec![|t| {
                (median(&t.lows) < 0.45 || median(&t.highs) > 2.2).then(|| "range too wide".into())
            }],
        ),
        ("A2 5 positions", 7902, Case { n: 5, ..BASE }, vec![holds]),
        (
            "A3 trial 40° off",
            7903,
            off,
            vec![holds, |t| {
                let (m, b) = (median(&t.offsets), median(&t.back_offsets));
                ((m + 67.5).abs() > 10.0 || (b - 67.5).abs() > 10.0)
                    .then(|| format!("median place {m}, from the back {b}"))
            }],
        ),
        (
            "A4 trial 1.5x",
            7904,
            Case { h: 30.0, ..BASE },
            vec![holds, |t| {
                ((t.went_past as f64) < 0.95 * t.shares as f64).then(|| "went past < 95%".into())
            }],
        ),
    ]
}

fn accept_cases_later() -> Vec<(&'static str, u64, Case, Vec<Check>)> {
    vec![
        (
            "A5 lift 0.92",
            7905,
            Case { lift: 0.92, ..BASE },
            vec![holds],
        ),
        (
            "A5 lift 1.08",
            7905,
            Case { lift: 1.08, ..BASE },
            vec![holds],
        ),
        (
            "A6 150 then 180, lift 1.08",
            7906,
            Case {
                amps: (150.0, 180.0),
                lift: 1.08,
                winds: (24.0, 0.0),
                ..BASE
            },
            vec![|t| held(t, 0.94), |t| {
                (t.wind_caveat < t.tests || t.wind_words < t.shares)
                    .then(|| "wind caveat missing".into())
            }],
        ),
        (
            "A7 trial 0.1 of U0",
            7907,
            Case { h: 2.0, ..BASE },
            vec![|t| {
                ((t.not_seen as f64) < 0.85 * t.tests as f64).then(|| "not seen < 85%".into())
            }],
        ),
        (
            "A7 no change",
            7907,
            Case { h: 0.0, ..BASE },
            vec![|t| (t.given() > 0.06).then(|| "share given > 6%".into())],
        ),
        (
            "A8 scatter 2x",
            7908,
            Case {
                scatter: 2.0,
                ..BASE
            },
            vec![|t| (t.given() > 0.10).then(|| "share given > 10%".into())],
        ),
        (
            "A9 later test at 0.4 U0",
            7909,
            Case {
                later: Some(0.4),
                ..BASE
            },
            vec![holds],
        ),
    ]
}

/// A1 to A9: Norm 79's bars on #2672, set before the run, which was made
/// once on seeds 7901 to 7909 with nothing changed after. Every case runs
/// before any bar is checked, each on a core of its own.
#[test]
fn a1_to_a9_the_range_and_place_hold_the_truth() {
    let mut cases = accept_cases();
    cases.extend(accept_cases_later());
    let results = crate::cores::on_every_core(&cases, |(name, seed, c, checks)| {
        let t = tally(*seed, ACCEPT_TRIALS, c);
        let missed: Vec<String> = checks.iter().filter_map(|f| f(&t)).collect();
        (format!("{name}: {}", t.summary()), missed)
    });
    let mut missed = Vec::new();
    for (line, m) in &results {
        eprintln!("{line}");
        if !m.is_empty() {
            missed.push(format!("{line} MISSED {m:?}"));
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

/// A10: one position at 220° in either test gives no share, naming it,
/// every time (seed 7910).
#[test]
fn a10_a_position_in_the_null_band_gives_no_share_and_is_named() {
    let mut rng = Rng::new(7910);
    for (test, which) in [(0, Test::Before), (1, Test::After)] {
        let c = Case {
            null_at: Some((test, 2)),
            ..BASE
        };
        for _ in 0..100 {
            let r = c.run(&mut rng);
            let Outcome::NoShare {
                why: NoShare::NullBand {
                    test, angle_deg, ..
                },
            } = r.outcome
            else {
                panic!("{:?}", r.outcome);
            };
            assert_eq!((test, angle_deg), (which, 90.0));
            assert!(r.text.contains(test_name(which)), "{}", r.text);
            assert!(r.text.contains("at 3H the amplitude is"), "{}", r.text);
        }
    }
}

/// A11: 4 upright positions in one test give no share, every time (seed
/// 7911).
#[test]
fn a11_four_positions_in_a_test_give_no_share() {
    let mut rng = Rng::new(7911);
    let c = Case {
        after_n: Some(4),
        ..BASE
    };
    for _ in 0..100 {
        let r = c.run(&mut rng);
        assert_eq!(
            r.outcome,
            Outcome::NoShare {
                why: NoShare::NoFit {
                    test: Test::After,
                    lacks: Lacks::Positions
                }
            }
        );
        assert!(r.text.contains("has 4 upright positions"), "{}", r.text);
    }
}

/// A12: where the latest test's own heavy spot is not named, the answer
/// is Done and no share: a trial that took the whole heavy spot off, with
/// no noise in the rates, deterministically; and over seeded tests
/// (seed 7912), whenever [`poise::fit`] withholds it as within the noise.
#[test]
fn a12_a_heavy_spot_within_the_noise_is_done() {
    let exact = Case {
        h: 20.0,
        scatter: 0.0,
        ..BASE
    };
    let mut rng = Rng::new(7912);
    let r = exact.run(&mut rng);
    assert_eq!(r.outcome, Outcome::Done);
    assert!(
        r.text.starts_with("No heavy spot stands clear"),
        "{}",
        r.text
    );
    let near = Case { h: 18.0, ..BASE };
    let mut done = 0;
    for _ in 0..200 {
        let before = near.state(&mut rng, 0, polar(near.u0, near.psi_deg), 3.0);
        let after = near.state(&mut rng, 1, near.u1(), -5.0);
        let within = poise::fit(&after.points, None)
            .is_some_and(|f| f.withheld == Some(poise::Withheld::WithinNoise));
        let r = correct(&before, &after, None, &near.trial(), None, None);
        // Checks 1 to 3 come first; past them, Done exactly when the
        // latest test's own heavy spot is within the noise.
        if matches!(r.outcome, Outcome::NoShare { .. }) {
            continue;
        }
        if within {
            done += 1;
            assert_eq!(r.outcome, Outcome::Done);
        } else {
            assert_ne!(r.outcome, Outcome::Done);
        }
    }
    assert!(done > 20, "{done}");
}

/// A14: the screw split by the sine rule, both the same way as the trial,
/// and a place on a screw puts it all on that screw.
#[test]
fn a14_the_share_is_split_onto_two_screws_by_the_sine_rule() {
    let w = screw_split(1.0, 30.0, &[0.0, 90.0, 180.0, 270.0]).unwrap();
    assert_eq!((w.first_deg, w.second_deg), (0.0, 90.0));
    let (s60, s30) = (60f64.to_radians().sin(), 30f64.to_radians().sin());
    assert!((w.first - s60).abs() < 1e-12, "{w:?}");
    assert!((w.second - s30).abs() < 1e-12, "{w:?}");
    assert!(w.first > 0.0 && w.second > 0.0);
    // The vector sum is the share at its place.
    let sum = [
        w.first + w.second * 90f64.to_radians().cos(),
        w.second * 90f64.to_radians().sin(),
    ];
    assert!((sum[1].atan2(sum[0]).to_degrees() - 30.0).abs() < 1e-9);
    let on = screw_split(0.7, 90.0, &[0.0, 90.0, 180.0, 270.0]).unwrap();
    assert_eq!(on.first_deg, 90.0);
    assert!(
        (on.first - 0.7).abs() < 1e-12 && on.second.abs() < 1e-12,
        "{on:?}"
    );
    // Across the wrap, between 315° and 45°.
    let wrap = screw_split(2.0, 350.0, &[45.0, 315.0]).unwrap();
    assert_eq!((wrap.first_deg, wrap.second_deg), (315.0, 45.0));
    let (a, b) = (55f64.to_radians().sin(), 35f64.to_radians().sin());
    let s = 90f64.to_radians().sin();
    assert!((wrap.first - 2.0 * a / s).abs() < 1e-12 && (wrap.second - 2.0 * b / s).abs() < 1e-12);
    // No split with one screw, or two either side 180° or more apart.
    assert!(screw_split(1.0, 30.0, &[0.0]).is_none());
    assert!(screw_split(1.0, 30.0, &[0.0, 180.0]).is_none());
    assert!(screw_split(1.0, 30.0, &[0.0, 200.0]).is_none());
}

/// A3's trap: the back mirrors the dial side, so a turn clockwise seen
/// from the dial is anticlockwise seen from the back.
#[test]
fn the_back_view_mirrors_the_dial_side() {
    assert_eq!(back_view_deg(0.0), 0.0);
    assert_eq!(back_view_deg(90.0), 270.0);
    assert_eq!(back_view_deg(270.0), 90.0);
    assert_eq!(back_view_deg(-30.0), 30.0);
    // 175° less 67.5° from the dial is 67.5° clockwise from the back.
    assert_eq!(wrap(back_view_deg(107.5) - back_view_deg(175.0)), 67.5);
}

/// The model's algebra: g(c) = u_L + c·H, its covariance through M(z),
/// and ĉ where g is zero.
#[test]
fn g_is_u_latest_plus_c_times_h_and_its_covariance_follows() {
    let s = |u: V2, own: M2, common: V2| Spot { u, own, common };
    let at = AtK {
        k: 1.0,
        chi2: 0.0,
        spots: vec![
            s([3.0, 1.0], [[0.5, 0.1], [0.1, 0.4]], [0.2, -0.1]),
            s([1.0, 2.0], [[0.3, -0.05], [-0.05, 0.6]], [0.1, 0.3]),
        ],
    };
    let c = [0.4, -0.7];
    let (g, cov) = at.g(c);
    let (h, hcov) = at.h();
    assert_eq!(h, [-2.0, 1.0]);
    let ch = cmul(c, h);
    assert!((g[0] - (1.0 + ch[0])).abs() < 1e-12 && (g[1] - (2.0 + ch[1])).abs() < 1e-12);
    // cov(H): each test's own plus the common error's difference.
    assert!((hcov[0][0] - (0.5 + 0.3 + 0.01)).abs() < 1e-12, "{hcov:?}");
    assert!(
        (hcov[0][1] - (0.1 - 0.05 + (-0.1) * 0.4)).abs() < 1e-12,
        "{hcov:?}"
    );
    // By brute force: g as Σ w_j·u_j, each a·cos + b·sin pair perturbed.
    let w1 = [1.0 + c[0], c[1]];
    let w0 = [-c[0], -c[1]];
    let m = |z: V2, s: M2| sandwich(mat(z), s);
    let (s0, s1) = (m(w0, at.spots[0].own), m(w1, at.spots[1].own));
    let v0 = mv(mat(w0), at.spots[0].common);
    let v1 = mv(mat(w1), at.spots[1].common);
    let v = [v0[0] + v1[0], v0[1] + v1[1]];
    for i in 0..2 {
        for j in 0..2 {
            let want = s0[i][j] + s1[i][j] + v[i] * v[j];
            assert!((cov[i][j] - want).abs() < 1e-12, "{i}{j}");
        }
    }
    let c0 = at.c_hat();
    let (g0, _) = at.g(c0);
    assert!(g0[0].abs() < 1e-12 && g0[1].abs() < 1e-12, "{g0:?}");
    assert_eq!(at.q(c0), 0.0);
    // M(z)·v is z·v.
    assert_eq!(mv(mat([0.0, 1.0]), [1.0, 0.0]), [0.0, 1.0]);
    assert_eq!(cmul([0.0, 1.0], [0.0, 1.0]), [-1.0, 0.0]);
    assert_eq!(cdiv([-1.0, 0.0], [0.0, 1.0]), [0.0, 1.0]);
}

/// With round ±s the range is the circle the algebra gives: q is
/// |u₁ − s·u₀|² / (σ₁² + |s|²·σ₀²) in s = c / (1 + c), here with u₀ = 4,
/// u₁ = 2 and σ = 0.5 each.
#[test]
fn the_edge_is_where_q_reaches_the_bar() {
    let s = |u: V2| Spot {
        u,
        own: [[0.25, 0.0], [0.0, 0.25]],
        common: [0.0; 2],
    };
    let at = AtK {
        k: 1.0,
        chi2: 0.0,
        spots: vec![s([4.0, 0.0]), s([2.0, 0.0])],
    };
    let t = agree_chi2();
    let edge = at.edge(t).unwrap();
    assert_eq!(edge.len(), RAYS);
    for b in &edge {
        assert!((at.q(*b) - t).abs() < 1e-6, "{}", at.q(*b));
    }
    // ĉ = 1; along the real line the edge is where (2 − 2c)² = t·0.25·
    // ((1 + c)² + c²).
    let f = |c: f64| (2.0 - 2.0 * c).powi(2) - t * 0.25 * ((1.0 + c).powi(2) + c * c);
    let hi = edge[0][0];
    assert!(f(hi).abs() < 1e-6, "{hi}");
    // Unbounded when the trial is not seen.
    let weak = AtK {
        k: 1.0,
        chi2: 0.0,
        spots: vec![s([4.0, 0.0]), s([3.5, 0.0])],
    };
    assert!(weak.seen() <= t);
    assert!(weak.edge(t).is_none());
}

#[test]
fn edge_root_finds_the_first_crossing_from_any_guess() {
    for guess in [1e-6, 0.3, 2.0, 1e6, f64::NAN, 0.0] {
        let r = edge_root(|r| r * r - 2.0, guess).unwrap();
        assert!((r - 2f64.sqrt()).abs() < 1e-8, "{guess}: {r}");
    }
    assert!(edge_root(|_| -1.0, 1.0).is_none());
}

#[test]
fn the_shown_range_is_rounded_outward() {
    let s = Share {
        point: 1.0,
        low: 0.76,
        high: 1.31,
        offset_deg: 0.0,
        place_deg: 0.0,
        within_deg: 8.2,
        back_view_deg: 0.0,
        went_past: false,
        step: 0.7,
        screws: None,
        moved_off_deg: None,
    };
    assert_eq!(s.shown(), (0.7, 1.4, 9.0));
    assert_eq!(round_down(0.3), 0.3);
    assert_eq!(round_up(0.3), 0.3);
    assert_eq!(round_down(0.29), 0.2);
}

/// The base case's words: the range, the place from the back, the step
/// for a removal, the assumption; a screwed balance splits the share.
#[test]
fn the_words_give_the_range_place_and_step() {
    let mut rng = Rng::new(9701);
    let c = Case {
        place_deg: 175.0,
        se: 0.3,
        ..BASE
    };
    let before = c.state(&mut rng, 0, polar(c.u0, c.psi_deg), 3.0);
    let after = c.state(&mut rng, 1, c.u1(), -5.0);
    let r = correct(&before, &after, None, &c.trial(), None, None);
    let Outcome::Share(s) = &r.outcome else {
        panic!("{:?}", r.outcome);
    };
    assert!(r.text.starts_with("Still needed: "), "{}", r.text);
    assert!(r
        .text
        .contains("clockwise from the trial's place seen from the back"));
    assert!(!r.text.contains("anticlockwise"), "{}", r.text);
    assert!(r.text.contains(&format!(
        "remove {} trials' worth there",
        fixed_text(s.step, 1)
    )));
    assert!(r
        .text
        .ends_with("Assumes only the trial changed between the two tests."));
    assert_eq!(s.step, round_down(s.low));
    assert!(!s.went_past && s.moved_off_deg.is_none());
    let screws = Trial {
        place_deg: 175.0,
        balance: Balance::Screws {
            places_deg: vec![0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0],
            adds: false,
        },
    };
    let r = correct(&before, &after, None, &screws, None, None);
    let Outcome::Share(s) = &r.outcome else {
        panic!("{:?}", r.outcome);
    };
    let w = s.screws.unwrap();
    assert_eq!(s.step, s.point);
    assert_eq!((w.first_deg, w.second_deg), (90.0, 135.0));
    assert!(
        r.text.contains("On the screws at 90° and 135°"),
        "{}",
        r.text
    );
}

/// Where the trial moved the reading well away from where it was entered,
/// the words say so first, and the share still follows what it did; a
/// screw turned out is taken to move u towards its place.
#[test]
fn a_trial_that_moved_the_reading_elsewhere_is_noted() {
    let mut rng = Rng::new(9702);
    let c = Case { se: 0.3, ..BASE };
    let before = c.state(&mut rng, 0, polar(c.u0, c.psi_deg), 3.0);
    let after = c.state(&mut rng, 1, c.u1(), -5.0);
    let entered = |place_deg, balance| Trial { place_deg, balance };
    // Made at 135°, entered at 45°: H points at 315°, 90° from 225°.
    let r = correct(
        &before,
        &after,
        None,
        &entered(45.0, Balance::Rim),
        None,
        None,
    );
    let Outcome::Share(s) = &r.outcome else {
        panic!("{:?}", r.outcome);
    };
    let off = s.moved_off_deg.unwrap();
    assert!((off - 90.0).abs() < 10.0, "{off}");
    assert!(
        r.text.starts_with("The trial moved the reading 8")
            || r.text.starts_with("The trial moved the reading 9"),
        "{}",
        r.text
    );
    assert!(
        s.offset_deg.abs() < 15.0 && (s.point - 1.0).abs() < 0.3,
        "{s:?}"
    );
    // Entered where it was made, as a removal: no note.
    let r = correct(
        &before,
        &after,
        None,
        &entered(135.0, Balance::Rim),
        None,
        None,
    );
    let Outcome::Share(s) = &r.outcome else {
        panic!("{:?}", r.outcome);
    };
    assert_eq!(s.moved_off_deg, None);
    // The same data taken as weight added at 315°: H points where it was
    // made, so no note either; at 135° it is half a turn off.
    let adds = |place| {
        Balance::Screws {
            places_deg: vec![0.0, 90.0, 180.0, 270.0],
            adds: true,
        }
        .clone()
        .then_at(place)
    };
    let r = correct(&before, &after, None, &adds(315.0), None, None);
    let Outcome::Share(s) = &r.outcome else {
        panic!("{:?}", r.outcome);
    };
    assert_eq!(s.moved_off_deg, None);
    let r = correct(&before, &after, None, &adds(135.0), None, None);
    let Outcome::Share(s) = &r.outcome else {
        panic!("{:?}", r.outcome);
    };
    assert!(s.moved_off_deg.unwrap().abs() > 170.0, "{s:?}");
}

trait At {
    fn then_at(self, place_deg: f64) -> Trial;
}

impl At for Balance {
    fn then_at(self, place_deg: f64) -> Trial {
        Trial {
            place_deg,
            balance: self,
        }
    }
}

/// The checks' words: the trial not seen, a test that scatters, and the
/// caveats each said once.
#[test]
fn not_seen_scatter_and_caveats_have_their_words() {
    let mut rng = Rng::new(9703);
    let c = Case {
        h: 0.0,
        se: 0.3,
        ..BASE
    };
    let before = c.state(&mut rng, 0, polar(c.u0, c.psi_deg), 3.0);
    let after = c.state(&mut rng, 1, c.u1(), -5.0);
    let r = correct(&before, &after, None, &c.trial(), None, None);
    assert_eq!(r.outcome, Outcome::NotSeen);
    assert!(r
        .text
        .starts_with("The trial did not move the reading clearly. Make a larger"));
    assert!(!r.text.contains("undo"), "{}", r.text);
    assert!(r.trial_chi2.unwrap() <= r.seen_chi2);
    let wild = Case {
        scatter: 6.0,
        ..BASE
    };
    let before = wild.state(&mut rng, 0, polar(c.u0, c.psi_deg), 3.0);
    let after = wild.state(&mut rng, 1, wild.u1(), -5.0);
    let r = correct(&before, &after, None, &wild.trial(), None, None);
    assert!(
        matches!(
            r.outcome,
            Outcome::NoShare {
                why: NoShare::Scatter { dof: 10, .. }
            }
        ),
        "{:?}",
        r.outcome
    );
    // The wind and the last comparison's caveats.
    let c = Case {
        se: 0.3,
        winds: (0.0, 24.0),
        ..BASE
    };
    let before = c.state(&mut rng, 0, polar(c.u0, c.psi_deg), 3.0);
    let after = c.state(&mut rng, 1, c.u1(), -5.0);
    let prior = poise_compare::Outcome::Disagree {
        amplitude_wave: false,
        slope: None,
        amplitude_se: true,
    };
    let r = correct(&before, &after, None, &c.trial(), None, Some(&prior));
    assert!(r.caveats.contains(&Caveat::WindDiffers));
    assert!(r.caveats.contains(&Caveat::PartNotBalance));
    assert!(r
        .text
        .contains("Re-test at the same wind as the first test."));
    assert!(r
        .text
        .contains("evens the rates out at this amplitude only."));
    let agree = poise_compare::Outcome::CantTell {
        why: poise_compare::CantTell::Scatter { chi2: 1.0, dof: 2 },
    };
    let r = correct(&before, &after, None, &c.trial(), None, Some(&agree));
    assert!(!r.caveats.contains(&Caveat::PartNotBalance));
}

/// A slope taken off: its common error reaches every test's heavy spot
/// together, and its caveat is carried over once.
#[test]
fn a_slope_is_taken_off_each_test_and_said_once() {
    let mut rng = Rng::new(9704);
    let c = Case { se: 0.3, ..BASE };
    let mut before = c.state(&mut rng, 0, polar(c.u0, c.psi_deg), 3.0);
    let mut after = c.state(&mut rng, 1, c.u1(), -5.0);
    // An amplitude wave, so the slope's lever is not zero.
    for s in [&mut before, &mut after] {
        for p in &mut s.points {
            let a = p.angle_deg.to_radians();
            p.amplitude_deg = p.amplitude_deg.map(|x| x + 6.0 * a.cos());
        }
    }
    let slope = Slope {
        s_per_day_per_deg: 0.0,
        se: 0.2,
    };
    let r = correct(&before, &after, None, &c.trial(), Some(slope), None);
    assert!(matches!(r.outcome, Outcome::Share(_)), "{:?}", r.outcome);
    let n = r.text.matches("Corrected for isochronism").count();
    assert_eq!(n, 1, "{}", r.text);
    let tests = [(Test::Before, &before), (Test::After, &after)];
    let prepared: Vec<Prepared> = tests
        .iter()
        .map(|(_, s)| prepare(s, Some(slope)).unwrap())
        .collect();
    let at = at_k(&prepared, 1.0, Some(slope)).unwrap();
    assert!(at
        .spots
        .iter()
        .all(|s| s.common[0].hypot(s.common[1]) > 1e-3));
    let plain = at_k(&prepared, 1.0, None).unwrap();
    assert!(plain.spots.iter().all(|s| s.common == [0.0; 2]));
}
