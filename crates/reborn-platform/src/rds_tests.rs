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

/// A group of type 0A of station `code` whose block B carries `pty`.
fn typed(sequence: u32, code: u16, pty: u16) -> Group {
    Group {
        sequence,
        blocks: [code, pty << 5, 0, 0x4142],
        good: 15,
    }
}

#[test]
fn the_programme_type_counts_once_it_arrives_twice_alike() {
    let mut decoder = Decoder::default();
    // The first group only shows the station's code; then two alike.
    decoder.feed(&[typed(0, 0x5201, 10), typed(1, 0x5201, 10)]);
    assert_eq!(decoder.pty(), None, "heard once");
    decoder.feed(&[typed(2, 0x5201, 10)]);
    assert_eq!(decoder.pty(), Some(10));
    // A damaged block B does not replace it, a changed programme does once it repeats.
    decoder.feed(&[typed(3, 0x5201, 27), typed(4, 0x5201, 10)]);
    assert_eq!(decoder.pty(), Some(10));
    decoder.feed(&[typed(5, 0x5201, 24), typed(6, 0x5201, 24)]);
    assert_eq!(decoder.pty(), Some(24));
    // 0 is "no programme type", not a type.
    decoder.feed(&[typed(7, 0x5201, 0), typed(8, 0x5201, 0)]);
    assert_eq!(decoder.pty(), None);
    // Another station on the frequency starts over.
    decoder.feed(&[typed(9, 0x5201, 11), typed(10, 0x5201, 11)]);
    assert_eq!(decoder.pty(), Some(11));
    let others: Vec<_> = (11..17).map(|i| typed(i, 0x3301, 0)).collect();
    decoder.feed(&others);
    assert_eq!((decoder.pi(), decoder.pty()), (Some(0x3301), None));
}

#[test]
fn a_block_that_failed_its_check_gives_no_programme_type() {
    let mut decoder = Decoder::default();
    let mut groups: Vec<_> = (0..6).map(|i| typed(i, 0x5201, 10)).collect();
    for group in &mut groups {
        group.good &= !B;
    }
    decoder.feed(&groups);
    assert_eq!(decoder.pty(), None);
}

#[test]
fn the_programme_types_of_the_dumps_are_what_the_stations_send() {
    let pty = |dump| heard(dump).pty();
    assert_eq!(pty(include_str!("../testdata/rds/steady-a.txt")), Some(11));
    assert_eq!(pty(include_str!("../testdata/rds/steady-b.txt")), Some(7));
    assert_eq!(
        pty(include_str!("../testdata/rds/scrolling-a.txt")),
        Some(9)
    );
    // Noisy stations: the true type or nothing, never one of the damaged values.
    let noisy = pty(include_str!("../testdata/rds/noisy-a.txt"));
    assert!(matches!(noisy, Some(10) | None), "{noisy:?}");
}

/// A group 10A: two characters in each of blocks C and D, segment `at` of the name with `flag`.
fn pty_name_group(sequence: u32, flag: bool, at: u16, characters: &[u8; 4]) -> Group {
    Group {
        sequence,
        blocks: [
            0x5201,
            0xa000 | u16::from(flag) << 4 | at,
            u16::from_be_bytes([characters[0], characters[1]]),
            u16::from_be_bytes([characters[2], characters[3]]),
        ],
        good: 15,
    }
}

#[test]
fn the_programme_type_name_needs_both_halves_twice() {
    let mut decoder = Decoder::default();
    let mut sequence = 102;
    let mut send = |decoder: &mut Decoder, flag, at, text: &[u8; 4]| {
        decoder.feed(&[pty_name_group(sequence, flag, at, text)]);
        sequence += 1;
    };
    // The station's code first, twice.
    decoder.feed(&[typed(100, 0x5201, 0), typed(101, 0x5201, 0)]);
    send(&mut decoder, false, 0, b"Jazz");
    send(&mut decoder, false, 0, b"Jazz");
    assert_eq!(decoder.pty_name(), None, "one half");
    send(&mut decoder, false, 1, b" Roc");
    assert_eq!(decoder.pty_name(), None, "the second half once");
    send(&mut decoder, false, 1, b" Roc");
    assert_eq!(decoder.pty_name(), Some("Jazz Roc"));
    // The flag flips for another name: the old one goes, the new one needs its two halves.
    send(&mut decoder, true, 0, b"Folk");
    assert_eq!(decoder.pty_name(), None);
}

