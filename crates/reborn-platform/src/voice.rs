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
/// The files of the model (Moonshine tiny, English).
pub const MODEL_FILES: [&str; 3] = [
    "encoder_model.ort",
    "decoder_model_merged.ort",
    "tokens.txt",
];
/// The recognizer program is looked for in this order.
const PROGRAMS: [&str; 2] = ["/usr/bin/y2-asr", "/data/system/voice/y2-asr"];

/// The recognizer program, if it is installed.
pub fn program() -> Option<PathBuf> {
    PROGRAMS.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// The model folder when all its files are in it.
pub fn model_folder() -> Option<PathBuf> {
    let dir = Path::new(FOLDER).join("model");
    MODEL_FILES
        .iter()
        .all(|f| dir.join(f).is_file())
        .then_some(dir)
}
