use super::*;
use crate::scenarios::{beat_log, Scenario};
use crate::take_context::Stretches;

/// A steady watch's beats and 2 s windows over `secs`.
fn watch(secs: f64) -> BeatLog {
    let s = Scenario {
        name: "steady",
        summary: "",
        expect: "",
        finds: &[],
        duration_s: secs,
        rate: Box::new(|_| 5.0),
        amplitude: Box::new(|_| 270.0),
        beat_error: Box::new(|_| 0.4),
    };
    beat_log(&s, 7)
}

/// Each beat's number and time, to compare two logs by.
fn beats(log: &BeatLog) -> Vec<(i64, u64)> {
    log.beats
        .iter()
        .map(|b| (b.index, b.time.to_bits()))
        .collect()
}

/// Each 2 s window's ends, to compare two logs by.
fn windows(log: &BeatLog) -> Vec<(u64, u64)> {
    log.amplitude_windows
        .iter()
        .map(|w| (w.start_s.to_bits(), w.end_s.to_bits()))
        .collect()
}

/// `log`'s readings over time at `average_s`, read as an opened take's are.
fn trend(log: &BeatLog, average_s: f64) -> Vec<TrendReading> {
    let cfg = LiveConfig {
        max_beats: usize::MAX,
        ..Default::default()
    };
    reading_engine(log.clone(), cfg, Cuts::default(), None).trend(average_s)
}

/// `log`'s readings with every one said to hear the watch: the first
/// seconds' readings wait for 10 s heard and say none (#2014).
fn heard_throughout(log: &BeatLog) -> Vec<TrendReading> {
    let mut t = trend(log, AVERAGE_S);
    for p in &mut t {
        p.heard = true;
    }
    t
}

/// Every reading over `from..to` said to hear no watch.
fn unheard_over(trend: &mut [TrendReading], (from, to): (f64, f64)) {
    for p in trend.iter_mut().filter(|p| p.t > from && p.t <= to) {
        p.heard = false;
    }
}

const AVERAGE_S: f64 = 10.0;
const GAP: (f64, f64) = (300.0, 400.0);

/// A watch, then 100 s whose readings hear none, then the watch again,
/// read whole: no beat or 2 s window of the unheard stretch is read, a
/// break sits at each end of it, and no reading spans it (Norm's A3 on
/// #2480).
#[test]
fn a_stretch_no_reading_hears_a_watch_in_is_left_out_and_cut_at_both_ends() {
    let log = watch(700.0);
    let mut t = trend(&log, AVERAGE_S);
    assert!(
        t.iter().filter(|p| p.t > 20.0).all(|p| p.heard),
        "the watch is heard after its first seconds"
    );
    for p in &mut t {
        p.heard = true;
    }
    unheard_over(&mut t, GAP);
    let heard = Heard {
        trend: &t,
        average_s: AVERAGE_S,
        end_s: log.duration_s,
    };
    let unheard = heard.unheard();
    assert_eq!(unheard.len(), 1, "{unheard:?}");
    let (u, v) = unheard[0];
    assert!(
        (GAP.0 - 5.0..=GAP.0).contains(&u) && (GAP.1 - AVERAGE_S..GAP.1).contains(&v),
        "{u}..{v}"
    );
    let read = heard_read::<()>(log, Vec::new(), Vec::new(), None, Some(heard), None);
    assert_eq!(read.unheard, unheard);
    assert!(
        read.log.beats.iter().all(|b| b.time < u || b.time > v),
        "a beat of {u}..{v} is read"
    );
    assert!(
        read.log
            .amplitude_windows
            .iter()
            .all(|w| w.end_s <= u + 1e-9 || w.start_s >= v - 1e-9),
        "a 2 s window reaches into {u}..{v}"
    );
    let at = |x: f64| read.breaks.iter().any(|b| (b.audio_s - x).abs() < 1e-9);
    assert!(at(u) && at(v), "no break at both ends: {:?}", read.breaks);
    let (grids, _) = crate::steadiness::reading_grids(&read.log, None, &read.breaks, AVERAGE_S);
    let mut kept = 0;
    for g in &grids {
        for (i, y) in g.y.iter().enumerate().filter(|(_, y)| y.is_finite()) {
            let from = g.t0 + i as f64 * g.step;
            assert!(
                from + g.step <= u + 1e-6 || from >= v - 1e-6,
                "a reading over {from}..{} reaches into {u}..{v} ({y})",
                from + g.step
            );
            kept += 1;
        }
    }
    assert!(kept >= 3 * 50, "{kept} readings");
}

