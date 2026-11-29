//! A take folder still being recorded into is never added to a watch
//! (#2582): neither copied in half written nor moved from under its
//! recorder, by `add-take` or by the app's Open-and-add. Once its
//! recording has stopped, it goes in as any other.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use timegrapher_core::capture::Block;
use timegrapher_core::library::{Library, Watch};
use timegrapher_core::recorder::{self, Recorder, SessionInfo};

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tg-add-recording-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    d
}

/// Every file under `dir` with its bytes, in order.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut all = vec![];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                stack.push(e.path());
            } else {
                all.push((e.path(), fs::read(e.path()).unwrap()));
            }
        }
    }
    all.sort();
    all
}

#[test]
fn a_take_being_recorded_is_neither_copied_nor_moved_in() {
    let root = scratch("lib");
    let outside = scratch("outside");
    let mut lib = Library::create(&root).unwrap();
    let watch = lib.add(&Watch::new("Pepsi")).unwrap();
    let id = lib.find("Pepsi").unwrap().watch.id.clone();
    let info = SessionInfo {
        watch: "Pepsi".into(),
        position: "DU".into(),
        lift_deg: 52.0,
        bph: None,
        device: "test".into(),
        sample_rate: 8000,
        bits: 16,
        software: "test".into(),
        calibre: String::new(),
        escapement: None,
    };
    let mut r = Recorder::start(&outside, info).unwrap();
    r.write(&Block {
        samples: vec![0.1; 8000],
        at: SystemTime::now(),
    })
    .unwrap();
    r.flush().unwrap();
    let dir = r.dir().to_path_buf();
    assert!(recorder::in_use(&dir));
    let before = files(&dir);

    for keep_original in [true, false] {
        let e = lib.plan_add(&dir, &id, keep_original).unwrap_err();
        assert_eq!(
            e,
            format!(
                "{} is being recorded now; stop its recording first",
                dir.display()
            )
        );
        let e = lib.add_take(&dir, &id, keep_original).unwrap_err();
        assert!(e.contains("is being recorded now"), "{e}");
        assert_eq!(files(&dir), before);
        assert!(lib.find("Pepsi").unwrap().takes.is_empty());
        // Nothing put in the watch's takes, staging folders included.
        let takes = watch.join(timegrapher_core::library::TAKES);
        assert!(fs::read_dir(&takes).map(|d| d.count() == 0).unwrap_or(true));
    }

    // Through a link to it, too: the lock is beside the real folder.
    #[cfg(unix)]
    {
        let link = scratch("link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        for keep_original in [true, false] {
            let e = lib.plan_add(&link, &id, keep_original).unwrap_err();
            assert!(e.contains("is being recorded now"), "{e}");
        }
        assert_eq!(files(&dir), before);
        assert!(lib.find("Pepsi").unwrap().takes.is_empty());
        fs::remove_file(&link).unwrap();
    }

    // The app's Open-and-add of a folder with no session.toml (or of a
    // lone sound file in it) takes add_recording: refused the same way.
    let toml = [("session.toml", String::from("watch = \"Pepsi\"\n"))];
    let wav = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "wav"))
        .expect("the recorder writes a WAV");
    for from in [dir.clone(), wav.clone()] {
        let e = lib.add_recording(&from, &id, "Live", &toml).unwrap_err();
        assert_eq!(
            e,
            format!(
                "{} is being recorded now; stop its recording first",
                dir.display()
            )
        );
        assert_eq!(files(&dir), before);
        assert!(lib.find("Pepsi").unwrap().takes.is_empty());
        let takes = watch.join(timegrapher_core::library::TAKES);
        assert!(fs::read_dir(&takes).map(|d| d.count() == 0).unwrap_or(true));
    }

    #[cfg(unix)]
    {
        // A link to the live WAV from another folder: its real folder
        // is checked, not the link's.
        let elsewhere = scratch("wav-link");
        fs::create_dir_all(&elsewhere).unwrap();
        let wav_link = elsewhere.join("audio.wav");
        std::os::unix::fs::symlink(&wav, &wav_link).unwrap();
        let e = lib
            .add_recording(&wav_link, &id, "Live", &toml)
            .unwrap_err();
        assert!(e.contains("is being recorded now"), "{e}");
        assert_eq!(files(&dir), before);
        assert!(lib.find("Pepsi").unwrap().takes.is_empty());
        let _ = fs::remove_dir_all(&elsewhere);
    }

    // Stopped, it moves in as any other take.
    let done = r.finish(None).unwrap();
    assert!(!recorder::in_use(&done));
    let (to, left) = lib.add_take(&done, &id, false).unwrap();
    assert_eq!(left, None);
    assert!(to.is_dir() && !done.exists());
    assert_eq!(lib.find("Pepsi").unwrap().takes.len(), 1);
    drop(lib);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&outside);
}
