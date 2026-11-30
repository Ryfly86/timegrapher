//! `timegrapher session` on a Dynamic Poise take kept in a Watches folder
//! after a kept trial gives core's trial correction (#2672): the trial and
//! the tests it rests on are found by core's `poise_balance::trial_tests`,
//! and the answer is core's `poise_correction::correct`, in the JSON, the
//! plain output and report.html.
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use timegrapher_core::library::{Library, Watch, POISE_TEST_FILE, TAKES};
use timegrapher_core::poise_balance::{Act, Balance, KeptTrial, Kind, TRIAL_FILE};
use timegrapher_core::synth::{generate, SynthConfig};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tg-poise-trial-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Seconds of each stop in a take's one recording: the eight stops end
/// to end hold the 30 rate values a rate's ± takes its scatter from
/// (#1470), as a test the app records does.
const STOP_S: f64 = 50.0;

/// A Dynamic Poise take in `dir`: the eight stops end to end in one
/// recording at 280°, the rate wave `size` s/d, fastest at 9H, each rate
/// wobbling a little so it has a scatter, marked as the app marks the
/// test.
fn poise_take(dir: &Path, size: f64, seed: u64) {
    poise_take_at(dir, size, seed, |_| "");
}

/// [`poise_take`], each stop's session-file entry given `wind(i)`'s
/// extra lines.
fn poise_take_at(dir: &Path, size: f64, seed: u64, wind: impl Fn(usize) -> &'static str) {
    std::fs::create_dir_all(dir).unwrap();
    let stops = ["9H", "7H30", "6H", "4H30", "3H", "1H30", "12H", "10H30"];
    let rate_at = move |i: usize| size * f64::to_radians(-45.0 * i as f64).cos();
    let audio = generate(
        &SynthConfig {
            duration_s: STOP_S * stops.len() as f64,
            beat_error_ms: 0.4,
            seed,
            ..Default::default()
        },
        |_| 280.0,
        move |t| {
            let i = ((t / STOP_S) as usize).min(7);
            rate_at(i) + 0.8 * (std::f64::consts::TAU * t / 37.0).sin()
        },
    );
    timegrapher_core::audio::write_wav(&dir.join("take.wav"), &audio).unwrap();
    let mut toml = String::from("bph = 28800\nlift = 52\n\n");
    for (i, pos) in stops.iter().enumerate() {
        let start = STOP_S * i as f64;
        toml += &format!(
            "[[recording]]\nfile = \"take.wav\"\nposition = \"{pos}\"\nstart_s = {start}\nend_s = {}\nsettle_s = 5\n{}\n",
            start + STOP_S,
            wind(i)
        );
    }
    std::fs::write(dir.join("session.toml"), toml).unwrap();
    let mark = timegrapher_core::poise_test::Mark::new(None, None, Path::new("")).text();
    std::fs::write(dir.join(POISE_TEST_FILE), mark).unwrap();
}

