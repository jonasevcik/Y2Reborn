//! The microphone for Voice Search: `arecord` records 16 kHz mono from the player's built-in
//! microphone (ALSA card Y2Audio, device 3) while the button is held.
//!
//! `arecord` is already in the image; running it keeps ALSA capture out of Reborn's own native
//! code and out of the ratchet's `unsafe` count, and what it records is what the Y2Linux
//! microphone page measured. FM radio's capture shares the chip's interrupt: while it records,
//! opening the microphone fails with "busy", so the radio is paused before the microphone is
//! opened.
use reborn_core::voice_audio::{MAX_SECONDS, POP_MS, SAMPLE_RATE};
use std::{
    io::Read,
    process::{Child, Command, Stdio},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const PROGRAM: &str = "arecord";
/// The microphone of the Y2Audio card (`hw:0,3`, "Y2 Mic Capture").
const DEVICE: &str = "hw:Y2Audio,3";
/// Cut after the end of the listening sound as well: its echo in the room.
const AFTER_SOUND: Duration = Duration::from_millis(50);

#[derive(Debug, PartialEq, Eq)]
pub enum MicError {
    /// Something else records (FM radio) or opens it.
    Busy,
    /// No microphone, or the recorder program could not run.
    Missing(String),
    /// The button was released before anything useful was recorded.
    TooShort,
}

pub struct Recorder {
    /// Just before the recorder program started: its first sample is a little later.
    started: Instant,
    child: Child,
    pcm: Option<JoinHandle<Vec<u8>>>,
    errors: Option<JoinHandle<String>>,
}

impl Recorder {
    /// Starts recording from the player's microphone.
    pub fn open() -> Result<Self, MicError> {
        Self::start(PROGRAM, DEVICE)
    }

    /// Starts recording with `program` from `device`; it ends by itself after `MAX_SECONDS`.
    pub fn start(program: &str, device: &str) -> Result<Self, MicError> {
        let started = Instant::now();
        let mut child = Command::new(program)
            .args([
                "-q", "-D", device, "-t", "raw", "-f", "S16_LE", "-c", "1", "-r",
            ])
            .arg(SAMPLE_RATE.to_string())
            .args(["-d", &MAX_SECONDS.to_string(), "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| MicError::Missing(format!("cannot run {program}: {e}")))?;
        let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(MicError::Missing("recorder has no pipes".into()));
        };
        let pcm = thread::Builder::new()
            .name("voice-pcm".into())
            .spawn(move || {
                let mut bytes = Vec::new();
                let _ = stdout.read_to_end(&mut bytes);
                bytes
            });
        let errors = thread::Builder::new()
            .name("voice-mic-err".into())
            .spawn(move || {
                let mut text = String::new();
                let _ = stderr.read_to_string(&mut text);
                text
            });
        match (pcm, errors) {
            (Ok(pcm), Ok(errors)) => Ok(Recorder {
                started,
                child,
                pcm: Some(pcm),
                errors: Some(errors),
            }),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                Err(MicError::Missing("cannot start the readers".into()))
            }
        }
    }

    /// The recorder program has ended: after `MAX_SECONDS`, or because the microphone failed.
    pub fn ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// Stops recording and returns what was recorded, without the pop of the microphone switching
    /// on, and without the listening sound the player played meanwhile, which is heard until
    /// `sound_until`. Counting from the program's start cuts a little more than the sound, never
    /// less.
    pub fn finish(mut self, sound_until: Option<Instant>) -> Result<Vec<i16>, MicError> {
        let finished = matches!(self.child.try_wait(), Ok(Some(status)) if status.success());
        if !finished {
            // Whatever the program already wrote is in the pipe; the last few milliseconds in its
            // own buffer are lost, which the margin around the speech makes no difference to.
            let _ = self.child.kill();
        }
        let status = self.child.wait();
        let bytes = self
            .pcm
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or_default();
        let errors = self
            .errors
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or_default();
        let failed = !finished && matches!(&status, Ok(s) if s.code().is_some_and(|c| c != 0));
        if failed {
            return Err(mic_error(&errors));
        }
        if bytes.len() < 2 * (SAMPLE_RATE as usize) / 10 {
            // A recorder that failed says so on stderr; silence on both is only a quick release.
            return Err(if errors.trim().is_empty() {
                MicError::TooShort
            } else {
                mic_error(&errors)
            });
        }
        let pop = (SAMPLE_RATE * POP_MS / 1000) as usize;
        let sound = sound_until.map_or(0, |until| {
            let heard = (until + AFTER_SOUND).saturating_duration_since(self.started);
            usize::try_from(heard.as_millis() * u128::from(SAMPLE_RATE) / 1000)
                .unwrap_or(usize::MAX)
        });
        Ok(bytes
            .as_chunks::<2>()
            .0
            .iter()
            .skip(pop.max(sound))
            .map(|b| i16::from_le_bytes(*b))
            .collect())
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        // A recording that is never finished (the app stops) must not keep the microphone open.
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn mic_error(errors: &str) -> MicError {
    if errors.to_ascii_lowercase().contains("busy") {
        MicError::Busy
    } else {
        let line = errors.lines().next().unwrap_or("no sound recorded");
        MicError::Missing(line.trim().to_string())
    }
}

#[cfg(test)]
#[path = "recorder_tests.rs"]
mod tests;
