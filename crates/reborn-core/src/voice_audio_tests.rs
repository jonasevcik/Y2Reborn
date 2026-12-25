use super::*;

/// Repeatable noise of about `level` RMS around `offset`.
fn noise(n: usize, level: f64, offset: i16, seed: &mut u64) -> Vec<i16> {
    (0..n)
        .map(|_| {
            *seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let unit = ((*seed >> 33) as f64 / (1u64 << 31) as f64) * 2.0 - 1.0;
            (unit * level * 1.732) as i16 + offset
        })
        .collect()
}

/// A voice-like tone of about `level` RMS.
fn tone(n: usize, level: f64, offset: i16) -> Vec<i16> {
    (0..n)
        .map(|i| {
            let t = i as f64 / f64::from(SAMPLE_RATE);
            ((t * 300.0 * std::f64::consts::TAU).sin() * level * 1.414) as i16 + offset
        })
        .collect()
}

fn seconds(s: f64) -> usize {
    (s * f64::from(SAMPLE_RATE)) as usize
}

fn recording(quiet_before: f64, speech: f64, quiet_after: f64, level: f64) -> Vec<i16> {
    let mut seed = 7;
    let mut r = noise(seconds(quiet_before), 12.0, -115, &mut seed);
    r.extend(tone(seconds(speech), level, -115));
    r.extend(noise(seconds(quiet_after), 12.0, -115, &mut seed));
    r
}

#[test]
fn speech_in_the_middle_is_cut_with_a_margin() {
    let r = recording(2.0, 1.5, 2.0, 500.0);
    let kept = prepare(r.clone()).expect("speech");
    // The speech, its margins and the silence around them.
    let expected = 1.5 + 0.8 + 0.8;
    let got = kept.len() as f64 / f64::from(SAMPLE_RATE);
    assert!(
        (got - expected).abs() < 0.1,
        "kept {got} s, wanted about {expected} s"
    );
    assert!(kept.len() < r.len());
    let pad = seconds(0.4);
    assert!(kept[..pad]
        .iter()
        .chain(&kept[kept.len() - pad..])
        .all(|&s| s == 0));
    assert!(kept[pad..pad + seconds(0.1)].iter().any(|&s| s != 0));
}

#[test]
fn the_margin_stops_at_the_ends_of_the_recording() {
    let r = recording(0.1, 1.0, 0.1, 500.0);
    let kept = prepare(r.clone()).expect("speech");
    assert_eq!(kept.len(), r.len() + 2 * seconds(0.4));
}

#[test]
fn quiet_speech_still_counts_but_noise_alone_does_not() {
    assert!(prepare(recording(1.0, 1.0, 1.0, 200.0)).is_some());
    let mut seed = 99;
    let silence = noise(seconds(4.0), 12.0, -115, &mut seed);
    assert_eq!(prepare(silence), None);
    assert_eq!(prepare(Vec::new()), None);
    assert_eq!(prepare(vec![0; 10]), None);
}

#[test]
fn a_click_is_not_speech() {
    let mut seed = 3;
    let mut r = noise(seconds(3.0), 12.0, -115, &mut seed);
    for s in &mut r[seconds(1.0)..seconds(1.0) + 100] {
        *s = 9000;
    }
    assert_eq!(prepare(r), None, "5 ms is a click, not a word");
}

#[test]
fn a_loud_room_does_not_hide_the_voice() {
    // Room noise of 120, voice of 900: four times the quiet fifth would be 480, a quarter of the
    // loudest 225; the lower one rules, and the voice passes while the room does not.
    let mut seed = 5;
    let mut r = noise(seconds(1.5), 120.0, 0, &mut seed);
    r.extend(tone(seconds(1.0), 900.0, 0));
    r.extend(noise(seconds(1.5), 120.0, 0, &mut seed));
    let kept = prepare(r).expect("speech");
    let got = kept.len() as f64 / f64::from(SAMPLE_RATE);
    assert!((got - 2.6).abs() < 0.15, "kept {got} s");
}

#[test]
fn the_offset_is_removed() {
    let mut s = recording(0.5, 1.0, 0.5, 400.0);
    remove_offset(&mut s);
    let mean: i64 = s.iter().map(|&x| i64::from(x)).sum::<i64>() / s.len() as i64;
    assert!(mean.abs() <= 1, "mean {mean}");
}

#[test]
fn the_wav_header_is_what_the_recognizer_reads() {
    let w = wav(&[1, -2, 3]);
    assert_eq!(&w[..4], b"RIFF");
    assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 36 + 6);
    assert_eq!(&w[8..16], b"WAVEfmt ");
    assert_eq!(u16::from_le_bytes(w[20..22].try_into().unwrap()), 1, "PCM");
    assert_eq!(u16::from_le_bytes(w[22..24].try_into().unwrap()), 1, "mono");
    assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 16_000);
    assert_eq!(u32::from_le_bytes(w[28..32].try_into().unwrap()), 32_000);
    assert_eq!(u16::from_le_bytes(w[34..36].try_into().unwrap()), 16);
    assert_eq!(&w[36..40], b"data");
    assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 6);
    assert_eq!(w.len(), 44 + 6);
    assert_eq!(i16::from_le_bytes(w[46..48].try_into().unwrap()), -2);
}
