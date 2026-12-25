//! What the codes of an FM station say about it, in words: its country from the programme
//! identification (PI) and the extended country code (ECC), its kind of programme from the programme
//! type (PTY). The tables are those of EN 50067:1998 (annexes D and F) and the RDS Forum's later
//! additions to the country codes.
use reborn_core::RadioStation;

/// The country of an extended country code and the first digit of the PI (1 to F), as a lower-case
/// ISO 3166 code; empty where the standard leaves the place unassigned.
const COUNTRIES: [(u8, [&str; 15]); 20] = [
    (
        0xa0,
        [
            "us", "us", "us", "us", "us", "us", "us", "us", "us", "us", "us", "", "us", "us", "",
        ],
    ),
    (
        0xa1,
        [
            "", "", "", "", "", "", "", "", "", "", "ca", "ca", "ca", "ca", "gl",
        ],
    ),
    (
        0xa2,
        [
            "ai", "ag", "ec", "fk", "bb", "bz", "ky", "cr", "cu", "ar", "br", "bm", "an", "gp",
            "bs",
        ],
    ),
    (
        0xa3,
        [
            "bo", "co", "jm", "mq", "gf", "py", "ni", "", "pa", "dm", "do", "cl", "gd", "tc", "gy",
        ],
    ),
    (
        0xa4,
        [
            "gt", "hn", "aw", "", "ms", "tt", "pe", "sr", "uy", "kn", "lc", "sv", "ht", "ve", "",
        ],
    ),
    (
        0xa5,
        [
            "", "", "", "", "", "", "", "", "", "", "mx", "vc", "mx", "mx", "mx",
        ],
    ),
    (
        0xa6,
        ["", "", "", "", "", "", "", "", "", "", "", "", "", "", "pm"],
    ),
    (
        0xd0,
        [
            "cm", "cf", "dj", "mg", "ml", "ao", "gq", "ga", "gn", "za", "bf", "cg", "tg", "bj",
            "mw",
        ],
    ),
    (
        0xd1,
        [
            "na", "lr", "gh", "mr", "st", "cv", "sn", "gm", "bi", "", "bw", "km", "tz", "et", "",
        ],
    ),
    (
        0xd2,
        [
            "sl", "zw", "mz", "ug", "sz", "ke", "so", "ne", "td", "gw", "zr", "ci", "tz", "zm", "",
        ],
    ),
    (
        0xd3,
        [
            "", "", "eh", "", "rw", "ls", "", "sc", "", "mu", "", "sd", "", "", "",
        ],
    ),
    (
        0xe0,
        [
            "de", "dz", "ad", "il", "it", "be", "ru", "ps", "al", "at", "hu", "mt", "de", "", "eg",
        ],
    ),
    (
        0xe1,
        [
            "gr", "cy", "sm", "ch", "jo", "fi", "lu", "bg", "dk", "gi", "iq", "gb", "ly", "ro",
            "fr",
        ],
    ),
    (
        0xe2,
        [
            "ma", "cz", "pl", "va", "sk", "sy", "tn", "", "li", "is", "mc", "lt", "rs", "es", "no",
        ],
    ),
    (
        0xe3,
        [
            "me", "ie", "tr", "mk", "", "", "", "nl", "lv", "lb", "az", "hr", "kz", "se", "by",
        ],
    ),
    (
        0xe4,
        [
            "md", "ee", "kg", "", "", "ua", "ks", "pt", "si", "am", "", "ge", "", "", "ba",
        ],
    ),
    (
        0xf0,
        [
            "au", "au", "au", "au", "au", "au", "au", "au", "sa", "af", "mm", "cn", "kp", "bh",
            "my",
        ],
    ),
    (
        0xf1,
        [
            "ki", "bt", "bd", "pk", "fj", "om", "nr", "ir", "nz", "sb", "bn", "lk", "tw", "kr",
            "hk",
        ],
    ),
    (
        0xf2,
        [
            "kw", "qa", "kh", "ws", "in", "mo", "vn", "ph", "jp", "sg", "mv", "id", "ae", "np",
            "vu",
        ],
    ),
    (
        0xf3,
        [
            "la", "th", "to", "", "", "", "", "", "pg", "", "ye", "", "", "fm", "mn",
        ],
    ),
];

