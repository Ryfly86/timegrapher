//! A reading whose every amplitude side reads outside 100° to 380° at the
//! lift angle in use says why it gives no amplitude (#2578): the
//! `amplitude_out_of_range` caveat, in every reader, worded once in core.
//!
//! The watch is synthetic: 21,600 bph at 300° with a 36° lift, so its
//! unlock-to-drop time is about 6.4 ms, as short as a co-axial's. Read at
//! the default 52° that is about 433°, over the 380° gate on both sides in
//! every window, as a co-axial take with no lift known reads.

use timegrapher_core::amplitude::{AmplitudeWindow, MAX_AMPLITUDE_DEG};
use timegrapher_core::analysis::analyze;
use timegrapher_core::escapement::Escapement;
use timegrapher_core::live::{LiveAnalyzer, LiveConfig};
use timegrapher_core::measure::{self, Caveat};
use timegrapher_core::session;
use timegrapher_core::stream::{analyze_samples, BeatLog, StreamConfig};
use timegrapher_core::synth::{generate, SynthConfig};

const LIFT_DEG: f64 = 36.0;
const AMPLITUDE_DEG: f64 = 300.0;

fn audio() -> (u32, timegrapher_core::audio::Audio) {
    let cfg = SynthConfig {
        duration_s: 40.0,
        bph: 21_600,
        lift_deg: LIFT_DEG,
        ..Default::default()
    };
    (cfg.sample_rate, generate(&cfg, |_| AMPLITUDE_DEG, |_| 0.0))
}

fn stream_cfg(lift_deg: f64, escapement: Escapement) -> StreamConfig {
    let mut cfg = StreamConfig::default();
    cfg.analysis.bph = Some(21_600);
    cfg.analysis.amplitude.lift_deg = lift_deg;
    cfg.analysis.amplitude.escapement = escapement;
    cfg
}

fn log_at(lift_deg: f64, escapement: Escapement) -> BeatLog {
    let (fs, audio) = audio();
    analyze_samples(&audio.samples, fs, &stream_cfg(lift_deg, escapement))
}

fn out_of_range(caveats: &[Caveat]) -> Vec<Caveat> {
    caveats
        .iter()
        .filter(|c| matches!(c, Caveat::AmplitudeOutOfRange { .. }))
        .copied()
        .collect()
}

/// Read at 52°, the saved take's reading, `analyze`, and live each give no
/// amplitude and say why; read at the watch's own 36°, each gives one and
/// says nothing of a range. A lever and a co-axial read alike.
#[test]
fn every_reader_says_why_an_out_of_range_amplitude_is_missing() {
    for escapement in [Escapement::SwissLever, Escapement::CoAxial] {
        for (lift, missing) in [(52.0, true), (LIFT_DEG, false)] {
            let at = format!("{escapement:?} at {lift}°");
            let log = log_at(lift, escapement);
            let m = session::measure(&log, None, 0.0, log.duration_s);
            assert!(m.watch_heard, "{at}");
            assert_eq!(m.amplitude_deg.is_none(), missing, "session {at}");
            let said = out_of_range(&m.caveats);
            assert_eq!(said.len(), usize::from(missing), "session {at}: {said:?}");
            if let [Caveat::AmplitudeOutOfRange { sides, windows }] = said[..] {
                // Both sides in every window, so twice as many sides.
                assert!(windows > 10, "{windows}");
                assert_eq!(sides, 2 * windows, "session {at}");
            }

            let (_, audio) = audio();
            let s = analyze(&audio, &stream_cfg(lift, escapement).analysis).summary;
            assert_eq!(s.amplitude_deg.is_none(), missing, "analyze {at}");
            assert_eq!(
                out_of_range(&s.caveats).len(),
                usize::from(missing),
                "analyze {at}"
            );

            let cfg = LiveConfig {
                analysis: stream_cfg(lift, escapement).analysis,
                ..Default::default()
            };
            let r = LiveAnalyzer::from_log(log, cfg).reading(20.0);
            assert_eq!(r.amplitude_deg.is_none(), missing, "live {at}");
            assert_eq!(
                out_of_range(&r.caveats).len(),
                usize::from(missing),
                "live {at}"
            );
        }
    }
}

/// The JSON code agents read, and its words: the range and the lift
/// angle used, named in core once for the app, the CLI and MCP.
#[test]
fn the_caveat_names_the_range_and_the_lift() {
    let c = Caveat::AmplitudeOutOfRange {
        sides: 2,
        windows: 1,
    };
    assert_eq!(
        serde_json::to_value(c).unwrap(),
        serde_json::json!({"code": "amplitude_out_of_range", "sides": 2, "windows": 1})
    );
    assert_eq!(
        c.short(52.0, 0).as_deref(),
        Some("amplitude outside 100° to 380° at a 52° lift")
    );
    assert_eq!(
        c.long(Some(52.0)).as_deref(),
        Some(
            "No amplitude: at a lift angle of 52°, 2 sides in 1 window read outside 100° to \
             380°, the range an amplitude is read in, and no window read both sides inside \
             it. Every amplitude is worked out from the lift angle."
        )
    );
    assert!(c
        .long(None)
        .unwrap()
        .starts_with("No amplitude: at the lift angle used, 2 sides"));
    assert_eq!(c.reading_scope(), Some(measure::Scope::Amplitude));
    assert_eq!(MAX_AMPLITUDE_DEG, 380.0, "the words name the gate");
}

/// The rule: only where no window gives an amplitude, and only with a
/// side read out of range. One window reading both sides keeps the
/// amplitude, so nothing is said; a window with one side out and one in
/// counts its one side (#2578: one take showed a Tick and a Tock, each
/// from other windows, and no headline).
#[test]
fn the_rule_counts_out_of_range_sides_only_where_no_window_reads_both() {
    let window = |even: Option<f64>, odd: Option<f64>| {
        let mut w = AmplitudeWindow {
            start_s: 0.0,
            end_s: 2.0,
            even_deg: even,
            odd_deg: odd,
            beat_error_ms: Some(0.3),
            beat_error_unlock_ms: None,
            even_unlock_ms: None,
            odd_unlock_ms: None,
            even_drop_ms: None,
            odd_drop_ms: None,
            extra: None,
            sound_1: [f32::NAN; 2],
        };
        let culled = |a: Option<f64>| a.is_none().then_some([-5.0, 0.0]);
        w.set_culled([culled(even), culled(odd)]);
        w
    };
    let tick_only = window(Some(344.0), None);
    let tock_only = window(None, Some(369.0));
    let neither = window(None, None);
    assert_eq!(
        measure::out_of_range(&[&tick_only, &tock_only, &neither]),
        Some(Caveat::AmplitudeOutOfRange {
            sides: 4,
            windows: 3
        })
    );
    let both = window(Some(300.0), Some(310.0));
    assert_eq!(measure::out_of_range(&[&both, &neither]), None);
    assert_eq!(measure::out_of_range(&[]), None);
}
