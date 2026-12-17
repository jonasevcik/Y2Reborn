//! Voice Search, the sound side (pure): cut the recording to the speech and wrap it as a WAV file.
//!
//! The microphone is 16 kHz mono 16-bit. Its noise floor is about 12 (RMS) and speech 200 to 900,
//! with a constant offset of about -115 that the recognizer does not need.

/// What the recognizer wants: 16 000 samples a second, one channel.
pub const SAMPLE_RATE: u32 = 16_000;
/// A hold longer than this is cut: the recognizer takes 30 s at most, and a song name is short.
pub const MAX_SECONDS: u32 = 12;
/// The first part of a recording holds the pop of the microphone switching on.
pub const POP_MS: u32 = 250;

const FRAME: usize = (SAMPLE_RATE as usize) / 50;
/// Quiet room: at least this much is speech, whatever the noise says.
const MIN_THRESHOLD: f64 = 150.0;
/// Speech is the part with this many frames in a row above the threshold.
const RUN: usize = 3;
/// Kept around the speech so a soft first or last word survives.
const MARGIN: usize = (SAMPLE_RATE as usize) * 2 / 5;
/// Silence put before and after the clip. The matcher's limits were measured on clips with this
/// much silence around them (`tools/voice/hear.py`), so the player's clips get the same.
const PAD: usize = (SAMPLE_RATE as usize) * 2 / 5;

/// Takes the constant offset out.
pub fn remove_offset(samples: &mut [i16]) {
    if samples.is_empty() {
        return;
    }
    let sum: i64 = samples.iter().map(|&s| i64::from(s)).sum();
    let mean = sum / samples.len() as i64;
    for s in samples {
        *s = (i64::from(*s) - mean).clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
    }
}

fn frame_levels(samples: &[i16]) -> Vec<f64> {
    samples
        .chunks(FRAME)
        .map(|f| {
            let sum: f64 = f.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
            (sum / f.len() as f64).sqrt()
        })
        .collect()
}

/// The speech in a recording, with a margin: the range of samples to keep, or none when nobody
/// spoke. A frame is 20 ms; the threshold is four times the level of the quiet fifth of the
/// frames, but at least 150 and at most a quarter of the loudest frame (a loud room still lets
/// the voice through).
pub fn speech_range(samples: &[i16]) -> Option<std::ops::Range<usize>> {
    let levels = frame_levels(samples);
    if levels.len() < RUN {
        return None;
    }
    let mut sorted = levels.clone();
    sorted.sort_by(f64::total_cmp);
    let quiet = sorted[sorted.len() / 5];
    let loudest = sorted[sorted.len() - 1];
    let threshold = MIN_THRESHOLD.max((4.0 * quiet).min(loudest / 4.0));
    let active = |i: usize| levels[i] >= threshold;
    let first = (0..=levels.len() - RUN).find(|&i| (i..i + RUN).all(active))?;
    let last = (RUN - 1..levels.len())
        .rev()
        .find(|&i| (i + 1 - RUN..=i).all(active))?;
    let start = (first * FRAME).saturating_sub(MARGIN);
    let end = ((last + 1) * FRAME + MARGIN).min(samples.len());
    Some(start..end)
}

/// The recording as it goes to the recognizer: offset removed, cut to the speech, silence around
/// it. None: no speech.
pub fn prepare(mut samples: Vec<i16>) -> Option<Vec<i16>> {
    remove_offset(&mut samples);
    let range = speech_range(&samples)?;
    let mut clip = Vec::with_capacity(range.len() + 2 * PAD);
    clip.resize(PAD, 0);
    clip.extend_from_slice(&samples[range]);
    clip.resize(clip.len() + PAD, 0);
    Some(clip)
}

/// A WAV file (RIFF, PCM, 16 bit, mono) of `samples`.
pub fn wav(samples: &[i16]) -> Vec<u8> {
    let data = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX - 36);
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
#[path = "voice_audio_tests.rs"]
mod tests;