#[test]
fn a_damaged_half_of_the_programme_type_name_is_not_believed() {
    let mut decoder = Decoder::default();
    decoder.feed(&[typed(100, 0x5201, 0), typed(101, 0x5201, 0)]);
    let groups = [
        pty_name_group(102, false, 0, b"News"),
        pty_name_group(103, false, 0, b"News"),
        pty_name_group(104, false, 1, b"&Wxk"),
        pty_name_group(105, false, 1, b"Jaz?"),
        pty_name_group(106, false, 1, b"Info"),
    ];
    decoder.feed(&groups);
    assert_eq!(decoder.pty_name(), None);
}

/// Group 3A announcing RT+ in `code` (type and version of the group that carries its tags).
fn rt_plus_announcement(sequence: u32, code: u16, aid: u16) -> Group {
    Group {
        sequence,
        blocks: [0x5201, 0x3000 | code, 0, aid],
        good: 15,
    }
}

/// A tag group: (content type, start, length) twice, as the station sends it.
fn rt_plus_tags(
    sequence: u32,
    code: u16,
    running: bool,
    first: (u16, u16, u16),
    second: (u16, u16, u16),
) -> Group {
    let (t1, s1, l1) = first;
    let (t2, s2, l2) = second;
    let b = code << 11 | u16::from(running) << 3 | t1 >> 3;
    let c = (t1 & 7) << 13 | s1 << 7 | (l1 - 1) << 1 | t2 >> 5;
    let d = (t2 & 31) << 11 | s2 << 5 | (l2 - 1);
    Group {
        sequence,
        blocks: [0x5201, b, c, d],
        good: 15,
    }
}

/// A decoder that has the text "Aria Vox - Night Train" (with `gap` blanks before the title) and
/// feeds `rest` after it. The text is sent three times so it is confirmed.
fn song_decoder(gap: usize, flag: u16, rest: impl FnOnce(u32) -> Vec<Group>) -> (Decoder, u32) {
    let mut text = format!("Aria Vox -{}Night Train", " ".repeat(gap)).into_bytes();
    while text.len() % 4 != 0 {
        text.push(b' ');
    }
    let mut decoder = Decoder::default();
    let mut sequence = 0;
    for _ in 0..3 {
        for (at, part) in text.chunks(4).enumerate() {
            let part: [u8; 4] = part.try_into().unwrap();
            decoder.feed(&[text_group(sequence, flag, at as u16, &part, false)]);
            sequence += 1;
        }
    }
    // Every group is a new one (the decoder skips sequence numbers it has read).
    let mut groups = rest(sequence);
    for group in &mut groups {
        group.sequence = sequence;
        sequence += 1;
    }
    decoder.feed(&groups);
    (decoder, sequence)
}

const RT_PLUS_11A: u16 = 22;

#[test]
fn rt_plus_gives_the_artist_and_the_title() {
    // "Aria Vox - Night Train": artist 0..8, title from 11 (one blank after the dash).
    let (decoder, _) = song_decoder(1, 0, |s| {
        let announce = rt_plus_announcement(s, RT_PLUS_11A, RT_PLUS);
        let tags = |i| rt_plus_tags(s + i, RT_PLUS_11A, true, (1, 11, 11), (4, 0, 9));
        vec![announce, announce, tags(2), tags(3)]
    });
    assert_eq!(
        decoder.song(),
        Some(("Night Train".into(), Some("Aria Vox".into())))
    );
    assert_eq!(decoder.line().as_deref(), Some("Aria Vox – Night Train"));
    // The radio text is still there under it.
    assert_eq!(decoder.text(), Some("Aria Vox - Night Train"));
}

#[test]
fn rt_plus_counts_characters_of_the_text_as_sent_blanks_included() {
    // Three blanks after the dash: the title starts at 13. Counted on the collapsed text it would
    // not.
    let (decoder, _) = song_decoder(3, 0, |s| {
        let announce = rt_plus_announcement(s, RT_PLUS_11A, RT_PLUS);
        let tags = |i| rt_plus_tags(s + i, RT_PLUS_11A, true, (1, 13, 11), (4, 0, 9));
        vec![announce, announce, tags(2), tags(3)]
    });
    assert_eq!(decoder.line().as_deref(), Some("Aria Vox – Night Train"));
}

