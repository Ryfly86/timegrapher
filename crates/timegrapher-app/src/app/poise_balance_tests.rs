use super::*;
use timegrapher_core::poise::{amplitude_factor, Point};
use timegrapher_core::poise_correction::{Level, ScrewSplit, Trial};

fn themed() -> egui::Context {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx
}

/// The view drawn twice in a `size` square, with `input`'s balance and
/// the heavy spot named `heavy`; its shapes and what a press asked for.
fn drawn(
    input: &BalanceIn,
    heavy: Option<f64>,
    size: f32,
    events: &[Vec<egui::Event>],
) -> (
    Vec<egui::epaint::ClippedShape>,
    Option<BalanceAction>,
    egui::Rect,
) {
    let ctx = themed();
    let mut out = (Vec::new(), None, egui::Rect::NOTHING);
    let frames = events.len().max(2);
    for f in 0..frames {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::splat(size + 40.0),
            )),
            events: events.get(f).cloned().unwrap_or_default(),
            ..Default::default()
        };
        let mut action = None;
        let mut at = egui::Rect::NOTHING;
        let full = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
                at = rect;
                action = balance_view(ui, rect, input, heavy);
            });
        });
        out = (full.shapes, action.or(out.1), at);
    }
    out
}

fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Pos2)> {
    shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => Some((
                t.galley.text().to_string(),
                t.galley.rect.translate(t.pos.to_vec2()).center(),
            )),
            _ => None,
        })
        .collect()
}

fn text_at(shapes: &[egui::epaint::ClippedShape], words: &str) -> egui::Pos2 {
    texts(shapes)
        .into_iter()
        .find(|t| t.0 == words)
        .unwrap_or_else(|| panic!("{words} in {:?}", texts(shapes)))
        .1
}

/// The screws drawn: each circle of a screw's radius, where and filled.
fn screws(shapes: &[egui::epaint::ClippedShape]) -> Vec<(egui::Pos2, egui::Color32)> {
    shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Circle(k) if (k.radius - SCREW_R).abs() < 1e-3 => Some((k.center, k.fill)),
            _ => None,
        })
        .collect()
}

/// The screws picked out: filled in the text's colour, in either theme.
fn lit(shapes: &[egui::epaint::ClippedShape]) -> Vec<usize> {
    let text = [theme::palette(false).text, theme::palette(true).text];
    screws(shapes)
        .iter()
        .enumerate()
        .filter(|(_, s)| text.contains(&s.1))
        .map(|(i, _)| i)
        .collect()
}

fn screwed(n: usize) -> Balance {
    let mut b = Balance::new(Kind::Screws);
    b.set_count(n).unwrap();
    b
}

fn input(balance: Option<Balance>) -> BalanceIn {
    BalanceIn {
        balance,
        correction: None,
        trial: None,
        can_trial: Err("not here"),
    }
}

fn centre(rect: egui::Rect) -> egui::Pos2 {
    wheel_in(egui::Rect::from_min_max(
        rect.min,
        egui::pos2(rect.right(), rect.bottom() - CONTROLS_H),
    ))
    .centre
}

