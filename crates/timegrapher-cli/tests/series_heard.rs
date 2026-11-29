//! `series` reads only the stretches a watch is heard in, as the app's
//! steadiness and distributions panes do (#2480): a lone sound file, a
//! take folder, and a take whose settling would otherwise reach into the
//! first reading.
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A fresh folder for one test.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tg-series-heard-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Run the command line with `args` in `dir`.
fn run(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_timegrapher"))
        .current_dir(dir)
        .env("TIMEGRAPHER_CONFIG_DIR", dir)
        .args(args)
        .output()
        .unwrap()
}

/// A synthetic watch of `secs` at `dir/w.wav` (16-bit mono, 48 kHz), with
/// `from..to` seconds replaced by noise of peak `peak`: no watch is heard
/// there.
fn watch_with(dir: &Path, secs: u32, (from, to): (f64, f64), peak: i32) {
    let wav = dir.join("w.wav");
    let d = secs.to_string();
    let out = run(dir, &["synth", wav.to_str().unwrap(), "--duration", &d]);
    assert!(out.status.success());
    let mut bytes = std::fs::read(&wav).unwrap();
    let mut seed: u32 = 1;
    for i in (from * 48_000.0) as usize..(to * 48_000.0) as usize {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let v = (seed >> 16) as i32 % (2 * peak + 1) - peak;
        let at = 44 + 2 * i;
        bytes[at..at + 2].copy_from_slice(&(v as i16).to_le_bytes());
    }
    std::fs::write(&wav, bytes).unwrap();
}

/// The `series` JSON of `what` in `dir`.
fn series(dir: &Path, what: &str) -> Value {
    let out = run(dir, &["series", what, "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The stretches `series` left out, start and end.
fn masked(v: &Value) -> Vec<(f64, f64)> {
    v["input"]["settings"]["masked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m[0].as_f64().unwrap(), m[1].as_f64().unwrap()))
        .collect()
}

/// Whether `masked` leaves out most of `from..to`, and nothing far
/// outside it: what no reading hears a watch in, to within a reading.
fn leaves_out(masked: &[(f64, f64)], (from, to): (f64, f64)) -> bool {
    masked
        .iter()
        .any(|&(a, b)| a >= from - 10.0 && a <= from + 5.0 && b >= to - 10.0 && b <= to + 10.0)
}

const QUIET: (f64, f64) = (50.0, 80.0);

/// A lone sound file with 30 s no watch is heard in: `series` leaves the
/// stretch out (A2 and A3 on #2480).
#[test]
fn series_leaves_out_what_no_reading_hears_in_a_lone_file() {
    let dir = folder("file");
    watch_with(&dir, 120, QUIET, 3);
    let v = series(&dir, "w.wav");
    let m = masked(&v);
    assert!(leaves_out(&m, QUIET), "{m:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same recording as a take folder: the stretch is left out, and the
/// one run keeps its time over it (Norm's amendment on #2480).
#[test]
fn series_leaves_out_what_no_reading_hears_in_a_take() {
    let dir = folder("take");
    watch_with(&dir, 120, QUIET, 3);
    std::fs::write(
        dir.join("session.toml"),
        "bph = 28800\nlift = 52\n\n[[recording]]\nfile = \"w.wav\"\nposition = \"DU\"\n",
    )
    .unwrap();
    let v = series(&dir, ".");
    let m = masked(&v);
    assert!(leaves_out(&m, QUIET), "{m:?}");
    let runs = &v["input"]["settings"]["stretches"];
    assert_eq!(runs.as_array().map(Vec::len), Some(1), "{runs}");
    let (a, b) = (runs[0][0].as_f64().unwrap(), runs[0][1].as_f64().unwrap());
    assert!(a < QUIET.0 && b > QUIET.1, "{runs}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A take handled for its first 35 s, with the settling given: the
/// readings the heard flags come from are cut at the settling's end, as
/// the app's are, so the first reading after it hears the watch and the
/// run is read from there. Read through the settling instead, the reading
/// over its end hears the handling, and the run starts a reading later.
#[test]
fn series_reads_the_heard_flags_cut_at_a_settling() {
    let dir = folder("settle");
    let settle_s = 35.0;
    watch_with(&dir, 150, (0.0, settle_s), 8000);
    std::fs::write(
        dir.join("session.toml"),
        format!(
            "bph = 28800\nlift = 52\n\n[[recording]]\nfile = \"w.wav\"\n\
             position = \"DU\"\nsettle_s = {settle_s:.1}\n"
        ),
    )
    .unwrap();
    let v = series(&dir, ".");
    let runs = &v["input"]["settings"]["stretches"];
    let from = runs[0][0].as_f64().unwrap();
    assert!(
        (settle_s..settle_s + 2.0).contains(&from),
        "the run is read from {from} s, not from the settling's end: {runs}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
