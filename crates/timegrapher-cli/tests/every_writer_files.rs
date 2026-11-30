//! One input, every writer (#2429, fixtures 4 and 6), through the command
//! line. Each writer is held to one answer:
//!
//! - Fixture 4, takes that share a name (#2401): two watches whose takes
//!   have the same folder name, added (`watches add-take`, the import),
//!   moved (`watches move-take`) and recorded (`record --watch`, the app's
//!   save into a watch, by its start minute). Every take is kept, under a
//!   name of its own, and reads its own sound in `watches show` and in
//!   `session`.
//! - Fixture 6, writers at once (#2407, #2408, #2416): two or more of the
//!   same command into one place at the same moment. A run that says it
//!   succeeded has what it wrote kept, whole; a run that can't says so and
//!   leaves no part of its work. Where the destination is named
//!   (`long --out`, `session --out`), what is there after is one run's
//!   whole output, never parts of two.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("otg-every-writer-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// `timegrapher ARGS` started with the settings folder `config`.
fn start(config: &Path, args: &[&std::ffi::OsStr]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_timegrapher"))
        .args(args)
        .env("TIMEGRAPHER_CONFIG_DIR", config)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// `timegrapher ARGS`, run to its end; it must succeed. Its standard output.
fn tg(config: &Path, args: &[&std::ffi::OsStr]) -> String {
    let out = start(config, args).wait_with_output().unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// Each command of `runs` started at once, then each one's end.
fn at_once<S: AsRef<std::ffi::OsStr>>(config: &Path, runs: &[Vec<S>]) -> Vec<Output> {
    let started: Vec<Child> = (runs.iter())
        .map(|a| {
            let a: Vec<&std::ffi::OsStr> = a.iter().map(AsRef::as_ref).collect();
            start(config, &a)
        })
        .collect();
    started
        .into_iter()
        .map(|c| c.wait_with_output().unwrap())
        .collect()
}

/// A synthetic watch at `rate` s/d, `seconds` long, at 28,800 bph.
fn synth(config: &Path, wav: &Path, rate: f64, seconds: u32) {
    tg(
        config,
        &[
            "synth".as_ref(),
            wav.as_os_str(),
            format!("--rate={rate}").as_ref(),
            format!("--duration={seconds}").as_ref(),
        ],
    );
}

/// A take folder `dir`, as a take is imported: its session file and 40 s
/// of a watch at `rate` s/d.
fn take(config: &Path, dir: &Path, rate: f64) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("session.toml"),
        "bph = 28800\n\n[[recording]]\nfile = \"audio-001.wav\"\nposition = \"DU\"\n",
    )
    .unwrap();
    synth(config, &dir.join("audio-001.wav"), rate, 40);
}

/// Whether `read` is `want` s/d, to the synthetic watch's 1 s/d.
fn near(read: Option<f64>, want: f64) -> bool {
    read.is_some_and(|r| (r - want).abs() < 1.0)
}

/// Each take of the watch `name` in the library `lib`: its folder and its
/// Watches reading's rate.
fn takes_of(config: &Path, lib: &Path, name: &str) -> Vec<(PathBuf, Option<f64>)> {
    let doc: Value = serde_json::from_str(&tg(
        config,
        &[
            "watches".as_ref(),
            "show".as_ref(),
            name.as_ref(),
            "--library".as_ref(),
            lib.as_os_str(),
            "--json".as_ref(),
        ],
    ))
    .unwrap();
    (doc["takes"].as_array().unwrap().iter())
        .map(|t| {
            (
                PathBuf::from(t["path"].as_str().unwrap()),
                t["reading"]["rate_s_per_day"].as_f64(),
            )
        })
        .collect()
}

/// The rate `session` reads for the take folder `dir`.
fn session_rate(config: &Path, dir: &Path) -> Option<f64> {
    let doc: Value = serde_json::from_str(&tg(
        config,
        &["session".as_ref(), dir.as_os_str(), "--json".as_ref()],
    ))
    .unwrap();
    doc["readings"][0]["measurement"]["rate_s_per_day"].as_f64()
}

