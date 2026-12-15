//! Now Playing's tuner for an FM station: the wheel moves along a ruler of frequencies, the tuner
//! follows once the wheel rests, Select saves the frequency in the FM list. It sits where the seek
//! screen does (`scrub`) and works the same way: a bare Now Playing, the song's controls aside.
use crate::{canvas::Canvas, text::Face, theme::color, Action, AppModel, Effect, Screen, Ui};
use reborn_core::{mhz, RadioRequest};
use std::time::{Duration, Instant};

/// The tuner is set this long after the last detent (the stock firmware does the same): the
/// readout follows the wheel at once, the sound does not restart for every detent of a spin.
const REST: Duration = Duration::from_millis(400);
/// The raster of the ruler and of a detent.
const STEP: i64 = 100;
/// A fast spin (the same speed the seek screen takes for a long jump) moves this far a detent.
const FAST_STEP: i64 = 500;
/// A spin this fast (`Action::WheelClockwise`'s steps) is a fast one.
const FAST_SPEED: u8 = 3;
const KHZ_LOW: u32 = 87_500;
/// The wide band's low end.
const KHZ_WIDE: u32 = 76_000;
const KHZ_HIGH: u32 = 108_000;
/// Pixels from one ruler tick (100 kHz) to the next, as in the stock firmware.
const TICK_PX: f32 = 20.;
const TOP: f32 = 232.;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Tune {
    /// The frequency the readout shows.
    khz: u32,
    /// The frequency playing when the tuner last looked.
    seen: u32,
    /// The frequency the tuner has asked for and not seen playing yet.
    asked: Option<u32>,
    /// When it last moved, until the tuner has been set to it.
    moved: Option<Instant>,
    /// The panel shows. A closed one still sets the tuner to a frequency the wheel left a moment
    /// ago.
    open: bool,
}

impl Ui {
    /// The frequency of the FM station playing.
    fn fm_playing(m: &AppModel) -> Option<u32> {
        let track = m.current().filter(|t| t.is_radio())?;
        track.path.to_str()?.strip_prefix("fm:")?.parse().ok()
    }

    /// A bare Now Playing with an FM station: the only place the tuner shows.
    fn tune_screen(&self, m: &AppModel) -> bool {
        self.scrub_screen(m)
            && Self::fm_playing(m).is_some()
            && !matches!(self.radio.fm, crate::FmView::Scanning { .. })
    }

    /// The tuner's range: the band the search covers up to 108 MHz. A station listed or playing
    /// below it (Wide Band switched off since) stays within reach.
    fn tune_range(&self) -> (u32, u32) {
        let low = match self.radio.fm_low {
            0 => KHZ_LOW,
            low => low,
        };
        let listed = self.radio.fm_marks.first().copied();
        let shown = self.tune.map(|t| t.khz);
        let below = listed.into_iter().chain(shown).any(|khz| khz < low);
        (if below { KHZ_WIDE } else { low }, KHZ_HIGH)
    }

    /// The station changed under the tuner (Next on a headset, `rebornctl`): the readout follows
    /// it, and a turn not yet tuned is dropped.
    fn tune_follow(&mut self, m: &AppModel) {
        let (Some(tune), Some(khz)) = (self.tune.as_mut(), Self::fm_playing(m)) else {
            return;
        };
        if tune.seen == khz {
            return;
        }
        tune.seen = khz;
        // The tuner's own retune arriving is no change from outside.
        if tune.asked.take() != Some(khz) {
            tune.khz = khz;
            tune.moved = None;
        }
    }

    /// Opens the tuner at the station playing; anything else has nothing to tune.
    pub fn start_tune(&mut self, m: &AppModel) {
        let Some(khz) = Self::fm_playing(m).filter(|_| self.tune_screen(m)) else {
            return;
        };
        self.volume_until = None;
        self.tune = Some(Tune {
            khz,
            seen: khz,
            asked: None,
            moved: None,
            open: true,
        });
    }

    /// Radio > FM Radio > Tune Manually: to Now Playing, where the player starts a station and the
    /// tuner opens. From the tuner's page back to the list first, as Search Again does.
    pub(crate) fn fm_manual(&mut self, m: &mut AppModel) -> Effect {
        if m.screen == Screen::Customize && m.navigation.filter == crate::customize::FM_TUNER {
            Self::back(m);
        }
        Self::go(m, Screen::NowPlaying, "");
        Effect::Radio(RadioRequest::FmTuner)
    }

    /// The tuner shows: still an FM station, still on a bare Now Playing.
    pub fn tuning(&self, m: &AppModel) -> bool {
        self.tune.is_some_and(|t| t.open) && self.tune_screen(m)
    }

    /// The frequency the readout shows while the tuner does.
    pub(crate) fn tune_target(&self, m: &AppModel) -> Option<u32> {
        self.tune.filter(|_| self.tuning(m)).map(|t| t.khz)
    }

