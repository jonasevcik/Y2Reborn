use super::*;

fn song(id: i64, artist: &str, title: &str) -> Song {
    Song {
        id,
        artist: artist.to_string(),
        title: title.to_string(),
        album: format!("Album {artist}"),
        track: u32::try_from(id).unwrap_or(0),
        ..Song::default()
    }
}

/// A small library of made-up artists and songs.
fn library() -> Index {
    let songs = vec![
        song(1, "Alpha Foxes", "505"),
        song(2, "Alpha Foxes", "Moonlight Drive"),
        song(3, "Alpha Foxes", "Hollow Bones (Remastered)"),
        song(4, "Beta Wolves", "Intro"),
        song(5, "Gamma Ray Gun", "Intro"),
        song(6, "Delta Dust", "Rolling Thunder feat. Epsilon"),
        song(7, "Delta Dust", "Silver Rain"),
        song(8, "Mister Zeta", "Simon & Garfunkel Night"),
        song(9, "Zeta and the Rockets", "Mr. Brightside Blues"),
        song(10, "Sigma", "Sigma"),
        song(11, "Eta Quartet; Theta Players", "Night Train"),
        song(12, "Šárka Řezníčková", "Čeřený Zítřek"),
        song(13, "Beta Wolves", "Last Light of Autumn"),
        song(14, "Gamma Ray Gun", "Last Light of Winter"),
    ];
    Index::build(&songs)
}

fn plays(o: &Outcome) -> Pick {
    match o {
        Outcome::Play(p) => p.clone(),
        other => panic!("expected Play, got {other:?}"),
    }
}

#[test]
fn normalize_reads_the_way_it_is_said() {
    assert_eq!(normalize("505"), "five o five");
    assert_eq!(normalize("5.05."), "five o five");
    assert_eq!(normalize("Five, oh five,"), "five o five");
    assert_eq!(normalize("1,000 Miles"), "one o o o miles");
    assert_eq!(normalize("Don't Stop (Live)"), "dont stop");
    assert_eq!(normalize("Hollow Bones [2011 Remaster]"), "hollow bones");
    assert_eq!(normalize("Rock and Roll"), "rock & roll");
    assert_eq!(normalize("Rock & Roll"), "rock & roll");
    assert_eq!(normalize("Mister Smith"), "mr smith");
    assert_eq!(normalize("Mr. Smith"), "mr smith");
    assert_eq!(normalize("Song feat. Someone Else"), "song");
    assert_eq!(normalize("Song (feat. Someone)"), "song");
    assert_eq!(normalize("Šárka Řezníčková"), "sarka reznickova");
    assert_eq!(normalize("Straße"), "strasse");
    assert_eq!(normalize("  ...  "), "");
    // Nothing but a bracket is still the title.
    assert_eq!(normalize("[Intro]"), "intro");
    assert_eq!(normalize("(Untitled)"), "untitled");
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
                b'a' + ((seed >> 40) % alphabet) as u8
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
        for alphabet in [2, 5, 26] {
            let (p, t) = (word(m, alphabet), word(n, alphabet));
            assert_eq!(
                Pattern::new(&p).lcs(&t, None),
                plain(&p, &t),
                "{m} x {n} over {alphabet}"
            );
        }
    }
}