/// The watch `name`'s takes in `lib` are each a folder of its own and read
/// `rates`, one take each (in any order), in `watches show` and in
/// `session`.
fn kept_and_read(config: &Path, lib: &Path, name: &str, rates: &[f64]) {
    let takes = takes_of(config, lib, name);
    let mut folders: Vec<&PathBuf> = takes.iter().map(|(p, _)| p).collect();
    folders.sort();
    folders.dedup();
    assert_eq!(folders.len(), rates.len(), "{name}'s takes: {takes:?}");
    let mut left: Vec<f64> = rates.to_vec();
    for (dir, shown) in &takes {
        let read = session_rate(config, dir);
        assert!(
            near(*shown, read.unwrap_or(f64::NAN)),
            "{}: watches show {shown:?}, session {read:?}",
            dir.display()
        );
        let at = (left.iter())
            .position(|r| near(*shown, *r))
            .unwrap_or_else(|| {
                panic!(
                    "{name}: {} reads {shown:?}, not one of {left:?}",
                    dir.display()
                )
            });
        left.remove(at);
    }
}

#[test]
fn takes_that_share_a_name_are_each_kept_and_read_as_their_own() {
    let dir = scratch("basename");
    let (config, lib) = (dir.0.join("config"), dir.0.join("library"));
    let lib_arg: [&std::ffi::OsStr; 2] = ["--library".as_ref(), lib.as_os_str()];
    let watches = |args: &[&str]| {
        let mut all: Vec<&std::ffi::OsStr> = vec!["watches".as_ref()];
        all.extend(args.iter().map(std::ffi::OsStr::new));
        all.extend(lib_arg);
        tg(&config, &all)
    };
    watches(&["new", "A"]);
    watches(&["new", "B"]);
    // Three takes from elsewhere, all named for the same minute.
    let minute = "2026-11-30 10.00";
    let from = |k: u32| dir.0.join(format!("from-{k}")).join(minute);
    for (k, rate) in [(1, 5.0), (2, 25.0), (3, -10.0)] {
        take(&config, &from(k), rate);
    }
    let path = |p: PathBuf| p.to_string_lossy().into_owned();
    watches(&["add-take", "A", &path(from(1))]);
    watches(&["add-take", "B", &path(from(2))]);
    watches(&["add-take", "A", &path(from(3))]);
    kept_and_read(&config, &lib, "A", &[5.0, -10.0]);
    kept_and_read(&config, &lib, "B", &[25.0]);

    // A's take of that minute moved into B, which has one of that name.
    let a_minute = lib.join("A").join("takes").join(minute);
    watches(&["move-take", &path(a_minute), "--to", "B"]);
    kept_and_read(&config, &lib, "A", &[-10.0]);
    kept_and_read(&config, &lib, "B", &[25.0, 5.0]);

    // Two takes recorded into A at once start in the same minute: the
    // app's save into a watch names a take by its start minute.
    let (s1, s2) = (dir.0.join("s1.wav"), dir.0.join("s2.wav"));
    synth(&config, &s1, 15.0, 12);
    synth(&config, &s2, 35.0, 12);
    let record = |wav: &Path| -> Vec<std::ffi::OsString> {
        let mut a: Vec<std::ffi::OsString> = [
            "record",
            "--watch",
            "A",
            "--position",
            "DU",
            "--seconds",
            "12",
            "--file",
        ]
        .map(std::ffi::OsString::from)
        .to_vec();
        a.push(wav.into());
        a.extend(lib_arg.map(std::ffi::OsString::from));
        a
    };
    let runs = at_once(&config, &[record(&s1), record(&s2)]);
    let mut rates = vec![-10.0];
    for (run, rate) in runs.iter().zip([15.0, 35.0]) {
        if run.status.success() {
            rates.push(rate);
        } else {
            assert!(!run.stderr.is_empty(), "a refused record says why");
        }
    }
    kept_and_read(&config, &lib, "A", &rates);
}

