use super::*;
use std::sync::OnceLock;

/// The built-in English word list, unpacked once for all tests.
fn words() -> &'static Words {
    static WORDS: OnceLock<Words> = OnceLock::new();
    WORDS.get_or_init(Words::english)
}

fn song(id: i64, artist: &str, title: &str, album: &str) -> Song {
    Song {
        id,
        artist: artist.to_string(),
        title: title.to_string(),
        album: album.to_string(),
        track: u32::try_from(id).unwrap_or(0),
        ..Song::default()
    }
}

/// A small library of made-up artists, albums and songs.
fn library() -> Index {
    let mut songs = vec![
        song(1, "Alpha Foxes", "505", "Night Owls"),
        song(2, "Alpha Foxes", "Moonlight Drive", "Night Owls"),
        song(3, "Alpha Foxes", "Hollow Bones (Remastered)", "Night Owls"),
        song(4, "Beta Wolves", "Intro", "Howl"),
        song(5, "Gamma Ray Gun", "Intro", "Gamma Ray Gun"),
        song(
            6,
            "Delta Dust",
            "Rolling Thunder feat. Epsilon",
            "Silver Rain",
        ),
        song(7, "Delta Dust", "Silver Rain", "Silver Rain"),
        // A single: its album is the song.
        song(
            8,
            "Mister Zeta",
            "Simon & Garfunkel Night",
            "Simon & Garfunkel Night",
        ),
        song(9, "Zeta and the Rockets", "Mr. Brightside Blues", ""),
        song(10, "Sigma", "Sigma", ""),
        song(11, "Eta Quartet; Theta Players", "Night Train", ""),
        song(12, "Šárka Řezníčková", "Čeřený Zítřek", "Zítřek"),
        song(13, "Beta Wolves", "Last Light of Autumn", "Howl"),
        song(14, "Gamma Ray Gun", "Last Light of Winter", "Gamma Ray Gun"),
        song(15, "Narrator", "Chapter One", "A Long Book"),
        song(16, "Narrator", "Chapter Two", "A Long Book"),
        song(17, "Various", "Rainy Night", "Kings of the Road"),
        song(18, "Others", "Long Road Home", "Kings of the Road"),
    ];
    songs[14].book = true;
    songs[15].book = true;
    for s in &mut songs[16..] {
        s.album_artist = "Road Crew".into();
    }
    Index::build(&songs, words())
}

fn plays(o: &Outcome) -> Pick {
    match o {
        Outcome::Play(p) => p.clone(),
        other => panic!("expected Play, got {other:?}"),
    }
}

fn album(name: &str, artist: &str) -> Pick {
    Pick::Album {
        name: name.into(),
        artist: artist.into(),
    }
}

#[test]
fn normalize_groups_names_that_are_the_same() {
    assert_eq!(normalize("505"), "five o five");
    assert_eq!(normalize("5.05."), "five o five");
    assert_eq!(normalize("1,000 Miles"), "one o o o miles");
    assert_eq!(normalize("Don't Stop (Live)"), "dont stop");
    assert_eq!(normalize("Hollow Bones [2011 Remaster]"), "hollow bones");
    assert_eq!(normalize("Rock and Roll"), "rock & roll");
    assert_eq!(normalize("Rock & Roll"), "rock & roll");
    assert_eq!(normalize("Mr. Smith"), normalize("Mister Smith"));
    assert_eq!(normalize("Song (feat. Someone)"), "song");
    assert_eq!(normalize("Šárka Řezníčková"), "sarka reznickova");
    assert_eq!(normalize("Straße"), "strasse");
    assert_eq!(normalize("  ...  "), "");
    assert_eq!(normalize("[Intro]"), "intro");
}

