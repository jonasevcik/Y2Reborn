//! The wheel click (#67, #77): a few milliseconds of tick on the wired output while no music plays,
//! in the paused stream or a sink kept (or opened) for it: the click plays over silence, and the
//! stream stops again. Voice Search's listening sound plays the same way.
use crate::volume::{decode, encode};
use reborn_core::PcmFormat;
use std::{
    f64::consts::PI,
    time::{Duration, Instant},
};

/// The click's peak at full volume, as a share of full scale; it follows the volume.
const LEVEL: f64 = 0.3;
/// How long the click sounds.
const LENGTH_MS: u32 = 4;
/// The tick's pitch and how fast it dies away.
const PITCH_HZ: f64 = 3000.0;
const DECAY_S: f64 = 0.0008;
/// A paused stream that clicked plays silence this long after the last click, then pauses again.
pub(super) const LINGER: Duration = Duration::from_secs(1);
/// A sink opened (or kept) for clicks stays open this long after the last one (#77).
pub(super) const CLICK_KEEP: Duration = Duration::from_secs(10);

/// The listening sound's peak at full volume; it follows the volume too.
const LISTENING_LEVEL: f64 = 0.3;
/// The listening sound: three bell notes up a C major chord (C6, E6, G6, each a little louder),
/// one every 50 ms, 280 ms in all. Picked by ear on 2026-12-18 from five made the same way.
const LISTENING_MS: u32 = 280;
const LISTENING_STEP_MS: u32 = 50;
const LISTENING_NOTES: [(f64, f64); 3] = [(1046.50, 0.8), (1318.51, 0.9), (1567.98, 1.0)];
/// A bell note's partials: a multiple of its pitch, its level and a share of the note's decay.
const BELL: [(f64, f64, f64); 3] = [(1.0, 1.0, 1.0), (2.0, 0.25, 0.5), (3.0, 0.08, 0.3)];
const BELL_ATTACK_S: f64 = 0.003;
const BELL_DECAY_S: f64 = 0.07;
/// The listening sound fades to zero over its last 30 ms.
const LISTENING_FADE_MS: u32 = 30;
/// A listening sound the sink never said it played (it failed, or a new song took the output) is
/// taken to be over this long after it was asked for.
const LISTENING_LATEST: Duration = Duration::from_secs(1);

/// What the sink thread plays over silence. The numbers are what `Playback` passes to it: a
/// listening sound asked for with a click is kept over the click.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sound {
    /// The wheel click (#67).
    #[default]
    Tick = 1,
    /// Voice Search listens: speak now.
    Listening = 2,
}

impl Sound {
    pub(super) fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Sound::Tick),
            2 => Some(Sound::Listening),
            _ => None,
        }
    }
    fn level(self) -> f64 {
        match self {
            Sound::Tick => LEVEL,
            Sound::Listening => LISTENING_LEVEL,
        }
    }
}

/// Where the last listening sound is, for the microphone, which must not record it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListeningSound {
    /// Asked for then, and not played out yet.
    Asked(Instant),
    /// Its last frame is heard by then.
    Ends(Instant),
}

impl ListeningSound {
    /// Until when what the microphone records may hold the sound, seen at `now`: until its end;
    /// one not played out yet overlaps all that was recorded up to now, but lasts no longer than
    /// `LISTENING_LATEST`.
    pub(crate) fn heard_until(self, now: Instant) -> Instant {
        match self {
            ListeningSound::Ends(at) => at,
            ListeningSound::Asked(at) => now.min(at + LISTENING_LATEST),
        }
    }
}

/// The click's samples at `rate`, from -1 to 1.
fn wave(rate: u32) -> Vec<f64> {
    let frames = (rate * LENGTH_MS / 1000) as usize;
    (0..frames)
        .map(|i| {
            let t = i as f64 / f64::from(rate);
            (-t / DECAY_S).exp() * (2.0 * PI * PITCH_HZ * t).sin()
        })
        .collect()
}

/// One bell note of `pitch`, `t` seconds after it was struck.
fn bell(pitch: f64, t: f64) -> f64 {
    let rise = if t < BELL_ATTACK_S {
        0.5 - 0.5 * (PI * t / BELL_ATTACK_S).cos()
    } else {
        1.0
    };
    let partials: f64 = BELL
        .iter()
        .map(|(ratio, level, decay)| {
            level * (-t / (BELL_DECAY_S * decay)).exp() * (2.0 * PI * pitch * ratio * t).sin()
        })
        .sum();
    rise * partials
}

