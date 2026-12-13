//! Voice Search: hold the button, say "Artist, Song", release, and it plays.
//!
//! While the button is held the microphone records (`reborn_platform::voice`), the music is
//! paused (the speaker is next to the microphone, and FM radio's capture would keep the
//! microphone busy). On release the recording is cut to the speech (`reborn_core::voice_audio`),
//! handed to the speech recognizer that stays loaded in the background
//! (`reborn_platform::voice`), and what it heard is matched with the library
//! (`reborn_core::voice`). A sure hit plays; an unsure one is a short list; nothing resumes the
//! music.
//!
//! The speech model is not part of the image. It is downloaded once when Voice Search is turned on,
//! and the recognizer is loaded only while the setting is on.
use crate::*;
use reborn_core::voice::{Index, Outcome, Pick, Song};
use reborn_core::voice_audio;
use reborn_platform::voice::{
    self as platform, Config, Engine, MicError, Recorder, Reply, ANSWER_TIMEOUT, READY_TIMEOUT,
};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};

/// Loading the model at the start would slow the boot: not before this.
const START_DELAY: Duration = Duration::from_secs(20);
/// Threads of the recognizer: measured on the player, 4 recognize a phrase in about 1.2 s.
const THREADS: u32 = 4;
/// A microphone that is busy (the radio is still letting go of it) is tried again for this long.
const BUSY_RETRY: Duration = Duration::from_millis(1500);
/// The recognizer or its model is looked for again after this long.
const MISSING_WAIT: Duration = Duration::from_secs(15);
/// The wait between those tries.
const BUSY_WAIT: Duration = Duration::from_millis(100);
/// The library is indexed again at most this often.
const REINDEX_EVERY: Duration = Duration::from_secs(60);
/// Longest heard text shown in a notice.
const SHOWN: usize = 36;

enum Phase {
    Idle,
    /// The button is held and the microphone records.
    Listening {
        /// None while a busy microphone waits to be tried again.
        recorder: Option<Recorder>,
        started: Instant,
        retry_at: Instant,
        /// Music was playing and is resumed if nothing plays.
        resume: bool,
        /// The screen is off: a list cannot be read.
        blind: bool,
    },
    /// The recording was sent to the recognizer.
    Searching {
        serial: u64,
        resume: bool,
        blind: bool,
    },
}

pub(crate) struct Controller {
    created: Instant,
    engine: Option<Engine>,
    ready: bool,
    /// The recognizer failed this many times in a row.
    failures: u32,
    retry_at: Option<Instant>,
    index: Option<Index>,
    building: Option<Receiver<Index>>,
    /// The library changed since the index was built.
    stale: bool,
    indexed_at: Option<Instant>,
    phase: Phase,
    serial: u64,
    /// The unsure answers of the last search, for the list.
    pub(crate) choices: Vec<Pick>,
    /// Music paused for the list: Back resumes it.
    pub(crate) resume_after_choice: bool,
}

impl Default for Controller {
    fn default() -> Self {
        Controller {
            created: Instant::now(),
            engine: None,
            ready: false,
            failures: 0,
            retry_at: None,
            index: None,
            building: None,
            stale: true,
            indexed_at: None,
            phase: Phase::Idle,
            serial: 0,
            choices: Vec::new(),
            resume_after_choice: false,
        }
    }
}

fn recording_path() -> PathBuf {
    std::env::temp_dir().join("reborn-voice.wav")
}

/// What a heard text leads to.
pub(crate) enum Verdict {
    Play(reborn_core::voice::Queue),
    Choose(Vec<Pick>),
    /// A notice to show.
    Notice(String),
}

/// Decides what `heard` means for `index`.
pub(crate) fn verdict(index: &Index, heard: &str, blind: bool) -> Verdict {
    match index.decide(heard, blind) {
        Outcome::Play(pick) => match index.queue(&pick) {
            Some(queue) => Verdict::Play(queue),
            None => Verdict::Notice(no_match(heard)),
        },
        Outcome::Choose(picks) => Verdict::Choose(picks),
        Outcome::NoMatch => Verdict::Notice(no_match(heard)),
    }
}

fn no_match(heard: &str) -> String {
    let heard = heard.trim();
    if heard.chars().all(|c| !c.is_alphanumeric()) {
        return "Nothing heard.".into();
    }
    let shown: String = heard.chars().take(SHOWN).collect();
    let dots = if heard.chars().count() > SHOWN {
        "..."
    } else {
        ""
    };
    format!("No match. \"{shown}{dots}\"")
}

impl Controller {
    /// The library changed: the index is made again.
    pub(crate) fn library_changed(&mut self) {
        self.stale = true;
    }

