//! A session read on Auto gives no beat rate where none was heard (#2566,
//! Norm on #2548): hiss that listening never locks on to, 5 s of it with
//! the verdict still waiting or 15 s with no watch heard, reads "Auto" in
//! the header and `bph` null in the JSON and on the reading; a watch heard
//! still gives its rate.
use std::{path::Path, path::PathBuf, process::Command};
use timegrapher_core::audio::{write_wav, Audio};

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let p =
            std::env::temp_dir().join(format!("tg-session-guessed-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tg(args: &[&std::ffi::OsStr]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_timegrapher"))
        .env("TIMEGRAPHER_CONFIG_DIR", std::env::temp_dir())
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn line<'a>(text: &'a str, lead: &str) -> &'a str {
    (text.lines())
        .find(|l| l.starts_with(lead))
        .unwrap_or_else(|| panic!("no {lead:?} line in\n{text}"))
}

/// 1 s of exact zeros, then `hiss_s` of uniform hiss of ±0.001, seeded,
/// as the issue's recording.
fn hiss(hiss_s: f64) -> Audio {
    let fs = 48_000_usize;
    let mut seed: u64 = 0x2566;
    let mut samples = vec![0.0_f32; fs];
    samples.extend((0..(hiss_s * fs as f64) as usize).map(|_| {
        // xorshift64*
        seed ^= seed >> 12;
        seed ^= seed << 25;
        seed ^= seed >> 27;
        let u = (seed.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64;
        (0.001 * (2.0 * u - 1.0)) as f32
    }));
    Audio {
        samples,
        sample_rate: fs as u32,
    }
}

/// `session --settle 0` on `dir` as text and as JSON.
fn session(dir: &Path) -> (String, serde_json::Value) {
    let args = ["session".as_ref(), "--settle=0".as_ref(), dir.as_os_str()];
    let text = tg(&args);
    let json = tg(&[args[0], args[1], args[2], "--json".as_ref()]);
    (text, serde_json::from_str(&json).unwrap())
}

#[test]
fn hiss_gives_no_rate_and_a_watch_its_rate() {
    for secs in [5.0, 15.0] {
        let dir = Dir::new(&format!("hiss{secs}"));
        write_wav(&dir.0.join("DU.wav"), &hiss(secs)).unwrap();
        let (text, doc) = session(&dir.0);
        assert!(
            line(&text, "Watch").starts_with("Watch        Auto, lift angle"),
            "{secs} s: {text}"
        );
        let rated = |t: &str| {
            (timegrapher_core::beats::STANDARD_BPH.iter()).any(|b| t.contains(&format!("{b} bph")))
        };
        assert!(!rated(&text), "{secs} s: {text}");
        assert!(doc["bph"].is_null(), "{secs} s: {}", doc["bph"]);
        let r = &doc["readings"][0];
        assert!(r["bph"].is_null(), "{secs} s: {}", r["bph"]);
        assert!(r["bph_set"].is_null(), "{secs} s");
        for t in doc["text_reports"].as_array().into_iter().flatten() {
            let t = t["text"].as_str().unwrap();
            assert!(
                !t.lines().any(|l| l.starts_with("Beat Rate")),
                "{secs} s: {t}"
            );
        }
    }
    let dir = Dir::new("watch");
    let wav = dir.0.join("DU.wav");
    tg(&["synth".as_ref(), wav.as_os_str(), "--duration=15".as_ref()]);
    let (text, doc) = session(&dir.0);
    assert!(
        line(&text, "Watch").starts_with("Watch        Auto, 28800 bph found"),
        "{text}"
    );
    assert_eq!(doc["bph"], 28800);
    assert_eq!(doc["readings"][0]["bph"], 28800);
    let report = doc["text_reports"][0]["text"].as_str().unwrap();
    assert!(report.contains("Beat Rate  28,800 bph"), "{report}");
}
