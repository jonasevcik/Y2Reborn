//! The downloads of Voice Search. The image carries neither the speech model (71 MB) nor the
//! recognizer program (26 MB): when Voice Search is turned on for the first time the player
//! fetches what is missing over HTTPS with `curl`, program first. Everything is checked against the
//! sha256 pinned here before it is put in place. The model is an archive: unpacked, every file
//! checked again, and only then its folder is put in place. A download that is canceled, fails or
//! does not match leaves what was there before untouched.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// The model: ZIPA small (CC BY 4.0), its two files unchanged from sherpa-onnx's package with a
/// licence beside them, packed by Reborn `tools/voice/make_model.py` (sherpa-onnx's package has
/// no licence file, and it was replaced once under the same name). Published with the recognizer
/// in the fork's release `y2-asr-2` (2026-12-17).
const URL: &str =
    "https://github.com/jonasevcik/Y2Linux/releases/download/y2-asr-2/zipa-small-int8.tar.bz2";
const ARCHIVE_SIZE: u64 = 57_029_609;
const ARCHIVE_SHA256: &str = "0f4c4f86ad2bf2d371ccfa9cf83c24320a2159b8b400d36e45ecf5db7e52a1e9";
/// The folder in the archive.
const INSIDE: &str = "zipa-small-int8";
/// What is kept of the archive, with the sha256 of each file. The licence travels with the model.
const FILES: [(&str, &str); 3] = [
    (
        "model.int8.onnx",
        "d22fa851fccab37d19dd04f3adf40bbccd984cba66efffbe1d29c431ce24e61a",
    ),
    (
        "tokens.txt",
        "f8e042a0c9130532b22d03ec7cae2f75a23fbec70c450c31a8efb51787b2b8fe",
    ),
    (
        "LICENSE",
        "b1124de22b2947694b46b5a8ca186e9f6fb59644413fc6d417a1998c73117e98",
    ),
];
/// The unpacked files, in bytes.
const MODEL_BYTES: u64 = 70_677_867 + 769 + 19_551;
/// The recognizer program: one file, built from Y2Linux `tools/asr` (sherpa-onnx with ONNX Runtime,
/// static). The build is not reproducible: the hash names the build in the release, the one
/// tested on a player (2026-12-17).
const PROGRAM_URL: &str =
    "https://github.com/jonasevcik/Y2Linux/releases/download/y2-asr-2/y2-asr-2";
const PROGRAM_SIZE: u64 = 26_242_628;
const PROGRAM_SHA256: &str = "1a1e0a0f1df5b944d8775175f69984036faf97f014f3ef88058e8263edc62dc5";
/// Its name in the voice folder.
const PROGRAM_FILE: &str = "y2-asr-2";
/// What the English version of Voice Search kept in the voice folder: its model (44 MB), the
/// leftovers of its installs and its program (26 MB). Nothing reads them any more.
const ENGLISH_DIRS: [&str; 3] = ["model", "model.new", "model.old"];
const ENGLISH_PROGRAM: &str = "y2-asr";
/// Room kept free besides what a download holds at its fullest (the program, the archive and the
/// unpacked files at once): the data partition also holds the library's records.
const SPARE: u64 = 16_000_000;
const CURL: &str = "/usr/bin/curl";
/// Each download, and the unpacking, is stopped after this.
const DOWNLOAD_LIMIT: Duration = Duration::from_secs(30 * 60);
const UNPACK_LIMIT: Duration = Duration::from_secs(5 * 60);
/// The download is this much of the progress; checking and unpacking take the rest.
const DOWNLOAD_PERCENT: u64 = 90;
/// With both to fetch, the program (26 of the 83 MB) is this much of the progress.
const PROGRAM_SHARE: u64 = 31;

