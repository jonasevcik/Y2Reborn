use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A script standing in for `arecord`.
fn program(body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!(
        "reborn-voice-recorder-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("fake-arecord");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.display().to_string()
}

fn wait_until_ended(r: &mut Recorder) {
    let until = Instant::now() + Duration::from_secs(5);
    while !r.ended() && Instant::now() < until {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(r.ended());
}

#[test]
fn what_is_recorded_comes_back_without_the_pop() {
    // One second of 16 kHz samples, then the program keeps "recording" until it is stopped.
    let fake = program("head -c 32000 /dev/zero\nexec sleep 30");
    let mut r = Recorder::start(&fake, DEVICE).unwrap();
    thread::sleep(Duration::from_millis(300));
    assert!(!r.ended());
    let samples = r.finish(None).unwrap();
    assert_eq!(samples.len(), 16_000 - 4_000, "250 ms of pop dropped");
}

#[test]
fn a_recording_that_ends_by_itself_is_complete() {
    let fake = program("head -c 64000 /dev/zero");
    let mut r = Recorder::start(&fake, DEVICE).unwrap();
    wait_until_ended(&mut r);
    assert_eq!(r.finish(None).unwrap().len(), 32_000 - 4_000);
}

#[test]
fn a_busy_microphone_is_told_apart() {
    let fake = program("echo 'arecord: audio open error: Device or resource busy' >&2\nexit 1");
    let mut r = Recorder::start(&fake, DEVICE).unwrap();
    wait_until_ended(&mut r);
    assert_eq!(r.finish(None).unwrap_err(), MicError::Busy);
}

#[test]
fn a_missing_microphone_or_program_is_missing() {
    let fake = program("echo 'arecord: audio open error: No such file or directory' >&2\nexit 1");
    let mut r = Recorder::start(&fake, DEVICE).unwrap();
    wait_until_ended(&mut r);
    assert!(matches!(r.finish(None), Err(MicError::Missing(_))));
    assert!(matches!(
        Recorder::start("/nonexistent/arecord", DEVICE),
        Err(MicError::Missing(_))
    ));
}

#[test]
fn a_tap_of_the_button_records_too_little_to_use() {
    let fake = program("head -c 600 /dev/zero\nexec sleep 30");
    let r = Recorder::start(&fake, DEVICE).unwrap();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(r.finish(None).unwrap_err(), MicError::TooShort);
}

#[test]
fn the_listening_sound_is_cut_from_the_recording() {
    let fake = program("head -c 32000 /dev/zero\nexec sleep 30");
    let r = Recorder::start(&fake, DEVICE).unwrap();
    let started = r.started;
    thread::sleep(Duration::from_millis(300));
    let samples = r
        .finish(Some(started + Duration::from_millis(450)))
        .unwrap();
    assert_eq!(
        samples.len(),
        16_000 - 8_000,
        "450 ms and 50 ms of echo dropped"
    );
    // A sound over before the pop is cut only takes the pop.
    let r = Recorder::start(&fake, DEVICE).unwrap();
    let started = r.started;
    thread::sleep(Duration::from_millis(300));
    let samples = r
        .finish(Some(started + Duration::from_millis(100)))
        .unwrap();
    assert_eq!(samples.len(), 16_000 - 4_000);
    // One heard past the end of the recording leaves nothing.
    let r = Recorder::start(&fake, DEVICE).unwrap();
    let started = r.started;
    thread::sleep(Duration::from_millis(300));
    let samples = r.finish(Some(started + Duration::from_secs(2))).unwrap();
    assert!(samples.is_empty());
}