#[test]
fn rt_plus_with_a_title_alone_shows_the_title() {
    let (decoder, _) = song_decoder(1, 0, |s| {
        let announce = rt_plus_announcement(s, RT_PLUS_11A, RT_PLUS);
        let tags = |i| rt_plus_tags(s + i, RT_PLUS_11A, true, (1, 11, 11), (0, 0, 1));
        vec![announce, announce, tags(2), tags(3)]
    });
    assert_eq!(decoder.line().as_deref(), Some("Night Train"));
}

#[test]
fn the_radio_text_stands_when_rt_plus_gives_no_usable_title() {
    let text = Some("Aria Vox - Night Train".to_owned());
    let announce = |code, aid| {
        let group = rt_plus_announcement(0, code, aid);
        vec![group, group]
    };
    let tags = |code, running, first, second| {
        let group = rt_plus_tags(0, code, running, first, second);
        vec![group, group]
    };
    let (title, artist, nothing) = ((1, 11, 11), (4, 0, 9), (0, 0, 1));
    let cases = [
        ("no announcement", tags(RT_PLUS_11A, true, title, artist)),
        (
            "heard once only",
            [
                announce(RT_PLUS_11A, RT_PLUS),
                tags(RT_PLUS_11A, true, title, artist)[..1].to_vec(),
            ]
            .concat(),
        ),
        (
            "item not running",
            [
                announce(RT_PLUS_11A, RT_PLUS),
                tags(RT_PLUS_11A, false, title, artist),
            ]
            .concat(),
        ),
        (
            "artist without a title",
            [
                announce(RT_PLUS_11A, RT_PLUS),
                tags(RT_PLUS_11A, true, artist, nothing),
            ]
            .concat(),
        ),
        (
            "range outside the text",
            [
                announce(RT_PLUS_11A, RT_PLUS),
                tags(RT_PLUS_11A, true, (1, 50, 11), artist),
            ]
            .concat(),
        ),
        (
            "range of blanks",
            [
                announce(RT_PLUS_11A, RT_PLUS),
                tags(RT_PLUS_11A, true, (1, 22, 2), nothing),
            ]
            .concat(),
        ),
        (
            "another group type than announced",
            [
                announce(RT_PLUS_11A, RT_PLUS),
                tags(24, true, title, artist),
            ]
            .concat(),
        ),
        (
            "another application",
            [
                announce(RT_PLUS_11A, 0x4bd8),
                tags(RT_PLUS_11A, true, title, artist),
            ]
            .concat(),
        ),
    ];
    for (what, groups) in cases {
        let (decoder, _) = song_decoder(1, 0, |_| groups);
        assert_eq!(decoder.song(), None, "{what}");
        assert_eq!(decoder.text(), text.as_deref(), "{what}");
        assert_eq!(decoder.line(), text, "{what}");
    }
}

#[test]
fn rt_plus_in_another_announced_group_type_is_read_too() {
    // 12A is type 12, version A: code 24.
    let (decoder, _) = song_decoder(1, 0, |s| {
        let announce = rt_plus_announcement(s, 24, RT_PLUS);
        let tags = |i| rt_plus_tags(s + i, 24, true, (1, 11, 11), (4, 0, 9));
        vec![announce, announce, tags(2), tags(3)]
    });
    assert_eq!(decoder.line().as_deref(), Some("Aria Vox – Night Train"));
}

#[test]
fn rt_plus_groups_about_the_station_leave_the_song() {
    // Tag groups of a station name and a homepage (content types 31 and 39) come between.
    for alternating in [false, true] {
        let (decoder, _) = song_decoder(1, 0, |s| {
            let announce = rt_plus_announcement(s, RT_PLUS_11A, RT_PLUS);
            let song = rt_plus_tags(s, RT_PLUS_11A, true, (1, 11, 11), (4, 0, 9));
            let other = rt_plus_tags(s, RT_PLUS_11A, true, (31, 0, 4), (39, 0, 4));
            let mut groups = vec![announce, announce];
            groups.extend(if alternating {
                [song, other, song, other]
            } else {
                [song, song, other, other]
            });
            groups
        });
        assert_eq!(
            decoder.line().as_deref(),
            Some("Aria Vox – Night Train"),
            "alternating {alternating}"
        );
    }
}

