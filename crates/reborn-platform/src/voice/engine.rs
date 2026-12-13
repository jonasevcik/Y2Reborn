//! The speech recognizer (`y2-asr`) as a child process that stays loaded.
//!
//! Loading the model takes several seconds and about 90 MB, so the program is started once and
//! asked for each recording: it prints `READY` when it is loaded, then answers each line (the
//! path of a WAV file) with `OK <text>` or `ERR <reason>`. Everything that waits happens on one
//! supervisor thread; the main loop only sends orders and polls replies.
use reborn_observability::{Level, Observer};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// How long a model may take to load before the engine is given up (about 7 s on the player).
pub const READY_TIMEOUT: Duration = Duration::from_secs(90);
/// How long one recording may take to recognize (about 1.5 s on the player).
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(25);
/// After `QUIT` the program gets this long to leave before it is stopped.
const QUIT_WAIT: Duration = Duration::from_secs(2);
/// The recognizer's log lines kept per run (it prints a few at start and two per answer).
const LOG_LINES: usize = 40;

#[derive(Clone)]
pub struct Config {
    /// The `y2-asr` program.
    pub program: PathBuf,
    /// The model folder it loads.
    pub model: PathBuf,
    pub threads: u32,
    pub ready_timeout: Duration,
    pub answer_timeout: Duration,
}

pub enum Reply {
    /// The model is loaded.
    Ready,
    /// What was heard in recording `serial`.
    Heard { serial: u64, text: String },
    /// Recording `serial` could not be recognized.
    Failed { serial: u64, reason: String },
    /// The program is gone (never started, died, or stopped answering). The engine is over.
    Gone(String),
}

enum Inbox {
    Recognize {
        serial: u64,
        wav: PathBuf,
    },
    Quit,
    Line(String),
    /// The program's output ended.
    Eof,
}

pub struct Engine {
    inbox: Sender<Inbox>,
    replies: Receiver<Reply>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Starts the program and begins loading; `Reply::Ready` follows.
    pub fn start(config: Config, log: Observer) -> Self {
        let (inbox, orders) = channel();
        let (reply, replies) = channel();
        let own = inbox.clone();
        let thread = thread::Builder::new()
            .name("voice-engine".into())
            .spawn(move || Supervisor::new(config, log, own, orders, reply).run())
            .ok();
        Engine {
            inbox,
            replies,
            thread,
        }
    }

    /// Asks for recording `serial` (a WAV file in the recognizer's format) to be recognized.
    pub fn recognize(&self, serial: u64, wav: PathBuf) {
        let _ = self.inbox.send(Inbox::Recognize { serial, wav });
    }

    pub fn reply(&self) -> Option<Reply> {
        self.replies.try_recv().ok()
    }

    /// Whether the supervisor thread still runs.
    pub fn running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // The supervisor stops the program by itself; waiting here would hold the main loop.
        let _ = self.inbox.send(Inbox::Quit);
    }
}

struct Supervisor {
    config: Config,
    log: Observer,
    own: Sender<Inbox>,
    orders: Receiver<Inbox>,
    reply: Sender<Reply>,
}

/// What the supervisor waits for.
enum Wait {
    Ready(Instant),
    Idle,
    Answer { serial: u64, until: Instant },
}

impl Supervisor {
    fn new(
        config: Config,
        log: Observer,
        own: Sender<Inbox>,
        orders: Receiver<Inbox>,
        reply: Sender<Reply>,
    ) -> Self {
        Supervisor {
            config,
            log,
            own,
            orders,
            reply,
        }
    }

