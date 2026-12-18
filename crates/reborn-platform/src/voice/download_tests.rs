use super::*;
use std::sync::atomic::AtomicU64;

static NEXT: AtomicU64 = AtomicU64::new(0);
const MODEL: &str = "model-any";
const STAGED: &str = "model-any.new";
const OLD: &str = "model-any.old";

fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "reborn-voice-download-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A small archive laid out like the model's, and the settings that expect exactly it.
fn model(folder: &Path, curl_body: &dyn Fn(&Path) -> String) -> Settings {
    use std::os::unix::fs::PermissionsExt;
    let stock = folder.join("stock");
    let inside = stock.join("inside");
    fs::create_dir_all(&inside).unwrap();
    let names = ["model.int8.onnx", "tokens.txt", "LICENSE"];
    for name in names {
        fs::write(inside.join(name), format!("content of {name}")).unwrap();
    }
    let archive = folder.join("fixture.tar.bz2");
    let status = Command::new("tar")
        .arg("-cjf")
        .arg(&archive)
        .arg("-C")
        .arg(&stock)
        .arg("inside")
        .status()
        .unwrap();
    assert!(status.success());
    let curl = folder.join("fake-curl");
    fs::write(&curl, format!("#!/bin/sh\n{}\n", curl_body(&archive))).unwrap();
    fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
    Settings {
        folder: folder.join("voice"),
        curl: curl.display().to_string(),
        program: None,
        model: true,
        url: "https://example.org/model.tar.bz2".into(),
        archive_size: fs::metadata(&archive).unwrap().len(),
        archive_sha256: sha256(&archive).unwrap(),
        inside: "inside".into(),
        files: names
            .iter()
            .map(|n| (n.to_string(), sha256(&inside.join(n)).unwrap()))
            .collect(),
        needed: 0,
    }
}

/// What a fake curl does to put the archive where `--output` says.
fn copies(archive: &Path) -> String {
    format!(
        "while [ $# -gt 0 ]; do [ \"$1\" = --output ] && out=\"$2\"; shift; done\ncp '{}' \"$out\"",
        archive.display()
    )
}

/// A fake curl that serves the program for its URL and the archive for any other.
fn serves(program: &Path, archive: &Path) -> String {
    format!(
        concat!(
            "while [ $# -gt 0 ]; do [ \"$1\" = --output ] && out=\"$2\"; last=\"$1\"; shift; done\n",
            "case \"$last\" in */y2-asr) cp '{}' \"$out\" ;; *) cp '{}' \"$out\" ;; esac"
        ),
        program.display(),
        archive.display()
    )
}

/// The recognizer program of a test: a small script, and the settings that expect exactly it.
fn with_program(root: &Path) -> (Settings, PathBuf) {
    let program = root.join("served-y2-asr");
    fs::write(&program, "#!/bin/sh\necho READY\n").unwrap();
    let mut settings = model(root, &|a| serves(&program, a));
    settings.program = Some(Program {
        url: "https://example.org/y2-asr".into(),
        size: fs::metadata(&program).unwrap().len(),
        sha256: sha256(&program).unwrap(),
    });
    (settings, program)
}

fn wait(download: &Download) -> Result<(), String> {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(result) = download.finished() {
            return result;
        }
        assert!(Instant::now() < until, "the download did not end");
        thread::sleep(Duration::from_millis(20));
    }
}

fn old_model(settings: &Settings) -> PathBuf {
    let dir = settings.folder.join(MODEL);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("tokens.txt"), "the model before").unwrap();
    dir
}

#[test]
fn the_model_is_checked_unpacked_and_put_in_place() {
    let root = folder();
    let settings = model(&root, &copies);
    let download = Download::start(settings.clone()).unwrap();
    wait(&download).unwrap();
    assert_eq!(download.percent(), 100);
    let dir = settings.folder.join(MODEL);
    for (name, _) in &settings.files {
        assert_eq!(
            fs::read_to_string(dir.join(name)).unwrap(),
            format!("content of {name}")
        );
    }
    assert!(
        !settings.folder.join("download").exists(),
        "scratch is gone"
    );
    assert!(!settings.folder.join(STAGED).exists());
}

#[test]
fn a_model_that_replaces_an_old_one_leaves_nothing_of_it() {
    let root = folder();
    let settings = model(&root, &copies);
    let dir = old_model(&settings);
    fs::write(dir.join("stale.bin"), "x").unwrap();
    wait(&Download::start(settings).unwrap()).unwrap();
    assert!(!dir.join("stale.bin").exists());
    assert_eq!(
        fs::read_to_string(dir.join("tokens.txt")).unwrap(),
        "content of tokens.txt"
    );
}