/// The same take with every reading heard reads exactly as with no cut:
/// whole, and in positions joined on the runs (A3 on #2480).
#[test]
fn a_take_heard_throughout_reads_as_with_no_cut() {
    let log = watch(700.0);
    let t = heard_throughout(&log);
    let heard = Heard {
        trend: &t,
        average_s: AVERAGE_S,
        end_s: log.duration_s,
    };
    assert!(heard.unheard().is_empty());
    let whole = heard_read::<()>(log.clone(), Vec::new(), Vec::new(), None, Some(heard), None);
    assert_eq!(beats(&whole.log), beats(&log));
    assert_eq!(windows(&whole.log), windows(&log));
    assert!(whole.breaks.is_empty() && whole.masked.is_empty());
    let runs = Stretches {
        read: vec![(0.0, 300.0), (400.0, 700.0)],
        holes: vec![(150.0, 160.0)],
        at: vec![(), ()],
    };
    let read = heard_read(
        log.clone(),
        Vec::new(),
        Vec::new(),
        Some(&runs),
        Some(heard),
        None,
    );
    let (mut cut, mut breaks, mut masked) = (log, Vec::new(), Vec::new());
    crate::session::leave_out(&mut cut, &mut breaks, &mut masked, &runs.holes);
    let (joined, joined_breaks) = crate::joined::join(&cut, &runs.read, &breaks, None);
    assert_eq!(read.runs.as_deref(), Some(&runs.read[..]));
    assert_eq!(beats(&read.log), beats(&joined));
    assert_eq!(windows(&read.log), windows(&joined));
    assert_eq!(read.breaks, joined_breaks);
    assert_eq!(read.masked, masked);
}

/// In positions, a run's unheard stretch is cut on the take's time before
/// the join: the heard parts alone are joined, and none of its beats is.
#[test]
fn a_runs_unheard_stretch_is_cut_before_the_join() {
    let log = watch(700.0);
    let mut t = heard_throughout(&log);
    unheard_over(&mut t, GAP);
    let heard = Heard {
        trend: &t,
        average_s: AVERAGE_S,
        end_s: log.duration_s,
    };
    let (u, v) = heard.unheard()[0];
    let runs = Stretches {
        read: vec![(0.0, 700.0)],
        holes: Vec::new(),
        at: vec![()],
    };
    let read = heard_read(
        log.clone(),
        Vec::new(),
        Vec::new(),
        Some(&runs),
        Some(heard),
        None,
    );
    // The run keeps its time over the stretch: only changes of position
    // are joined (Norm on #2480).
    assert_eq!(read.runs, Some(vec![(0.0, 700.0)]));
    assert!((read.log.duration_s - log.duration_s).abs() < 1e-6);
    let heard_beats = log
        .beats
        .iter()
        .filter(|b| b.time < u || b.time >= v)
        .count();
    assert_eq!(read.log.beats.len(), heard_beats);
}

/// With no reading at all, nothing is known to hold a watch, so nothing
/// is read (#2183).
#[test]
fn with_no_reading_nothing_is_read() {
    let log = watch(100.0);
    let heard = Heard {
        trend: &[],
        average_s: AVERAGE_S,
        end_s: log.duration_s,
    };
    let read = heard_read::<()>(log, Vec::new(), Vec::new(), None, Some(heard), None);
    assert!(read.log.beats.is_empty() && read.log.amplitude_windows.is_empty());
}