    fn run(self) {
        let started = Instant::now();
        let (mut child, mut stdin) = match self.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.say(Level::Warn, "start_failed", json!({ "error": &e }));
                let _ = self.reply.send(Reply::Gone(e));
                return;
            }
        };
        let end = self.serve(&mut stdin, started);
        drop(stdin);
        // A failure is reported at once; stopping the program takes a moment longer.
        if let Err(reason) = &end {
            self.say(Level::Warn, "gone", json!({ "reason": reason }));
            let _ = self.reply.send(Reply::Gone(reason.clone()));
            let _ = child.kill();
        }
        self.stop(&mut child);
    }

    /// Runs until told to quit (`Ok`) or the program fails (`Err` with the reason).
    fn serve(&self, stdin: &mut ChildStdin, started: Instant) -> Result<(), String> {
        let mut wait = Wait::Ready(started + self.config.ready_timeout);
        loop {
            let message = match self.next(&wait) {
                Some(m) => m,
                None => return Err(timeout_reason(&wait)),
            };
            match (message, &wait) {
                (Inbox::Quit, _) => {
                    let _ = writeln!(stdin, "QUIT");
                    return Ok(());
                }
                (Inbox::Eof, _) => return Err("recognizer ended".into()),
                (Inbox::Line(line), Wait::Ready(_)) if line == "READY" => {
                    self.say(
                        Level::Info,
                        "ready",
                        json!({ "load_ms": started.elapsed().as_millis() }),
                    );
                    let _ = self.reply.send(Reply::Ready);
                    wait = Wait::Idle;
                }
                (Inbox::Line(line), Wait::Answer { serial, .. }) => {
                    if let Some(reply) = answer(*serial, &line) {
                        let _ = self.reply.send(reply);
                        wait = Wait::Idle;
                    }
                }
                (Inbox::Line(line), _) => {
                    self.say(Level::Debug, "unexpected", json!({ "line": line }))
                }
                (Inbox::Recognize { serial, wav }, Wait::Idle) => {
                    let sent = writeln!(stdin, "{}", wav.display()).and_then(|()| stdin.flush());
                    if let Err(e) = sent {
                        return Err(format!("recognizer stopped listening: {e}"));
                    }
                    let until = Instant::now() + self.config.answer_timeout;
                    wait = Wait::Answer { serial, until };
                }
                (Inbox::Recognize { serial, .. }, _) => {
                    let reason = "recognizer is busy or not ready".to_string();
                    let _ = self.reply.send(Reply::Failed { serial, reason });
                }
            }
        }
    }

    /// The next message, or None when the deadline of what is awaited passed.
    fn next(&self, wait: &Wait) -> Option<Inbox> {
        match wait {
            Wait::Idle => self.orders.recv().ok().or(Some(Inbox::Quit)),
            Wait::Ready(until) | Wait::Answer { until, .. } => {
                let left = until.saturating_duration_since(Instant::now());
                match self.orders.recv_timeout(left) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => Some(Inbox::Quit),
                }
            }
        }
    }

    fn spawn(&self) -> Result<(Child, ChildStdin), String> {
        // Loading uses every core for seconds: below the music's decoder and the screen.
        let nice = ["/usr/bin/nice", "/bin/nice"]
            .into_iter()
            .find(|p| std::path::Path::new(p).exists());
        let mut command = match nice {
            Some(nice) => {
                let mut c = Command::new(nice);
                c.args(["-n", "10"]).arg(&self.config.program);
                c
            }
            None => Command::new(&self.config.program),
        };
        let mut child = command
            .arg(&self.config.model)
            .arg(self.config.threads.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", self.config.program.display()))?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            return Err("recognizer has no pipes".into());
        };
        let own = self.own.clone();
        let out = thread::Builder::new()
            .name("voice-out".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if own.send(Inbox::Line(line)).is_err() {
                        return;
                    }
                }
                let _ = own.send(Inbox::Eof);
            });
        let log = self.log.clone();
        let err = thread::Builder::new()
            .name("voice-err".into())
            .spawn(move || {
                // Always read to the end so the program never blocks on a full pipe.
                for (n, line) in BufReader::new(stderr)
                    .lines()
                    .map_while(Result::ok)
                    .enumerate()
                {
                    if n < LOG_LINES {
                        log.emit(
                            Level::Debug,
                            "voice",
                            "recognizer_log",
                            &line,
                            None,
                            json!({}),
                        );
                    }
                }
            });
        if out.is_err() || err.is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cannot start the readers".into());
        }
        Ok((child, stdin))
    }

    /// The program is asked to leave and stopped if it does not.
    fn stop(&self, child: &mut Child) {
        let until = Instant::now() + QUIT_WAIT;
        while Instant::now() < until {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    fn say(&self, level: Level, event: &'static str, fields: serde_json::Value) {
        self.log.emit(
            level,
            "voice",
            event,
            "Voice Search recognizer",
            None,
            fields,
        );
    }
}

fn timeout_reason(wait: &Wait) -> String {
    match wait {
        Wait::Ready(_) => "recognizer did not get ready in time".into(),
        _ => "recognizer did not answer in time".into(),
    }
}

/// The reply to one answer line of the recognizer (`OK <text>` or `ERR <reason>`); None for any
/// other line.
fn answer(serial: u64, line: &str) -> Option<Reply> {
    let word = |prefix: &str| {
        let rest = line.strip_prefix(prefix)?;
        (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim().to_string())
    };
    if let Some(text) = word("OK") {
        Some(Reply::Heard { serial, text })
    } else {
        word("ERR").map(|reason| Reply::Failed { serial, reason })
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