/// Hugh's amendment on #2672: the heavy spot named "9H at the top" hangs
/// towards the dial's 3H, which seen from the back is the crown's side,
/// at 9H there; "3H at the top" is on the far side. Every place is
/// core's `back_view_deg`: an app that mirrored nothing, or twice, fails.
#[test]
fn heavy_is_drawn_on_the_crowns_side_with_9h_at_the_top() {
    let b = input(Some(Balance::new(Kind::PlainRim)));
    for (named, crown_side) in [(270.0, true), (90.0, false)] {
        let (shapes, _, rect) = drawn(&b, Some(named), 400.0, &[]);
        let c = centre(rect);
        let (heavy, light) = (text_at(&shapes, "Heavy"), text_at(&shapes, "Light"));
        assert_eq!(heavy.x < c.x - 20.0, crown_side, "{named}: {heavy:?} {c:?}");
        assert_eq!(light.x < c.x - 20.0, !crown_side, "{named}: {light:?}");
        assert!((heavy.y - c.y).abs() < 2.0 && (light.y - c.y).abs() < 2.0);
    }
    // The case's crown, its widest point, is on the left.
    let (shapes, _, rect) = drawn(&b, None, 400.0, &[]);
    let c = centre(rect);
    let xs: Vec<f32> = shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Path(p) => Some(p.points.iter().map(|q| q.x).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect();
    let left = xs.iter().fold(f32::MAX, |a, &b| a.min(b));
    let right = xs.iter().fold(f32::MIN, |a, &b| a.max(b));
    assert!(c.x - left > right - c.x + 10.0, "{left} {right} {c:?}");
}

/// 12H at the top hangs lowest at the dial's 6H: seen from the back
/// that is 6H too, under the middle.
#[test]
fn heavy_with_12h_at_the_top_is_drawn_at_the_bottom() {
    let (shapes, _, rect) = drawn(&input(Some(screwed(4))), Some(0.0), 400.0, &[]);
    let c = centre(rect);
    assert!(text_at(&shapes, "Heavy").y > c.y + 20.0);
    assert!(text_at(&shapes, "Light").y < c.y - 20.0);
    assert!(text_at(&shapes, "12H").y < c.y);
    assert!(texts(&shapes).iter().any(|t| t.0 == "Seen from the back"));
}

#[test]
fn with_no_heavy_spot_named_the_balance_is_bare() {
    let (shapes, _, _) = drawn(&input(Some(screwed(6))), None, 400.0, &[]);
    let words: Vec<String> = texts(&shapes).into_iter().map(|t| t.0).collect();
    assert!(
        words.contains(&"No heavy spot named".to_string()),
        "{words:?}"
    );
    assert!(!words.iter().any(|w| w == "Heavy" || w == "Light"));
    assert!(lit(&shapes).is_empty(), "none picked out");
}

/// Each screw is drawn and numbered 1 to N clockwise seen from the back
/// from the one nearest 12H, and those nearest the heavy spot are picked
/// out, as core's `heavy_screws` names them.
#[test]
fn the_screws_are_numbered_and_those_by_the_heavy_spot_picked_out() {
    let mut b = screwed(4);
    b.move_screw(0, 350.0);
    let (shapes, _, rect) = drawn(&input(Some(b.clone())), Some(135.0), 400.0, &[]);
    let c = centre(rect);
    let drawn_screws = screws(&shapes);
    assert_eq!(drawn_screws.len(), 4);
    // Screw 1, nearest 12H, at the top; 2 at 3H seen from the back.
    assert!(text_at(&shapes, "1").y < c.y - 20.0);
    assert!(text_at(&shapes, "2").x > c.x + 20.0);
    let lit = lit(&shapes);
    let mut want = b.heavy_screws(135.0);
    want.sort();
    assert_eq!(lit, want);
    assert!(!lit.is_empty());
}

/// A screw dragged round the rim is asked to be kept where it was let go.
#[test]
fn a_dragged_screw_is_kept_where_it_is_let_go() {
    let b = input(Some(screwed(4)));
    let (shapes, _, rect) = drawn(&b, None, 400.0, &[]);
    let start = screws(&shapes)[0].0;
    let c = centre(rect);
    let r = (start - c).length();
    let end = c + Vec2::new(r, 0.0);
    let press = |p: egui::Pos2, down: bool| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: down,
        modifiers: Default::default(),
    };
    let mid = c + Vec2::new(r * 0.7, -r * 0.7);
    let events = vec![
        vec![egui::Event::PointerMoved(start)],
        vec![press(start, true)],
        vec![egui::Event::PointerMoved(start + Vec2::new(8.0, 0.0))],
        vec![egui::Event::PointerMoved(mid)],
        vec![egui::Event::PointerMoved(end)],
        vec![press(end, false)],
        vec![],
    ];
    let (_, action, _) = drawn(&b, None, 400.0, &events);
    match action {
        Some(BalanceAction::Screw(0, deg)) => assert!((deg - 90.0).abs() < 1.0, "{deg}"),
        other => panic!("{other:?}"),
    }
}

/// A share on screws: the screws core's split names are picked out, each
/// with an arrow the trial's way and its level's name from core; on a
/// plain rim, the level is core's step's, read from the range's low end,
/// never the point.
#[test]
fn a_share_is_drawn_on_the_screws_its_split_names() {
    let b = screwed(8);
    let split = ScrewSplit {
        first_deg: b.screws_named()[2],
        first: 0.8,
        second_deg: b.screws_named()[3],
        second: 0.2,
        first_level: Some(Level::Medium),
        second_level: Some(Level::VerySmall),
    };
    let share = share_at(Some(split), None);
    let trial = KeptTrial::new(b.screws_back_deg[2], Act::TurnedIn, &b).unwrap();
    let mut inp = input(Some(screwed(4)));
    inp.correction = Some(correction(Outcome::Share(share), &trial));
    inp.trial = Some(trial);
    let (shapes, _, _) = drawn(&inp, Some(90.0), 420.0, &[]);
    let words: Vec<String> = texts(&shapes).into_iter().map(|t| t.0).collect();
    assert!(
        words.contains(&"Medium".into()) && words.contains(&"Very Small".into()),
        "{words:?}"
    );
    let lit = lit(&shapes);
    // Drawn on the trial's eight screws, not the watch's four now.
    assert_eq!(screws(&shapes).len(), 8);
    assert_eq!(lit, vec![2, 3]);
}

#[test]
fn a_rim_shares_level_is_its_steps_not_its_points() {
    let mut s = share_at(None, Some(Level::Medium));
    // The point alone would read Large.
    (s.point, s.low, s.step) = (1.3, 0.62, 0.6);
    assert_eq!(Level::of(s.point), Level::Large);
    let rim = Balance::new(Kind::PlainRim);
    let trial = KeptTrial::new(0.0, Act::Removed, &rim).unwrap();
    let mut inp = input(Some(rim));
    inp.correction = Some(correction(Outcome::Share(s), &trial));
    inp.trial = Some(trial);
    let (shapes, _, _) = drawn(&inp, Some(0.0), 420.0, &[]);
    let words: Vec<String> = texts(&shapes).into_iter().map(|t| t.0).collect();
    assert!(words.contains(&"Medium".into()), "{words:?}");
    assert!(!words.contains(&"Large".into()));
}

