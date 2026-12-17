//! Voice Search, the parts that touch the player: the speech recognizer program and its model
//! files, and the microphone. The matching and the flow are in Reborn's core and app.
mod download;
mod engine;
mod recorder;

pub use download::{tidy as tidy_download, Download, Settings as DownloadSettings};
pub use engine::{Config, Engine, Reply, ANSWER_TIMEOUT, READY_TIMEOUT};
pub use recorder::{MicError, Recorder};
use std::path::{Path, PathBuf};

/// Where the speech model and the downloaded recognizer program live.
pub const FOLDER: &str = "/data/system/voice";
/// The model's folder in `FOLDER`. The English version of Voice Search keeps its model in `model`
/// and its program as `y2-asr`: they are left alone, so both versions work on one player.
pub const MODEL_DIR: &str = "model-any";
/// The files of the model (ZIPA small, any language).
pub const MODEL_FILES: [&str; 2] = ["model.int8.onnx", "tokens.txt"];
/// The recognizer program is looked for in this order. Its name carries the build that loads this
/// model: an older build would be started with a model it cannot read.
const PROGRAMS: [&str; 2] = ["/usr/bin/y2-asr-2", "/data/system/voice/y2-asr-2"];

/// The recognizer program, if it is installed.
pub fn program() -> Option<PathBuf> {
    PROGRAMS.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// The model folder when all its files are in it.
pub fn model_folder() -> Option<PathBuf> {
    let dir = Path::new(FOLDER).join(MODEL_DIR);
    MODEL_FILES
        .iter()
        .all(|f| dir.join(f).is_file())
        .then_some(dir)
}
