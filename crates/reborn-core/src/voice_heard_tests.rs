//! The matcher against what the speech model heard for public names spoken by computer voices
//! (`tools/voice/hear.py`): how many it finds and plays per language, and that it never plays
//! the wrong thing or plays anything for ordinary talk. Computer voices are cleaner than a real
//! voice through the player's microphone; the human test on a player decides.
use super::*;
use std::collections::BTreeMap;

const NAMES: &str = include_str!("../../../tools/voice/names.tsv");
const HEARD: &str = include_str!("voice_heard.tsv");

/// Found (played or listed) at least this share of each language's names, in percent.
const FOUND: usize = 85;
/// Played at once at least this share, with the screen on.
const PLAYS: usize = 70;
/// Languages below those targets, held at what they reached so they get no worse (language,
/// found, plays). French: the model mishears its computer voices ("Stromae" as "tswɛlbaʊt"), and
/// some French names give no sign of being French, so their numbers are not tried in French
/// ("1987" by Calogero). Russian: the album "45" is found but listed, not played.
const BELOW_TARGET: &[(&str, usize, usize)] = &[("fr", 72, 39), ("ru", 95, 69)];

fn rows(text: &str, columns: usize) -> impl Iterator<Item = Vec<&str>> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(move |l| {
            let mut cells: Vec<&str> = l.split('\t').collect();
            cells.resize(columns, "");
            cells
        })
}

/// The library: every name of names.tsv, two songs for an album, one for an artist alone.
fn library() -> (Index, HashMap<(String, String), i64>) {
    let mut songs: Vec<Song> = Vec::new();
    let mut ids = HashMap::new();
    let mut add = |artist: &str, title: &str, album: &str| {
        let id = i64::try_from(songs.len()).unwrap_or(0) + 1;
        songs.push(Song {
            id,
            artist: artist.into(),
            title: title.into(),
            album: album.into(),
            track: u32::try_from(id).unwrap_or(0),
            ..Song::default()
        });
        id
    };
    for row in rows(NAMES, 4) {
        let (kind, artist, name) = (row[1], row[2], row[3]);
        match kind {
            "artist" => {
                add(artist, "Intro", "");
            }
            "album" => {
                add(artist, "Track 1", name);
                add(artist, "Track 2", name);
            }
            _ => {
                let id = add(artist, name, "");
                ids.insert((artist.to_owned(), name.to_owned()), id);
            }
        }
    }
    (Index::build(&songs, &Words::english()), ids)
}

#[derive(Default)]
struct Tally {
    said: usize,
    found: usize,
    plays: usize,
    blind: usize,
    wrong: Vec<String>,
}

#[test]
fn heard_names_are_found_and_nothing_wrong_plays() {
    let (index, ids) = library();
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut talk_plays = Vec::new();
    let verbose = std::env::var_os("VOICE_HEARD_VERBOSE").is_some();
    for row in rows(HEARD, 6) {
        let (lang, voice, kind, artist, name, heard) =
            (row[0], row[1], row[2], row[3], row[4], row[5]);
        let outcomes = [index.decide(heard, false), index.decide(heard, true)];
        if kind == "talk" {
            for o in &outcomes {
                if let Outcome::Play(p) = o {
                    talk_plays.push(format!("{lang} {voice} {name:?} {heard}: {p:?}"));
                }
            }
            continue;
        }
        let expected = match kind {
            "artist" => Pick::Artist(artist.to_owned()),
            "song" | "title" => match ids.get(&(artist.to_owned(), name.to_owned())) {
                Some(&id) => Pick::Song(id),
                None => panic!("{artist} {name} is not in names.tsv"),
            },
            _ => Pick::Album {
                name: name.to_owned(),
                artist: String::new(),
            },
        };
        let t = tallies.entry(format!("{lang} {voice}")).or_default();
        t.said += 1;
        let [seen, blind] = &outcomes;
        let found = match seen {
            Outcome::Play(p) => *p == expected,
            Outcome::Choose(list) => list.contains(&expected),
            Outcome::NoMatch => false,
        };
        t.found += usize::from(found);
        t.plays += usize::from(*seen == Outcome::Play(expected.clone()));
        t.blind += usize::from(*blind == Outcome::Play(expected.clone()));
        for o in &outcomes {
            if let Outcome::Play(p) = o {
                if *p != expected {
                    t.wrong
                        .push(format!("{kind} {artist:?} {name:?} {heard}: {p:?}"));
                }
            }
        }
        let played = *seen == Outcome::Play(expected.clone());
        if verbose && !played {
            let top: Vec<String> = index
                .hits(heard)
                .iter()
                .take(3)
                .map(|h| format!("{:?}{}={}", h.kind, h.target, h.score))
                .collect();
            let what = if found { "LIST" } else { "MISS" };
            eprintln!(
                "{what} {lang} {voice} {kind} {artist:?} {name:?} {heard} [{}] {top:?}",
                fold(heard)
            );
        }
    }
    // Per voice to read, per language to hold.
    let mut languages: BTreeMap<String, Tally> = BTreeMap::new();
    for (who, t) in &tallies {
        let lang = who.split(' ').next().unwrap_or_default().to_owned();
        let l = languages.entry(lang).or_default();
        l.said += t.said;
        l.found += t.found;
        l.plays += t.plays;
        l.blind += t.blind;
    }
    let mut table = String::from("\n               said found plays blind wrong\n");
    let line = |who: &str, t: &Tally| {
        let pct = |n: usize| 100 * n / t.said.max(1);
        format!(
            "{who:14} {:4} {:4}% {:4}% {:4}% {:5}\n",
            t.said,
            pct(t.found),
            pct(t.plays),
            pct(t.blind),
            t.wrong.len()
        )
    };
    for (who, t) in &tallies {
        table.push_str(&line(who, t));
    }
    let mut short = Vec::new();
    for (lang, t) in &languages {
        table.push_str(&line(lang, t));
        let (found, plays) = BELOW_TARGET
            .iter()
            .find(|(l, _, _)| l == lang)
            .map_or((FOUND, PLAYS), |&(_, f, p)| (f, p));
        let pct = |n: usize| 100 * n / t.said.max(1);
        if pct(t.found) < found || pct(t.plays) < plays {
            short.push(lang.clone());
        }
    }
    let wrong: Vec<&String> = tallies.values().flat_map(|t| &t.wrong).collect();
    if verbose {
        eprintln!("{table}");
        for w in &wrong {
            eprintln!("WRONG {w}");
        }
        for t in &talk_plays {
            eprintln!("TALK {t}");
        }
    }
    assert!(wrong.is_empty(), "{table}wrong plays: {wrong:#?}");
    assert!(talk_plays.is_empty(), "{table}talk plays: {talk_plays:#?}");
    assert!(short.is_empty(), "{table}below target: {short:?}");
}

