#![forbid(unsafe_code)]
//! Prototype: Reborn's own wheel steps, from the pads under the finger.
//!
//! The controller's firmware sends the first step after a touch only after about 38 degrees of movement, later ones
//! after about 11. Here the first step comes after 24 degrees and each later one after 36, ten a turn: one every 12
//! was far too fast on the player. The controller is then in its test mode: it sends no steps of its own, and the
//! driver's key events (old ones, sent again) only say that the pad mask changed. With the screen off the controller
//! is back in its normal mode.
//!
//! `/run/reborn/wheel-steps` changes it without a restart: `off`, or three numbers `first next reverse`.
use crate::wheel::{Bus, I2cBus, Wheel, WheelChip};
use std::f64::consts::TAU;
use std::path::PathBuf;

const CONFIG: &str = "/run/reborn/wheel-steps";
const PADS: usize = 15;
/// Positions a turn: one for each half pad.
const POSITIONS: i32 = 30;
/// Steps closer than this are dropped: the firmware's own fastest is one in 30 ms, and Reborn's acceleration and
/// letter jumps are tuned to it.
const MIN_GAP_US: u64 = 30_000;
/// Steps' worth of travel kept for the events still queued behind a slow frame, which all read the same, latest mask.
const CARRY_STEPS: i32 = 4;
/// A jump this far from the last mask after this long without an event is a new touch whose lift was not seen.
const NEW_TOUCH: (i32, u64) = (4, 200_000);

/// Positions the finger moves for a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thresholds {
    /// The first step after a touch.
    first: i32,
    /// Each further step the same way.
    next: i32,
    /// A step the other way; more than one, so a finger between two pads does not flicker.
    reverse: i32,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            first: 2,
            next: 3,
            reverse: 3,
        }
    }
}

/// `off` gives `None`; anything that is not three numbers gives the defaults.
fn parse(text: &str) -> Option<Thresholds> {
    if text.trim() == "off" {
        return None;
    }
    let numbers: Vec<i32> = text
        .split_whitespace()
        .filter_map(|n| n.parse().ok())
        .filter(|n| (1..=10).contains(n))
        .collect();
    Some(match numbers[..] {
        [first, next, reverse] => Thresholds {
            first,
            next,
            reverse,
        },
        _ => Thresholds::default(),
    })
}

/// Where the finger is, 0 to 29 clockwise. `None` with no pad, and with pads in two places (two fingers).
fn position(mask: u16) -> Option<i32> {
    let lit = |i: usize| mask >> (i % PADS) & 1 == 1;
    // A group of pads starts where a pad is lit and the two before it are not.
    let groups = (0..PADS)
        .filter(|&i| lit(i) && !lit(i + PADS - 1) && !lit(i + PADS - 2))
        .count();
    if groups > 1 {
        return None;
    }
    let (mut x, mut y) = (0.0_f64, 0.0_f64);
    for pad in (0..PADS).filter(|&pad| lit(pad)) {
        let angle = TAU * pad as f64 / PADS as f64;
        x += angle.cos();
        y += angle.sin();
    }
    if x.hypot(y) < 1e-6 {
        return None;
    }
    let turns = y.atan2(x) / TAU;
    Some(((turns * f64::from(POSITIONS)).round() as i32).rem_euclid(POSITIONS))
}

/// The shorter way round from `from` to `to`, positive clockwise.
fn turn(from: i32, to: i32) -> i32 {
    let moved = (to - from).rem_euclid(POSITIONS);
    if moved > POSITIONS / 2 {
        moved - POSITIONS
    } else {
        moved
    }
}

/// The steps of one finger.
#[derive(Debug, Default)]
struct Steps {
    /// Where the last step (or the touch) was.
    anchor: Option<i32>,
    /// The furthest the finger got since, the way of the last step: a change of direction is measured from here.
    far: i32,
    /// Where the finger was at the last event.
    seen: i32,
    /// The way of the last step of this touch.
    last: Option<bool>,
    stepped_us: Option<u64>,
    seen_us: u64,
}