#[test]
fn tags_that_move_before_the_new_text_arrives_do_not_cut_the_old_one() {
    let (mut decoder, sequence) = song_decoder(1, 0, |s| {
        let announce = rt_plus_announcement(s, RT_PLUS_11A, RT_PLUS);
        let tags = |i| rt_plus_tags(s + i, RT_PLUS_11A, true, (1, 11, 11), (4, 0, 9));
        vec![announce, announce, tags(2), tags(3)]
    });
    assert_eq!(decoder.line().as_deref(), Some("Aria Vox – Night Train"));
    // The next song's tags come twice before its text: they point into the old text.
    let moved = |i| rt_plus_tags(sequence + i, RT_PLUS_11A, true, (1, 3, 5), (4, 0, 1));
    decoder.feed(&[moved(0), moved(1), moved(2)]);
    assert_eq!(decoder.song(), None);
    assert_eq!(decoder.line().as_deref(), Some("Aria Vox - Night Train"));
}

#[test]
fn a_new_text_drops_the_tags_of_the_old_one() {
    let (mut decoder, mut sequence) = song_decoder(1, 0, |s| {
        let announce = rt_plus_announcement(s, RT_PLUS_11A, RT_PLUS);
        let tags = |i| rt_plus_tags(s + i, RT_PLUS_11A, true, (1, 11, 11), (4, 0, 9));
        vec![announce, announce, tags(2), tags(3)]
    });
    assert!(decoder.song().is_some());
    // Another text under the other flag: its tags (title 7..12) are not known yet, and the old ones
    // must not cut this text.
    let next = b"Ad: Buy now! Great deals    ";
    for _ in 0..3 {
        for (at, part) in next.chunks(4).enumerate() {
            let part: [u8; 4] = part.try_into().unwrap();
            decoder.feed(&[text_group(sequence, 1, at as u16, &part, false)]);
            sequence += 1;
        }
    }
    assert_eq!(decoder.song(), None);
    assert_eq!(decoder.line().as_deref(), Some("Ad: Buy now! Great deals"));
    // The new tags, twice, are believed.
    let tags = |i| rt_plus_tags(sequence + i, RT_PLUS_11A, true, (1, 4, 8), (4, 0, 2));
    decoder.feed(&[tags(0)]);
    assert_eq!(decoder.song(), None, "once is not enough");
    decoder.feed(&[tags(1)]);
    assert_eq!(decoder.line().as_deref(), Some("Ad – Buy now!"));
}

/// Replays a capture (`REBORN_RDS_CAPTURE`: per group a leading column, then "sequence A B C D
/// good"; a line starting with "=" begins another station) and prints, per station, what is shown
/// and which of it came from RT+. The captures are private: not in the repository.
#[test]
#[ignore = "needs a capture named by REBORN_RDS_CAPTURE"]
fn rt_plus_on_a_capture() {
    let path = std::env::var("REBORN_RDS_CAPTURE").expect("REBORN_RDS_CAPTURE");
    let capture = std::fs::read_to_string(path).unwrap();
    let mut stations: Vec<Vec<&str>> = vec![vec![]];
    for line in capture.lines() {
        if line.starts_with('=') {
            stations.push(vec![]);
        } else if let Some((_, group)) = line.split_once(' ') {
            stations.last_mut().unwrap().push(group);
        }
    }
    let mut songs = 0;
    for lines in stations {
        let mut decoder = Decoder::default();
        let mut shown: Vec<String> = vec![];
        for group in parse(&lines.join("\n")) {
            decoder.feed(&[group]);
            if decoder.song().is_some() {
                songs += 1;
            }
            if let Some(line) = decoder.line() {
                if shown.last() != Some(&line) {
                    shown.push(line);
                }
            }
        }
        println!("{} groups: {shown:?}", lines.len());
    }
    assert!(songs > 0, "no RT+ song in the capture");
}

/// The groups with the block of `bit` marked as failed.
fn without(mut groups: Vec<Group>, bit: u8) -> Vec<Group> {
    for group in &mut groups {
        group.good &= !bit;
    }
    groups
}

/// The same blocks `times` over, numbered from `from`.
fn repeated(from: u32, blocks: [u16; 4], times: u32) -> Vec<Group> {
    (from..from + times)
        .map(|sequence| Group {
            sequence,
            blocks,
            good: 15,
        })
        .collect()
}