    /// The recognizer is loaded and the library indexed.
    pub(crate) fn ready(&self) -> bool {
        self.ready && self.index.is_some()
    }

    pub(crate) fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }
}

impl Runtime {
    /// Once per pass of the main loop: loads or unloads the recognizer, keeps the index, collects
    /// answers.
    pub(crate) fn voice_tick(&mut self) {
        let want = self.model.settings.voice_search;
        if !want {
            if self.voice.engine.is_some() || self.voice.index.is_some() {
                self.voice_unload();
            }
            return;
        }
        self.voice_engine_tick();
        self.voice_index_tick();
        self.voice_listening_tick();
        while let Some(reply) = self.voice.engine.as_ref().and_then(Engine::reply) {
            self.voice_reply(reply);
        }
        if self.voice.engine.as_ref().is_some_and(|e| !e.running()) {
            self.voice_gone("recognizer thread ended".into());
        }
    }

    fn voice_unload(&mut self) {
        // The listening or searching in progress ends with the engine.
        if self.voice.busy() {
            self.voice_abandon(false);
        }
        self.voice.engine = None;
        self.voice.ready = false;
        self.voice.index = None;
        self.voice.building = None;
        self.voice.stale = true;
        self.voice.failures = 0;
        self.voice.retry_at = None;
    }

    fn voice_engine_tick(&mut self) {
        let v = &mut self.voice;
        let due = v.retry_at.is_none_or(|at| Instant::now() >= at);
        if v.engine.is_some() || v.failures >= 3 || !due || v.created.elapsed() < START_DELAY {
            return;
        }
        let (Some(program), Some(model)) = (platform::program(), platform::model_folder()) else {
            // Not installed (yet): looked for again in a while, not on every pass.
            v.retry_at = Some(Instant::now() + MISSING_WAIT);
            return;
        };
        let config = Config {
            program,
            model,
            threads: THREADS,
            ready_timeout: READY_TIMEOUT,
            answer_timeout: ANSWER_TIMEOUT,
        };
        v.engine = Some(Engine::start(config, self.log.clone()));
    }

    /// Makes the index of the library on a worker thread, when there is none or the library
    /// changed.
    fn voice_index_tick(&mut self) {
        if let Some(rx) = &self.voice.building {
            match rx.try_recv() {
                Ok(index) => {
                    self.voice.index = Some(index);
                    self.voice.building = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    // The worker ended without an index: made again.
                    self.voice.building = None;
                    self.voice.stale = true;
                }
            }
        }
        let recent = self
            .voice
            .indexed_at
            .is_some_and(|at| at.elapsed() < REINDEX_EVERY);
        let waits = self.model.library.scanning && self.voice.index.is_some();
        if !self.voice.stale
            || self.voice.building.is_some()
            || recent && self.voice.index.is_some()
            || waits
            || self.model.library.tracks.is_empty()
        {
            return;
        }
        let songs: Vec<Song> = self.model.library.tracks.iter().map(Song::from).collect();
        let (tx, rx) = channel();
        let built = thread::Builder::new()
            .name("voice-index".into())
            .spawn(move || {
                let _ = tx.send(Index::build(&songs));
            });
        if built.is_ok() {
            self.voice.building = Some(rx);
            self.voice.stale = false;
            self.voice.indexed_at = Some(Instant::now());
        }
    }

    fn voice_reply(&mut self, reply: Reply) {
        match reply {
            Reply::Ready => {
                self.voice.ready = true;
                self.voice.failures = 0;
            }
            Reply::Heard { serial, text } => self.voice_heard(serial, &text),
            Reply::Failed { serial, reason } => {
                self.log_voice("recognize_failed", json!({"reason": reason}));
                if matches!(self.voice.phase, Phase::Searching { serial: s, .. } if s == serial) {
                    self.voice_done("Nothing heard.");
                }
            }
            Reply::Gone(reason) => self.voice_gone(reason),
        }
    }

    fn voice_gone(&mut self, reason: String) {
        self.log_voice("engine_gone", json!({"reason": reason}));
        self.voice.engine = None;
        self.voice.ready = false;
        self.voice.failures += 1;
        // Again after a pause that grows: 30 s, 60 s, then never until it is turned off and on.
        let wait = Duration::from_secs(30 * u64::from(self.voice.failures));
        self.voice.retry_at = Some(Instant::now() + wait);
        if matches!(self.voice.phase, Phase::Searching { .. }) {
            self.voice_done("Voice Search stopped.");
        }
    }