impl Steps {
    /// The pad mask changed: a step clockwise (true) or back, or none.
    fn update(&mut self, mask: u16, at_us: u64, t: Thresholds) -> Option<bool> {
        if mask == 0 {
            self.anchor = None;
            self.last = None;
            return None;
        }
        let here = position(mask)?;
        let quiet = at_us.saturating_sub(self.seen_us);
        self.seen_us = at_us;
        let jump = turn(self.seen, here).abs();
        self.seen = here;
        let lifted_unseen = jump > NEW_TOUCH.0 && quiet >= NEW_TOUCH.1;
        let Some(mut from) = self.anchor.filter(|_| !lifted_unseen) else {
            self.anchor = Some(here);
            self.far = here;
            if lifted_unseen {
                self.last = None;
            }
            return None;
        };
        if let Some(last) = self.last {
            let beyond = turn(self.far, here);
            if beyond != 0 && (beyond > 0) == last {
                self.far = here;
            } else if beyond != 0 {
                from = self.far;
            }
        }
        let moved = turn(from, here);
        let clockwise = moved > 0;
        let needed = match self.last {
            None => t.first,
            Some(last) if last == clockwise => t.next,
            Some(_) => t.reverse,
        };
        if moved.abs() < needed {
            return None;
        }
        // Only this step's travel is used up, and at most `CARRY_STEPS` further steps are left over.
        let used = needed.max(moved.abs() - CARRY_STEPS * t.next);
        self.anchor = Some((from + moved.signum() * used).rem_euclid(POSITIONS));
        self.far = here;
        self.last = Some(clockwise);
        if self
            .stepped_us
            .is_some_and(|then| at_us.saturating_sub(then) < MIN_GAP_US)
        {
            return None;
        }
        self.stepped_us = Some(at_us);
        Some(clockwise)
    }
}

/// The controller, read by Reborn while the screen is on.
pub struct OwnWheel<B: Bus = I2cBus> {
    chip: Wheel<B>,
    steps: Steps,
    thresholds: Option<Thresholds>,
    config: PathBuf,
    lit: bool,
}

impl OwnWheel {
    /// `None` when the controller's bus does not open.
    pub fn open() -> Option<Self> {
        WheelChip::recover();
        Some(Self::new(WheelChip::open().ok()?, PathBuf::from(CONFIG)))
    }
}

impl<B: Bus> OwnWheel<B> {
    fn new(chip: Wheel<B>, config: PathBuf) -> Self {
        Self {
            chip,
            steps: Steps::default(),
            thresholds: None,
            config,
            lit: false,
        }
    }

    fn read_config(&mut self) {
        self.thresholds = parse(&std::fs::read_to_string(&self.config).unwrap_or_default());
        if self.thresholds.is_none() {
            self.chip.leave();
        }
    }

    /// The screen is on or off. Off puts the normal mode back.
    pub fn set_lit(&mut self, lit: bool) {
        if lit && self.lit {
            return;
        }
        self.lit = lit;
        self.steps = Steps::default();
        if !lit {
            self.chip.leave();
            return;
        }
        self.read_config();
        // In test mode the driver sends events only if the controller's last frame was a rotation. After its reset
        // there is none yet: then the first step is the controller's own, and `translate` takes over from it.
        if self.thresholds.is_some() && self.chip.sample().is_some_and(|s| s.valid && s.rotated) {
            self.chip.enter();
        }
    }

    /// A wheel event of the driver, `clockwise` as it says: the step it is, if any.
    pub fn translate(&mut self, clockwise: bool, at_us: u64) -> Option<bool> {
        if !self.lit {
            // Still in test mode (the write failed): the event is not a step.
            return (!self.chip.is_on()).then_some(clockwise);
        }
        if self.steps.anchor.is_none() {
            self.read_config();
        }
        let Some(t) = self.thresholds else {
            return Some(clockwise);
        };
        let Some(sample) = self.chip.sample().filter(|s| s.valid) else {
            return (!self.chip.is_on()).then_some(clockwise);
        };
        if !self.chip.is_on() || !sample.testing {
            // The controller's own step. Its finger goes on with `next`, not `first`.
            self.chip.enter();
            self.steps = Steps {
                last: Some(clockwise),
                stepped_us: Some(at_us),
                ..Steps::default()
            };
            return Some(clockwise);
        }
        self.steps.update(sample.mask, at_us, t)
    }
}

#[cfg(test)]
#[path = "wheel_steps_tests.rs"]
mod tests;