/// The recognizer program to fetch.
#[derive(Clone)]
pub struct Program {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// What a download needs; `Settings::real` is the real thing on the player, tests use their own.
#[derive(Clone)]
pub struct Settings {
    /// Where the program and the model's folder go, and the scratch folder beside them.
    pub folder: PathBuf,
    pub curl: String,
    /// The recognizer program, when it is missing: fetched first.
    pub program: Option<Program>,
    /// The model, when it is missing.
    pub model: bool,
    pub url: String,
    pub archive_size: u64,
    pub archive_sha256: String,
    pub inside: String,
    pub files: Vec<(String, String)>,
    /// Free bytes the download needs before it starts; 0 does not look.
    pub needed: u64,
}

impl Settings {
    /// What is wanted of the real downloads: the program and/or the model.
    pub fn real(program: bool, model: bool) -> Self {
        Settings {
            folder: PathBuf::from(super::FOLDER),
            curl: CURL.into(),
            program: program.then(|| Program {
                url: PROGRAM_URL.into(),
                size: PROGRAM_SIZE,
                sha256: PROGRAM_SHA256.into(),
            }),
            model,
            url: URL.into(),
            archive_size: ARCHIVE_SIZE,
            archive_sha256: ARCHIVE_SHA256.into(),
            inside: INSIDE.into(),
            files: FILES
                .iter()
                .map(|&(n, h)| (n.to_owned(), h.to_owned()))
                .collect(),
            needed: if program { PROGRAM_SIZE } else { 0 }
                + if model { ARCHIVE_SIZE + MODEL_BYTES } else { 0 }
                + SPARE,
        }
    }
}

/// The model's folder, the one it is staged in, and the one it was before an install.
fn model_dirs(folder: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let name = super::MODEL_DIR;
    (
        folder.join(name),
        folder.join(format!("{name}.new")),
        folder.join(format!("{name}.old")),
    )
}

/// A download in the background.
pub struct Download {
    percent: Arc<AtomicU8>,
    cancel: Arc<AtomicBool>,
    done: Receiver<Result<(), String>>,
}

impl Download {
    pub fn start(settings: Settings) -> io::Result<Download> {
        let percent = Arc::new(AtomicU8::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, done) = channel();
        let job = Job {
            settings,
            percent: Arc::clone(&percent),
            cancel: Arc::clone(&cancel),
        };
        thread::Builder::new()
            .name("voice-download".into())
            .spawn(move || {
                let result = job.run();
                job.clean();
                let _ = tx.send(result);
            })?;
        Ok(Download {
            percent,
            cancel,
            done,
        })
    }

    pub fn percent(&self) -> u8 {
        self.percent.load(Ordering::Relaxed)
    }

    /// The end of the download, once: it is in place, or why not.
    pub fn finished(&self) -> Option<Result<(), String>> {
        match self.done.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Some(Err("the download stopped".into()))
            }
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// What a download left in `folder` when the app stopped in the middle of it, and the English
/// version's files. Nothing is running then: call it before the first download.
pub fn tidy(settings: &Settings) {
    let folder = &settings.folder;
    let (model, staged, old) = model_dirs(folder);
    // Stopped between the two renames of an install: the model before comes back.
    if !model.exists() && old.exists() {
        let _ = fs::rename(&old, &model);
    }
    let _ = fs::remove_dir_all(folder.join("download"));
    let _ = fs::remove_dir_all(staged);
    let _ = fs::remove_dir_all(old);
    for dir in ENGLISH_DIRS {
        let _ = fs::remove_dir_all(folder.join(dir));
    }
    let _ = fs::remove_file(folder.join(ENGLISH_PROGRAM));
}

struct Job {
    settings: Settings,
    percent: Arc<AtomicU8>,
    cancel: Arc<AtomicBool>,
}

const CANCELED: &str = "canceled";

impl Job {
    fn scratch(&self) -> PathBuf {
        self.settings.folder.join("download")
    }

    fn clean(&self) {
        let _ = fs::remove_dir_all(self.scratch());
        let _ = fs::remove_dir_all(model_dirs(&self.settings.folder).1);
    }

    /// `part` percent of the way through the stretch `window` of the whole progress.
    fn set(&self, window: (u64, u64), part: u64) {
        let (from, to) = window;
        let percent = from + to.saturating_sub(from) * part.min(100) / 100;
        self.percent
            .store(percent.min(100) as u8, Ordering::Relaxed);
    }

