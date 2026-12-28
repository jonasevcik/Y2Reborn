use super::*;
use std::sync::OnceLock;

fn song(id: i64, artist: &str, title: &str, album: &str) -> Song {
    Song {
        id,
        artist: artist.into(),
        title: title.into(),
        album: album.into(),
        track: u32::try_from(id).unwrap_or(0),
        ..Song::default()
    }
}

/// Heard sounds are written as the speech model writes them (IPA, no spaces).
fn index() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| {
        Index::build(
            &[
                song(1, "Alpha Foxes", "Moonlight Drive", "Night Owls"),
                song(2, "Alpha Foxes", "Hollow Bones", "Night Owls"),
                song(3, "Beta Wolves", "Intro", ""),
                song(4, "Gamma Ray Gun", "Intro", ""),
            ],
            &Words::english(),
        )
    })
}

#[test]
fn a_sure_hit_plays_the_artists_songs_under_the_artists_name() {
    // "Alpha Foxes, Hollow Bones".
    match verdict(index(), "ælfəfɑksɪzhɑloʊboʊnz", false) {
        Verdict::Play(q, origin) => {
            assert_eq!(
                (q.name.as_str(), q.songs, q.from),
                ("Alpha Foxes", vec![1, 2], 1)
            );
            assert_eq!(origin, None);
        }
        _ => panic!("expected Play"),
    }
}

#[test]
fn an_album_plays_as_from_its_own_page() {
    // "album Night Owls".
    match verdict(index(), "ælbəmnaɪtaʊlz", false) {
        Verdict::Play(q, origin) => {
            assert_eq!(
                (q.name.as_str(), q.songs, q.from),
                ("Night Owls", vec![1, 2], 0)
            );
            assert_eq!(
                origin,
                Some(reborn_core::QueueOrigin {
                    screen: Screen::Album,
                    filter: "album:\u{1f}Night Owls".into(),
                })
            );
        }
        _ => panic!("expected Play"),
    }
}

#[test]
fn an_unsure_hit_is_a_list() {
    assert!(matches!(verdict(index(), "ɪntɹoʊ", false), Verdict::Choose(p) if p.len() == 2));
}

#[test]
fn no_match_does_not_show_the_sounds_heard() {
    // "Purple Elephant Parade".
    let Verdict::Notice(n) = verdict(index(), "pɝpəlɛləfəntpəɹeɪd", false) else {
        panic!("expected a notice")
    };
    assert_eq!(n, "No match.");
}

#[test]
fn nothing_heard_is_said_as_such() {
    // Silence comes back empty, or as marks without a sound.
    for heard in ["", "  ", "ˈː", "▁"] {
        let Verdict::Notice(n) = verdict(index(), heard, false) else {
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
fn the_list_names_songs_albums_and_artists() {
    let track = |id, artist: &str, album_artist: &str, title: &str, album: &str| Track {
        id,
        artist: artist.into(),
        album_artist: album_artist.into(),
        title: title.into(),
        album: album.into(),
        ..Track::default()
    };
    let tracks = [
        track(1, "Beta Wolves", "", "Intro", "Howl"),
        track(2, "", "Gamma Ray Gun", "Intro", "Lasers"),
        track(
            3,
            "Various",
            "Road Crew",
            "Rainy Night",
            "Kings of the Road",
        ),
    ];
    let choice = |pick| {
        let c = choice_of(&tracks, &pick);
        (c.title, c.detail)
    };
    assert_eq!(
        choice(Pick::Song(1)),
        ("Intro".to_owned(), "Beta Wolves".to_owned())
    );
    // A song without an artist tag is listed under its album artist, as it is matched.
    assert_eq!(choice(Pick::Song(2)).1, "Gamma Ray Gun");
    assert_eq!(
        choice(Pick::Artist("Alpha Foxes".into())),
        ("Alpha Foxes".to_owned(), "All songs".to_owned())
    );
    // An album by its album artist, else by its first song's artist.
    let album = |name: &str, artist: &str| Pick::Album {
        name: name.into(),
        artist: artist.into(),
    };
    assert_eq!(
        choice(album("Kings of the Road", "Road Crew")),
        (
            "Kings of the Road".to_owned(),
            "Album \u{b7} Road Crew".to_owned()
        )
    );
    assert_eq!(choice(album("Howl", "")).1, "Album \u{b7} Beta Wolves");
    assert_eq!(choice(album("Gone", "")).1, "Album");
}