    /// The button went down: listen.
    pub(crate) fn voice_start(&mut self) {
        if !self.model.settings.voice_search || self.voice.busy() {
            return;
        }
        if platform::model_folder().is_none() || platform::program().is_none() {
            self.ui.flash("Voice Search files not found.");
            return;
        }
        if self.voice.engine.is_none() && self.voice.failures >= 3 {
            self.ui.flash("Voice Search failed. Turn it off and on.");
            return;
        }
        if !self.voice.ready() {
            self.ui.flash("Voice Search is getting ready...");
            return;
        }
        let blind = self.model.screen_off;
        let resume = matches!(
            self.model.playback,
            PlaybackState::Playing | PlaybackState::Buffering
        );
        if resume {
            self.pause();
        }
        match Recorder::open() {
            Ok(recorder) => {
                self.voice.phase = Phase::Listening {
                    recorder: Some(recorder),
                    started: Instant::now(),
                    retry_at: Instant::now(),
                    resume,
                    blind,
                };
                self.ui.flash("Listening...");
                self.dirty.mark_render();
            }
            Err(e) => {
                self.voice_mic_failed(&e);
                self.voice_resume(resume);
            }
        }
    }

    /// The button came up: search for what was said.
    pub(crate) fn voice_end(&mut self) {
        let Phase::Listening {
            recorder,
            resume,
            blind,
            ..
        } = std::mem::replace(&mut self.voice.phase, Phase::Idle)
        else {
            return;
        };
        match recorder.map(Recorder::finish) {
            Some(recorded) => self.voice_recorded(recorded, resume, blind),
            // Still waiting for a busy microphone: nothing was recorded.
            None => self.voice_recorded(Err(MicError::Busy), resume, blind),
        }
    }

    /// What came of a recording: a search, or a notice and the music again.
    fn voice_recorded(&mut self, recorded: Result<Vec<i16>, MicError>, resume: bool, blind: bool) {
        match recorded {
            Ok(samples) => self.voice_search(samples, resume, blind),
            Err(MicError::TooShort) => self.voice_done_resuming("Nothing heard.", resume),
            Err(e) => {
                self.voice_mic_failed(&e);
                self.voice_resume(resume);
            }
        }
    }

    /// While listening: a busy microphone is tried again, the longest recording ends by itself.
    fn voice_listening_tick(&mut self) {
        let Phase::Listening {
            recorder, retry_at, ..
        } = &mut self.voice.phase
        else {
            return;
        };
        let ended = recorder.as_mut().is_some_and(Recorder::ended);
        match recorder {
            None if Instant::now() >= *retry_at => self.voice_reopen(),
            None => {}
            Some(_) if ended => self.voice_listening_ended(),
            Some(_) if self.ui.notice.is_empty() => {
                self.ui.flash("Listening...");
                self.dirty.mark_render();
            }
            Some(_) => {}
        }
    }

    /// The recorder ended while the button is held: the longest recording, or a failure.
    fn voice_listening_ended(&mut self) {
        let Phase::Listening {
            recorder,
            started,
            resume,
            blind,
            ..
        } = std::mem::replace(&mut self.voice.phase, Phase::Idle)
        else {
            return;
        };
        let Some(recorder) = recorder else {
            return;
        };
        match recorder.finish() {
            // The radio's capture is still closing: again in a moment, still holding.
            Err(MicError::Busy) if started.elapsed() < BUSY_RETRY => {
                self.voice.phase = Phase::Listening {
                    recorder: None,
                    started,
                    retry_at: Instant::now() + BUSY_WAIT,
                    resume,
                    blind,
                };
            }
            recorded => self.voice_recorded(recorded, resume, blind),
        }
    }

    /// Tries the microphone again after it was busy.
    fn voice_reopen(&mut self) {
        let Phase::Listening {
            recorder,
            started,
            retry_at,
            resume,
            blind,
        } = std::mem::replace(&mut self.voice.phase, Phase::Idle)
        else {
            return;
        };
        match Recorder::open() {
            Ok(opened) => {
                self.voice.phase = Phase::Listening {
                    recorder: Some(opened),
                    started,
                    retry_at,
                    resume,
                    blind,
                };
            }
            Err(e) => {
                drop(recorder);
                self.voice_mic_failed(&e);
                self.voice_resume(resume);
            }
        }
    }

    fn voice_mic_failed(&mut self, error: &MicError) {
        self.log_voice("microphone_failed", json!({"error": format!("{error:?}")}));
        self.ui.flash("No microphone.");
    }

