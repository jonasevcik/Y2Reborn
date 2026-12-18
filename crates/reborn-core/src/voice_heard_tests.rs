//! The matcher against what the speech model heard for public names spoken by computer voices
//! (`tools/voice/hear.py`): how many it finds and plays per language, that it never plays the
//! wrong thing, and that it answers ordinary talk with "No match." (but for `TALK_LISTS`).
//! Computer voices are cleaner than a real voice through the player's microphone; the human test
//! on a player decides.
use super::*;
use std::collections::BTreeMap;

const NAMES: &str = include_str!("../../../tools/voice/names.tsv");
const HEARD: &str = include_str!("voice_heard.tsv");

/// Found (played or listed) at least this share of each language's names, in percent.
/// 2026-12-18: 85 % found and 70 % played held among 250 songs, where a list cost nothing; among
/// 3000, with talk all but never listed, this is what the languages reach.
const FOUND: usize = 75;
/// Played at once at least this share, with the screen on.
const PLAYS: usize = 55;
/// Languages below those targets, held at what they reached so they get no worse (language,
/// found, plays). French: the model mishears its computer voices ("Stromae" as "tswɛlbaʊt"), and
/// some French names give no sign of being French, so their numbers are not tried in French
/// ("1987" by Calogero). Russian: short names are heard a step below what their length asks
/// ("Выхода нет" scores 77 where 9 codes ask 84), and the album "45" is heard as "sorabpʲjats".
const BELOW_TARGET: &[(&str, usize, usize)] = &[("fr", 35, 22), ("ru", 69, 47)];

fn rows(text: &str, columns: usize) -> impl Iterator<Item = Vec<&str>> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(move |l| {
            let mut cells: Vec<&str> = l.split('\t').collect();
            cells.resize(columns, "");
            cells
        })
}

/// Made-up songs in the library beside the names of names.tsv. A library of a few hundred songs
/// hides how many names sound like a word by chance: limits set on one listed something for most
/// talk in a library of 3000.
const MADE_UP: usize = 2500;

/// Talk rows that may bring up a list, held so they get no more: two long sentences score 66
/// with a song, the least a list of a long run of sounds needs. Talk never plays.
const TALK_LISTS: usize = 2;