/// The listening sound's samples at `rate`, from -1 to 1, starting and ending at zero.
fn listening_wave(rate: u32) -> Vec<f64> {
    let frames = (rate * LISTENING_MS / 1000) as usize;
    let step = (rate * LISTENING_STEP_MS / 1000) as usize;
    let mut wave: Vec<f64> = (0..frames)
        .map(|i| {
            let mut value = 0.0;
            for (k, (pitch, level)) in LISTENING_NOTES.iter().enumerate() {
                if i >= k * step {
                    value += level * bell(*pitch, (i - k * step) as f64 / f64::from(rate));
                }
            }
            value
        })
        .collect();
    let fade = (rate * LISTENING_FADE_MS / 1000) as usize;
    let start = wave.len() - fade;
    for (i, value) in wave[start..].iter_mut().enumerate() {
        *value *= 0.5 + 0.5 * (PI * (i + 1) as f64 / fade as f64).cos();
    }
    let peak = wave.iter().fold(0.0_f64, |peak, v| peak.max(v.abs()));
    for value in &mut wave {
        *value /= peak;
    }
    wave
}

fn full_scale(format: PcmFormat) -> f64 {
    match format {
        PcmFormat::S16LE => f64::from(i16::MAX),
        PcmFormat::S24LE => 8_388_607.0,
        PcmFormat::S32LE => f64::from(i32::MAX),
    }
}

/// The click or listening sound sounding in the output, as far as the sink took it.
#[derive(Default)]
pub(super) struct Click {
    tick: Vec<f64>,
    /// Made when first asked for at this rate (about 13 000 samples).
    listening: Vec<f64>,
    rate: u32,
    sound: Sound,
    at: Option<usize>,
}

impl Click {
    /// Starts `sound` at `rate`. A wheel step does not cut the listening sound short.
    pub(super) fn start(&mut self, rate: u32, sound: Sound) {
        if sound == Sound::Tick && self.at.is_some() && self.sound == Sound::Listening {
            return;
        }
        if rate != self.rate {
            self.tick = wave(rate);
            self.listening.clear();
            self.rate = rate;
        }
        if sound == Sound::Listening && self.listening.is_empty() {
            self.listening = listening_wave(rate);
        }
        self.sound = sound;
        self.at = Some(0);
    }
    pub(super) fn stop(&mut self) {
        self.at = None;
    }
    fn wave(&self) -> &[f64] {
        match self.sound {
            Sound::Tick => &self.tick,
            Sound::Listening => &self.listening,
        }
    }
    /// The rate the sound was made at.
    pub(super) fn rate(&self) -> u32 {
        self.rate
    }
    /// Add the rest of the sound to `pcm` (stereo frames) at the volume's `gain`. Like the gain's
    /// render, speculative: `advance` follows with the frames the sink took.
    pub(super) fn mix(&self, pcm: &mut [u8], format: PcmFormat, gain: f64) {
        let Some(at) = self.at else { return };
        let peak = self.sound.level() * gain * full_scale(format);
        let width = format.bytes_per_sample();
        let frames = pcm.chunks_exact_mut(format.bytes_per_frame());
        let mut sample = Vec::with_capacity(width);
        for (frame, value) in frames.zip(&self.wave()[at..]) {
            for slot in frame.chunks_exact_mut(width) {
                sample.clear();
                encode(decode(slot, format) + value * peak, format, &mut sample);
                slot.copy_from_slice(&sample);
            }
        }
    }
    /// The sink took `frames`; true when that was the last of a listening sound.
    pub(super) fn advance(&mut self, frames: usize) -> bool {
        let Some(at) = self.at else { return false };
        let length = self.wave().len();
        self.at = Some(at + frames).filter(|at| *at < length);
        self.at.is_none() && self.sound == Sound::Listening
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo16(values: &[i16]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|v| [*v, *v])
            .flat_map(i16::to_le_bytes)
            .collect()
    }