#[test]
fn what_arrives_in_a_block_that_failed_its_check_is_not_read() {
    let name = name_groups(0x5201, b"STATION ", 5, 0);
    let heard = |groups: &[Group]| {
        let mut decoder = Decoder::default();
        decoder.feed(groups);
        decoder
    };
    assert_eq!(heard(&name).name(), Some("STATION"));
    assert_eq!(heard(&without(name.clone(), D)).name(), None);
    assert_eq!(heard(&without(name.clone(), B)).name(), None);
    assert_eq!(heard(&without(name, A)).pi(), None);
    // Radio text: blocks C and D in version A, D alone in version B.
    for (short, characters, needed) in [(false, b"Hi\r ", C | D), (true, b"  i\r", D)] {
        let text: Vec<Group> = (0..4)
            .map(|n| text_group(n, 0, 0, characters, short))
            .collect();
        assert!(heard(&text).text().is_some(), "short {short}");
        for bit in [C, D].into_iter().filter(|bit| needed & bit != 0) {
            let damaged = without(text.clone(), bit);
            assert_eq!(heard(&damaged).text(), None, "short {short}, block {bit}");
        }
    }
    // The country code is in block C of group 1A, variant 0.
    let country = repeated(0, [0x5201, 0x1000, 0x00a3, 0], 4);
    assert_eq!(heard(&country).ecc(), Some(0xa3));
    assert_eq!(heard(&without(country, C)).ecc(), None);
    for blocks in [[0x5201, 0x1000, 0x30a3, 0], [0x5201, 0x1800, 0x00a3, 0]] {
        assert_eq!(heard(&repeated(0, blocks, 4)).ecc(), None, "{blocks:x?}");
    }
}

#[test]
fn a_name_is_shown_once_it_has_come_twice_over() {
    let mut decoder = Decoder::default();
    // The first group only establishes the station, the second pass confirms the characters.
    decoder.feed(&name_groups(0x5201, b"STATION ", 3, 0));
    assert_eq!(decoder.name(), None, "confirmed once");
    decoder.feed(&name_groups(0x5201, b"STATION ", 1, 12));
    assert_eq!(decoder.name(), Some("STATION"));
    // Two letters or digits make a name, one does not (scrolled text passes through those).
    for (sent, shown) in [(b"A2      ", Some("A2")), (b"- A --  ", None)] {
        let mut decoder = Decoder::default();
        decoder.feed(&name_groups(0x5201, sent, 5, 0));
        assert_eq!(decoder.name(), shown);
    }
}

#[test]
fn the_beginning_of_a_text_is_not_the_whole_of_it() {
    let mut decoder = Decoder::default();
    let mut sequence = 0;
    let mut send = |decoder: &mut Decoder, at, part: &[u8; 4]| {
        decoder.feed(&[text_group(sequence, 0, at, part, false)]);
        sequence += 1;
    };
    for _ in 0..4 {
        send(&mut decoder, 0, b"Now ");
    }
    assert_eq!(decoder.text(), None, "segment 0 alone");
    for _ in 0..3 {
        send(&mut decoder, 1, b"on a");
        send(&mut decoder, 2, b"ir  ");
    }
    assert_eq!(decoder.text(), None, "no end yet");
    send(&mut decoder, 0, b"Now ");
    assert_eq!(decoder.text(), Some("Now on air"));
}

#[test]
fn a_station_that_scrolls_keeps_the_name_shown_in_a_short_list() {
    let mut decoder = Decoder::knowing(Some("OWN"));
    for i in 0..60u8 {
        let c = if i < 26 { b'A' + i } else { b'a' + i % 26 };
        let name = [c, c, c, b'0' + i / 10, b'0' + i % 10, b' ', b' ', b' '];
        decoder.feed(&name_groups(0x5201, &name, 3, u32::from(i) * 12));
    }
    assert_eq!(decoder.name(), Some("OWN"));
    assert_eq!(decoder.name.counted.len(), NAMES);
    assert!(decoder.name.counted.iter().any(|(name, _)| name == "OWN"));
}

#[test]
fn a_programme_type_name_needs_both_of_its_blocks() {
    let half = |sequence, at: u16| Group {
        sequence,
        blocks: [0x5201, 0xa000 | at, 0x4a61, 0x7a7a],
        good: 15,
    };
    let groups: Vec<Group> = (0..6).map(|n| half(n, (n % 2) as u16)).collect();
    let named = |groups: &[Group]| {
        let mut decoder = Decoder::default();
        decoder.feed(groups);
        decoder.pty_name().map(str::to_owned)
    };
    assert_eq!(named(&groups).as_deref(), Some("JazzJazz"));
    for bit in [C, D] {
        assert_eq!(named(&without(groups.clone(), bit)), None, "block {bit}");
    }
    // 10B is something else.
    let other: Vec<Group> = groups
        .iter()
        .map(|g| Group {
            blocks: [0x5201, g.blocks[1] | 0x0800, 0x4a61, 0x7a7a],
            ..*g
        })
        .collect();
    assert_eq!(named(&other), None);
}

