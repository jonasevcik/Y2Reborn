use super::*;
use crate::radiodns::About;

#[test]
fn a_country_is_named_by_the_first_digit_of_the_code_and_the_extended_code() {
    // Digit 6 under E1 is Finland, 1 under A0 the United States, D under E0 Germany.
    assert_eq!(country_code(0x6201, 0xe1), Some("fi"));
    assert_eq!(country_code(0x1000, 0xa0), Some("us"));
    assert_eq!(country_code(0xd5a1, 0xe0), Some("de"));
    // The same digit means another country under another extended code.
    assert_eq!(country_code(0x9201, 0xe1), Some("dk"));
    assert_eq!(country_code(0x8201, 0xe3), Some("nl"));
    // Digit 0 does not exist, an unknown extended code is no country, and the standard leaves
    // some places unassigned.
    assert_eq!(country_code(0x0201, 0xe1), None);
    assert_eq!(country_code(0x6201, 0x77), None);
    assert_eq!(country_code(0xe201, 0xe0), None);
    // A code is two lower-case letters, or empty where the standard assigns none.
    for (ecc, row) in COUNTRIES {
        for code in row {
            assert!(
                code.is_empty()
                    || (code.len() == 2 && code.chars().all(|c| c.is_ascii_lowercase())),
                "{ecc:x} {code}"
            );
        }
    }
}

#[test]
fn a_country_code_has_a_name_for_the_screen() {
    assert_eq!(country_name("fi"), Some("Finland"));
    assert_eq!(country_name("DE"), Some("Germany"));
    assert_eq!(country_name("zz"), None);
    // Every country the codes name that the player knows by name is named; those it does not know
    // (old or disputed codes) stay without one, they are never made up.
    let named = COUNTRIES
        .iter()
        .flat_map(|(_, row)| row)
        .filter(|c| !c.is_empty())
        .filter(|c| country_name(c).is_some())
        .count();
    assert!(named > 150, "{named}");
}

#[test]
fn programme_types_are_named_by_the_list_of_the_country() {
    assert_eq!(pty_name(11, None), Some("Rock music"));
    assert_eq!(pty_name(24, Some(0xe1)), Some("Jazz music"));
    // North America's list differs from the same number on.
    assert_eq!(pty_name(11, Some(0xa0)), Some("Oldies"));
    assert_eq!(pty_name(10, Some(0xa1)), Some("Country"));
    assert_eq!(pty_name(26, Some(0xa5)), Some("Hip hop"));
    // None, the alarms and the unassigned numbers are no kind of station.
    for pty in [0, 30, 31, 32, 200] {
        assert_eq!(pty_name(pty, None), None, "{pty}");
    }
    assert_eq!(pty_name(27, Some(0xa0)), None);
    assert_eq!(pty_name(30, Some(0xa0)), None);
}

fn fm_station(khz: u32) -> RadioStation {
    crate::fm::station(khz, Some("EXAMPLE"))
}

#[test]
fn what_rds_says_is_the_stations_kind_and_country() {
    let mut station = fm_station(98_100);
    let programme = Programme {
        pty: 11,
        name: Some("Jazz Rock".into()),
    };
    describe(
        &mut station,
        Some(0x6201),
        Some(0xe1),
        Some(&programme),
        None,
    );
    // Its own name for the kind of programme first, then the standard's.
    assert_eq!(station.genres(3), ["Jazz Rock", "Rock Music"]);
    assert_eq!(station.country, "Finland");
    assert_eq!(
        (station.homepage.as_str(), station.description.as_str()),
        ("", "")
    );
}

#[test]
fn the_broadcasters_words_add_to_rds_and_never_replace_it() {
    let mut station = fm_station(98_100);
    let programme = Programme {
        pty: 11,
        name: None,
    };
    let about = About {
        description: Some("Music for the day".into()),
        website: Some("https://radio.example.org/".into()),
        genres: vec!["Rock".into(), "Rock music".into(), "News".into()],
        country: Some("de".into()),
    };
    describe(
        &mut station,
        Some(0x6201),
        Some(0xe1),
        Some(&programme),
        Some(&about),
    );
    // The same genre twice (in any case) is one, and RDS comes first.
    assert_eq!(station.genres(3), ["Rock Music", "Rock", "News"]);
    // The station's own code names the country; the broadcaster's only fills in where it has none.
    assert_eq!(station.country, "Finland");
    assert_eq!(station.homepage, "https://radio.example.org/");
    assert_eq!(station.description, "Music for the day");
    let mut unknown = fm_station(98_100);
    describe(&mut unknown, Some(0x6201), None, None, Some(&about));
    assert_eq!(unknown.country, "Germany");
}

#[test]
fn a_station_that_told_nothing_has_no_facts_to_make_up() {
    let mut station = fm_station(98_100);
    describe(&mut station, None, None, None, None);
    assert_eq!(station, fm_station(98_100));
}

#[test]
fn a_bulletin_does_not_change_what_a_station_is_known_for() {
    assert!(lasting(11) && lasting(24));
    for transient in [0, 1, 16, 22, 30, 31] {
        assert!(!lasting(transient), "{transient}");
    }
}

#[test]
fn a_comma_in_a_programme_type_name_does_not_make_two_genres() {
    let mut station = fm_station(98_100);
    let programme = Programme {
        pty: 0,
        name: Some("Rock,Pop".into()),
    };
    describe(&mut station, None, None, Some(&programme), None);
    assert_eq!(station.genres(3), ["Rock Pop"]);
}

#[test]
fn a_place_the_standard_leaves_open_or_i_could_not_confirm_names_no_country() {
    // D1 digit F was Bulgaria in the table this was copied from, which is E1's digit 8.
    assert_eq!(country_code(0xf000, 0xd1), None);
    assert_eq!(country_code(0x8000, 0xe1), Some("bg"));
}
