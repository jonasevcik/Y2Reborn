//! A 24-bit stream that cannot run ends with an xrun (the kernel's only way to say so), and
//! recovering from it starts the same stream again: after a few in a row the output is given up.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// This many xruns within `WINDOW` of the first give the 24-bit output up.
const LIMIT: u32 = 5;
const WINDOW: Duration = Duration::from_secs(10);

/// Set once the 24-bit output was given up, for the rest of the run.
static BROKEN: AtomicBool = AtomicBool::new(false);

/// Whether the 24-bit output failed in this run and is not used again.
pub fn hires_broken() -> bool {
    BROKEN.load(Ordering::Relaxed)
}

pub(crate) fn note_hires_broken() {
    BROKEN.store(true, Ordering::Relaxed);
}

/// One sink's recent xruns.
#[derive(Default)]
pub(crate) struct Xruns {
    since: Option<Instant>,
    count: u32,
}

impl Xruns {
    /// Count the xrun seen at `now`; true when there were too many.
    pub(crate) fn too_many(&mut self, now: Instant) -> bool {
        if self
            .since
            .is_none_or(|since| now.duration_since(since) > WINDOW)
        {
            self.since = Some(now);
            self.count = 0;
        }
        self.count += 1;
        self.count >= LIMIT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_xruns_close_together_are_too_many() {
        let (mut xruns, start) = (Xruns::default(), Instant::now());
        for second in 0..4 {
            assert!(!xruns.too_many(start + Duration::from_secs(second)));
        }
        assert!(xruns.too_many(start + Duration::from_secs(4)));
    }

    #[test]
    fn xruns_far_apart_are_not() {
        let (mut xruns, start) = (Xruns::default(), Instant::now());
        for n in 0..20 {
            assert!(!xruns.too_many(start + Duration::from_secs(11 * n)));
        }
    }
}
