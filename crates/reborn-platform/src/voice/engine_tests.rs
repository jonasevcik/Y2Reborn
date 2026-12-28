use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A folder of its own for one test.
fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "reborn-voice-engine-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn observer(dir: &std::path::Path) -> Observer {
    Observer::new(&dir.join("logs")).unwrap()
}

/// A shell script that talks like `y2-asr`: `body` runs with the model folder as $1 and the
/// threads as $2.
fn recognizer(dir: &std::path::Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("fake-asr");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn config(program: PathBuf, dir: &std::path::Path) -> Config {
    Config {
        program,
        model: dir.join("model"),
        threads: 2,
        ready_timeout: Duration::from_secs(10),
        answer_timeout: Duration::from_secs(10),
    }
}

fn next(engine: &Engine) -> Reply {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if let Some(r) = engine.reply() {
            return r;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("no reply in 10 s");
}

/// Answers every path with "OK heard <path>", "ERR" for a path with "bad" in it.
const ANSWERING: &str = r#"echo READY
while read line; do
  case "$line" in
    QUIT) exit 0 ;;
    *bad*) echo "ERR cannot read $line" ;;
    *) echo "OK heard $line" ;;
  esac
done"#;

#[test]
fn it_gets_ready_and_answers_each_recording() {
    let dir = folder();
    let engine = Engine::start(config(recognizer(&dir, ANSWERING), &dir), observer(&dir));
    assert!(matches!(next(&engine), Reply::Ready));
    engine.recognize(1, "/tmp/one.wav".into());
    match next(&engine) {
        Reply::Heard { serial, text } => {
            assert_eq!((serial, text.as_str()), (1, "heard /tmp/one.wav"))
        }
        _ => panic!("expected an answer"),
    }
    engine.recognize(2, "/tmp/bad.wav".into());
    match next(&engine) {
        Reply::Failed { serial, reason } => {
            assert_eq!((serial, reason.as_str()), (2, "cannot read /tmp/bad.wav"));
        }
        _ => panic!("expected a failure"),
    }
    // An error does not end the engine.
    engine.recognize(3, "/tmp/three.wav".into());
    assert!(matches!(next(&engine), Reply::Heard { serial: 3, .. }));
    assert!(engine.running());
}

#[test]
fn a_recording_before_ready_is_refused_not_queued() {
    let dir = folder();
    let engine = Engine::start(
        config(recognizer(&dir, "sleep 1; echo READY; exec sleep 5"), &dir),
        observer(&dir),
    );
    engine.recognize(7, "/tmp/early.wav".into());
    assert!(matches!(next(&engine), Reply::Failed { serial: 7, .. }));
    assert!(matches!(next(&engine), Reply::Ready));
}

#[test]
fn dropping_the_engine_tells_the_program_to_quit() {
    let dir = folder();
    let marker = dir.join("quit-seen");
    let body = format!(
        "echo READY\nwhile read line; do [ \"$line\" = QUIT ] && touch {} && exit 0; done",
        marker.display()
    );
    let engine = Engine::start(config(recognizer(&dir, &body), &dir), observer(&dir));
    assert!(matches!(next(&engine), Reply::Ready));
    drop(engine);
    let until = Instant::now() + Duration::from_secs(5);
    while !marker.exists() && Instant::now() < until {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(marker.exists(), "the program was not told to quit");
}

#[test]
fn a_program_that_is_missing_is_gone_at_once() {
    let dir = folder();
    let engine = Engine::start(config(dir.join("nothing-here"), &dir), observer(&dir));
    assert!(matches!(next(&engine), Reply::Gone(_)));
}

#[test]
fn a_model_that_never_loads_is_given_up() {
    let dir = folder();
    let mut c = config(recognizer(&dir, "exec sleep 30"), &dir);
    c.ready_timeout = Duration::from_millis(300);
    let engine = Engine::start(c, observer(&dir));
    match next(&engine) {
        Reply::Gone(reason) => assert!(reason.contains("get ready"), "{reason}"),
        _ => panic!("expected Gone"),
    }
}

#[test]
fn a_program_that_stops_answering_is_given_up() {
    let dir = folder();
    let mut c = config(recognizer(&dir, "echo READY\nexec sleep 30"), &dir);
    c.answer_timeout = Duration::from_millis(300);
    let engine = Engine::start(c, observer(&dir));
    assert!(matches!(next(&engine), Reply::Ready));
    engine.recognize(1, "/tmp/a.wav".into());
    match next(&engine) {
        Reply::Gone(reason) => assert!(reason.contains("answer"), "{reason}"),
        _ => panic!("expected Gone"),
    }
}

#[test]
fn a_program_that_dies_after_ready_is_gone() {
    let dir = folder();
    let engine = Engine::start(
        config(recognizer(&dir, "echo READY\nread line\nexit 3"), &dir),
        observer(&dir),
    );
    assert!(matches!(next(&engine), Reply::Ready));
    engine.recognize(1, "/tmp/a.wav".into());
    assert!(matches!(next(&engine), Reply::Gone(_)));
}

#[test]
fn a_model_that_fails_to_load_is_gone() {
    let dir = folder();
    let engine = Engine::start(
        config(
            recognizer(&dir, "echo 'ERR model failed to load'\nexit 1"),
            &dir,
        ),
        observer(&dir),
    );
    assert!(matches!(next(&engine), Reply::Gone(_)));
}

#[test]
fn only_exact_ok_and_err_lines_answer() {
    assert!(matches!(answer(1, "OK hello"), Some(Reply::Heard { .. })));
    assert!(matches!(answer(1, "OK"), Some(Reply::Heard { .. })));
    assert!(matches!(answer(1, "ERR no"), Some(Reply::Failed { .. })));
    assert!(answer(1, "OKAY").is_none());
    assert!(answer(1, "READY").is_none());
    assert!(answer(1, "").is_none());
}
