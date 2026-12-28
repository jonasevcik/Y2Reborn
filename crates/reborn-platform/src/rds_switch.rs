//! Switching the tuner's RDS on or off without waiting for the chip.
//!
//! The kernel takes the `rds` write under the tuner's lock and talks to the chip, so it waits for a
//! tune or a search that holds the lock: on the UI thread that is a frozen screen. The writes go
//! to a worker instead, in order; whatever is still queued when it comes round counts only as its
//! last value (a station changed three times during a search needs one write, not three).
use crate::fm::Paths;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

#[derive(Default)]
pub struct RdsSwitch {
    /// The worker's queue, once the first command started it.
    commands: Option<Sender<bool>>,
    /// The last switch-on the tuner refused (it was not powered yet): ask again.
    failed: Arc<AtomicBool>,
}

impl RdsSwitch {
    /// Ask for RDS on or off; returns at once.
    pub fn set(&mut self, paths: &Paths, on: bool) {
        if self.commands.as_ref().is_some_and(|c| c.send(on).is_ok()) {
            return;
        }
        let (queue, commands) = channel();
        let (paths, failed) = (paths.clone(), self.failed.clone());
        let started = std::thread::Builder::new()
            .name("fm-rds".into())
            .spawn(move || work(&paths, &commands, &failed));
        if started.is_ok() && queue.send(on).is_ok() {
            self.commands = Some(queue);
        }
    }

    /// Whether the last switch-on was refused, once: the caller sends it again.
    pub fn take_failed(&self) -> bool {
        self.failed.swap(false, Ordering::Relaxed)
    }
}

fn work(paths: &Paths, commands: &Receiver<bool>, failed: &AtomicBool) {
    while let Ok(mut on) = commands.recv() {
        while let Ok(later) = commands.try_recv() {
            on = later;
        }
        failed.store(paths.set_rds(on).is_err() && on, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("reborn-rds-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn paths(sysfs: &std::path::Path) -> Paths {
        Paths {
            sysfs: sysfs.to_owned(),
            ..Paths::default()
        }
    }

    /// Wait up to two seconds for `done`.
    fn soon(mut done: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        done()
    }

    #[test]
    fn a_write_the_kernel_holds_back_does_not_hold_the_caller() {
        let sysfs = dir("fifo");
        // Opening a pipe for writing waits for a reader: the kernel's lock, as a caller sees it.
        assert!(std::process::Command::new("mkfifo")
            .arg(sysfs.join("rds"))
            .status()
            .unwrap()
            .success());
        let paths = paths(&sysfs);
        let mut switch = RdsSwitch::default();
        let started = Instant::now();
        switch.set(&paths, true);
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "set waited for the write"
        );
        // The write is still on its way: a reader gets it (on a thread, so a worker that never
        // writes fails the test instead of hanging it).
        let (read, answer) = channel();
        let file = sysfs.join("rds");
        std::thread::spawn(move || {
            let _ = read.send(std::fs::read_to_string(file));
        });
        let text = answer
            .recv_timeout(Duration::from_secs(3))
            .expect("a write");
        assert_eq!(text.unwrap(), "1");
        let _ = std::fs::remove_dir_all(sysfs);
    }

    #[test]
    fn the_last_request_is_what_the_tuner_ends_up_with() {
        let sysfs = dir("order");
        let paths = paths(&sysfs);
        let file = sysfs.join("rds");
        let mut switch = RdsSwitch::default();
        for on in [true, false, true, false] {
            switch.set(&paths, on);
        }
        assert!(soon(
            || std::fs::read_to_string(&file).is_ok_and(|t| t == "0")
        ));
        switch.set(&paths, true);
        assert!(soon(
            || std::fs::read_to_string(&file).is_ok_and(|t| t == "1")
        ));
    }

    #[test]
    fn a_refused_switch_on_is_reported_once_and_a_good_one_clears_it() {
        let sysfs = dir("failed");
        let tuner = sysfs.join("no-such-tuner");
        let mut switch = RdsSwitch::default();
        switch.set(&paths(&tuner), true);
        assert!(soon(|| switch.failed.load(Ordering::Relaxed)));
        assert!(switch.take_failed());
        assert!(!switch.take_failed());

        // A refused switch-off is not worth asking again.
        let mut off = RdsSwitch::default();
        off.set(&paths(&tuner), false);
        std::thread::sleep(Duration::from_millis(100));
        assert!(!off.take_failed());

        // Refused again, then the tuner turns up: the same worker's next write goes through and
        // the refusal is forgotten without anyone taking it.
        switch.set(&paths(&tuner), true);
        assert!(soon(|| switch.failed.load(Ordering::Relaxed)));
        std::fs::create_dir_all(&tuner).unwrap();
        switch.set(&paths(&tuner), true);
        assert!(soon(|| tuner.join("rds").exists()));
        assert!(soon(|| !switch.failed.load(Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(sysfs);
    }
}
