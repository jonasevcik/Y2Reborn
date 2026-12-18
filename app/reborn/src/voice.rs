//! Voice Search: hold the button, say "Artist, Song", release, and it plays.
//!
//! While the button is held the microphone records (`reborn_platform::voice`), the music is
//! paused (the speaker is next to the microphone, and FM radio's capture would keep the
//! microphone busy). A short sound says it listens, for the screen that is off; the recording
//! leaves it out. On release the recording is cut to the speech (`reborn_core::voice_audio`),
//! handed to the speech recognizer that stays loaded in the background
//! (`reborn_platform::voice`), and what it heard is matched with the library
//! (`reborn_core::voice`). A sure hit plays; an unsure one is a short list; nothing resumes the
//! music.
//!
//! Neither the speech model nor the recognizer program is part of the image. What is missing is
//! downloaded once when Voice Search is turned on, and the recognizer is loaded only while the
//! setting is on.
use crate::playback::Sound;
use crate::*;
use reborn_core::voice::{Choice, Index, Outcome, Pick, Queue, Song};
use reborn_core::voice_audio;
use reborn_core::voice_sounds::Words;
use reborn_platform::voice::{
    self as platform, Config, Download, DownloadSettings, Engine, MicError, Recorder, Reply,
    ANSWER_TIMEOUT, READY_TIMEOUT,
};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};

/// Loading the model at the start would slow the boot: not before this.
/// An engine that stayed up this long before it died was not failing at once.
const STABLE: Duration = Duration::from_secs(600);
const START_DELAY: Duration = Duration::from_secs(20);
/// Threads of the recognizer: on the player, 4 recognize a phrase in 1.9 s (median of 31, the
/// slowest 3.0 s; 2026-12-17).
const THREADS: u32 = 4;
/// A microphone that is busy (the radio is still letting go of it) is tried again for this long.
const BUSY_RETRY: Duration = Duration::from_millis(1500);
/// The recognizer or its model is looked for again after this long.
const MISSING_WAIT: Duration = Duration::from_secs(15);
/// The wait between those tries.
const BUSY_WAIT: Duration = Duration::from_millis(100);
/// The library is indexed again at most this often.
const REINDEX_EVERY: Duration = Duration::from_secs(60);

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
    /// When the recognizer last reported ready: an engine that stayed up a while was not failing.
    ready_at: Option<Instant>,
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
    /// The speech model is being downloaded.
    download: Option<Download>,
    /// The download was canceled and is still stopping.
    canceling: bool,
    /// The model on the player was looked for.
    model_checked: bool,
    /// When the recognizer was asked, and how long the clip was (ms): for the log.
    asked_at: Option<(Instant, u64)>,
    /// The listening sound of this hold plays on the speaker, next to the microphone.
    sound_on_speaker: bool,
}

impl Default for Controller {
    fn default() -> Self {
        Controller {
            created: Instant::now(),
            engine: None,
            ready: false,
            ready_at: None,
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
            download: None,
            canceling: false,
            model_checked: false,
            asked_at: None,
            sound_on_speaker: false,
        }
    }
}

fn recording_path() -> PathBuf {
    std::env::temp_dir().join("reborn-voice.wav")
}

/// What heard sounds lead to.
pub(crate) enum Verdict {
    Play(Queue, Option<reborn_core::QueueOrigin>),
    Choose(Vec<Pick>),
    /// A notice to show.
    Notice(String),
}

/// Decides what `heard` means for `index`.
pub(crate) fn verdict(index: &Index, heard: &str, blind: bool) -> Verdict {
    match index.decide(heard, blind) {
        Outcome::Play(pick) => match index.queue(&pick) {
            Some(queue) => Verdict::Play(queue, origin_of(&pick)),
            None => Verdict::Notice(no_match(heard)),
        },
        Outcome::Choose(picks) => Verdict::Choose(picks),
        Outcome::NoMatch => Verdict::Notice(no_match(heard)),
    }
}

