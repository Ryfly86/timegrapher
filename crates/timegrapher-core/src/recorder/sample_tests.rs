//! How a take's sound and times are kept: dates, and samples wider than
//! 16 bits.

use super::*;
use std::time::Duration;

#[test]
fn utc_dates() {
    let t = UNIX_EPOCH + Duration::from_millis(1_791_493_065_123);
    assert_eq!(utc(t), "2026-10-08T20:57:45.123Z");
    assert_eq!(utc(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
    let leap = UNIX_EPOCH + Duration::from_secs(951_782_400);
    assert_eq!(&utc(leap)[..10], "2000-02-29");
}

/// A wider integer sample keeps at 16 bits rounded half away from
/// zero, the top in range; 16 bits or fewer keep as they are.
#[test]
fn a_wide_sample_rounds_to_the_nearest_16_bit_step() {
    assert_eq!(stored_int(127, 24), 0);
    assert_eq!(stored_int(128, 24), 1);
    assert_eq!(stored_int(-128, 24), -1);
    assert_eq!(stored_int(-129, 24), -1);
    assert_eq!(stored_int(0x7f_ff_ff, 24), 32_767);
    assert_eq!(stored_int(-0x80_00_00, 24), -32_768);
    assert_eq!(stored_int(i32::MAX, 32), 32_767);
    assert_eq!(stored_int(i32::MIN, 32), -32_768);
    assert_eq!(stored_int(0x12_34 << 8, 24), 0x12_34);
    assert_eq!(stored_int(-5, 16), -5);
    assert_eq!(stored_int(100, 8), 100);
}

/// A 24-bit microphone's take is kept at 16 bits, each sample the
/// sound rounded to the nearest 16-bit step (#1176).
#[test]
fn a_24_bit_microphone_is_kept_at_16_bits() {
    let parent = std::env::temp_dir().join(format!("tg-rec-16-{}", std::process::id()));
    let _ = fs::remove_dir_all(&parent);
    let info = SessionInfo {
        watch: "Depth".into(),
        position: "DU".into(),
        lift_deg: 52.0,
        bph: None,
        device: "24-bit".into(),
        sample_rate: 8000,
        bits: 24,
        software: "test".into(),
        calibre: String::new(),
        escapement: None,
    };
    let mut r = Recorder::start(&parent, info).unwrap();
    let samples = vec![0.0, 0.5, -0.5, 1.0, -1.0, 1.4e-5, -2.0e-5, 0.123_456];
    r.write(&Block {
        samples: samples.clone(),
        at: SystemTime::now(),
    })
    .unwrap();
    let wav = r.dir().join("audio-001.wav");
    r.flush().unwrap();
    let mut read = hound::WavReader::open(&wav).unwrap();
    assert_eq!(read.spec().bits_per_sample, 16);
    let kept: Vec<i32> = read.samples::<i32>().map(Result::unwrap).collect();
    let want: Vec<i32> = samples
        .iter()
        .map(|s| (s * 32_767.0).round() as i32)
        .collect();
    assert_eq!(kept, want);
    drop(r);
    let _ = fs::remove_dir_all(&parent);
}