#[test]
fn bit_parallel_matches_the_plain_algorithm() {
    fn plain(a: &[u8], b: &[u8]) -> usize {
        let mut row = vec![0usize; b.len() + 1];
        for &x in a {
            let mut diagonal = 0;
            for (j, &y) in b.iter().enumerate() {
                let up = row[j + 1];
                row[j + 1] = if x == y { diagonal + 1 } else { up.max(row[j]) };
                diagonal = up;
            }
        }
        row[b.len()]
    }
    let mut seed = 11u64;
    let mut word = |n: usize, alphabet: u64| -> Vec<u8> {
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                b'A' + ((seed >> 40) % alphabet) as u8
            })
            .collect()
    };
    // Lengths on both sides of the word borders (64, 128) and a small alphabet for many matches.
    for (m, n) in [
        (1, 5),
        (13, 40),
        (63, 70),
        (64, 64),
        (65, 30),
        (127, 200),
        (128, 90),
        (190, 190),
    ] {
        for alphabet in [2, 5, 16] {
            let (p, t) = (word(m, alphabet), word(n, alphabet));
            assert_eq!(
                Pattern::new(&p).lcs(&t),
                plain(&p, &t),
                "{m} x {n} over {alphabet}"
            );
        }
    }
}

#[test]
fn what_was_heard_may_say_play_album_or_by() {
    let forms = |heard: &str| -> Vec<(String, bool)> {
        variants(heard)
            .into_iter()
            .map(|v| (v.sounds, v.albums_only))
            .collect()
    };
    // "play Moonlight": the word "play" is not part of the name, but may be the start of one.
    assert_eq!(
        forms("pleɪmunlaɪt"),
        [
            ("MUNLAIT".to_owned(), false),
            ("PLEIMUNLAIT".to_owned(), false)
        ]
    );
    // "play" alone is what was said.
    assert_eq!(forms("pleɪ"), [("PLEI".to_owned(), false)]);
    // "album Howl": also only among the albums.
    assert_eq!(
        forms("ælbəmhaʊl"),
        [("ALPMHAUL".to_owned(), false), ("HAUL".to_owned(), true)]
    );
    // "Intro by Beta Wolves": also with the artist first, as the library has it.
    assert_eq!(
        forms("ɪntɹoʊbaɪbeɪtəwʊlvz"),
        [
            ("INTROUPAIPEITFULFS".to_owned(), false),
            ("PEITFULFSINTROU".to_owned(), false)
        ]
    );
    assert!(forms("").is_empty());
    assert!(forms("ˈː▁").is_empty());
}

#[test]
fn artist_and_title_play_that_song_and_queue_the_artists_songs() {
    let index = library();
    // "Alpha Foxes, five oh five".
    let pick = plays(&index.decide("ælfəfɑksɪzfaɪvoʊfaɪv", false));
    assert_eq!(pick, Pick::Song(1));
    // The queue is the artist's songs, from the one heard.
    let queue = index.queue(&pick).expect("queue");
    assert_eq!(
        (queue.name.as_str(), queue.songs, queue.from),
        ("Alpha Foxes", vec![1, 2, 3], 0)
    );
    let queue = index.queue(&Pick::Song(3)).expect("queue");
    assert_eq!((queue.songs, queue.from), (vec![1, 2, 3], 2));
}

#[test]
fn every_way_to_say_a_song_finds_it() {
    let index = library();
    for heard in [
        // "Alpha Foxes 505", the way ZIPA writes a weak vowel and an English voice.
        "ælfəfɑksɪzfaɪvoʊfaɪv",
        "alfafoksesfajvofajv",
        // "Play 505 by Alpha Foxes".
        "pleɪfaɪvoʊfaɪvbaɪælfəfɑksɪz",
        // "Alpha Foxes, pět set pět", in Czech.
        "alfafoksespjɛtsɛtpjɛt",
    ] {
        assert_eq!(plays(&index.decide(heard, false)), Pick::Song(1), "{heard}");
    }
}