#[test]
fn an_archive_that_is_not_the_model_is_refused_and_the_old_model_stays() {
    let root = folder();
    let mut settings = model(&root, &copies);
    settings.archive_sha256 = "0".repeat(64);
    let dir = old_model(&settings);
    let err = wait(&Download::start(settings.clone()).unwrap()).unwrap_err();
    assert!(err.contains("not the model"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.join("tokens.txt")).unwrap(),
        "the model before"
    );
    assert!(!settings.folder.join("download").exists());
}

#[test]
fn a_file_that_is_not_the_expected_one_is_refused() {
    let root = folder();
    let mut settings = model(&root, &copies);
    settings.files[1].1 = "f".repeat(64);
    let dir = old_model(&settings);
    let err = wait(&Download::start(settings.clone()).unwrap()).unwrap_err();
    assert!(err.contains("tokens.txt"), "{err}");
    assert_eq!(
        fs::read_to_string(dir.join("tokens.txt")).unwrap(),
        "the model before"
    );
    assert!(!settings.folder.join(STAGED).exists());
}

#[test]
fn a_failed_download_says_why() {
    let root = folder();
    let failing = "echo 'curl: (22) The requested URL returned error: 404' >&2\nexit 22";
    let settings = model(&root, &|_| failing.to_owned());
    let err = wait(&Download::start(settings).unwrap()).unwrap_err();
    assert!(err.contains("404"), "{err}");
}

#[test]
fn a_missing_curl_is_an_error_not_a_hang() {
    let root = folder();
    let mut settings = model(&root, &copies);
    settings.curl = root.join("no-such-curl").display().to_string();
    let err = wait(&Download::start(settings).unwrap()).unwrap_err();
    assert!(err.starts_with("curl:"), "{err}");
}

#[test]
fn a_canceled_download_stops_curl_and_cleans_up() {
    let root = folder();
    let settings = model(&root, &|_| "exec sleep 30".to_owned());
    let dir = old_model(&settings);
    let download = Download::start(settings.clone()).unwrap();
    thread::sleep(Duration::from_millis(400));
    assert!(download.finished().is_none());
    download.cancel();
    assert_eq!(wait(&download).unwrap_err(), "canceled");
    assert!(!settings.folder.join("download").exists());
    assert!(dir.join("tokens.txt").is_file());
}

#[test]
fn what_a_stopped_download_left_is_tidied_and_an_interrupted_install_is_undone() {
    let root = folder();
    let settings = model(&root, &copies);
    fs::create_dir_all(settings.folder.join("download")).unwrap();
    fs::create_dir_all(settings.folder.join(STAGED)).unwrap();
    // Stopped between the two renames: only the old model is left, under its other name.
    let old = settings.folder.join(OLD);
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("tokens.txt"), "the model before").unwrap();
    tidy(&settings);
    assert!(!settings.folder.join("download").exists());
    assert!(!settings.folder.join(STAGED).exists());
    assert!(!old.exists());
    assert_eq!(
        fs::read_to_string(settings.folder.join(MODEL).join("tokens.txt")).unwrap(),
        "the model before"
    );
    // A model that is there stays, whatever else is lying around.
    fs::create_dir_all(&old).unwrap();
    tidy(&settings);
    assert!(settings.folder.join(MODEL).join("tokens.txt").is_file() && !old.exists());
}

#[test]
fn the_program_comes_first_is_checked_and_made_executable() {
    use std::os::unix::fs::PermissionsExt;
    let root = folder();
    let (settings, program) = with_program(&root);
    let download = Download::start(settings.clone()).unwrap();
    wait(&download).unwrap();
    assert_eq!(download.percent(), 100);
    let installed = settings.folder.join(PROGRAM_FILE);
    assert_eq!(
        fs::read(&installed).unwrap(),
        fs::read(&program).unwrap(),
        "the program is whole"
    );
    assert_eq!(
        fs::metadata(&installed).unwrap().permissions().mode() & 0o777,
        0o755
    );
    // And the model came after it.
    assert!(settings.folder.join(MODEL).join("tokens.txt").is_file());
    assert!(!settings.folder.join("download").exists());
}

#[test]
fn only_the_program_is_fetched_when_the_model_is_there() {
    let root = folder();
    let (mut settings, _) = with_program(&root);
    settings.model = false;
    let dir = old_model(&settings);
    let download = Download::start(settings.clone()).unwrap();
    wait(&download).unwrap();
    assert_eq!(download.percent(), 100);
    assert!(settings.folder.join(PROGRAM_FILE).is_file());
    assert_eq!(
        fs::read_to_string(dir.join("tokens.txt")).unwrap(),
        "the model before"
    );
}