    #[test]
    fn a_click_rides_on_the_music_across_writes_and_follows_the_volume() {
        let mut click = Click::default();
        click.start(44_100, Sound::Tick);
        let length = click.wave().len();
        assert_eq!(length, 176);
        let music = stereo16(&[1000; 200]);
        let mut first = music.clone();
        click.mix(&mut first, PcmFormat::S16LE, 1.0);
        assert_ne!(first, music, "the click sounds over the music");
        assert_eq!(first[..4], music[..4], "it starts at zero");
        assert!(!click.advance(100));
        let mut second = music.clone();
        click.mix(&mut second, PcmFormat::S16LE, 0.0);
        assert_eq!(second, music, "no volume, no click");
        let mut quiet = music.clone();
        click.mix(&mut quiet, PcmFormat::S16LE, 0.5);
        assert_ne!(quiet, music);
        assert_eq!(
            quiet[76 * 4..],
            music[76 * 4..],
            "the rest after its end is untouched"
        );
        assert!(!click.advance(100), "a click is no listening sound");
        assert_eq!(click.at, None, "the click is over");
    }

    /// The sound picked by ear: these samples are the ones of the file listened to (48 kHz).
    #[test]
    fn the_listening_sound_is_the_one_picked() {
        let wave = listening_wave(48_000);
        assert_eq!(wave.len(), 13_440);
        for (i, heard) in [
            (1, 1.461_944_059_605_606_9e-5),
            (100, 0.426_596_354_151_937_3),
            (1000, -0.401_122_998_414_571_33),
            (2400, 0.201_211_505_378_650_37),
            (2500, -0.416_097_814_476_317_05),
            (4800, -0.255_789_051_745_791_1),
            (7000, -0.232_884_505_073_746_72),
            (13_000, -0.003_655_385_678_448_688_4),
        ] {
            assert!((wave[i] - heard).abs() < 1e-9, "{i}: {} {heard}", wave[i]);
        }
    }

    #[test]
    fn the_listening_sound_starts_and_ends_at_zero_and_follows_the_volume() {
        for rate in [44_100, 48_000, 96_000] {
            let wave = listening_wave(rate);
            assert_eq!(wave.len(), (rate * 280 / 1000) as usize);
            assert_eq!(wave[0], 0.0, "no pop at its start");
            assert_eq!(wave[wave.len() - 1], 0.0, "none at its end");
            let peak = wave.iter().fold(0.0_f64, |p, v| p.max(v.abs()));
            assert!((peak - 1.0).abs() < 1e-12);
        }
        let mut click = Click::default();
        click.start(48_000, Sound::Listening);
        let silence = stereo16(&[0; 13_440]);
        let mut loud = silence.clone();
        click.mix(&mut loud, PcmFormat::S16LE, 1.0);
        let top = |pcm: &[u8]| {
            pcm.as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b).unsigned_abs())
                .max()
                .unwrap()
        };
        let full = f64::from(top(&loud));
        assert!((full - LISTENING_LEVEL * 32767.0).abs() <= 1.0, "{full}");
        let mut quiet = silence.clone();
        click.mix(&mut quiet, PcmFormat::S16LE, 0.5);
        assert!((f64::from(top(&quiet)) - full / 2.0).abs() <= 1.0);
    }

    #[test]
    fn a_wheel_step_does_not_cut_the_listening_sound_short_and_its_end_is_told() {
        let mut click = Click::default();
        click.start(44_100, Sound::Listening);
        assert!(!click.advance(1000));
        click.start(44_100, Sound::Tick);
        assert_eq!((click.sound, click.at), (Sound::Listening, Some(1000)));
        assert!(!click.advance(11_000));
        assert!(click.advance(1000), "the last of it went out");
        assert_eq!(click.at, None);
        assert!(!click.advance(1000), "told once");
        click.start(44_100, Sound::Tick);
        assert_eq!(
            (click.sound, click.at),
            (Sound::Tick, Some(0)),
            "then it clicks"
        );
    }

    #[test]
    fn a_listening_sound_not_played_out_is_taken_to_last_until_now_but_at_most_a_second() {
        let asked = Instant::now();
        let ends = asked + Duration::from_millis(450);
        let now = asked + Duration::from_millis(300);
        assert_eq!(ListeningSound::Ends(ends).heard_until(now), ends);
        assert_eq!(ListeningSound::Asked(asked).heard_until(now), now);
        let late = asked + Duration::from_secs(3);
        assert_eq!(
            ListeningSound::Asked(asked).heard_until(late),
            asked + LISTENING_LATEST
        );
    }
}
