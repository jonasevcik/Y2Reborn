//! The dumps under `testdata/rds` are what a later-revision Y2 received (2026-12-11), about twelve
//! seconds of each station. They are anonymized: letters and digits are replaced by others (the
//! same one always by the same), programme codes by made-up ones, and groups that carry anything but
//! the name, the text and the country are blanked. What is left is what the decoder has to cope
//! with: repeats, damage, scrolling.
use super::*;

fn heard(dump: &str) -> Decoder {
    let mut decoder = Decoder::default();
    assert!(decoder.feed(&parse(dump)));
    decoder
}

#[test]
fn real_stations_give_their_names_and_texts() {
    let steady = heard(include_str!("../testdata/rds/steady-a.txt"));
    assert_eq!(steady.name(), Some("RILDPWEA"));
    assert!(steady
        .text()
        .unwrap()
        .starts_with("VEQPYE CPGIU - Cdnuzn gedze"));
    let other = heard(include_str!("../testdata/rds/steady-b.txt"));
    assert_eq!(other.name(), Some("D-VSTPVP"));
}

#[test]
fn damaged_groups_never_become_a_name() {
    // A weak station: a quarter of the blocks marked good are wrong.
    let weak = heard(include_str!("../testdata/rds/weak-a.txt"));
    assert!(
        matches!(weak.name(), Some("NIPT") | None),
        "{:?}",
        weak.name()
    );
    // Too noisy to confirm anything but its real name.
    let noisy = heard(include_str!("../testdata/rds/noisy-a.txt"));
    assert!(
        matches!(noisy.name(), Some("KER") | None),
        "{:?}",
        noisy.name()
    );
}

#[test]
fn a_scrolling_station_settles_on_its_own_name() {
    let scrolling = heard(include_str!("../testdata/rds/scrolling-a.txt"));
    assert_eq!(scrolling.name(), Some("D-NDXA"));
}

#[test]
fn two_names_taking_turns_do_not_flip() {
    let groups = parse(include_str!("../testdata/rds/alternating-a.txt"));
    let mut decoder = Decoder::default();
    let mut seen: Vec<String> = vec![];
    for group in groups {
        decoder.feed(&[group]);
        if let Some(name) = decoder.name() {
            if seen.last().is_none_or(|last| last != name) {
                seen.push(name.to_owned());
            }
        }
    }
    assert_eq!(seen.len(), 1, "{seen:?}");
}

/// Group lines for a name sent `times` over, by station `code`.
fn name_groups(code: u16, name: &[u8; 8], times: u32, from: u32) -> Vec<Group> {
    (0..times * 4)
        .map(|i| {
            let at = (i % 4) as u16;
            let pair = usize::from(at) * 2;
            Group {
                sequence: from + i,
                blocks: [
                    code,
                    at,
                    0,
                    u16::from_be_bytes([name[pair], name[pair + 1]]),
                ],
                good: 15,
            }
        })
        .collect()
}

#[test]
fn a_remembered_name_stays_until_another_clearly_replaces_it() {
    let mut decoder = Decoder::knowing(Some("OLD"));
    decoder.feed(&name_groups(0x5201, b"NEW     ", 5, 0));
    assert_eq!(decoder.name(), Some("OLD"));
    decoder.feed(&name_groups(0x5201, b"NEW     ", 6, 20));
    assert_eq!(decoder.name(), Some("NEW"));
}

#[test]
fn another_station_on_the_frequency_starts_over() {
    let mut decoder = Decoder::default();
    decoder.feed(&name_groups(0x5201, b"FIRST   ", 4, 0));
    assert_eq!(decoder.name(), Some("FIRST"));
    decoder.feed(&name_groups(0x5999, b"SECOND  ", 4, 16));
    assert_eq!(decoder.name(), Some("SECOND"));
}

#[test]
fn skipped_and_repeated_groups_are_not_read_again() {
    let groups = name_groups(0x5201, b"STATION ", 4, 0);
    let mut decoder = Decoder::default();
    decoder.skip(&groups);
    assert!(!decoder.feed(&groups));
    assert_eq!(decoder.name(), None);
}

/// Radio text group 2A, or 2B when `short`.
fn text_group(sequence: u32, flag: u16, at: u16, characters: &[u8; 4], short: bool) -> Group {
    let [c0, c1, d0, d1] = *characters;
    Group {
        sequence,
        blocks: [
            0x5201,
            0x2000 | if short { 0x0800 } else { 0 } | flag << 4 | at,
            u16::from_be_bytes([c0, c1]),
            u16::from_be_bytes([d0, d1]),
        ],
        good: 15,
    }
}

#[test]
fn radio_text_ends_at_a_return_or_when_the_station_starts_over() {
    let mut decoder = Decoder::default();
    // With a carriage return; the first group only establishes the station.
    let ended = [b"Now ", b"on a", b"ir\r "];
    let mut sequence = 0;
    for _ in 0..3 {
        for (at, part) in ended.iter().enumerate() {
            decoder.feed(&[text_group(sequence, 0, at as u16, part, false)]);
            sequence += 1;
        }
    }
    assert_eq!(decoder.text(), Some("Now on air"));
    // A new flag, no return: shown once segment 0 comes round again.
    let open = [b"Next", b" up!"];
    for _ in 0..3 {
        for (at, part) in open.iter().enumerate() {
            decoder.feed(&[text_group(sequence, 1, at as u16, part, false)]);
            sequence += 1;
        }
    }
    assert_eq!(decoder.text(), Some("Next up!"));
    // The two-character form carries its text in block D alone.
    for _ in 0..3 {
        for (at, part) in [b"..OK", b"..!\r"].iter().enumerate() {
            decoder.feed(&[text_group(sequence, 0, at as u16, part, true)]);
            sequence += 1;
        }
    }
    assert_eq!(decoder.text(), Some("OK!"));
}