/// The country a station's codes name (its ISO 3166 code in lower case), or none when the station
/// sends no country code or the standard has no country for it.
pub fn country_code(pi: u16, ecc: u8) -> Option<&'static str> {
    let digit = usize::from(pi >> 12);
    let (_, row) = COUNTRIES.iter().find(|(code, _)| *code == ecc)?;
    row.get(digit.checked_sub(1)?)
        .copied()
        .filter(|c| !c.is_empty())
}

/// The country's English name for the screen.
pub fn country_name(code: &str) -> Option<&'static str> {
    reborn_core::clock::countries()
        .iter()
        .find(|(iso, _, _)| iso.eq_ignore_ascii_case(code))
        .map(|(_, name, _)| *name)
}

/// North America names its programme types differently (RBDS): the countries whose extended
/// country codes are the United States', Canada's and Mexico's.
fn rbds(ecc: Option<u8>) -> bool {
    matches!(ecc, Some(0xa0 | 0xa1 | 0xa5))
}

/// What a programme type is called. The two lists agree on 0 (none) and differ above it. The alarm
/// types (30, 31) are tests and emergencies, not a kind of station.
pub fn pty_name(pty: u8, ecc: Option<u8>) -> Option<&'static str> {
    const RDS: [&str; 30] = [
        "",
        "News",
        "Current affairs",
        "Information",
        "Sport",
        "Education",
        "Drama",
        "Culture",
        "Science",
        "Varied",
        "Pop music",
        "Rock music",
        "Easy listening",
        "Light classical",
        "Serious classical",
        "Other music",
        "Weather",
        "Finance",
        "Children's programmes",
        "Social affairs",
        "Religion",
        "Phone-in",
        "Travel",
        "Leisure",
        "Jazz music",
        "Country music",
        "National music",
        "Oldies music",
        "Folk music",
        "Documentary",
    ];
    const RBDS: [&str; 30] = [
        "",
        "News",
        "Information",
        "Sports",
        "Talk",
        "Rock",
        "Classic rock",
        "Adult hits",
        "Soft rock",
        "Top 40",
        "Country",
        "Oldies",
        "Soft",
        "Nostalgia",
        "Jazz",
        "Classical",
        "Rhythm and blues",
        "Soft rhythm and blues",
        "Language",
        "Religious music",
        "Religious talk",
        "Personality",
        "Public",
        "College",
        "Spanish talk",
        "Spanish music",
        "Hip hop",
        "",
        "",
        "Weather",
    ];
    let list = if rbds(ecc) { &RBDS } else { &RDS };
    list.get(usize::from(pty))
        .copied()
        .filter(|name| !name.is_empty())
}

/// Programme types that last for a news bulletin or a travel report, not for the station: they
/// are shown while heard but do not replace what the station is known for.
pub fn lasting(pty: u8) -> bool {
    !matches!(pty, 0 | 1 | 16 | 22 | 30 | 31)
}

/// What a station's RDS told of its programme, kept per frequency.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Programme {
    /// The programme type (PTY), 0 for none.
    #[serde(default)]
    pub pty: u8,
    /// The programme type name (PTYN), a finer description.
    #[serde(default)]
    pub name: Option<String>,
}

/// Put a station's programme and country on an FM station for its Station Info: the kinds of
/// programme (its own name for it first), the country and, from its broadcaster, the website and a
/// description. `ecc` is the country code the station sent or the one that found its broadcaster.
pub fn describe(
    station: &mut RadioStation,
    pi: Option<u16>,
    ecc: Option<u8>,
    programme: Option<&Programme>,
    about: Option<&crate::radiodns::About>,
) {
    let mut kinds: Vec<String> = vec![];
    if let Some(programme) = programme {
        // Commas separate the genres of `tags`; a name with one would be two.
        kinds.extend(programme.name.as_ref().map(|name| name.replace(',', " ")));
        kinds.extend(pty_name(programme.pty, ecc).map(str::to_owned));
    }
    if let Some(about) = about {
        kinds.extend(about.genres.iter().cloned());
    }
    station.tags = kinds.join(",");
    let rds_country = pi
        .zip(ecc)
        .and_then(|(pi, ecc)| country_code(pi, ecc))
        .and_then(country_name);
    let country = rds_country.or_else(|| {
        about
            .and_then(|a| a.country.as_deref())
            .and_then(country_name)
    });
    station.country = country.unwrap_or_default().to_owned();
    if let Some(about) = about {
        station.homepage = about.website.clone().unwrap_or_default();
        station.description = about.description.clone().unwrap_or_default();
    }
}

#[cfg(test)]
#[path = "fm_info_tests.rs"]
mod tests;
