use super::*;

fn song(id: i64, artist: &str, title: &str) -> Song {
    Song {
        id,
        artist: artist.into(),
        title: title.into(),
        track: u32::try_from(id).unwrap_or(0),
        ..Song::default()
    }
}

fn index() -> Index {
    Index::build(&[
        song(1, "Alpha Foxes", "Moonlight Drive"),
        song(2, "Alpha Foxes", "Hollow Bones"),
        song(3, "Beta Wolves", "Intro"),
        song(4, "Gamma Ray Gun", "Intro"),
    ])
}

#[test]
fn a_sure_hit_plays_the_artists_songs_under_the_artists_name() {
    match verdict(&index(), "Alpha Foxes, Hollow Bones", false) {
        Verdict::Play(q) => assert_eq!(
            (q.name.as_str(), q.songs, q.from),
            ("Alpha Foxes", vec![1, 2], 1)
        ),
        _ => panic!("expected Play"),
    }
}

#[test]
fn an_unsure_hit_is_a_list() {
    assert!(matches!(verdict(&index(), "Intro", false), Verdict::Choose(p) if p.len() == 2));
}

#[test]
fn no_match_names_what_was_heard() {
    let Verdict::Notice(n) = verdict(&index(), "Purple Elephant Parade", false) else {
        panic!("expected a notice")
    };
    assert_eq!(n, "No match. \"Purple Elephant Parade\"");
    let long = "word ".repeat(30);
    let Verdict::Notice(n) = verdict(&index(), &long, false) else {
        panic!("expected a notice")
    };
    assert!(n.ends_with("...\""), "{n}");
    assert!(n.chars().count() < 60, "{n}");
}

#[test]
fn nothing_heard_is_said_as_such() {
    for heard in ["", "  ", "...", "?!"] {
        let Verdict::Notice(n) = verdict(&index(), heard, false) else {
            panic!("expected a notice")
        };
        assert_eq!(n, "Nothing heard.", "{heard:?}");
    }
}

#[test]
fn a_fresh_controller_is_idle_and_not_ready() {
    let c = Controller::default();
    assert!(!c.ready() && !c.busy());
}

#[test]
fn the_list_names_songs_by_title_and_artist_and_artists_by_name() {
    let track = |id, artist: &str, album_artist: &str, title: &str| Track {
        id,
        artist: artist.into(),
        album_artist: album_artist.into(),
        title: title.into(),
        ..Track::default()
    };
    let tracks = [
        track(1, "Beta Wolves", "", "Intro"),
        track(2, "", "Gamma Ray Gun", "Intro"),
    ];
    let choice = |pick| choice_of(&tracks, &pick);
    assert_eq!(
        (choice(Pick::Song(1)).title, choice(Pick::Song(1)).detail),
        ("Intro".to_owned(), "Beta Wolves".to_owned())
    );
    // A song without an artist tag is listed under its album artist, as it is matched.
    assert_eq!(choice(Pick::Song(2)).detail, "Gamma Ray Gun");
    let artist = choice(Pick::Artist("Alpha Foxes".into()));
    assert_eq!(
        (artist.title.as_str(), artist.detail.as_str()),
        ("Alpha Foxes", "All songs")
    );
}
