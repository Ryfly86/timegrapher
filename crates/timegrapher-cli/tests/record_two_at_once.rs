//! Two `timegrapher record`s into one new session folder at once (#2407).
//! Each chose its settings before it recorded, when the folder had no
//! session file. The one that finishes second checks again, holding the
//! session file's lock, against the file the first wrote: a take at
//! another beat rate is not added to it and is kept on its own, and the
//! error says where it is. With the same settings both are added.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_timegrapher"))
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tg-record-two-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// A slow `record` at `slow_bph` (played back in real time) starts first;
/// once its take folder is made, and so its settings chosen, a quick one
/// at `quick_bph` records into the same folder and finishes first. Their
/// outputs, slow first, and the session folder.
fn race(name: &str, slow_bph: u32, quick_bph: u32) -> (Output, Output, PathBuf) {
    let dir = scratch(name);
    let wav = dir.join("watch.wav");
    assert!(bin()
        .args(["synth", wav.to_str().unwrap(), "--duration", "20"])
        .status()
        .unwrap()
        .success());
    let session = dir.join("session");
    let record = |pos: &str, bph: u32, seconds: &str| {
        let mut c = bin();
        c.args(["record", session.to_str().unwrap(), "--position", pos])
            .args(["--seconds", seconds, "--bph", &bph.to_string()])
            .arg(format!("--file={}", wav.display()));
        c
    };
    let slow = record("DU", slow_bph, "8")
        .arg(format!("--live={}", dir.join("live.json").display()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while fs::read_dir(&session).map_or(true, |mut d| d.next().is_none()) {
        assert!(start.elapsed() < Duration::from_secs(30), "no take folder");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !session.join("session.toml").exists(),
        "the slow take chose its settings before any session file"
    );
    let quick = record("DD", quick_bph, "2").output().unwrap();
    let slow = slow.wait_with_output().unwrap();
    (slow, quick, session)
}

fn ok(o: &Output) -> bool {
    // 3: recorded, but the quick check heard no steady watch.
    matches!(o.status.code(), Some(0 | 3))
}

fn session_bph(file: &Path) -> Option<i64> {
    let t: toml::Value = toml::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    t.get("bph").and_then(toml::Value::as_integer)
}

fn listed(session: &Path) -> Vec<String> {
    let t: toml::Value =
        toml::from_str(&fs::read_to_string(session.join("session.toml")).unwrap()).unwrap();
    t["recording"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["file"].as_str().unwrap().to_string())
        .collect()
}

/// The take folders in `session`, by position.
fn take_of(session: &Path, pos: &str) -> PathBuf {
    fs::read_dir(session)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.is_dir() && p.file_name().unwrap().to_string_lossy().contains(pos))
        .unwrap_or_else(|| panic!("no {pos} take in {}", session.display()))
}

fn a_take_at_another_rate_is_kept_on_its_own(name: &str, slow_bph: u32, quick_bph: u32) {
    let (slow, quick, session) = race(name, slow_bph, quick_bph);
    assert!(ok(&quick), "{}", String::from_utf8_lossy(&quick.stderr));
    assert!(!ok(&slow), "the second to finish is refused");
    let err = String::from_utf8_lossy(&slow.stderr);
    let du = take_of(&session, "DU");
    assert!(err.contains(&format!("bph {quick_bph}")), "{err}");
    assert!(err.contains(&format!("bph {slow_bph}")), "{err}");
    assert!(err.contains("kept on its own at"), "{err}");
    assert!(err.contains(&du.display().to_string()), "{err}");
    // The session file is the quick take's alone, at its rate.
    let file = session.join("session.toml");
    assert_eq!(session_bph(&file), Some(quick_bph.into()));
    let dd = take_of(&session, "DD");
    let dd_name = dd.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(listed(&session), vec![dd_name]);
    // The refused take is whole, with its own session file at its rate.
    assert_eq!(session_bph(&du.join("session.toml")), Some(slow_bph.into()));
    let _ = fs::remove_dir_all(session.parent().unwrap());
}

#[test]
fn an_18000_take_finishing_second_is_kept_on_its_own() {
    a_take_at_another_rate_is_kept_on_its_own("slow18000", 18000, 28800);
}

#[test]
fn a_28800_take_finishing_second_is_kept_on_its_own() {
    a_take_at_another_rate_is_kept_on_its_own("slow28800", 28800, 18000);
}

#[test]
fn takes_at_the_same_rate_are_both_added() {
    let (slow, quick, session) = race("same", 28800, 28800);
    assert!(ok(&quick), "{}", String::from_utf8_lossy(&quick.stderr));
    assert!(ok(&slow), "{}", String::from_utf8_lossy(&slow.stderr));
    assert_eq!(session_bph(&session.join("session.toml")), Some(28800));
    let mut got = listed(&session);
    got.sort();
    let mut want: Vec<String> = ["DD", "DU"]
        .iter()
        .map(|p| {
            let t = take_of(&session, p);
            t.file_name().unwrap().to_string_lossy().into_owned()
        })
        .collect();
    want.sort();
    assert_eq!(got, want);
    let _ = fs::remove_dir_all(session.parent().unwrap());
}