/// What to say when nothing matched. The sounds heard are not shown: they are written in the
/// phonetic alphabet, not in words.
fn no_match(heard: &str) -> String {
    if reborn_core::voice_sounds::fold(heard).is_empty() {
        "Nothing heard.".into()
    } else {
        "No match.".into()
    }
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
        // A notice shown here ("No match.", a failure) comes with no input that draws it: with no
        // music to resume it stayed unseen until it expired.
        let shown = self.ui.notice_until;
        self.voice_steps();
        if self.ui.notice_until != shown {
            self.dirty.mark_render();
        }
    }

    fn voice_steps(&mut self) {
        self.voice_model_tick();
        self.voice_choices_tick();
        let want = self.model.settings.voice_search;
        if !want {
            let v = &self.voice;
            if v.engine.is_some()
                || v.index.is_some()
                || v.building.is_some()
                || v.failures > 0
                || v.retry_at.is_some()
            {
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

    /// Voice Search on or off (Customize, Buttons). Off unloads the recognizer; the model stays.
    pub(crate) fn voice_set(&mut self, on: bool) {
        self.model.settings.voice_search = on;
        self.checkpoint();
        self.dirty.mark_render();
        if on && platform::program().is_none() {
            self.ui
                .flash("Voice Search is on, but its program is missing.");
        }
    }

    /// The model is looked for once; a download's progress and end are collected.
    fn voice_model_tick(&mut self) {
        if !self.voice.model_checked {
            self.voice.model_checked = true;
            // What a download left when the app stopped in the middle of it, first: it may put
            // the model back. The English version's files go too.
            platform::tidy_download(&DownloadSettings::real(false, false));
            self.voice_look_for_files();
            // Turned on without this version's files, as the English version left it: off until
            // they are downloaded.
            let voice = &self.model.voice;
            if self.model.settings.voice_search && (!voice.model_present || voice.program_missing) {
                self.voice_set(false);
                self.ui.flash("Voice Search is off: it needs new files.");
            }
        }
        let Some(download) = &self.voice.download else {
            return;
        };
        match download.finished() {
            None if self.voice.canceling => {}
            None => {
                let percent = download.percent();
                if self.model.voice.downloading != Some(percent) {
                    self.model.voice.downloading = Some(percent);
                    self.dirty.mark_render();
                }
            }
            Some(result) => {
                self.voice.download = None;
                self.model.voice.downloading = None;
                self.dirty.mark_render();
                if std::mem::take(&mut self.voice.canceling) {
                    // Canceled: what was finished meanwhile is there, but not switched on.
                    self.voice_look_for_files();
                    return;
                }
                match result {
                    Ok(()) => {
                        self.log_voice("model_downloaded", json!({}));
                        self.voice_look_for_files();
                        self.model.voice.failed = false;
                        // It was asked for to use it: the switch goes on.
                        self.ui.flash("Voice Search is on");
                        self.voice_set(true);
                    }
                    Err(reason) => {
                        let network =
                            reason.starts_with("download failed") || reason.starts_with("curl");
                        self.log_voice("model_download_failed", json!({"reason": reason}));
                        // The program may have come before the model failed.
                        self.voice_look_for_files();
                        self.model.voice.failed = true;
                        self.ui
                            .flash(match reason.strip_prefix("not enough space: ") {
                                Some(sizes) => format!("Not enough space: {sizes}."),
                                None if network => "Download failed. Is Wi-Fi on?".into(),
                                None => "Download failed.".into(),
                            });
                    }
                }
            }
        }
    }

    /// What is on the player: the speech model and the recognizer program.
    fn voice_look_for_files(&mut self) {
        self.model.voice.model_present = platform::model_folder().is_some();
        self.model.voice.program_missing = platform::program().is_none();
    }

    /// The download starts: the switch stays off until the program and the model are on the player.
    pub(crate) fn voice_model_download(&mut self) {
        if self.voice.download.is_some() {
            self.ui.flash("The last download is still stopping.");
            return;
        }
        // Only what is missing: the program, the model, or both.
        let (program, model) = (
            platform::program().is_none(),
            platform::model_folder().is_none(),
        );
        if !program && !model {
            // Both came by hand since the question was asked.
            self.voice_look_for_files();
            self.voice_set(true);
            return;
        }
        match Download::start(DownloadSettings::real(program, model)) {
            Ok(download) => {
                self.voice.download = Some(download);
                self.model.voice.downloading = Some(0);
                self.model.voice.failed = false;
                self.ui.flash("Downloading Voice Search...");
            }
            Err(e) => {
                self.log_voice("model_download_failed", json!({"reason": e.to_string()}));
                self.model.voice.failed = true;
                self.ui.flash("Download failed.");
            }
        }
        self.dirty.mark_render();
    }

    pub(crate) fn voice_model_cancel(&mut self) {
        // It stops within moments; its end is collected by `voice_model_tick`.
        if let Some(download) = &self.voice.download {
            download.cancel();
            self.voice.canceling = true;
        }
        self.model.voice.downloading = None;
        self.dirty.mark_render();
    }

    /// The list closed without a pick (Back): the music that was paused comes back.
    fn voice_choices_tick(&mut self) {
        if self.voice.choices.is_empty() {
            return;
        }
        if self.model.navigation.modal == Some(reborn_core::Modal::VoiceChoices) {
            // Nobody can read it in a pocket: it closes as Back does, and the music comes back.
            if self.model.screen_off {
                let _ = self
                    .ui
                    .model_action(&mut self.model, reborn_core::Action::Back);
            }
            return;
        }
        self.voice.choices.clear();
        self.model.voice.choices.clear();
        let resume = std::mem::take(&mut self.voice.resume_after_choice);
        self.voice_resume(resume);
    }

    /// A row of the list: its song, or its artist's songs from the first.
    pub(crate) fn voice_pick(&mut self, at: usize) {
        let Some(pick) = self.voice.choices.get(at).cloned() else {
            return;
        };
        self.voice.choices.clear();
        self.model.voice.choices.clear();
        // Music paused for the list comes back if the pick cannot play.
        let resume = std::mem::take(&mut self.voice.resume_after_choice);
        let queue = self
            .voice
            .index
            .as_ref()
            .and_then(|index| index.queue(&pick));
        match queue {
            Some(queue) => self.voice_play(queue, origin_of(&pick), resume),
            None => self.voice_done_resuming("No match.", resume),
        }
    }

    fn voice_unload(&mut self) {
        // The listening or searching in progress ends with the engine.
        if self.voice.busy() {
            self.voice_abandon(false);
        }
        self.voice.engine = None;
        self.voice.ready = false;
        self.voice.ready_at = None;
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
                let _ = tx.send(Index::build(&songs, &Words::english()));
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
                self.voice.ready_at = Some(Instant::now());
            }
            Reply::Heard { serial, text } => {
                self.voice.failures = 0;
                self.voice_heard(serial, &text);
            }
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
        // One that ran for a while and then died (not one that dies as soon as it is up) starts over.
        if self
            .voice
            .ready_at
            .take()
            .is_some_and(|at| at.elapsed() >= STABLE)
        {
            self.voice.failures = 0;
        }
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
        if self.voice.busy() {
            return;
        }
        if !self.model.settings.voice_search {
            self.ui
                .flash("Voice Search is off. Turn it on in Customize, Buttons.");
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
                // Speak now: heard with the screen off too.
                self.voice.sound_on_speaker = self.cue(Sound::Listening) && self.speaker_route();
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
        // A search that is already running (the 12 s cap, or a second hold) is not the button's to end.
        if !matches!(self.voice.phase, Phase::Listening { .. }) {
            return;
        }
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
        let sound_until = self.voice_sound_until(started);
        match recorder.map(|r| r.finish(sound_until)) {
            Some(recorded) => self.voice_recorded(recorded, resume, blind),
            // Still waiting for a busy microphone: nothing was recorded.
            None => self.voice_recorded(Err(MicError::Busy), resume, blind),
        }
    }

    /// What came of a recording: a search, or a notice and the music again.
    fn voice_recorded(&mut self, recorded: Result<Vec<i16>, MicError>, resume: bool, blind: bool) {
        match recorded {
            Ok(samples) => self.voice_search(samples, resume, blind),
            Err(MicError::TooShort) => {
                self.log_voice("too_short", json!({}));
                self.voice_done_resuming("Nothing heard.", resume);
            }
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
        match recorder.finish(self.voice_sound_until(started)) {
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

    /// Until when the microphone may have recorded the listening sound of the hold that began at
    /// `started` (an earlier hold's sound is over by then). Only one on the speaker: headphones
    /// keep it from the microphone, and cutting it there would only lose the start of what was
    /// said.
    fn voice_sound_until(&self, started: Instant) -> Option<Instant> {
        let until = (self.playback.listening_sound())
            .map(|sound| sound.heard_until(Instant::now()))
            .filter(|until| *until > started);
        let speaker = self.voice.sound_on_speaker;
        self.log_voice(
            "listening_ended",
            json!({
                "held_ms": started.elapsed().as_millis(),
                "sound_until_ms": until.map(|until| until.duration_since(started).as_millis()),
                "speaker": speaker,
            }),
        );
        until.filter(|_| speaker)
    }

    fn voice_mic_failed(&mut self, error: &MicError) {
        self.log_voice("microphone_failed", json!({"error": format!("{error:?}")}));
        self.ui.flash("No microphone.");
    }

    /// Cuts the recording to the speech and asks the recognizer.
    fn voice_search(&mut self, samples: Vec<i16>, resume: bool, blind: bool) {
        let kept_ms = samples.len() as u64 * 1000 / u64::from(voice_audio::SAMPLE_RATE);
        let Some(clip) = voice_audio::prepare(samples) else {
            self.log_voice("no_speech", json!({ "kept_ms": kept_ms }));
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
        let clip_ms = clip.len() as u64 * 1000 / u64::from(voice_audio::SAMPLE_RATE);
        self.voice.asked_at = Some((Instant::now(), clip_ms));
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
        let (asked, clip_ms) = self.voice.asked_at.take().unwrap_or((Instant::now(), 0));
        let recognize_ms = asked.elapsed().as_millis() as u64;
        let Some(index) = &self.voice.index else {
            self.log_voice("heard", json!({"chars": text.chars().count()}));
            self.voice_done_resuming("Voice Search is getting ready...", resume);
            return;
        };
        let matching = Instant::now();
        let verdict = verdict(index, text, blind);
        let kind = match &verdict {
            Verdict::Play(..) => "play",
            Verdict::Choose(_) => "choose",
            Verdict::Notice(_) => "none",
        };
        self.log_voice(
            "heard",
            json!({"chars": text.chars().count(), "clip_ms": clip_ms,
                "recognize_ms": recognize_ms,
                "match_ms": matching.elapsed().as_millis() as u64, "result": kind}),
        );
        match verdict {
            Verdict::Play(queue, origin) => self.voice_play(queue, origin, resume),
            Verdict::Choose(picks) => self.voice_choose(picks, resume),
            Verdict::Notice(notice) => self.voice_done_resuming(&notice, resume),
        }
    }

    /// Plays the artist's songs from the one heard, or the album from its first, and shows Now
    /// Playing.
    fn voice_play(&mut self, queue: Queue, origin: Option<reborn_core::QueueOrigin>, resume: bool) {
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
        // An answer arrives in Voice Search's own tick, not as an Effect: the start goes through
        // `with_model_action` as every other one does, so that the main loop polls it to its end,
        // which hands the decoder its song. Without it the output opened and the song stayed at
        // "Starting".
        let played = self.with_model_action(|runtime| {
            runtime.play_members(index, members, ShuffleMode::Off, source, origin)
        });
        match played {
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
        let tracks = &self.model.library.tracks;
        let rows: Vec<Choice> = picks.iter().map(|p| choice_of(tracks, p)).collect();
        self.voice.phase = Phase::Idle;
        let _ = std::fs::remove_file(recording_path());
        self.voice.choices = picks;
        self.voice.resume_after_choice = resume;
        self.model.voice.choices = rows;
        if !self.ui.show_voice_choices(&mut self.model) {
            // Something else is on screen now: no list over it.
            self.voice.choices.clear();
            self.model.voice.choices.clear();
            self.voice.resume_after_choice = false;
            self.ui.flash("Not sure what you said.");
            self.voice_resume(resume);
        }
        self.dirty.mark_both();
    }
}

/// Where a pick plays from, as Up Next and the way back remember it: an album as from its own
/// page; a song or an artist from nowhere in particular.
fn origin_of(pick: &Pick) -> Option<reborn_core::QueueOrigin> {
    match pick {
        Pick::Album { name, artist } => Some(reborn_core::QueueOrigin {
            screen: Screen::Album,
            filter: format!("album:{artist}\u{1f}{name}"),
        }),
        Pick::Song(_) | Pick::Artist(_) => None,
    }
}

/// How the list shows a pick: a song by its title and artist, an album by its name and artist,
/// an artist by its name.
pub(crate) fn choice_of(tracks: &[Track], pick: &Pick) -> Choice {
    match pick {
        Pick::Song(id) => {
            let track = tracks.iter().find(|t| t.id == *id);
            Choice {
                title: track.map_or_else(String::new, |t| t.title.clone()),
                detail: track.map_or_else(String::new, |t| {
                    if t.artist.is_empty() {
                        t.album_artist.clone()
                    } else {
                        t.artist.clone()
                    }
                }),
            }
        }
        Pick::Artist(name) => Choice {
            title: name.clone(),
            detail: "All songs".into(),
        },
        Pick::Album { name, artist } => {
            // The album artist as Albums shows it: its tag, else its first song's artist.
            let shown = tracks
                .iter()
                .find(|t| t.album == *name && t.album_artist == *artist)
                .map_or("", |t| {
                    if t.album_artist.is_empty() {
                        t.artists()[0]
                    } else {
                        &t.album_artist
                    }
                });
            Choice {
                title: name.clone(),
                detail: if shown.is_empty() {
                    "Album".into()
                } else {
                    format!("Album \u{b7} {shown}")
                },
            }
        }
    }
}

impl Runtime {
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

    /// The music paused for Voice Search plays again. A pause that let its output go starts the
    /// song anew: as `voice_play`, through `with_model_action`.
    fn voice_resume(&mut self, resume: bool) {
        if resume && self.model.playback != PlaybackState::Playing {
            if let Err(e) = self.with_model_action(Self::toggle) {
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