fn session(dir: &Path, config: &Path, json: bool) -> std::process::Output {
    let mut args = vec!["session", dir.to_str().unwrap()];
    if json {
        args.push("--json");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_timegrapher"))
        .args(args)
        .env("TIMEGRAPHER_CONFIG_DIR", config)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// A watch with a Dynamic Poise take, a trial removed at its heavy spot
/// kept with it, and a re-test a day later at 40% of the wave: the
/// folders of the watch's two takes, before then after.
fn watch_with_trial(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = scratch(name);
    let mut lib = Library::create(&root.join("Watches")).unwrap();
    let w = lib.add(&Watch::new("W")).unwrap();
    let before = w.join(TAKES).join("2026-11-20 10.00");
    let after = w.join(TAKES).join("2026-11-21 10.00");
    poise_take(&before, 10.0, 71);
    poise_take(&after, 4.0, 91);
    lib.scan();
    let trial = KeptTrial::new(90.0, Act::Removed, &Balance::new(Kind::PlainRim)).unwrap();
    lib.keep_trial(&before, &trial).unwrap();
    drop(lib);
    (root, before, after)
}

/// The re-test after the trial gives core's share of the trial still
/// needed, named by the take it rests on, in the JSON, the plain output
/// and report.html; the test the trial was made on gives none.
#[test]
fn a_retest_after_a_kept_trial_gives_cores_correction() {
    let (root, before, after) = watch_with_trial("found");
    let config = root.join("config");
    let doc: Value = serde_json::from_slice(&session(&after, &config, true).stdout).unwrap();
    let t = &doc["poise_trial"];
    assert_eq!(t["before"], "2026-11-20 10.00", "{t}");
    assert!(t["after"].is_null() && t.get("later").is_none(), "{t}");
    let c = &t["correction"];
    assert_eq!(c["outcome"]["outcome"], "share", "{c}");
    // u₁ = 0.4·u₀, so H = −0.6·u₀ and c = −u₁/H: two thirds of the trial.
    let point = c["outcome"]["point"].as_f64().unwrap();
    assert!((0.45..0.9).contains(&point), "{point}");
    let words = c["text"].as_str().expect("core's words");
    assert!(words.starts_with("Still needed: "), "{words}");
    let plain = String::from_utf8_lossy(&session(&after, &config, false).stdout).into_owned();
    assert!(
        plain.contains(&format!("Poise trial correction: {words}")),
        "{plain}"
    );
    let html = std::fs::read_to_string(
        after
            .join(timegrapher_core::take::REPORT_DIR)
            .join("report.html"),
    )
    .unwrap();
    assert!(
        html.contains("<h3>Dynamic Poise trial correction</h3>"),
        "{html}"
    );
    // The test the trial was made on: nothing to set it against.
    let first: Value = serde_json::from_slice(&session(&before, &config, true).stdout).unwrap();
    assert!(first.get("poise_trial").is_none(), "{first}");
}

/// A trial that can't be read stops the answer and says why: no older
/// trial stands in for it (Felix 121 on #2690).
#[test]
fn a_trial_that_cant_be_read_is_said_and_gives_no_correction() {
    let (root, before, after) = watch_with_trial("unread");
    std::fs::write(before.join(TRIAL_FILE), "{").unwrap();
    let doc: Value =
        serde_json::from_slice(&session(&after, &root.join("config"), true).stdout).unwrap();
    let t = &doc["poise_trial"];
    let why = t["error"].as_str().expect("why");
    assert!(
        why.starts_with("The trial kept with 2026-11-20 10.00 can't be read"),
        "{why}"
    );
    assert!(t.get("correction").is_none(), "{t}");
}

/// A Dynamic Poise take outside a Watches folder has no trial to look
/// for, and gives none.
#[test]
fn a_take_outside_a_watches_folder_gives_no_trial() {
    let root = scratch("outside");
    let dir = root.join("takes").join("2026-11-21 10.00");
    poise_take(&dir, 4.0, 91);
    let doc: Value =
        serde_json::from_slice(&session(&dir, &root.join("config"), true).stdout).unwrap();
    assert!(doc["poise"].as_array().is_some_and(|p| !p.is_empty()));
    assert!(doc.get("poise_trial").is_none(), "{doc}");
}

/// A re-test whose upright positions span two states of wind is not one
/// test: no correction, and core's words why (Norm 109 on #2760).
#[test]
fn a_retest_at_two_states_of_wind_gives_no_correction() {
    let (root, _before, after) = watch_with_trial("winds");
    std::fs::remove_dir_all(&after).unwrap();
    poise_take_at(&after, 4.0, 91, |i| {
        if i < 4 {
            "wind_h = 0\n"
        } else {
            "wind_h = 24\n"
        }
    });
    let doc: Value =
        serde_json::from_slice(&session(&after, &root.join("config"), true).stdout).unwrap();
    let t = &doc["poise_trial"];
    assert_eq!(
        t["error"],
        "Can't say how much to correct: the test after the trial holds upright positions at more than \
         one state of wind, so it is not one test.",
        "{t}"
    );
    assert!(t.get("correction").is_none(), "{t}");
}