#[test]
fn a_weak_station_still_gets_its_text_through() {
    // A weak station, 24 seconds: some groups arrive claiming another text.
    let weak = heard(include_str!("../testdata/rds/weak-b.txt"));
    assert_eq!(weak.text(), Some("IOJDIQBG NDXA 745.2 BG"));
}

#[test]
fn stray_groups_neither_restart_nor_hold_back_a_text() {
    let parts = [b"Now ", b"on a", b"ir!!"];
    // After every pass: a group claiming a new text, or one claiming a far segment.
    for stray in [(1, 2), (0, 15)] {
        let mut decoder = Decoder::default();
        let mut sequence = 0;
        for pass in 0..4 {
            for (at, part) in parts.iter().enumerate() {
                decoder.feed(&[text_group(sequence, 0, at as u16, part, false)]);
                sequence += 1;
            }
            decoder.feed(&[text_group(
                sequence,
                stray.0,
                stray.1,
                &[b'#', b'0' + pass, b'?', b'#'],
                false,
            )]);
            sequence += 1;
        }
        decoder.feed(&[text_group(sequence, 0, 0, parts[0], false)]);
        assert_eq!(decoder.text(), Some("Now on air!!"), "stray {stray:?}");
    }
}

#[test]
fn a_shorter_text_replaces_a_longer_one_without_a_new_flag() {
    let mut decoder = Decoder::default();
    let mut sequence = 0;
    let mut seen: Vec<String> = vec![];
    for parts in [&[b"A lo", b"nger", b" one"][..], &[b"Shor", b"t   "][..]] {
        for _ in 0..4 {
            for (at, part) in parts.iter().enumerate() {
                decoder.feed(&[text_group(sequence, 0, at as u16, part, false)]);
                sequence += 1;
                if let Some(text) = decoder.text() {
                    if seen.last().is_none_or(|last| last != text) {
                        seen.push(text.to_owned());
                    }
                }
            }
        }
    }
    assert_eq!(decoder.text(), Some("Short"));
    // Never a piece of either on the way.
    assert_eq!(seen, ["A longer one", "Short"]);
}

#[test]
fn a_full_list_of_scrolled_names_still_takes_the_stations_own() {
    let mut decoder = Decoder::default();
    // Thirty different names, each heard once.
    for i in 0..30u8 {
        let c = if i < 26 { b'A' + i } else { b'a' + i - 26 };
        decoder.feed(&name_groups(0x5201, &[c; 8], 2, u32::from(i) * 8));
    }
    assert_eq!(decoder.name(), None);
    decoder.feed(&name_groups(0x5201, b"STATION ", 4, 240));
    assert_eq!(decoder.name(), Some("STATION"));
}

#[test]
fn the_character_set_has_its_accents() {
    assert_eq!(HIGH.chars().count(), 127);
    assert_eq!(decode(&[0x91, 0xcb, 0xd9, 0xf5]), "äČÜý");
    assert_eq!(decode(b"Stra\x8de"), "Straße");
    assert_eq!(decode(b"  A\x0a  B \x00"), "A B");
}

#[test]
fn the_station_code_and_the_country_come_from_the_dumps() {
    // One station sends its country (group 1A with its extended country code).
    let sent = heard(include_str!("../testdata/rds/country-sent.txt"));
    assert_eq!((sent.pi(), sent.ecc()), (Some(0x5fb5), Some(0xa3)));
    // Another never does; a third sends 00, which means unset.
    let none = heard(include_str!("../testdata/rds/no-country.txt"));
    assert_eq!((none.pi(), none.ecc()), (Some(0x5b31), None));
    let unset = heard(include_str!("../testdata/rds/country-unset.txt"));
    assert_eq!((unset.pi(), unset.ecc()), (Some(0x56f2), None));
}

#[test]
fn a_country_code_counts_once_it_arrives_twice_alike() {
    let group = |sequence, ecc: u16| Group {
        sequence,
        blocks: [0x5201, 0x1000, ecc, 0],
        good: 15,
    };
    let mut decoder = Decoder::default();
    decoder.feed(&[group(0, 0xa3), group(1, 0xa3), group(2, 0xa3)]);
    assert_eq!(decoder.ecc(), Some(0xa3));
    // A station with the linkage actuator set (bit 15) still sends its country code in 1A.
    let mut linked = Decoder::default();
    let with_la = |sequence| Group {
        sequence,
        blocks: [0x5201, 0x1000, 0x80a3, 0],
        good: 15,
    };
    linked.feed(&[with_la(0), with_la(1), with_la(2)]);
    assert_eq!(linked.ecc(), Some(0xa3));
    // One damaged group does not replace it.
    decoder.feed(&[group(3, 0x31)]);
    assert_eq!(decoder.ecc(), Some(0xa3));
    // Another station on the frequency has its own.
    let mut other = Decoder::default();
    other.feed(&[group(0, 0xa3), group(1, 0xa3), group(2, 0xa3)]);
    assert_eq!(other.ecc(), Some(0xa3));
    other.feed(&[Group {
        sequence: 3,
        blocks: [0x3301, 0x1000, 0xe1, 0],
        good: 15,
    }]);
    assert_eq!(other.ecc(), Some(0xa3), "a new station needs four groups");
    for sequence in 4..9 {
        other.feed(&[Group {
            sequence,
            blocks: [0x3301, 0x1000, 0xe1, 0],
            good: 15,
        }]);
    }
    assert_eq!((other.pi(), other.ecc()), (Some(0x3301), Some(0xe1)));
}