    fn canceled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn run(&self) -> Result<(), String> {
        let s = &self.settings;
        self.room()?;
        let scratch = self.scratch();
        let _ = fs::remove_dir_all(&scratch);
        fs::create_dir_all(&scratch).map_err(|e| format!("no room for the download: {e}"))?;
        // Progress is shared by size: the program is a third of the two.
        let (program_end, model_start) = match (&s.program, s.model) {
            (Some(_), true) => (PROGRAM_SHARE, PROGRAM_SHARE),
            _ => (100, 0),
        };
        if let Some(program) = &s.program {
            self.install_program(program, &scratch, program_end)?;
        }
        if s.model {
            self.install_model(&scratch, model_start)?;
        }
        Ok(())
    }

    /// Whether the data partition has room for the download at its fullest. Asked of the voice
    /// folder, or of the nearest folder above it that is there yet.
    fn room(&self) -> Result<(), String> {
        let s = &self.settings;
        if s.needed == 0 {
            return Ok(());
        }
        let Some(there) = s.folder.ancestors().find(|p| p.is_dir()) else {
            return Ok(());
        };
        let free = crate::native::free_bytes(there)?;
        if free < s.needed {
            let mb = |b: u64| b.div_ceil(1_000_000);
            return Err(format!(
                "not enough space: {} MB free, {} MB needed",
                mb(free),
                mb(s.needed)
            ));
        }
        Ok(())
    }

    /// The program: fetched, checked, made executable and moved into the voice folder in one rename,
    /// so a program that is there is a whole one.
    fn install_program(&self, program: &Program, scratch: &Path, end: u64) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;
        let s = &self.settings;
        let file = scratch.join(PROGRAM_FILE);
        self.fetch(&program.url, program.size, &file, (0, end))?;
        self.set((0, end), DOWNLOAD_PERCENT);
        if sha256(&file)? != program.sha256 {
            return Err("the download is not the recognizer that was expected".into());
        }
        if self.canceled() {
            return Err(CANCELED.into());
        }
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{PROGRAM_FILE}: {e}"))?;
        fs::File::open(&file)
            .and_then(|f| f.sync_all())
            .map_err(|e| format!("{PROGRAM_FILE}: {e}"))?;
        fs::rename(&file, s.folder.join(PROGRAM_FILE))
            .map_err(|e| format!("{PROGRAM_FILE}: {e}"))?;
        if let Ok(dir) = fs::File::open(&s.folder) {
            let _ = dir.sync_all();
        }
        self.set((0, end), 100);
        Ok(())
    }

    fn install_model(&self, scratch: &Path, start: u64) -> Result<(), String> {
        let s = &self.settings;
        let window = (start, 100);
        let archive = scratch.join("model.tar.bz2");
        self.fetch(&s.url, s.archive_size, &archive, window)?;
        self.set(window, DOWNLOAD_PERCENT);
        if sha256(&archive)? != s.archive_sha256 {
            return Err("the download is not the model that was expected".into());
        }
        self.set(window, DOWNLOAD_PERCENT + 3);
        let unpacked = scratch.join("unpacked");
        fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
        self.unpack(&archive, &unpacked)?;
        self.set(window, DOWNLOAD_PERCENT + 7);
        // The archive is not needed any more: room for the files.
        let _ = fs::remove_file(&archive);
        let (model, staged, old) = model_dirs(&s.folder);
        let _ = fs::remove_dir_all(&staged);
        fs::create_dir_all(&staged).map_err(|e| e.to_string())?;
        for (name, hash) in &s.files {
            let from = unpacked.join(&s.inside).join(name);
            if sha256(&from)? != *hash {
                return Err(format!("{name} is not the file that was expected"));
            }
            fs::rename(&from, staged.join(name)).map_err(|e| format!("{name}: {e}"))?;
        }
        if self.canceled() {
            return Err(CANCELED.into());
        }
        // The files are on disk before they replace the model: a power cut cannot leave names
        // with no content.
        for (name, _) in &s.files {
            fs::File::open(staged.join(name))
                .and_then(|f| f.sync_all())
                .map_err(|e| format!("{name}: {e}"))?;
        }
        if let Ok(dir) = fs::File::open(&staged) {
            let _ = dir.sync_all();
        }
        let _ = fs::remove_dir_all(&old);
        let had = fs::rename(&model, &old).is_ok();
        if let Err(e) = fs::rename(&staged, &model) {
            // The model there before comes back.
            if had {
                let _ = fs::rename(&old, &model);
            }
            return Err(e.to_string());
        }
        let _ = fs::remove_dir_all(&old);
        self.set(window, 100);
        Ok(())
    }