    /// The wheel moves the frequency, Previous and Next go to the station before or after it,
    /// holding them moves by a step, Select saves the frequency (or takes it out of the list), Back
    /// closes the tuner. Volume goes on as it does; anything else closes the tuner and goes on as
    /// usual. `None`: not tuning, or the action is not ours.
    pub(crate) fn tune_action(&mut self, m: &AppModel, action: Action) -> Option<Effect> {
        if !self.tuning(m) {
            return None;
        }
        self.tune_follow(m);
        let (low, high) = self.tune_range();
        let marks = &self.radio.fm_marks;
        let tune = self.tune.as_mut()?;
        let step = |speed: u8| if speed >= FAST_SPEED { FAST_STEP } else { STEP };
        let khz = i64::from(tune.khz);
        let to = match action {
            Action::WheelClockwise(speed) => khz + step(speed),
            Action::WheelCounterClockwise(speed) => khz - step(speed),
            Action::SeekForward => khz + STEP,
            Action::SeekBackward => khz - STEP,
            Action::NextTrack | Action::PreviousTrack => {
                let next = action == Action::NextTrack;
                let jump = if next {
                    marks.iter().find(|&&k| k > tune.khz).or(marks.first())
                } else {
                    marks.iter().rev().find(|&&k| k < tune.khz).or(marks.last())
                };
                jump.map_or(khz, |&k| i64::from(k))
            }
            Action::Select => return Some(Effect::Radio(RadioRequest::FmKeep(tune.khz))),
            Action::Back => {
                tune.open = false;
                return Some(Effect::None);
            }
            Action::VolumeUp | Action::VolumeDown => return None,
            _ => {
                tune.open = false;
                return None;
            }
        };
        let to = to.clamp(i64::from(low), i64::from(high)) as u32;
        if to != tune.khz {
            tune.khz = to;
            tune.moved = Some(Instant::now());
        }
        Some(Effect::None)
    }

    /// The frequency to tune to now: the wheel rested on it, and it is not the one playing. Asked
    /// once a tick by the player, which starts the station.
    pub fn tune_due(&mut self, m: &AppModel) -> Option<u32> {
        self.tune_due_at(m, Instant::now())
    }

    pub(crate) fn tune_due_at(&mut self, m: &AppModel, now: Instant) -> Option<u32> {
        self.tune_follow(m);
        let tune = self.tune.as_mut()?;
        if now.saturating_duration_since(tune.moved?) < REST {
            return None;
        }
        tune.moved = None;
        let khz = tune.khz;
        Self::fm_playing(m).filter(|&playing| playing != khz)?;
        tune.asked = Some(khz);
        if !tune.open {
            self.tune = None;
        }
        Some(khz)
    }

    /// The tuner is done with: not an FM station any more, or something covered Now Playing. True
    /// when the panel went away.
    pub(crate) fn tune_closed(&mut self, m: &AppModel) -> bool {
        self.tune_follow(m);
        if self.tune.is_some() && Self::fm_playing(m).is_none() {
            self.tune = None;
            return true;
        }
        let covered = self.tune.is_some_and(|t| t.open) && !self.tune_screen(m);
        if covered {
            if let Some(tune) = self.tune.as_mut() {
                tune.open = false;
            }
        }
        covered
    }

    /// The panel: the frequency, what the signal there is, the ruler with the listed stations and
    /// the favorites marked, and what the keys do.
    pub(crate) fn draw_tune(&self, c: &mut Canvas, m: &AppModel) {
        let Some(khz) = self.tune_target(m) else {
            return;
        };
        let (low, high) = self.tune_range();
        c.rect(0., TOP, 480., 360. - TOP, color::BG);
        c.rect(0., TOP, 480., 1., color::RULE);
        let listed = self.radio.fm_marks.contains(&khz);
        let width = c.text(20., TOP + 38., &mhz(khz), Face::S28, color::TEXT);
        if listed {
            c.text(32. + width, TOP + 36., "In list", Face::R15, color::ACCENT);
        }
        // The signal is the playing station's: a frequency the wheel is still on has none yet.
        if let Some((dbm, stereo)) = self
            .radio
            .fm_signal
            .filter(|_| Self::fm_playing(m) == Some(khz))
        {
            let sound = if stereo { "Stereo" } else { "Mono" };
            c.text_right(
                460.,
                TOP + 36.,
                &format!("{dbm} dBm · {sound}"),
                Face::R15,
                color::MUTED,
            );
        }
        let at = |k: u32| 240. + (k as f32 - khz as f32) * TICK_PX / STEP as f32;
        let (ticks_top, ticks_bottom) = (TOP + 70., TOP + 94.);
        let tick = STEP as u32;
        for k in (low.next_multiple_of(tick)..=high).step_by(STEP as usize) {
            let x = at(k);
            if !(-20. ..500.).contains(&x) {
                continue;
            }
            if k.is_multiple_of(500) {
                c.rect(
                    x - 1.,
                    ticks_top,
                    2.,
                    ticks_bottom - ticks_top,
                    color::MUTED,
                );
                let label = format!("{:.1}", k as f32 / 1000.);
                c.text_center(x, TOP + 64., &label, Face::R13, color::MUTED);
            } else {
                let short = ticks_top + 10.;
                c.rect(x - 0.5, short, 1., ticks_bottom - short, color::DIM);
            }
        }
        for &k in &self.radio.fm_marks {
            let x = at(k);
            if (-20. ..500.).contains(&x) {
                let favorite = self.radio.favorites.contains(&format!("fm:{k}"));
                let dot = if favorite {
                    color::WARNING
                } else {
                    color::TEXT
                };
                c.disc(x, TOP + 104., 3.5, dot);
            }
        }
        // The pointer stays where the ruler is read; the ruler moves under it.
        c.rect(239., TOP + 58., 3., 42., color::ACCENT);
        let hint = if listed {
            "Turn to tune  ·  Select removes it  ·  Back to close"
        } else {
            "Turn to tune  ·  Select saves it  ·  Back to close"
        };
        c.text_center(240., 354., hint, Face::R15, color::MUTED);
    }
}