#[test]
fn a_misheard_name_still_finds_the_song() {
    let index = library();
    // "Alfa Fox Moonlight Drive", with the "x" lost and a "w" for the "v".
    assert_eq!(
        plays(&index.decide("ælfəfɑkmunlaɪtdɹaɪw", false)),
        Pick::Song(2)
    );
    // "Delta Dust, Rolling Thunder" with a Czech "r".
    assert_eq!(
        plays(&index.decide("dɛltadastrolinktandr", false)),
        Pick::Song(6)
    );
}

#[test]
fn brackets_and_guests_in_the_library_are_not_needed() {
    let index = library();
    assert_eq!(plays(&index.decide("hɑloʊboʊnz", false)), Pick::Song(3));
    assert_eq!(plays(&index.decide("ɹoʊlɪŋθʌndɚ", false)), Pick::Song(6));
}

#[test]
fn an_artist_alone_plays_all_their_songs_from_the_first() {
    let index = library();
    // The weak vowel of "Foxes" as the model writes it, and as the word list has it: an ə.
    let pick = plays(&index.decide("ælfəfɑksəz", false));
    assert_eq!(pick, Pick::Artist("Alpha Foxes".into()));
    assert_eq!(
        index.queue(&pick).map(|q| (q.songs, q.from)),
        Some((vec![1, 2, 3], 0))
    );
    // One name of a multi-artist tag finds the songs too.
    let pick = plays(&index.decide("θeɪtəpleɪɚz", false));
    assert_eq!(pick, Pick::Artist("Theta Players".into()));
    assert_eq!(
        index.queue(&pick).map(|q| (q.songs, q.from)),
        Some((vec![11], 0))
    );
}

#[test]
fn an_album_plays_from_its_first_song() {
    let index = library();
    // "Night Owls", "album Night Owls", "Alpha Foxes Night Owls".
    for heard in ["naɪtaʊlz", "ælbəmnaɪtaʊlz", "ælfəfɑksɪznaɪtaʊlz"] {
        let pick = plays(&index.decide(heard, false));
        assert_eq!(pick, album("Night Owls", ""), "{heard}");
    }
    let queue = index.queue(&album("Night Owls", "")).expect("queue");
    assert_eq!(
        (queue.name.as_str(), queue.songs, queue.from),
        ("Night Owls", vec![1, 2, 3], 0)
    );
    assert_eq!(index.album_artist("Night Owls", ""), Some("Alpha Foxes"));
    // An album artist names the album and is said with it.
    let pick = plays(&index.decide("ɹoʊdkɹukɪŋzʌvðəɹoʊd", true));
    assert_eq!(pick, album("Kings of the Road", "Road Crew"));
    assert_eq!(index.queue(&pick).map(|q| q.songs), Some(vec![17, 18]));
    assert_eq!(
        index.album_artist("Kings of the Road", "Road Crew"),
        Some("Road Crew")
    );
}

#[test]
fn an_album_of_one_song_is_that_song() {
    let index = library();
    let o = index.decide("saɪmənændɡɑɹfʌŋkəlnaɪt", false);
    assert_eq!(o, Outcome::Play(Pick::Song(8)));
    assert_eq!(
        index.album_artist("Simon & Garfunkel Night", ""),
        Some("Mister Zeta")
    );
    assert!(index.queue(&album("Simon & Garfunkel Night", "")).is_some());
}

#[test]
fn an_album_and_its_title_song_ask_and_play_the_album_unseen() {
    let index = library();
    // "Silver Rain": the album and its second song.
    let heard = "sɪlvɚɹeɪn";
    assert_eq!(
        index.decide(heard, false),
        Outcome::Choose(vec![album("Silver Rain", ""), Pick::Song(7)])
    );
    assert_eq!(
        index.decide(heard, true),
        Outcome::Play(album("Silver Rain", ""))
    );
    // "album Silver Rain" says which.
    assert_eq!(
        index.decide("ælbəmsɪlvɚɹeɪn", false),
        Outcome::Play(album("Silver Rain", ""))
    );
}