fn share_at(screws: Option<ScrewSplit>, level: Option<Level>) -> Share {
    Share {
        point: 0.9,
        low: 0.6,
        high: 1.2,
        offset_deg: 10.0,
        place_deg: 100.0,
        within_deg: 20.0,
        back_view_deg: back_view_deg(100.0),
        went_past: false,
        step: 0.6,
        screws,
        level,
        moved_off_deg: None,
    }
}

fn correction(outcome: Outcome, trial: &KeptTrial) -> Correction {
    let side = timegrapher_core::poise_compare::Side {
        wind_h: None,
        positions: 8,
        amplitude_deg: Some(270.0),
    };
    Correction {
        before: side,
        after: side,
        later: None,
        trial: trial.trial(),
        outcome,
        lift_scale: Some(1.0),
        trial_chi2: Some(40.0),
        seen_chi2: 6.18,
        caveats: Vec::new(),
        text: "core's whole answer".into(),
        short_text: "Still needed: Medium".into(),
    }
}

/// With no watch, the balance is a plain rim with nothing to set; with
/// one, its kind, its screw count and Record Trial… sit under it.
#[test]
fn the_controls_show_only_with_a_watch() {
    let (shapes, _, _) = drawn(&input(None), Some(0.0), 400.0, &[]);
    let words: Vec<String> = texts(&shapes).into_iter().map(|t| t.0).collect();
    assert!(!words
        .iter()
        .any(|w| w.contains("Record Trial") || w == "Plain Rim"));
    assert!(screws(&shapes).is_empty());
    let (shapes, _, _) = drawn(&input(Some(screwed(6))), Some(0.0), 400.0, &[]);
    let words: Vec<String> = texts(&shapes).into_iter().map(|t| t.0).collect();
    for w in ["Screws", "Screw Count", "6", "Record Trial…"] {
        assert!(words.contains(&w.to_string()), "{w} in {words:?}");
    }
}

/// Synthetic upright positions, eight 45° apart, of a heavy spot `u`
/// (s/d at a small swing) hanging lowest with `deg` at the top.
fn state(u: f64, deg: f64) -> State {
    let points = (0..8)
        .map(|i| {
            let a = 45.0 * i as f64;
            let f = amplitude_factor(270.0);
            Point {
                angle_deg: a,
                rate_s_per_day: 5.0 + f * u * (a - deg).to_radians().cos(),
                rate_se: Some(0.3),
                amplitude_deg: Some(270.0),
                amplitude_se: Some(1.0),
            }
        })
        .collect();
    State {
        wind_h: None,
        points,
    }
}

/// A trial kept with a test's take is read back as the trial core's
/// answer is worked out from, and the dialog's place names its screw.
#[test]
fn a_recorded_trial_is_kept_with_its_take() {
    let dir = std::env::temp_dir().join(format!("otg-app-trial-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = TimegrapherApp::with_devices(Vec::new(), None);
    let b = screwed(4);
    let d = TrialDialog {
        take: dir.clone(),
        balance: b.clone(),
        heavy_deg: 0.0,
        back_deg: b.screws_back_deg[2],
        act: Act::TurnedOut,
    };
    assert_eq!(trial_place(&d), "Screw 3");
    let rev = app.bench.test.poise_trial.rev;
    app.record_trial(&d);
    assert_eq!(app.bench.test.poise_trial.rev, rev + 1, "looked for again");
    let kept = KeptTrial::read(&dir).unwrap().unwrap();
    assert_eq!(kept.act, Act::TurnedOut);
    let t: Trial = kept.trial();
    assert_eq!(t.place_deg, 0.0, "6H seen from the back is 12H at the top");
    // Core's answer on it: a trial that moved the heavy spot clearly.
    let c = poise_correction::correct(&state(20.0, 0.0), &state(12.0, 0.0), None, &t, None, None);
    assert!(!c.text.is_empty());
    let named = TrialDialog {
        back_deg: 45.0,
        ..d
    };
    assert_eq!(trial_place(&named), "4H30 at the top");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The view for review, as an SVG in `SHOT_DIR` where set.
#[test]
fn shots() {
    let Ok(dir) = std::env::var("SHOT_DIR") else {
        return;
    };
    let mut b = screwed(12);
    b.move_screw(4, 130.0);
    let cases = [
        (
            "plain",
            input(Some(Balance::new(Kind::PlainRim))),
            Some(300.0),
        ),
        ("bare", input(Some(screwed(8))), None),
        ("screws", input(Some(b)), Some(45.0)),
    ];
    for (name, inp, heavy) in cases {
        for size in [300.0, 420.0] {
            let (shapes, _, _) = drawn(&inp, heavy, size, &[]);
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(size + 40.0));
            let svg = crate::export::svg(&shapes, rect, theme::palette(false).card);
            std::fs::write(format!("{dir}/balance-{name}-{size}.svg"), svg).unwrap();
        }
    }
}