/// A break with a gap inside an unheard stretch of a run keeps the time
/// its gap held: the run is left as it is, the stretch cut out as a mask
/// is, and its joined length is the run's (Norm on #2480).
#[test]
fn a_gap_inside_an_unheard_stretch_keeps_its_time() {
    let log = watch(700.0);
    let mut t = heard_throughout(&log);
    unheard_over(&mut t, GAP);
    let heard = Heard {
        trend: &t,
        average_s: AVERAGE_S,
        end_s: log.duration_s,
    };
    let gap = Break {
        audio_s: 350.0,
        gap_s: 1283.0,
    };
    let runs = Stretches {
        read: vec![(0.0, 700.0)],
        holes: Vec::new(),
        at: vec![()],
    };
    let read = heard_read(
        log.clone(),
        vec![gap],
        Vec::new(),
        Some(&runs),
        Some(heard),
        None,
    );
    let (whole, _) = crate::joined::join(&log, &runs.read, &[gap], None);
    assert!(
        (read.log.duration_s - whole.duration_s).abs() < 1e-6,
        "{} against the run's {}",
        read.log.duration_s,
        whole.duration_s
    );
    assert!(
        read.breaks
            .iter()
            .any(|b| (b.audio_s - gap.audio_s).abs() < 1e-6 && b.gap_s == gap.gap_s),
        "the gap's time is lost: {:?}",
        read.breaks
    );
}

/// A run that ends, or begins, in a stretch no reading hears a watch in
/// is read from its first heard instant to its last: what is joined is
/// trimmed at both ends (Norm's amendment on #2480).
#[test]
fn a_run_is_trimmed_to_its_first_and_last_heard_instant() {
    let log = watch(700.0);
    let mut t = heard_throughout(&log);
    unheard_over(&mut t, (250.0, 350.0));
    unheard_over(&mut t, (400.0, 500.0));
    let heard = Heard {
        trend: &t,
        average_s: AVERAGE_S,
        end_s: log.duration_s,
    };
    let unheard = heard.unheard();
    assert_eq!(unheard.len(), 2, "{unheard:?}");
    let (ends, begins) = (unheard[0].0, unheard[1].1);
    assert!(ends < 300.0 && begins > 450.0, "{unheard:?}");
    let runs = Stretches {
        read: vec![(0.0, 300.0), (450.0, 700.0)],
        holes: Vec::new(),
        at: vec![(), ()],
    };
    let read = heard_read(log, Vec::new(), Vec::new(), Some(&runs), Some(heard), None);
    assert_eq!(read.runs, Some(vec![(0.0, ends), (begins, 700.0)]));
}

/// A hole in a run and a stretch no reading hears a watch in are both
/// left out: neither one's beats is read (#2480).
#[test]
fn a_runs_hole_and_an_unheard_stretch_are_both_left_out() {
    let log = watch(700.0);
    let mut t = heard_throughout(&log);
    unheard_over(&mut t, GAP);
    let heard = Heard {
        trend: &t,
        average_s: AVERAGE_S,
        end_s: log.duration_s,
    };
    let (u, v) = heard.unheard()[0];
    let hole = (150.0, 160.0);
    let runs = Stretches {
        read: vec![(0.0, 700.0)],
        holes: vec![hole],
        at: vec![()],
    };
    let read = heard_read(
        log.clone(),
        Vec::new(),
        Vec::new(),
        Some(&runs),
        Some(heard),
        None,
    );
    for (a, b) in [hole, (u, v)] {
        assert!(
            read.masked
                .iter()
                .any(|m| m.0 <= a + 1e-9 && m.1 >= b - 1e-9),
            "{a}..{b} is not left out: {:?}",
            read.masked
        );
    }
    let outside = |x: f64, (a, b): (f64, f64)| x < a || x >= b;
    let kept = log
        .beats
        .iter()
        .filter(|b| outside(b.time, hole) && outside(b.time, (u, v)))
        .count();
    assert_eq!(read.log.beats.len(), kept);
}