#[test]
fn an_artist_and_their_own_album_or_song_ask_and_play_the_artist_unseen() {
    let index = library();
    // "Sigma" is the artist and their song.
    assert_eq!(
        index.decide("sɪɡmə", false),
        Outcome::Choose(vec![Pick::Artist("Sigma".into()), Pick::Song(10)])
    );
    assert_eq!(
        index.decide("sɪɡmə", true),
        Outcome::Play(Pick::Artist("Sigma".into()))
    );
    // "Gamma Ray Gun" is the artist and their album.
    let heard = "ɡæməɹeɪɡʌn";
    assert_eq!(
        index.decide(heard, false),
        Outcome::Choose(vec![
            Pick::Artist("Gamma Ray Gun".into()),
            album("Gamma Ray Gun", "")
        ])
    );
    assert_eq!(
        index.decide(heard, true),
        Outcome::Play(Pick::Artist("Gamma Ray Gun".into()))
    );
}

#[test]
fn a_title_several_artists_have_asks_and_never_plays() {
    let index = library();
    let o = index.decide("ɪntɹoʊ", false);
    let Outcome::Choose(list) = o else {
        panic!("expected Choose, got {o:?}")
    };
    assert_eq!(list, vec![Pick::Song(4), Pick::Song(5)]);
    // With the screen off nobody can answer.
    assert_eq!(index.decide("ɪntɹoʊ", true), Outcome::NoMatch);
    // With the artist the song is clear.
    assert_eq!(
        plays(&index.decide("ɡæməɹeɪɡʌnɪntɹoʊ", false)),
        Pick::Song(5)
    );
}

#[test]
fn a_close_call_asks() {
    let index = library();
    // "Last Light of".
    let o = index.decide("læstlaɪtʌv", false);
    let Outcome::Choose(list) = o else {
        panic!("expected Choose, got {o:?}")
    };
    assert!(
        list.contains(&Pick::Song(13)) && list.contains(&Pick::Song(14)),
        "{list:?}"
    );
    assert!(list.len() <= MAX_CHOICES);
    assert_eq!(index.decide("læstlaɪtʌv", true), Outcome::NoMatch);
}

#[test]
fn what_the_library_does_not_have_is_no_match() {
    let index = library();
    for heard in [
        // "Okay", "Purple Elephant Parade", "the the the", silence.
        "oʊkeɪ",
        "pɝpəlɛləfəntpəɹeɪd",
        "ðəðəðə",
        "",
        "ˈ",
    ] {
        assert_eq!(index.decide(heard, false), Outcome::NoMatch, "{heard:?}");
    }
    assert_eq!(Index::default().decide("ælfə", false), Outcome::NoMatch);
}

#[test]
fn audiobooks_are_not_found() {
    let index = library();
    // "Chapter One", "A Long Book", "Narrator": whatever else sounds a bit like them, never a book.
    let book = |p: &Pick| match p {
        Pick::Song(id) => [15, 16].contains(id),
        Pick::Artist(name) => name == "Narrator",
        Pick::Album { name, .. } => name == "A Long Book",
    };
    for heard in ["tʃæptɚwʌn", "əlɔŋbʊk", "næɹeɪtɚ"] {
        for blind in [false, true] {
            match index.decide(heard, blind) {
                Outcome::Play(p) => assert!(!book(&p), "{heard:?}: {p:?}"),
                Outcome::Choose(list) => assert!(!list.iter().any(book), "{heard:?}: {list:?}"),
                Outcome::NoMatch => {}
            }
        }
    }
    assert_eq!(index.queue(&Pick::Song(15)), None);
}

