//! A guessed rate is not a heard rate (Norm on #2548): on Auto, a beat
//! rate is heard only where listening locks on to it: live by its lock,
//! and a file's reading where the same lock test passes on one of live's
//! windows at the log's rate (Norm 44). Sound listening never locks on
//! to gives no rate, live, stopped and opened.

use super::*;
use crate::synth::{generate, SynthConfig};

const FS: u32 = 48_000;

/// 1 s of exact zeros, then `hiss_s` of uniform hiss of ±0.001, seeded.
pub(crate) fn hiss(hiss_s: f64) -> Vec<f32> {
    let mut seed: u64 = 0x2548;
    let mut x = vec![0.0_f32; FS as usize];
    x.extend((0..(hiss_s * FS as f64) as usize).map(|_| {
        // xorshift64*
        seed ^= seed >> 12;
        seed ^= seed << 25;
        seed ^= seed >> 27;
        let u = (seed.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64;
        (0.001 * (2.0 * u - 1.0)) as f32
    }));
    x
}

/// Live, `samples` pushed in 0.1 s blocks, and the readings each second
/// from 1 s at every Average Over, from `live`'s start and stopped.
fn listen(
    samples: &[f32],
    sample_rate: u32,
    each: &mut impl FnMut(&LiveAnalyzer, f64),
) -> LiveAnalyzer {
    let mut live = LiveAnalyzer::new(sample_rate, LiveConfig::default());
    let block = sample_rate as usize / 10;
    let mut next = 1.0;
    for b in samples.chunks(block) {
        live.push(b);
        if live.duration_s() + 1e-9 >= next {
            each(&live, next);
            next += 1.0;
        }
    }
    live.settle();
    live
}

/// Every reading of `live` each second from 1 s, at every Average Over.
fn readings(live: &LiveAnalyzer) -> Vec<(f64, f64, LiveReading)> {
    let mut out = Vec::new();
    let mut t = 1.0;
    while t <= live.duration_s() + 1e-9 {
        for average_s in AVERAGES {
            out.push((t, average_s, live.reading_at(t, average_s)));
        }
        t += 1.0;
    }
    out
}

/// No rate on any surface of `samples`' sound: live as it comes in,
/// stopped, and opened from its file's beat log.
pub(crate) fn assert_no_rate(samples: &[f32], sample_rate: u32, what: &str) {
    let live = listen(samples, sample_rate, &mut |live, t| {
        assert_eq!(live.bph(), None, "{what}: live at {t} s");
        for average_s in AVERAGES {
            let r = live.reading_at(t, average_s);
            assert_eq!(r.bph, None, "{what}: live, {average_s} s at {t} s");
        }
    });
    let log = crate::stream::analyze_samples(
        samples,
        sample_rate,
        &crate::stream::StreamConfig::default(),
    );
    assert!(log.rate_guessed, "{what}: the log's rate is a guess");
    let opened = LiveAnalyzer::from_log(log, LiveConfig::default());
    for (how, a) in [("stopped", &live), ("opened", &opened)] {
        assert_eq!(a.bph(), None, "{what}: {how}");
        for (t, average_s, r) in readings(a) {
            assert_eq!(r.bph, None, "{what}: {how}, {average_s} s at {t} s");
        }
    }
}

#[test]
fn hiss_reads_no_beat_rate_live_stopped_or_opened() {
    for hiss_s in [5.0, 9.0, 15.0] {
        assert_no_rate(&hiss(hiss_s), FS, &format!("{hiss_s} s of hiss"));
    }
}

/// Hiss read over 10 s keeps its verdict: no watch, opened as live.
#[test]
fn hiss_over_ten_seconds_is_still_no_watch_opened() {
    let log =
        crate::stream::analyze_samples(&hiss(15.0), FS, &crate::stream::StreamConfig::default());
    let opened = LiveAnalyzer::from_log(log, LiveConfig::default());
    let r = opened.reading_at(opened.duration_s(), 10.0);
    assert!(!r.watch_heard, "{r:?}");
    assert!(measure::no_watch_reason_in(&r.caveats).is_some(), "{r:?}");
}

/// A watch is heard live from its lock, before 10 s, and opened: its
/// rate stays.
#[test]
fn a_watch_keeps_its_rate_heard_live_and_opened() {
    for duration_s in [5.0, 15.0] {
        let audio = generate(
            &SynthConfig {
                duration_s,
                ..Default::default()
            },
            |_| 280.0,
            |_| 0.0,
        );
        let mut locked_at = None;
        let live = listen(&audio.samples, audio.sample_rate, &mut |live, t| {
            match (live.bph(), locked_at) {
                (Some(_), None) => locked_at = Some(t),
                (None, Some(at)) => panic!("{duration_s} s: lost at {t} s, locked at {at} s"),
                _ => {}
            }
            if let Some(bph) = live.bph() {
                assert_eq!(bph, 28_800, "{duration_s} s: live at {t} s");
            }
        });
        assert!(
            locked_at.is_some_and(|t| t < 5.0),
            "{duration_s} s: {locked_at:?}"
        );
        let log = crate::stream::analyze_samples(
            &audio.samples,
            audio.sample_rate,
            &crate::stream::StreamConfig::default(),
        );
        assert!(!log.rate_guessed, "{duration_s} s");
        let opened = LiveAnalyzer::from_log(log, LiveConfig::default());
        for (how, a) in [("stopped", &live), ("opened", &opened)] {
            assert_eq!(a.bph(), Some(28_800), "{duration_s} s, {how}");
            let r = a.reading_at(a.duration_s(), 2.0);
            assert_eq!(r.bph, Some(28_800), "{duration_s} s, {how}");
        }
    }
}

/// Live's lock is the same since its test became the one core function
/// a file's reading calls too ([`locks_on`], Norm on #2548): fed in 0.1 s
/// blocks, the synth watch locks at 28,800 bph from the block ending at
/// 3.1 s and holds it, as before; hiss never locks. Measured on main
/// before the move: the same first block, 30, and the same rate after.
#[test]
fn live_locks_where_it_did_before_the_test_was_shared() {
    for duration_s in [5.0, 15.0] {
        let audio = generate(
            &SynthConfig {
                duration_s,
                ..Default::default()
            },
            |_| 280.0,
            |_| 0.0,
        );
        for (what, x, fs, lock) in [
            ("watch", audio.samples, audio.sample_rate, Some(30)),
            ("hiss", hiss(duration_s), FS, None),
        ] {
            let mut live = LiveAnalyzer::new(fs, LiveConfig::default());
            let rates: Vec<Option<u32>> = x
                .chunks(fs as usize / 10)
                .map(|b| {
                    live.push(b);
                    live.bph()
                })
                .collect();
            let first = rates.iter().position(Option::is_some);
            assert_eq!(first, lock, "{what}, {duration_s} s");
            if let Some(k) = first {
                assert!(
                    rates[k..].iter().all(|r| *r == Some(28_800)),
                    "{what}: {rates:?}"
                );
            }
        }
    }
}

/// The synth watch, 28,800 bph at 280°, `duration_s` long at `snr_db`.
fn watch_at(duration_s: f64, snr_db: f64) -> crate::audio::Audio {
    generate(
        &SynthConfig {
            duration_s,
            snr_db,
            ..Default::default()
        },
        |_| 280.0,
        |_| 0.0,
    )
}

/// `audio`'s file read on Auto, opened, and its analysis's rate.
fn opened_and_analyzed(audio: &crate::audio::Audio) -> (LiveAnalyzer, Option<u32>) {
    let log = crate::stream::analyze_samples(
        &audio.samples,
        audio.sample_rate,
        &crate::stream::StreamConfig::default(),
    );
    let opened = LiveAnalyzer::from_log(log, LiveConfig::default());
    let s = crate::analysis::analyze(audio, &crate::analysis::AnalysisConfig::default()).summary;
    (opened, s.rate())
}

/// A watch the verdict hears is heard at its rate, though live may not
/// lock on it in noise (#2584): opened, each 10 s reading that hears a
/// watch, and `analyze` give 28,800 bph at 20, 15 and 10 dB (Norm on
/// #2548, item 12).
#[test]
fn a_noisy_watch_the_verdict_hears_keeps_its_rate_opened() {
    for snr_db in [20.0, 15.0, 10.0] {
        let audio = watch_at(60.0, snr_db);
        let (opened, rate) = opened_and_analyzed(&audio);
        assert_eq!(opened.bph(), Some(28_800), "{snr_db} dB opened");
        assert_eq!(rate, Some(28_800), "{snr_db} dB analyzed");
        let mut heard = 0;
        for k in 1..=6 {
            let t = 10.0 * k as f64;
            let r = opened.reading_at(t, 10.0);
            if r.watch_heard && r.listening.is_none() {
                heard += 1;
                assert_eq!(r.bph, Some(28_800), "{snr_db} dB at {t} s: {r:?}");
            }
        }
        assert!(heard > 0, "{snr_db} dB: no 10 s reading hears the watch");
    }
}

/// A watch that comes clear after a minute in noise is heard: the file
/// read keeps listening for a lock after its template is kept (Norm on
/// #2548, item 13). 9 dB to 60 s, then 30 dB to 120 s: the same beats
/// and the same draws of noise, scaled. At 15 dB the read keeps a
/// template in the noise, before any window locks, so the lock in the
/// clear minute is heard only by listening on (Trevor on #2581).
#[test]
fn a_watch_heard_clear_after_noise_keeps_its_rate() {
    for snr_db in [9.0, 15.0] {
        let noisy = watch_at(120.0, snr_db);
        let clear = watch_at(120.0, 30.0);
        let half = 60 * noisy.sample_rate as usize;
        let mut samples = noisy.samples[..half].to_vec();
        samples.extend_from_slice(&clear.samples[half..]);
        let audio = crate::audio::Audio {
            samples,
            sample_rate: noisy.sample_rate,
        };
        let log = crate::stream::analyze_samples(
            &audio.samples,
            audio.sample_rate,
            &crate::stream::StreamConfig::default(),
        );
        assert!(!log.rate_guessed, "{snr_db} dB");
        let (opened, rate) = opened_and_analyzed(&audio);
        assert_eq!(opened.bph(), Some(28_800), "{snr_db} dB opened");
        assert_eq!(rate, Some(28_800), "{snr_db} dB analyzed");
    }
}