/// The library: every name of names.tsv, two songs for an album, one for an artist alone; then
/// `MADE_UP` songs, ten to an artist and an album, named with words of those names put together
/// again. Each made-up name has two words or more, all in one script, and is none of the names
/// (a made-up artist "Stop" would rightly play for "Stop.").
fn library() -> (Index, HashMap<(String, String), i64>) {
    let mut songs: Vec<Song> = Vec::new();
    let mut ids = HashMap::new();
    let add = |songs: &mut Vec<Song>, artist: &str, title: &str, album: &str| {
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
    let mut names: HashSet<String> = HashSet::new();
    let mut words: [Vec<&str>; 2] = [Vec::new(), Vec::new()];
    for row in rows(NAMES, 4) {
        let (kind, artist, name) = (row[1], row[2], row[3]);
        for text in [artist, name] {
            names.insert(normalize(text));
            for w in text.split_whitespace() {
                let cyrillic = w.chars().any(|c| ('\u{400}'..='\u{4ff}').contains(&c));
                words[usize::from(cyrillic)].push(w);
            }
        }
        match kind {
            "artist" => {
                add(&mut songs, artist, "Intro", "");
            }
            "album" => {
                add(&mut songs, artist, "Track 1", name);
                add(&mut songs, artist, "Track 2", name);
            }
            _ => {
                let id = add(&mut songs, artist, name, "");
                ids.insert((artist.to_owned(), name.to_owned()), id);
            }
        }
    }
    // xorshift64: the same library on every run.
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % u64::try_from(n).unwrap_or(1)).unwrap_or(0)
    };
    let made_up = |count: usize, below: &mut dyn FnMut(usize) -> usize| loop {
        // One name in ten in Cyrillic, as the names are.
        let pool = &words[usize::from(below(10) == 0)];
        let text = (0..count)
            .map(|_| pool[below(pool.len())])
            .collect::<Vec<_>>()
            .join(" ");
        if !names.contains(&normalize(&text)) {
            return text;
        }
    };
    let (mut artist, mut album) = (String::new(), String::new());
    for i in 0..MADE_UP {
        if i % 10 == 0 {
            artist = made_up(2, &mut below);
            album = made_up(2 + below(2), &mut below);
        }
        let title = made_up(2 + below(3), &mut below);
        add(&mut songs, &artist, &title, &album);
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
    let mut talk_lists = Vec::new();
    let verbose = std::env::var_os("VOICE_HEARD_VERBOSE").is_some();
    for row in rows(HEARD, 6) {
        let (lang, voice, kind, artist, name, heard) =
            (row[0], row[1], row[2], row[3], row[4], row[5]);
        let outcomes = [index.decide(heard, false), index.decide(heard, true)];
        if kind == "talk" {
            for o in &outcomes {
                let said = format!("{lang} {voice} {name:?} {heard}: {o:?}");
                match o {
                    Outcome::Play(_) => talk_plays.push(said),
                    Outcome::Choose(_) => talk_lists.push(said),
                    Outcome::NoMatch => {}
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
        for t in talk_plays.iter().chain(&talk_lists) {
            eprintln!("TALK {t}");
        }
    }
    assert!(wrong.is_empty(), "{table}wrong plays: {wrong:#?}");
    assert!(talk_plays.is_empty(), "{table}talk plays: {talk_plays:#?}");
    assert!(
        talk_lists.len() <= TALK_LISTS,
        "{table}talk brings up a list: {talk_lists:#?}"
    );
    assert!(short.is_empty(), "{table}below target: {short:?}");
}

/// Tries other limits on the same measurements and prints the best that play nothing wrong and
/// answer no talk: `cargo test -p reborn-core --release tune_limits -- --ignored --nocapture`.
/// First it prints how high chance goes: the best score of each talk row, by its length in codes.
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
    let mut chance: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for (_, expected, hits, len) in &cases {
        if expected.is_none() {
            let band = match len {
                0..=10 => 10,
                11..=16 => 16,
                _ => 99,
            };
            chance
                .entry(band)
                .or_default()
                .push(hits.first().map_or(0, |h| h.score));
        }
    }
    for (band, scores) in &mut chance {
        scores.sort_unstable_by(|a, b| b.cmp(a));
        eprintln!(
            "talk up to {band} codes: best scores {:?}",
            &scores[..scores.len().min(8)]
        );
    }
    // VOICE_TUNE_SHOW=choose,rise,play,blind,sure_rise,margin: what those limits get wrong.
    let parse = |text: &str| -> Option<Limits> {
        let v: Vec<u32> = text.split(',').filter_map(|x| x.parse().ok()).collect();
        let [choose, rise, play, blind, sure_rise, margin] = v[..] else {
            return None;
        };
        Some(Limits {
            choose,
            rise,
            play,
            blind,
            sure_rise,
            margin,
            ..LIMITS
        })
    };
    if let Some(limits) = std::env::var("VOICE_TUNE_SHOW")
        .ok()
        .and_then(|t| parse(&t))
    {
        for (group, expected, hits, len) in &cases {
            for unseen in [false, true] {
                let o = index.decide_hits(hits, *len, unseen, &limits);
                let wrong = match (&o, expected) {
                    (Outcome::NoMatch, _) => false,
                    (_, None) => true,
                    (Outcome::Play(p), Some(e)) => p != e,
                    (Outcome::Choose(_), Some(_)) => false,
                };
                if wrong {
                    let top: Vec<String> = hits
                        .iter()
                        .take(3)
                        .map(|h| format!("{:?}{}={}", h.kind, h.target, h.score))
                        .collect();
                    eprintln!("BAD blind={unseen} {group} -> {o:?} {top:?}");
                }
            }
        }
    }
    let mut results = Vec::new();
    for choose in (62..=72).step_by(2) {
        for rise in [14, 16, 18, 20] {
            for play in (72..=80).step_by(2) {
                for blind in [play, play + 2, play + 4] {
                    for sure_rise in (8..=16).step_by(2) {
                        for margin in [4, 6, 8, 10] {
                            let limits = Limits {
                                choose,
                                rise,
                                play,
                                blind,
                                sure_rise,
                                margin,
                                ..LIMITS
                            };
                            let mut bad = 0;
                            let mut groups: BTreeMap<String, (usize, usize, usize, usize)> =
                                BTreeMap::new();
                            for (group, expected, hits, len) in &cases {
                                let seen = index.decide_hits(hits, *len, false, &limits);
                                let unseen = index.decide_hits(hits, *len, true, &limits);
                                let Some(e) = expected else {
                                    bad += usize::from(seen != Outcome::NoMatch)
                                        + usize::from(unseen != Outcome::NoMatch);
                                    continue;
                                };
                                for o in [&seen, &unseen] {
                                    if let Outcome::Play(p) = o {
                                        bad += usize::from(p != e);
                                    }
                                }
                                let lang = group.split(' ').next().unwrap_or_default().to_owned();
                                let g = groups.entry(lang).or_default();
                                g.0 += 1;
                                g.1 += usize::from(match &seen {
                                    Outcome::Play(p) => p == e,
                                    Outcome::Choose(list) => list.contains(e),
                                    Outcome::NoMatch => false,
                                });
                                g.2 += usize::from(seen == Outcome::Play(e.clone()));
                                g.3 += usize::from(unseen == Outcome::Play(e.clone()));
                            }
                            if bad > 0 {
                                continue;
                            }
                            let sum = |f: fn(&(usize, usize, usize, usize)) -> usize| {
                                groups.values().map(f).sum::<usize>()
                            };
                            results.push((sum(|g| g.1), sum(|g| g.2), sum(|g| g.3), limits));
                        }
                    }
                }
            }
        }
    }
    results.sort_by_key(|r| std::cmp::Reverse((r.0, r.1, r.2)));
    for (found, plays, blind, l) in results.iter().take(15) {
        eprintln!(
            "found {found:4} plays {plays:4} blind {blind:4}: choose {} rise {} play {} blind {} \
             sure_rise {} margin {}",
            l.choose, l.rise, l.play, l.blind, l.sure_rise, l.margin
        );
    }
}