#[test]
fn artist_and_title_play_that_song_and_queue_the_artists_songs() {
    let index = library();
    let pick = plays(&index.decide("Alpha Foxes, 5.05.", false));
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
fn every_way_to_say_a_number_finds_it() {
    let index = library();
    for heard in [
        "Alpha Foxes 505",
        "alpha foxes five oh five",
        "Alpha foxes, five o five.",
        "505 by Alpha Foxes",
    ] {
        assert_eq!(plays(&index.decide(heard, false)), Pick::Song(1), "{heard}");
    }
}

#[test]
fn a_typo_or_a_misheard_name_still_finds_the_song() {
    let index = library();
    assert_eq!(
        plays(&index.decide("Alfa Foxes Moonlight Drive", false)),
        Pick::Song(2)
    );
    assert_eq!(
        plays(&index.decide("Alpha Fox's moon light drive", false)),
        Pick::Song(2)
    );
    assert_eq!(
        plays(&index.decide("play Silver Rain", false)),
        Pick::Song(7)
    );
    assert_eq!(
        plays(&index.decide("Silver Rain by Delta Dust", false)),
        Pick::Song(7)
    );
}

#[test]
fn brackets_and_guests_in_the_library_are_not_needed() {
    let index = library();
    assert_eq!(plays(&index.decide("Hollow Bones", false)), Pick::Song(3));
    assert_eq!(
        plays(&index.decide("Delta Dust, Rolling Thunder", false)),
        Pick::Song(6)
    );
}

#[test]
fn an_artist_alone_plays_all_their_songs_from_the_first() {
    let index = library();
    let pick = plays(&index.decide("Alpha Foxes", false));
    assert_eq!(pick, Pick::Artist("Alpha Foxes".into()));
    assert_eq!(
        index.queue(&pick).map(|q| (q.songs, q.from)),
        Some((vec![1, 2, 3], 0))
    );
    // One name of a multi-artist tag finds the songs too.
    let pick = plays(&index.decide("Theta Players", false));
    assert_eq!(pick, Pick::Artist("Theta Players".into()));
    assert_eq!(
        index.queue(&pick).map(|q| (q.songs, q.from)),
        Some((vec![11], 0))
    );
}

#[test]
fn a_title_several_artists_have_asks_and_never_plays() {
    let index = library();
    let o = index.decide("Intro", false);
    let Outcome::Choose(list) = o else {
        panic!("expected Choose, got {o:?}")
    };
    assert_eq!(list, vec![Pick::Song(4), Pick::Song(5)]);
    // With the screen off nobody can answer.
    assert_eq!(index.decide("Intro", true), Outcome::NoMatch);
    // With the artist the song is clear.
    assert_eq!(
        plays(&index.decide("Gamma Ray Gun Intro", false)),
        Pick::Song(5)
    );
}

#[test]
fn a_close_call_asks_and_a_vague_one_gives_up() {
    let index = library();
    let o = index.decide("Last Light of", false);
    let Outcome::Choose(list) = o else {
        panic!("expected Choose, got {o:?}")
    };
    assert!(
        list.contains(&Pick::Song(13)) && list.contains(&Pick::Song(14)),
        "{list:?}"
    );
    assert!(list.len() <= MAX_CHOICES);
}

#[test]
fn what_the_library_does_not_have_is_no_match() {
    let index = library();
    for heard in ["Okay.", "", "   ", "Purple Elephant Parade", "the the the"] {
        assert_eq!(index.decide(heard, false), Outcome::NoMatch, "{heard:?}");
    }
    assert_eq!(
        Index::default().decide("Alpha Foxes", false),
        Outcome::NoMatch
    );
}

#[test]
fn the_screen_off_plays_only_a_sure_hit() {
    let index = library();
    assert_eq!(
        plays(&index.decide("Alpha Foxes five oh five", true)),
        Pick::Song(1)
    );
    // Close, but not sure: with a screen the list would show it, without it nothing plays.
    let heard = "Delta Rain";
    assert_eq!(
        index.decide(heard, false),
        Outcome::Choose(vec![Pick::Song(7)])
    );
    assert_eq!(index.decide(heard, true), Outcome::NoMatch);
    // 72 and over is sure enough to play unseen; with a screen it is still asked about.
    assert_eq!(
        index.decide("Alfa Fox Moonlite", false),
        Outcome::Choose(vec![Pick::Song(2)])
    );
    assert_eq!(
        index.decide("Alfa Fox Moonlite", true),
        Outcome::Play(Pick::Song(2))
    );
}

#[test]
fn accents_do_not_matter() {
    let index = library();
    assert_eq!(
        plays(&index.decide("Sarka Reznickova, Cereny Zitrek", false)),
        Pick::Song(12)
    );
    assert_eq!(
        plays(&index.decide("šárka řezníčková", false)),
        Pick::Artist("Šárka Řezníčková".into())
    );
}

#[test]
fn and_mister_and_ampersand_are_alike() {
    let index = library();
    assert_eq!(
        plays(&index.decide("Simon and Garfunkel Night", false)),
        Pick::Song(8)
    );
    assert_eq!(
        plays(&index.decide("Mr Zeta", false)),
        Pick::Artist("Mister Zeta".into())
    );
    assert_eq!(
        plays(&index.decide("Mister Brightside Blues", false)),
        Pick::Song(9)
    );
}

#[test]
fn a_long_text_is_cut_not_a_crash() {
    let index = library();
    let long = "alpha foxes ".repeat(100);
    let _ = index.decide(&long, false);
    let tag = "x".repeat(70_000);
    let big = Index::build(&[song(1, &tag, &tag)]);
    assert!(!big.is_empty());
    let _ = big.decide("x", false);
}

#[test]
fn a_big_library_is_searched_fast() {
    // 120 000 songs: the biggest card Reborn takes. Names are made up by a counter.
    let words = [
        "amber", "bright", "crimson", "dusk", "ember", "frost", "golden", "hollow", "ivory", "jade",
    ];
    let name = |n: usize, k: usize| -> String {
        format!(
            "{} {} {}",
            words[n % 10],
            words[(n / 10 + k) % 10],
            words[(n / 100 + 2 * k) % 10]
        )
    };
    let songs: Vec<Song> = (0..120_000usize)
        .map(|n| song(n as i64 + 1, &name(n % 2_000, 1), &name(n, 2)))
        .collect();
    let built = std::time::Instant::now();
    let index = Index::build(&songs);
    let build = built.elapsed();
    let searched = std::time::Instant::now();
    let _ = index.decide("amber bright dusk golden hollow", false);
    // A short word that most titles contain in some order passes the lowest threshold on very many
    // songs: the answer must not be quadratic in the hits.
    let _ = index.decide("amber", false);
    let _ = index.decide("a", false);
    let search = searched.elapsed();
    // Generous: the player is several times slower than a laptop (measured on it in stage 5).
    assert!(
        search.as_millis() < 1_500,
        "search {search:?} (build {build:?})"
    );
}