#[test]
fn the_screen_off_plays_only_a_sure_hit() {
    let index = library();
    assert_eq!(
        plays(&index.decide("ælfəfɑksɪzfaɪvoʊfaɪv", true)),
        Pick::Song(1)
    );
    // "Alpha Foxes Moonlight": close, but not sure. With a screen the list shows it, without it
    // nothing plays.
    let heard = "ælfəfɑksəzmunlaɪt";
    let o = index.decide(heard, false);
    let Outcome::Choose(list) = o else {
        panic!("expected Choose, got {o:?}")
    };
    assert!(list.contains(&Pick::Song(2)), "{list:?}");
    assert_eq!(index.decide(heard, true), Outcome::NoMatch);
    // "Rolling Thunder Delta": sure enough to play while the screen shows what plays, not unseen.
    let heard = "ɹoʊlɪŋθʌndɚdɛltə";
    assert_eq!(index.decide(heard, false), Outcome::Play(Pick::Song(6)));
    assert_eq!(index.decide(heard, true), Outcome::NoMatch);
}

#[test]
fn czech_names_are_found_as_czech_says_them() {
    let index = library();
    // "Šárka Řezníčková, Čeřený Zítřek", the ř heard as ʒ.
    assert_eq!(
        plays(&index.decide("ʃaːrkaʒɛɲiːtʃkovaːtʃɛʒɛniːziːtʃɛk", false)),
        Pick::Song(12)
    );
    assert_eq!(
        plays(&index.decide("ʃaːrkarʒɛzɲiːtʃkovaː", false)),
        Pick::Artist("Šárka Řezníčková".into())
    );
}

#[test]
fn and_and_mister_are_said_either_way() {
    let index = library();
    assert_eq!(
        plays(&index.decide("saɪmənəndɡɑɹfʌŋkəlnaɪt", false)),
        Pick::Song(8)
    );
    assert_eq!(
        plays(&index.decide("mɪstɚziːtə", false)),
        Pick::Artist("Mister Zeta".into())
    );
    assert_eq!(
        plays(&index.decide("mɪstɚbɹaɪtsaɪdbluz", false)),
        Pick::Song(9)
    );
}

#[test]
fn a_long_text_is_cut_not_a_crash() {
    let index = library();
    let long = "ælfəfɑksɪz".repeat(100);
    let _ = index.decide(&long, false);
    let tag = "x".repeat(70_000);
    let big = Index::build(&[song(1, &tag, &tag, &tag)], words());
    assert!(!big.is_empty());
    let _ = big.decide("ks", false);
}

#[test]
fn a_big_library_is_searched_fast() {
    // 120 000 songs, each its own: the biggest card Reborn takes. Names are made up from the
    // digits of a counter, one word a digit.
    let names = [
        "amber", "bright", "crimson", "dusk", "ember", "frost", "golden", "hollow", "ivory", "jade",
    ];
    let name = |mut n: usize, words: usize| -> String {
        let mut out = Vec::new();
        for _ in 0..words {
            out.push(names[n % 10]);
            n /= 10;
        }
        out.join(" ")
    };
    let songs: Vec<Song> = (0..120_000usize)
        .map(|n| {
            song(
                n as i64 + 1,
                &name(n / 20, 4),
                &name(n, 6),
                &name(n / 12, 5),
            )
        })
        .collect();
    let built = std::time::Instant::now();
    let index = Index::build(&songs, words());
    let build = built.elapsed();
    assert!(
        index.entries.len() > 300_000,
        "{} entries",
        index.entries.len()
    );
    let searched = std::time::Instant::now();
    // "amber bright dusk golden hollow".
    let _ = index.decide("æmbɚbɹaɪtdʌskɡoʊldənhɑloʊ", false);
    // A short sound that most names contain passes the lowest threshold on very many entries:
    // the answer must not be quadratic in the hits.
    let _ = index.decide("æmbɚ", false);
    let _ = index.decide("a", false);
    let search = searched.elapsed();
    // Generous: the player is several times slower than a laptop.
    assert!(
        search.as_millis() < 1_500,
        "search {search:?} (build {build:?}, {} entries)",
        index.entries.len()
    );
}