/// `excerpt` three times at once to one file that isn't there yet: one
/// writes it, whole, and two refuse.
fn excerpts_at_once(config: &Path, dir: &Path, wav: &Path) {
    let out = dir.join("excerpt.flac");
    let alone = dir.join("alone.flac");
    let excerpt = |to: &Path| -> Vec<std::ffi::OsString> {
        vec![
            "excerpt".into(),
            wav.into(),
            "--to".into(),
            "5".into(),
            "--out".into(),
            to.into(),
        ]
    };
    let e = excerpt(&out);
    let runs = at_once(config, &[e.clone(), e.clone(), e]);
    let wrote = runs.iter().filter(|r| r.status.success()).count();
    assert_eq!(wrote, 1, "{runs:?}");
    assert!(runs
        .iter()
        .all(|r| r.status.success() || !r.stderr.is_empty()));
    let alone_args = excerpt(&alone);
    let alone_args: Vec<&std::ffi::OsStr> = alone_args.iter().map(AsRef::as_ref).collect();
    tg(config, &alone_args);
    assert_eq!(
        std::fs::read(&out).unwrap(),
        std::fs::read(&alone).unwrap(),
        "the excerpt written at once is whole"
    );
}

/// `long --out` and `session --out` of two takes at once into one named
/// folder: both may succeed, and what is left is one run's whole output.
fn named_folders_at_once(config: &Path, dir: &Path) {
    let takes = [dir.join("take-5"), dir.join("take-25")];
    take(config, &takes[0], 5.0);
    take(config, &takes[1], 25.0);
    synth(config, &dir.join("take-5.wav"), 5.0, 40);
    synth(config, &dir.join("take-25.wav"), 25.0, 40);
    let (long, session) = (dir.join("long"), dir.join("session"));
    let run = |cmd: &str, take: &Path, to: &Path| -> Vec<std::ffi::OsString> {
        // long reads a file named for its rate, which its report names.
        let what = if cmd == "long" {
            dir.join(format!(
                "{}.wav",
                take.file_name().unwrap().to_string_lossy()
            ))
        } else {
            take.to_path_buf()
        };
        vec![cmd.into(), what.into(), "--out".into(), to.into()]
    };
    let runs = at_once(
        config,
        &[
            run("long", &takes[0], &long),
            run("long", &takes[1], &long),
            run("session", &takes[0], &session),
            run("session", &takes[1], &session),
        ],
    );
    for r in &runs {
        assert!(r.status.success() || !r.stderr.is_empty(), "{r:?}");
    }
    // long: summary.json, slices.csv and report.html all of one take.
    let summary: Value =
        serde_json::from_slice(&std::fs::read(long.join("summary.json")).unwrap()).unwrap();
    let rate = summary["overall"]["rate_s_per_day"].as_f64();
    let of = if near(rate, 5.0) { 0 } else { 1 };
    assert!(near(rate, [5.0, 25.0][of]), "long summary {rate:?}");
    let slices = std::fs::read_to_string(long.join("slices.csv")).unwrap();
    for row in slices.lines().skip(1) {
        let r = row.split(',').nth(2).and_then(|v| v.parse().ok());
        assert!(near(r, [5.0, 25.0][of]), "slices.csv mixes takes: {row}");
    }
    let report = std::fs::read_to_string(long.join("report.html")).unwrap();
    let name = |k: usize| format!("<h1>take-{}.wav</h1>", [5, 25][k]);
    assert!(
        report.contains(&name(of)) && !report.contains(&name(1 - of)),
        "long's report.html is of another take than its summary"
    );
    // session: summary.json, readings.csv and the positions report all of
    // one take.
    let summary: Value =
        serde_json::from_slice(&std::fs::read(session.join("summary.json")).unwrap()).unwrap();
    let of = usize::from(!summary.to_string().contains("take-5"));
    let readings = std::fs::read_to_string(session.join("readings.csv")).unwrap();
    let rate = readings
        .lines()
        .nth(1)
        .and_then(|l| l.split(',').nth(7)?.parse().ok());
    assert!(
        near(rate, [5.0, 25.0][of]),
        "readings.csv mixes takes: {readings}"
    );
    let report = std::fs::read_to_string(session.join("positions-report.txt")).unwrap();
    let want = ["+5.0", "+25.0"][of];
    assert!(report.contains(want), "positions-report.txt: {report}");
}