/// A decoder that has the song's text and then hears `rest`, as `song_decoder`.
fn tagged(rest: impl Fn(u32) -> Vec<Group>) -> Option<(String, Option<String>)> {
    song_decoder(1, 0, rest).0.song()
}

fn song_tags(s: u32, code: u16) -> Group {
    rt_plus_tags(s, code, true, (1, 11, 11), (4, 0, 9))
}

#[test]
fn rt_plus_needs_its_announcement_twice_and_whole_tags() {
    let announce = |s| rt_plus_announcement(s, RT_PLUS_11A, RT_PLUS);
    let good = move |s| vec![announce(s), announce(s), song_tags(s, 22), song_tags(s, 22)];
    assert!(tagged(good).is_some());
    // Two announcements that differ are none.
    assert_eq!(
        tagged(|s| {
            let another = rt_plus_announcement(s, 24, RT_PLUS);
            vec![announce(s), another, song_tags(s, 24), song_tags(s, 24)]
        }),
        None
    );
    // The application's identification is in block D, and only in group 3A.
    assert_eq!(
        tagged(|s| {
            let mut groups = good(s);
            groups.splice(..2, without(vec![announce(s), announce(s)], D));
            groups
        }),
        None
    );
    assert_eq!(tagged(|s| without(good(s), C)), None, "the tags' block C");
    assert_eq!(
        tagged(|s| {
            let mut groups = good(s);
            for group in &mut groups[..2] {
                group.blocks[1] |= 0x0800;
            }
            groups
        }),
        None
    );
}

#[test]
fn rt_plus_content_of_another_kind_is_neither_title_nor_artist() {
    // 33 and 36 end in the same three bits as title (1) and artist (4); so do 9 and 12.
    for (first, second) in [(33, 36), (9, 12)] {
        let found = tagged(|s| {
            let announce = rt_plus_announcement(s, RT_PLUS_11A, RT_PLUS);
            let tags = rt_plus_tags(s, RT_PLUS_11A, true, (first, 11, 11), (second, 0, 9));
            vec![announce, announce, tags, tags]
        });
        assert_eq!(found, None, "{first} {second}");
    }
    // The second tag's type has its top bit apart from the rest.
    let found = tagged(|s| {
        let announce = rt_plus_announcement(s, RT_PLUS_11A, RT_PLUS);
        let tags = rt_plus_tags(s, RT_PLUS_11A, true, (1, 11, 11), (36, 0, 9));
        vec![announce, announce, tags, tags]
    });
    assert_eq!(found, Some(("Night Train".to_owned(), None)));
}

#[test]
fn rt_plus_holds_back_when_either_part_moves_and_only_then() {
    let announce = |s| rt_plus_announcement(s, RT_PLUS_11A, RT_PLUS);
    let then = |later: Group| {
        tagged(move |s| {
            let song = song_tags(s, 22);
            vec![announce(s), announce(s), song, song, later, later, later]
        })
    };
    assert!(then(song_tags(0, 22)).is_some(), "the same tags again");
    let title = rt_plus_tags(0, RT_PLUS_11A, true, (1, 3, 5), (4, 0, 9));
    let artist = rt_plus_tags(0, RT_PLUS_11A, true, (1, 11, 11), (4, 0, 4));
    assert_eq!(then(title), None);
    assert_eq!(then(artist), None);
    // The item pauses and runs again: the same words, so the song is back.
    let paused = rt_plus_tags(0, RT_PLUS_11A, false, (1, 11, 11), (4, 0, 9));
    assert_eq!(then(paused), None, "not running");
    assert!(tagged(|s| {
        let song = song_tags(s, 22);
        let pause = rt_plus_tags(s, RT_PLUS_11A, false, (1, 11, 11), (4, 0, 9));
        vec![
            announce(s),
            announce(s),
            song,
            song,
            pause,
            pause,
            song,
            song,
        ]
    })
    .is_some());
}