#[test]
fn a_program_that_is_not_the_expected_one_is_refused_and_nothing_follows() {
    let root = folder();
    let (mut settings, _) = with_program(&root);
    settings.program.as_mut().unwrap().sha256 = "0".repeat(64);
    let err = wait(&Download::start(settings.clone()).unwrap()).unwrap_err();
    assert!(err.contains("not the recognizer"), "{err}");
    assert!(!settings.folder.join(PROGRAM_FILE).exists());
    assert!(!settings.folder.join(MODEL).exists(), "no model after it");
    assert!(!settings.folder.join("download").exists());
}

#[test]
fn a_failed_model_leaves_the_program_in_place() {
    let root = folder();
    let (mut settings, _) = with_program(&root);
    settings.archive_sha256 = "0".repeat(64);
    let err = wait(&Download::start(settings.clone()).unwrap()).unwrap_err();
    assert!(err.contains("not the model"), "{err}");
    assert!(settings.folder.join(PROGRAM_FILE).is_file());
}

#[test]
fn a_program_that_replaces_another_is_replaced_whole() {
    let root = folder();
    let (settings, program) = with_program(&root);
    fs::create_dir_all(&settings.folder).unwrap();
    fs::write(settings.folder.join(PROGRAM_FILE), "the program before").unwrap();
    // The download of a wrong file leaves the old one alone.
    let mut wrong = settings.clone();
    wrong.program.as_mut().unwrap().sha256 = "f".repeat(64);
    assert!(wait(&Download::start(wrong).unwrap()).is_err());
    assert_eq!(
        fs::read_to_string(settings.folder.join(PROGRAM_FILE)).unwrap(),
        "the program before"
    );
    wait(&Download::start(settings.clone()).unwrap()).unwrap();
    assert_eq!(
        fs::read(settings.folder.join(PROGRAM_FILE)).unwrap(),
        fs::read(&program).unwrap()
    );
}

#[test]
fn a_canceled_program_download_leaves_no_program() {
    let root = folder();
    let (mut settings, _) = with_program(&root);
    settings.curl = root.join("slow-curl").display().to_string();
    fs::write(&settings.curl, "#!/bin/sh\nexec sleep 30\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&settings.curl, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let download = Download::start(settings.clone()).unwrap();
    thread::sleep(Duration::from_millis(400));
    download.cancel();
    assert_eq!(wait(&download).unwrap_err(), "canceled");
    assert!(!settings.folder.join(PROGRAM_FILE).exists());
    assert!(!settings.folder.join("download").exists());
}

#[test]
fn the_progress_is_shared_by_size_and_never_goes_back() {
    let root = folder();
    let (settings, _) = with_program(&root);
    let download = Download::start(settings).unwrap();
    let mut last = 0;
    let until = Instant::now() + Duration::from_secs(30);
    while download.finished().is_none() {
        let now = download.percent();
        assert!(now >= last, "{now} after {last}");
        last = now;
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(download.percent(), 100);
}

#[test]
fn a_full_partition_is_said_before_anything_is_fetched() {
    let root = folder();
    let mut settings = model(&root, &copies);
    settings.needed = u64::MAX;
    let err = wait(&Download::start(settings.clone()).unwrap()).unwrap_err();
    assert!(err.starts_with("not enough space: "), "{err}");
    assert!(err.ends_with(" MB needed"), "{err}");
    assert!(!settings.folder.join(MODEL).exists());
    assert!(!settings.folder.join("download").exists());
    // Asked of the nearest folder there: the voice folder is not made yet.
    settings.needed = 1;
    assert_eq!(wait(&Download::start(settings).unwrap()), Ok(()));
}

#[test]
fn the_real_download_asks_for_room_for_what_it_holds_at_once() {
    let mb = |b: u64| b / 1_000_000;
    // Program, archive and unpacked files, and the spare room.
    assert_eq!(mb(Settings::real(true, true).needed), 169);
    assert_eq!(mb(Settings::real(false, true).needed), 143);
    assert_eq!(mb(Settings::real(true, false).needed), 42);
}

#[test]
fn the_english_versions_files_are_deleted_and_this_model_stays() {
    let root = folder();
    let settings = model(&root, &copies);
    assert_eq!(wait(&Download::start(settings.clone()).unwrap()), Ok(()));
    for dir in ["model", "model.new", "model.old"] {
        let english = settings.folder.join(dir);
        fs::create_dir_all(&english).unwrap();
        fs::write(english.join("tokens.txt"), "English").unwrap();
    }
    fs::write(settings.folder.join("y2-asr"), "English recognizer").unwrap();
    fs::write(settings.folder.join("y2-asr-2"), "this recognizer").unwrap();
    tidy(&settings);
    for name in ["model", "model.new", "model.old", "y2-asr"] {
        assert!(!settings.folder.join(name).exists(), "{name} is gone");
    }
    assert!(settings.folder.join("y2-asr-2").is_file());
    assert!(settings
        .folder
        .join(MODEL)
        .join("model.int8.onnx")
        .is_file());
}