/// `report --out` three times at once into one folder: three zips (#2416).
fn reports_at_once(config: &Path, dir: &Path) {
    let take = dir.join("take-5");
    let out = dir.join("reports");
    std::fs::create_dir_all(&out).unwrap();
    let r: Vec<&std::ffi::OsStr> = vec![
        "report".as_ref(),
        take.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
    ];
    let runs = at_once(config, &[r.clone(), r.clone(), r]);
    let ok = runs.iter().filter(|r| r.status.success()).count();
    let zips = std::fs::read_dir(&out).unwrap().count();
    assert_eq!(zips, ok, "{runs:?}");
}

/// `clock set` of six inputs at once: all six kept (#2408).
fn clock_sets_at_once(config: &Path) {
    let names: Vec<String> = (0..6).map(|k| format!("Input {k}")).collect();
    let runs: Vec<Vec<&std::ffi::OsStr>> = (names.iter())
        .map(|n| vec!["clock".as_ref(), "set".as_ref(), n.as_ref(), "1.5".as_ref()])
        .collect();
    let runs = at_once(config, &runs);
    let doc: Value = serde_json::from_str(&tg(
        config,
        &["clock".as_ref(), "list".as_ref(), "--json".as_ref()],
    ))
    .unwrap();
    let kept: Vec<&str> = (doc["devices"].as_array().unwrap().iter())
        .filter_map(|d| d["device"].as_str())
        .collect();
    for (n, r) in names.iter().zip(&runs) {
        assert!(
            !r.status.success() || kept.contains(&n.as_str()),
            "{n} said stored, not kept: {kept:?}"
        );
    }
}

/// `watches new` of one name three times at once into an empty folder:
/// one watch of that name, and each run that said it made it is that one.
fn watches_new_at_once(config: &Path, dir: &Path) {
    let lib = dir.join("library");
    let new: Vec<&std::ffi::OsStr> = vec![
        "watches".as_ref(),
        "new".as_ref(),
        "Same".as_ref(),
        "--library".as_ref(),
        lib.as_os_str(),
    ];
    let runs = at_once(config, &[new.clone(), new.clone(), new]);
    let made = runs.iter().filter(|r| r.status.success()).count();
    assert_eq!(made, 1, "{runs:?}");
    assert!(runs
        .iter()
        .all(|r| r.status.success() || !r.stderr.is_empty()));
    let listed: Value = serde_json::from_str(&tg(
        config,
        &[
            "watches".as_ref(),
            "list".as_ref(),
            "--library".as_ref(),
            lib.as_os_str(),
            "--json".as_ref(),
        ],
    ))
    .unwrap();
    let watches = listed["watches"].as_array().unwrap();
    assert_eq!(watches.len(), 1, "{listed}");
    assert_eq!(watches[0]["name"], "Same");
}

#[test]
fn writers_at_once_keep_what_they_say_they_wrote() {
    let dir = scratch("at-once");
    let config = dir.0.join("config");
    let wav = dir.0.join("w.wav");
    synth(&config, &wav, 5.0, 20);
    excerpts_at_once(&config, &dir.0, &wav);
    named_folders_at_once(&config, &dir.0);
    reports_at_once(&config, &dir.0);
    clock_sets_at_once(&config);
    watches_new_at_once(&config, &dir.0);
}