    /// Cuts the recording to the speech and asks the recognizer.
    fn voice_search(&mut self, samples: Vec<i16>, resume: bool, blind: bool) {
        let Some(clip) = voice_audio::prepare(samples) else {
            self.voice_done_resuming("Nothing heard.", resume);
            return;
        };
        let path = recording_path();
        if let Err(e) = std::fs::write(&path, voice_audio::wav(&clip)) {
            self.log_voice("wav_failed", json!({"error": e.to_string()}));
            self.voice_done_resuming("Voice Search failed.", resume);
            return;
        }
        self.voice.serial += 1;
        let serial = self.voice.serial;
        match &self.voice.engine {
            Some(engine) => engine.recognize(serial, path),
            None => {
                self.voice_done_resuming("Voice Search stopped.", resume);
                return;
            }
        }
        self.voice.phase = Phase::Searching {
            serial,
            resume,
            blind,
        };
        self.ui.flash("Searching...");
        self.dirty.mark_render();
    }

    fn voice_heard(&mut self, serial: u64, text: &str) {
        let Phase::Searching {
            serial: asked,
            resume,
            blind,
        } = self.voice.phase
        else {
            return;
        };
        if asked != serial {
            return;
        }
        let _ = std::fs::remove_file(recording_path());
        self.voice.phase = Phase::Idle;
        self.log_voice("heard", json!({"chars": text.chars().count()}));
        let Some(index) = &self.voice.index else {
            self.voice_done_resuming("Voice Search is getting ready...", resume);
            return;
        };
        match verdict(index, text, blind) {
            Verdict::Play(queue) => self.voice_play(queue, resume),
            Verdict::Choose(picks) => self.voice_choose(picks, resume),
            Verdict::Notice(notice) => self.voice_done_resuming(&notice, resume),
        }
    }

    /// Plays the artist's songs from the one heard, and shows Now Playing.
    fn voice_play(&mut self, queue: reborn_core::voice::Queue, resume: bool) {
        let positions: HashMap<i64, usize> = self
            .model
            .library
            .tracks
            .iter()
            .enumerate()
            .map(|(at, t)| (t.id, at))
            .collect();
        let members: Vec<usize> = queue
            .songs
            .iter()
            .filter_map(|id| positions.get(id).copied())
            .collect();
        let Some(&index) = queue.songs.get(queue.from).and_then(|id| positions.get(id)) else {
            self.voice_done_resuming("No match.", resume);
            return;
        };
        let source = queue.name.clone();
        match self.play_members(index, members, ShuffleMode::Off, source, None) {
            Ok(()) => {
                let _ = self
                    .ui
                    .model_action(&mut self.model, reborn_core::Action::ShowNowPlaying);
                self.dirty.mark_both();
            }
            Err(e) => {
                self.log_voice("play_failed", json!({"error": e}));
                self.voice_done_resuming("Voice Search failed.", resume);
            }
        }
    }

    /// An unsure answer: a short list of what it may have been.
    fn voice_choose(&mut self, picks: Vec<Pick>, resume: bool) {
        self.voice.choices = picks;
        self.voice.resume_after_choice = resume;
        // The list itself is the Voice Search screen (the button's release opens it).
        self.ui.flash("Which one?");
        self.dirty.mark_render();
    }

    /// Ends a search with a notice; the music that was playing continues.
    fn voice_done_resuming(&mut self, notice: &str, resume: bool) {
        self.voice.phase = Phase::Idle;
        let _ = std::fs::remove_file(recording_path());
        self.ui.flash(notice);
        self.voice_resume(resume);
    }

    fn voice_done(&mut self, notice: &str) {
        let resume = match self.voice.phase {
            Phase::Searching { resume, .. } | Phase::Listening { resume, .. } => resume,
            Phase::Idle => false,
        };
        self.voice_done_resuming(notice, resume);
    }

    /// Stops what Voice Search is doing without a notice (the setting went off, or the app stops).
    fn voice_abandon(&mut self, with_notice: bool) {
        let resume = match &self.voice.phase {
            Phase::Searching { resume, .. } | Phase::Listening { resume, .. } => *resume,
            Phase::Idle => false,
        };
        self.voice.phase = Phase::Idle;
        let _ = std::fs::remove_file(recording_path());
        if with_notice {
            self.ui.flash("Voice Search stopped.");
        }
        self.voice_resume(resume);
    }

    fn voice_resume(&mut self, resume: bool) {
        if resume && self.model.playback != PlaybackState::Playing {
            if let Err(e) = self.toggle() {
                self.fail("voice", e);
            }
        }
    }

    fn log_voice(&self, event: &'static str, fields: Value) {
        self.log
            .emit(Level::Info, "voice", event, "Voice Search", None, fields);
    }
}

#[cfg(test)]
mod tests;
