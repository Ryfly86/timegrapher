//! Automatic rate inference with alternating beat intervals (#477).

use timegrapher_core::beats::STANDARD_BPH;
use timegrapher_core::cores::on_every_core;
use timegrapher_core::synth::{generate, SynthConfig};
use timegrapher_core::{analyze, AnalysisConfig};

fn sweep(rates: impl Iterator<Item = u32>) {
    // Every (rate, seed, beat error) read is its own; they run side by
    // side and come back in this order.
    let cases: Vec<(u32, u64, u32)> = rates
        .flat_map(|bph| {
            [1, 477, 991]
                .into_iter()
                .flat_map(move |seed| (0..=9).map(move |error| (bph, seed, error)))
        })
        .collect();
    let wrong: Vec<String> = on_every_core(&cases, |&(bph, seed, error)| {
        let audio = generate(
            &SynthConfig {
                duration_s: 30.0,
                bph,
                beat_error_ms: error as f64,
                rate_s_per_day: 5.0,
                seed,
                ..Default::default()
            },
            |_| 270.0,
            |_| 0.0,
        );
        let summary = analyze(&audio, &AnalysisConfig::default()).summary;
        (summary.bph != bph)
            .then(|| format!("seed {seed}, {bph} bph, {error} ms: heard {}", summary.bph))
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn slower_standard_rates_keep_their_rate_with_large_beat_error() {
    sweep(
        STANDARD_BPH
            .into_iter()
            .filter(|&b| (18_000..28_800).contains(&b)),
    );
}

#[test]
fn faster_standard_rates_keep_their_rate_with_large_beat_error() {
    sweep(STANDARD_BPH.into_iter().filter(|&b| b >= 28_800));
}

#[test]
fn vintage_standard_rates_keep_their_rate_with_large_beat_error() {
    sweep([12_000, 14_400, 17_280].into_iter());
}