/// Tries other limits on the same measurements and prints the best that play nothing wrong and
/// nothing for talk: `cargo test -p reborn-core --release tune_limits -- --ignored --nocapture`.
#[test]
#[ignore = "tuning aid, prints a table"]
fn tune_limits() {
    let (index, ids) = library();
    // Per row: group, expected pick (None for talk), hits, heard length.
    let mut cases = Vec::new();
    for row in rows(HEARD, 6) {
        let (lang, voice, kind, artist, name, heard) =
            (row[0], row[1], row[2], row[3], row[4], row[5]);
        let expected = match kind {
            "talk" => None,
            "artist" => Some(Pick::Artist(artist.to_owned())),
            "song" | "title" => ids
                .get(&(artist.to_owned(), name.to_owned()))
                .map(|&id| Pick::Song(id)),
            _ => Some(Pick::Album {
                name: name.to_owned(),
                artist: String::new(),
            }),
        };
        let group = format!("{lang} {voice} {kind} {artist:?} {name:?} {heard}");
        cases.push((group, expected, index.hits(heard), fold(heard).len()));
    }
    // VOICE_TUNE_SHOW=play,margin,blind,shortest: what those limits play wrongly.
    if let Ok(show) = std::env::var("VOICE_TUNE_SHOW") {
        let v: Vec<u32> = show.split(',').filter_map(|x| x.parse().ok()).collect();
        if let [play, margin, blind, shortest] = v[..] {
            let limits = Limits {
                play,
                margin,
                blind,
                shortest: shortest as usize,
                ..LIMITS
            };
            for (group, expected, hits, len) in &cases {
                for unseen in [false, true] {
                    if let Outcome::Play(p) = index.decide_hits(hits, *len, unseen, &limits) {
                        if expected.as_ref() != Some(&p) {
                            let top: Vec<String> = hits
                                .iter()
                                .take(3)
                                .map(|h| format!("{:?}{}={}", h.kind, h.target, h.score))
                                .collect();
                            eprintln!(
                                "BAD blind={unseen} {group} -> {p:?} {top:?} expected {expected:?}"
                            );
                        }
                    }
                }
            }
        }
    }
    let mut results = Vec::new();
    let mut grid: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for play in (64..=82).step_by(2) {
        for margin in [4, 6, 8, 10, 12, 14] {
            for blind in (64..=84).step_by(2) {
                for shortest in [3, 4, 5] {
                    let limits = Limits {
                        play,
                        margin,
                        blind,
                        shortest,
                        ..LIMITS
                    };
                    let mut bad = 0;
                    let mut groups: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
                    for (group, expected, hits, len) in &cases {
                        let seen = index.decide_hits(hits, *len, false, &limits);
                        let unseen = index.decide_hits(hits, *len, true, &limits);
                        for o in [&seen, &unseen] {
                            if let Outcome::Play(p) = o {
                                bad += usize::from(expected.as_ref() != Some(p));
                            }
                        }
                        if let Some(e) = expected {
                            let who = group.splitn(3, ' ').take(2).collect::<Vec<_>>().join(" ");
                            let g = groups.entry(who).or_default();
                            g.0 += 1;
                            g.1 += usize::from(seen == Outcome::Play(e.clone()));
                            g.2 += usize::from(unseen == Outcome::Play(e.clone()));
                        }
                    }
                    if shortest == 4 && blind == play {
                        grid.insert((play, margin), bad);
                    }
                    if bad > 0 {
                        continue;
                    }
                    let worst = groups
                        .values()
                        .map(|g| 100 * g.1 / g.0.max(1))
                        .min()
                        .unwrap_or(0);
                    let plays: usize = groups.values().map(|g| g.1).sum();
                    let blinds: usize = groups.values().map(|g| g.2).sum();
                    results.push((worst, plays, blinds, limits));
                }
            }
        }
    }
    eprintln!("wrong plays, blind = play, shortest 4; margin across, play down");
    for play in (64..=82).step_by(2) {
        let row: Vec<String> = [4, 6, 8, 10, 12, 14]
            .iter()
            .map(|m| format!("{:3}", grid.get(&(play, *m)).copied().unwrap_or(0)))
            .collect();
        eprintln!("{play}: {}", row.join(" "));
    }
    results.sort_by_key(|r| std::cmp::Reverse((r.0, r.1, r.2)));
    for (worst, plays, blinds, l) in results.iter().take(15) {
        eprintln!(
            "worst {worst:3}% plays {plays:4} blind {blinds:4}: play {} margin {} blind {} shortest {}",
            l.play, l.margin, l.blind, l.shortest
        );
    }
}