    /// curl writes the file; its size drives the progress.
    fn fetch(
        &self,
        url: &str,
        size: u64,
        archive: &Path,
        window: (u64, u64),
    ) -> Result<(), String> {
        let s = &self.settings;
        let mut child = Command::new(&s.curl)
            .args(["--fail", "--location", "--silent", "--show-error"])
            .args(["--proto", "=https", "--proto-redir", "=https", "--tlsv1.2"])
            .args(["--connect-timeout", "20", "--retry", "2"])
            // Never more than the file was pinned at (and a little room).
            .arg("--max-filesize")
            .arg((size + (1 << 20)).to_string())
            .arg("--output")
            .arg(archive)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("curl: {e}"))?;
        let started = Instant::now();
        loop {
            if self.canceled() {
                stop(&mut child);
                return Err(CANCELED.into());
            }
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => {
                    let mut text = String::new();
                    if let Some(mut err) = child.stderr.take() {
                        let _ = io::Read::read_to_string(&mut err, &mut text);
                    }
                    let why = text.lines().last().unwrap_or("").trim();
                    return Err(format!("download failed ({status}): {why}"));
                }
                Ok(None) => {}
                Err(e) => return Err(e.to_string()),
            }
            if started.elapsed() > DOWNLOAD_LIMIT {
                stop(&mut child);
                return Err("the download took too long".into());
            }
            let got = fs::metadata(archive).map_or(0, |m| m.len());
            self.set(window, got.saturating_mul(DOWNLOAD_PERCENT) / size.max(1));
            thread::sleep(Duration::from_millis(200));
        }
    }

    /// `bzcat | tar -x`: the player's BusyBox tar cannot read bzip2 itself.
    fn unpack(&self, archive: &Path, into: &Path) -> Result<(), String> {
        let mut cat = Command::new("bzcat")
            .arg(archive)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("bzcat: {e}"))?;
        let feed = cat
            .stdout
            .take()
            .map(Stdio::from)
            .unwrap_or_else(Stdio::null);
        let mut tar = match Command::new("tar")
            .args(["-xf", "-", "-C"])
            .arg(into)
            .stdin(feed)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(tar) => tar,
            Err(e) => {
                stop(&mut cat);
                return Err(format!("tar: {e}"));
            }
        };
        let started = Instant::now();
        loop {
            if self.canceled() {
                stop(&mut tar);
                stop(&mut cat);
                return Err(CANCELED.into());
            }
            match tar.try_wait() {
                Ok(Some(status)) => {
                    // Whole data is vouched for by the archive hash checked before and the hash of
                    // every file after; bzcat may get a broken pipe once tar has what it needs.
                    stop(&mut cat);
                    return if status.success() {
                        Ok(())
                    } else {
                        Err(format!("the archive did not unpack ({status})"))
                    };
                }
                Ok(None) => {}
                Err(e) => {
                    stop(&mut cat);
                    return Err(e.to_string());
                }
            }
            if started.elapsed() > UNPACK_LIMIT {
                stop(&mut tar);
                stop(&mut cat);
                return Err("unpacking took too long".into());
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// The sha256 of a file, as `sha256sum` prints it.
fn sha256(path: &Path) -> Result<String, String> {
    let out = Command::new("sha256sum")
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("sha256sum: {e}"))?;
    if !out.status.success() {
        return Err(format!("{} cannot be read", path.display()));
    }
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .map(str::to_owned)
        .ok_or_else(|| "sha256sum gave no answer".to_owned())
}

#[cfg(test)]
#[path = "download_tests.rs"]
mod tests;
