//! Voice Search: which song, album or artist did the recognizer hear?
//!
//! Pure code, no I/O. The recognizer (ZIPA, see `app/reborn/src/voice.rs`) hands back the sounds
//! it heard in the phonetic alphabet, with no word boundaries ("kaɾelgotlɛdikarnɛval"); this
//! module compares them with the library and decides: play it, ask which of a few, or give up.
//! Every name in the library is read the way its language says it, and both sides are compared
//! in the code of `voice_sounds::fold`.
//!
//! The score of a pair is 200 x LCS / (length of both): 100 for the same sounds, 0 for none in
//! common. The longest common subsequence is found with the bit-parallel method (one machine
//! word holds 64 positions of the heard sounds), so a 120 000-song library is searched in a
//! fraction of a second on the player.
use crate::voice_sounds::{fold, language_of, Lang, Reader, Reading, Words};
use crate::Track;
use std::collections::{HashMap, HashSet};

/// A pair below this does not count at all.
const MIN_SCORE: u32 = 55;

/// When a hit plays or is listed. The scores below are what a hit needs when `long` codes or more
/// were heard; a shorter run of sounds needs `per_code` more for each code it lacks, up to `rise`
/// more: the shorter it is, the more names sound like it by chance.
#[derive(Clone, Copy, Debug)]
struct Limits {
    /// A hit at or above this may be offered in a list.
    choose: u32,
    /// With the screen off nobody can read a list: only a hit at or above this plays.
    blind: u32,
    /// A hit at or above this plays at once, when no other hit comes within `margin`.
    play: u32,
    margin: u32,
    long: usize,
    per_code: u32,
    /// The most a list asks more of a short run of sounds.
    rise: u32,
    /// The most a play asks more of it: a short name heard right plays.
    sure_rise: u32,
    /// A list shows only what comes within this of its best row: a short name ("Intro") is
    /// found inside many long ones, and those are not what was meant.
    list_margin: u32,
    /// Heard sounds shorter than this (a "no", a "hm") never play: too many names contain them.
    shortest: usize,
}

/// Set on what the speech model heard for public names, ordinary talk and words that are no name,
/// spoken by computer voices, among 3000 songs (`voice_heard_tests.rs`): no wrong song and no talk
/// plays there, and talk seldom brings up a list.
/// 2026-12-18: a flat 62 to list and 74 to play, set among 250 songs, brought up a list for most
/// talk among 3000 and played some of it. Among 3000 songs talk scores up to 85 when 10 codes or
/// fewer are heard, 75 up to 16 and 68 beyond (83, 70 and 66 in the test's made-up library); a name
/// heard right scores 85 to 95 at any length. Lists from 66 rather than 68: in a real library 7
/// more of 165 names are found, and 3 of 204 words that are no name bring up a list. There, wrong
/// songs played from plays of 72 (a short run of sounds then needs 86) or a margin of 2; these
/// keep a step away.
const LIMITS: Limits = Limits {
    choose: 66,
    blind: 76,
    play: 74,
    margin: 6,
    long: 20,
    per_code: 2,
    rise: 18,
    sure_rise: 14,
    list_margin: 20,
    shortest: 4,
};

impl Limits {
    /// What a hit needs, `base` for a long run of sounds, when `heard` codes were heard; `rise` is
    /// the most a short one asks more.
    fn need(&self, base: u32, rise: u32, heard: usize) -> u32 {
        let short = u32::try_from(self.long.saturating_sub(heard)).unwrap_or(u32::MAX);
        base.saturating_add(short.saturating_mul(self.per_code).min(rise))
    }
}

/// Rows a list offers.
pub const MAX_CHOICES: usize = 5;
/// Two hits closer than this sound the same.
const SAME_SOUND: u32 = 3;
/// Longest heard sounds compared, in codes (three machine words of the bit-parallel search).
const MAX_QUERY: usize = 192;
const WORDS: usize = MAX_QUERY / 64;
/// Ways an "artist title" (or "artist album") is said, at most: each name has up to four readings.
const MAX_PAIRS: usize = 6;

/// "play", "album" and "by" as they are said, in the matcher's code.
const PLAY: &str = "PLEI";
const ALBUM: [&str; 2] = ["ALPM", "ALPUM"];
const BY: &str = "PAI";

/// What was heard, as sounds to compare with the library.
struct Variant {
    sounds: String,
    /// After "album": only albums count.
    albums_only: bool,
}

/// The heard sounds and the forms a person may have said them in: without a leading "play"
/// (and the whole, as a name may start with those sounds: "Playground"); after a leading "album",
/// only albums; for each "by" inside, the parts swapped (the library has the artist first).
fn variants(heard: &str) -> Vec<Variant> {
    let whole = fold(heard);
    let mut sounds = whole.clone();
    if let Some(rest) = sounds.strip_prefix(PLAY) {
        if !rest.is_empty() {
            sounds = rest.to_owned();
        }
    }
    let mut out = vec![Variant {
        sounds: sounds.clone(),
        albums_only: false,
    }];
    if let Some(rest) = ALBUM.iter().find_map(|p| sounds.strip_prefix(p)) {
        if rest.len() >= 3 {
            out.push(Variant {
                sounds: rest.to_owned(),
                albums_only: true,
            });
        }
    }
    let mut from = 1;
    while let Some(at) = sounds
        .get(from..)
        .and_then(|s| s.find(BY))
        .map(|i| i + from)
    {
        let (title, artist) = (&sounds[..at], &sounds[at + BY.len()..]);
        if title.len() >= 2 && artist.len() >= 2 && out.len() < 4 {
            out.push(Variant {
                sounds: format!("{artist}{title}"),
                albums_only: false,
            });
        }
        from = at + 1;
    }
    if whole != sounds {
        out.push(Variant {
            sounds: whole,
            albums_only: false,
        });
    }
    for v in &mut out {
        v.sounds.truncate(MAX_QUERY);
    }
    out.retain(|v| !v.sounds.is_empty());
    out
}

/// Text as the library's names are grouped: lower case, accents folded, punctuation gone,
/// parentheses and "feat." parts cut, digits spelled ("505" is "five o five"), "and" is "&",
/// "mister" is "mr". Two names that normalize the same are one artist, one title.
pub fn normalize(text: &str) -> String {
    let plain = spell(text, true);
    // A title that is all brackets ("[Intro]") is what it is called.
    if plain.is_empty() {
        spell(text, false)
    } else {
        plain
    }
}

fn spell(text: &str, without_brackets: bool) -> String {
    let text = if without_brackets {
        drop_digit_separators(&drop_brackets(text))
    } else {
        drop_digit_separators(text)
    };
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_digit() {
            // Every digit is its own word: "505" is "five o five", as a person says it.
            flush(&mut word, &mut words);
            words.push(digit_word(c).to_string());
        } else if c == '\'' || c == '\u{2019}' {
            // "don't" is "dont".
        } else if c == '&' {
            flush(&mut word, &mut words);
            words.push("&".to_string());
        } else if c.is_alphanumeric() {
            fold_accent(c, &mut word);
        } else {
            flush(&mut word, &mut words);
        }
    }
    flush(&mut word, &mut words);
    for w in &mut words {
        match w.as_str() {
            "and" => *w = "&".to_string(),
            "mister" => *w = "mr".to_string(),
            "oh" | "zero" => *w = "o".to_string(),
            _ => {}
        }
    }
    // "feat. X" and "featuring X" name a guest, not the song.
    if let Some(at) = words
        .iter()
        .skip(1)
        .position(|w| matches!(w.as_str(), "feat" | "featuring" | "ft"))
    {
        words.truncate(at + 1);
    }
    words.join(" ")
}

fn flush(word: &mut String, words: &mut Vec<String>) {
    if !word.is_empty() {
        words.push(std::mem::take(word));
    }
}

fn digit_word(c: char) -> &'static str {
    match c {
        '0' => "o",
        '1' => "one",
        '2' => "two",
        '3' => "three",
        '4' => "four",
        '5' => "five",
        '6' => "six",
        '7' => "seven",
        '8' => "eight",
        _ => "nine",
    }
}

/// "(Remastered)" and "[Live]" are not part of what a person says.
pub(crate) fn drop_brackets(text: &str) -> String {
    let mut depth = 0u32;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// "5.05" and "1,000" are one number.
pub(crate) fn drop_digit_separators(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (i, &c) in chars.iter().enumerate() {
        let between = i > 0
            && chars[i - 1].is_ascii_digit()
            && chars.get(i + 1).is_some_and(char::is_ascii_digit);
        if !(between && (c == '.' || c == ',')) {
            out.push(c);
        }
    }
    out
}

/// Pushes `c` without its accent: "é" is "e", "ř" is "r", "ß" is "ss".
pub(crate) fn fold_accent(c: char, out: &mut String) {
    let plain = match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ě' | 'ę' | 'ė' => "e",
        'ğ' | 'ĝ' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ı' | 'į' => "i",
        'ĺ' | 'ľ' | 'ł' => "l",
        'ñ' | 'ń' | 'ň' | 'ņ' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'ŕ' | 'ř' => "r",
        'ś' | 'š' | 'ş' | 'ș' => "s",
        'ť' | 'ţ' | 'ț' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ů' | 'ū' | 'ű' | 'ų' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        _ => {
            out.push(c);
            return;
        }
    };
    out.push_str(plain);
}

/// The heard sounds in the form the bit-parallel search wants: for each code the positions it
/// has in the sounds.
struct Pattern {
    masks: Box<[[u64; WORDS]; 256]>,
    len: usize,
    words: usize,
}

impl Pattern {
    fn new(text: &[u8]) -> Self {
        let mut masks = Box::new([[0u64; WORDS]; 256]);
        for (i, &b) in text.iter().enumerate() {
            masks[usize::from(b)][i / 64] |= 1 << (i % 64);
        }
        Pattern {
            masks,
            len: text.len(),
            words: text.len().div_ceil(64),
        }
    }

    /// Length of the longest common subsequence with `text`.
    fn lcs(&self, text: &[u8]) -> usize {
        let mut v = [!0u64; WORDS];
        for &b in text {
            let m = &self.masks[usize::from(b)];
            let mut carry = 0u64;
            for w in 0..self.words {
                let x = v[w];
                let u = x & m[w];
                let (s, c1) = x.overflowing_add(u);
                let (s, c2) = s.overflowing_add(carry);
                carry = u64::from(c1 | c2);
                v[w] = s | (x & !m[w]);
            }
        }
        // Each zero bit among the first `len` is one matched position.
        let mut ones = 0;
        for (w, &x) in v.iter().enumerate().take(self.words) {
            let used = (self.len - w * 64).min(64);
            let mask = if used == 64 { !0 } else { (1u64 << used) - 1 };
            ones += (x & mask).count_ones() as usize;
        }
        self.len - ones
    }
}

fn score_of(lcs: usize, both: usize) -> u32 {
    (200 * lcs)
        .checked_div(both)
        .and_then(|score| u32::try_from(score).ok())
        .unwrap_or(0)
}

/// Scores one library entry against the heard forms that may match it.
fn best_score(heard: &[(Pattern, bool)], text: &[u8], kind: Kind) -> u32 {
    let mut best = 0;
    for (pattern, albums_only) in heard {
        if *albums_only && kind != Kind::Album {
            continue;
        }
        let both = pattern.len + text.len();
        // The best the pair could reach: skipped when even that is too low.
        if score_of(pattern.len.min(text.len()), both) >= MIN_SCORE {
            best = best.max(score_of(pattern.lcs(text), both));
        }
    }
    best
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// "artist title" of one song.
    Track,
    /// The title alone (for the songs that share it).
    Title,
    /// The artist alone.
    Artist,
    /// The album alone, or "artist album".
    Album,
}

struct Entry {
    start: u32,
    len: u16,
    kind: Kind,
    /// Track: song position; Title, Artist, Album: its group.
    target: u32,
}

struct ArtistGroup {
    name: String,
    /// Song positions in album order.
    songs: Vec<u32>,
}

struct AlbumGroup {
    name: String,
    /// The album artist as tagged (empty when the songs have none), as the album's page has it.
    album_artist: String,
    /// The artist to show: the album artist, else the first song's artist.
    shown_artist: String,
    /// The artist group of `shown_artist`.
    artist: Option<u32>,
    /// Song positions in album order.
    songs: Vec<u32>,
}

/// One answer of the matcher, naming a song, an album or an artist of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// A song (library track id).
    Song(i64),
    /// An artist: all songs, from the first.
    Artist(String),
    /// An album: its name and its album artist as tagged (empty when its songs have none).
    Album { name: String, artist: String },
}

/// The songs a pick plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queue {
    /// The artist or the album, as the queue's name.
    pub name: String,
    /// Library track ids in album order.
    pub songs: Vec<i64>,
    /// Where to start in `songs`.
    pub from: usize,
}

/// What to do with what was heard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Sure enough to play.
    Play(Pick),
    /// Not sure, or several share the name: ask (at most `MAX_CHOICES`).
    Choose(Vec<Pick>),
    /// Nothing in the library sounds like it.
    NoMatch,
}

/// One row of the list Voice Search offers when it is not sure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// The song's title, the album's name, or the artist's name.
    pub title: String,
    /// "Artist" for a song, "Album · Artist" for an album, "All songs" for an artist.
    pub detail: String,
}

/// What the downloads weigh, in whole MB, for the question before they start (the exact sizes are
/// pinned in the platform crate): the recognizer program, and the speech model's archive and files.
pub const PROGRAM_MB: u32 = 26;
pub const MODEL_DOWNLOAD_MB: u32 = 57;
pub const MODEL_DISK_MB: u32 = 71;

/// What Voice Search shows of itself, kept by the app, drawn by the UI.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VoiceState {
    /// The speech model is on the player.
    pub model_present: bool,
    /// The recognizer program is not on the player: a model would be of no use.
    pub program_missing: bool,
    /// Percent of the model downloaded, while it downloads.
    pub downloading: Option<u8>,
    /// The last download did not finish.
    pub failed: bool,
    pub choices: Vec<Choice>,
}

/// What the matcher needs of a library song: a copy cheap enough to hand to a worker thread.
#[derive(Debug, Clone, Default)]
pub struct Song {
    pub id: i64,
    pub artist: String,
    pub title: String,
    pub album: String,
    pub album_artist: String,
    pub disc: u32,
    pub track: u32,
    pub filename: String,
    /// Part of an audiobook: never found by voice, so a spoken title cannot restart a book and lose
    /// its place.
    pub book: bool,
}

impl From<&Track> for Song {
    fn from(t: &Track) -> Self {
        Song {
            id: t.id,
            // A song without an artist tag is filed under its album artist.
            artist: if t.artist.is_empty() {
                t.album_artist.clone()
            } else {
                t.artist.clone()
            },
            title: t.title.clone(),
            album: t.album.clone(),
            album_artist: t.album_artist.clone(),
            disc: t.disc,
            track: t.track,
            filename: t.filename.clone(),
            book: t.book,
        }
    }
}

/// The library as the matcher searches it. Built from the catalog (`Index::build`), again after the
/// library changes.
#[derive(Default)]
pub struct Index {
    ids: Vec<i64>,
    /// Per song: its artist group.
    song_artist: Vec<u32>,
    /// Per song: its album group, if it is on an album of more than one song.
    song_album: Vec<Option<u32>>,
    title_groups: Vec<Vec<u32>>,
    /// Per title group: how many artists have that title.
    title_artists: Vec<u32>,
    artists: Vec<ArtistGroup>,
    albums: Vec<AlbumGroup>,
    arena: String,
    entries: Vec<Entry>,
}

impl Index {
    /// The index of `songs`, every name read in the languages its spelling suggests; English words
    /// from `words`.
    pub fn build(songs: &[Song], words: &Words) -> Self {
        let songs: Vec<&Song> = songs.iter().filter(|s| !s.book).collect();
        let mut b = Builder::default();
        for (position, song) in songs.iter().enumerate() {
            b.add(u32::try_from(position).unwrap_or(u32::MAX), song);
        }
        b.finish(&songs, &mut Reader::new(words))
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// What `heard` (the recognizer's sounds) means. `blind`: the screen is off, nobody can read a
    /// list, so only a sure hit plays.
    pub fn decide(&self, heard: &str, blind: bool) -> Outcome {
        self.decide_hits(&self.hits(heard), fold(heard).len(), blind, &LIMITS)
    }

    /// `decide` on hits found already, `heard` codes long, by `limits`.
    fn decide_hits(&self, hits: &[Hit], heard: usize, blind: bool, limits: &Limits) -> Outcome {
        let Some(best) = hits.first() else {
            return Outcome::NoMatch;
        };
        let choose = limits.need(limits.choose, limits.rise, heard);
        let sure_base = if blind { limits.blind } else { limits.play };
        let sure = heard >= limits.shortest
            && best.score >= limits.need(sure_base, limits.sure_rise, heard);
        let close: Vec<&Hit> = hits
            .iter()
            .take_while(|h| h.score + limits.margin > best.score)
            .collect();
        // A title several artists have is never played blind: which one?
        if sure && close.len() == 1 && self.artists_sharing(best) <= 1 {
            return self
                .picks(best)
                .into_iter()
                .next()
                .map_or(Outcome::NoMatch, Outcome::Play);
        }
        // Close hits that are one family (an album and a song on it, an artist and their album).
        // When they sound the same, the largest plays unseen and the list asks with the screen
        // on; when the best stands out ("artist title" said and the artist alone scores lower,
        // or the other way round), it plays.
        if sure {
            if let Some(family) = self.family(&close) {
                let head = family[0];
                let play = |h: &Hit| {
                    self.picks(h)
                        .into_iter()
                        .next()
                        .map_or(Outcome::NoMatch, Outcome::Play)
                };
                let rivals = close
                    .iter()
                    .filter(|h| h.score + SAME_SOUND > best.score)
                    .count();
                return if rivals == 1 {
                    play(best)
                } else if blind {
                    play(head)
                } else {
                    Outcome::Choose(family.iter().flat_map(|h| self.picks(h)).collect())
                };
            }
        }
        if blind || best.score < choose {
            return Outcome::NoMatch;
        }
        let mut choices: Vec<Pick> = Vec::new();
        // A rival within `margin` kept the best from playing: the list shows it beside the best,
        // though it is short of what the length asks.
        let floor = choose
            .min(best.score.saturating_sub(limits.margin.saturating_sub(1)))
            .max(best.score.saturating_sub(limits.list_margin));
        for h in hits.iter().take_while(|h| h.score >= floor) {
            for pick in self.picks(h) {
                if !choices.contains(&pick) {
                    choices.push(pick);
                }
            }
            if choices.len() >= MAX_CHOICES {
                break;
            }
        }
        choices.truncate(MAX_CHOICES);
        Outcome::Choose(choices)
    }

    /// Close hits that are one family, largest first (artist, album, song): every song or album
    /// among them belongs to the artist or album first in the list. None when they are not, or
    /// when a title of several artists is among them.
    fn family<'h>(&self, close: &[&'h Hit]) -> Option<Vec<&'h Hit>> {
        let mut family = close.to_vec();
        family.sort_by_key(|h| match h.kind {
            Kind::Artist => 0,
            Kind::Album => 1,
            Kind::Track | Kind::Title => 2,
        });
        family.dedup_by(|a, b| a.kind == b.kind && a.target == b.target);
        let (head, rest) = family.split_first()?;
        let inside = |h: &Hit| match (head.kind, h.kind) {
            (Kind::Artist, Kind::Album) => {
                self.albums[h.target as usize].artist == Some(head.target)
            }
            (Kind::Artist, Kind::Track) => self.song_artist[h.target as usize] == head.target,
            (Kind::Album, Kind::Track) => self.song_album[h.target as usize] == Some(head.target),
            _ => false,
        };
        let one = rest.iter().all(|&h| inside(h));
        (one && !rest.is_empty()).then_some(family)
    }

    /// The songs to queue for a pick: an artist's songs, to start from the one heard (or the first
    /// when an artist was picked); an album's songs from the first.
    pub fn queue(&self, pick: &Pick) -> Option<Queue> {
        let (name, songs, from) = match pick {
            Pick::Song(id) => {
                let position = self.ids.iter().position(|i| i == id)?;
                let group = &self.artists[self.song_artist[position] as usize];
                let from = group
                    .songs
                    .iter()
                    .position(|&s| s as usize == position)
                    .unwrap_or(0);
                (&group.name, &group.songs, from)
            }
            Pick::Artist(name) => {
                let group = self.artists.iter().find(|g| &g.name == name)?;
                (&group.name, &group.songs, 0)
            }
            Pick::Album { name, artist } => {
                let album = self
                    .albums
                    .iter()
                    .find(|a| &a.name == name && &a.album_artist == artist)?;
                (&album.name, &album.songs, 0)
            }
        };
        Some(Queue {
            name: name.clone(),
            songs: songs.iter().map(|&s| self.ids[s as usize]).collect(),
            from,
        })
    }

    /// The album's artist to show in a list: its album artist, else its first song's artist.
    pub fn album_artist(&self, name: &str, artist: &str) -> Option<&str> {
        self.albums
            .iter()
            .find(|a| a.name == name && a.album_artist == artist)
            .map(|a| a.shown_artist.as_str())
    }

    fn hits(&self, heard: &str) -> Vec<Hit> {
        let heard: Vec<(Pattern, bool)> = variants(heard)
            .iter()
            .map(|v| (Pattern::new(v.sounds.as_bytes()), v.albums_only))
            .collect();
        if heard.is_empty() {
            return Vec::new();
        }
        let mut hits: HashMap<(u8, u32), u32> = HashMap::new();
        for e in &self.entries {
            let start = e.start as usize;
            let text = &self.arena.as_bytes()[start..start + usize::from(e.len)];
            let score = best_score(&heard, text, e.kind);
            if score < MIN_SCORE {
                continue;
            }
            let slot = hits.entry((e.kind as u8, e.target)).or_insert(0);
            *slot = (*slot).max(score);
        }
        let mut out: Vec<Hit> = hits
            .into_iter()
            .map(|((kind, target), score)| Hit {
                kind: match kind {
                    0 => Kind::Track,
                    1 => Kind::Title,
                    2 => Kind::Artist,
                    _ => Kind::Album,
                },
                target,
                score,
            })
            .collect();
        self.merge_same_song(&mut out);
        // Best first; equal scores keep the library's order so the answer does not wander.
        out.sort_by(|a, b| {
            let order = |h: &Hit| (h.kind as u8, h.target);
            b.score.cmp(&a.score).then(order(a).cmp(&order(b)))
        });
        out
    }

    /// A title only one artist has is that artist's song: the same answer as the song's own entry,
    /// not a rival to it.
    fn merge_same_song(&self, hits: &mut Vec<Hit>) {
        // The song of each hit, found once.
        let songs: Vec<Option<u32>> = hits.iter().map(|h| self.single_song(h)).collect();
        let mut best: HashMap<u32, u32> = HashMap::new();
        for (h, song) in hits.iter().zip(&songs) {
            if let Some(song) = song {
                let slot = best.entry(*song).or_insert(0);
                *slot = (*slot).max(h.score);
            }
        }
        let mut seen: HashSet<u32> = HashSet::new();
        let mut at = 0;
        hits.retain(|_| {
            let keep = songs[at].is_none_or(|song| seen.insert(song));
            at += 1;
            keep
        });
        for h in hits.iter_mut() {
            if let Some(song) = self.single_song(h) {
                h.kind = Kind::Track;
                h.target = song;
                h.score = best.get(&song).copied().unwrap_or(h.score);
            }
        }
    }

    /// The song a hit stands for, when it is exactly one.
    fn single_song(&self, h: &Hit) -> Option<u32> {
        match h.kind {
            Kind::Track => Some(h.target),
            Kind::Title if self.artists_sharing(h) <= 1 => {
                self.title_groups[h.target as usize].first().copied()
            }
            _ => None,
        }
    }

    /// How many artists share the title of a Title hit (0 for the other hits).
    fn artists_sharing(&self, h: &Hit) -> usize {
        match h.kind {
            Kind::Title => self.title_artists[h.target as usize] as usize,
            _ => 0,
        }
    }

    /// The picks a hit offers: its song, album or artist; for a title several artists share, one
    /// song each.
    fn picks(&self, h: &Hit) -> Vec<Pick> {
        match h.kind {
            Kind::Track => vec![Pick::Song(self.ids[h.target as usize])],
            Kind::Artist => vec![Pick::Artist(self.artists[h.target as usize].name.clone())],
            Kind::Album => {
                let album = &self.albums[h.target as usize];
                vec![Pick::Album {
                    name: album.name.clone(),
                    artist: album.album_artist.clone(),
                }]
            }
            Kind::Title => {
                let mut seen: Vec<u32> = Vec::new();
                let mut out = Vec::new();
                for &s in &self.title_groups[h.target as usize] {
                    let artist = self.song_artist[s as usize];
                    if !seen.contains(&artist) {
                        seen.push(artist);
                        out.push(Pick::Song(self.ids[s as usize]));
                    }
                }
                out
            }
        }
    }
}

struct Hit {
    kind: Kind,
    target: u32,
    score: u32,
}

/// The ways "first second" is said: the two read in the same language first, then English with
/// the other, at most `MAX_PAIRS`, none the same.
fn pairs(first: &[Reading], second: &[Reading]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |a: &Reading, b: &Reading| {
        // Heard as one run, "Pink" and "Kiss" share the "K": so does the entry.
        let rest = match (a.sounds.bytes().last(), b.sounds.bytes().next()) {
            (Some(x), Some(y)) if x == y => &b.sounds[1..],
            _ => &b.sounds[..],
        };
        let both = format!("{}{rest}", a.sounds);
        if out.len() < MAX_PAIRS && !out.contains(&both) {
            out.push(both);
        }
    };
    for a in first {
        for b in second.iter().filter(|b| b.lang == a.lang) {
            add(a, b);
        }
    }
    for a in first {
        for b in second {
            if a.lang == Lang::English || b.lang == Lang::English {
                add(a, b);
            }
        }
    }
    for a in first {
        for b in second {
            add(a, b);
        }
    }
    out
}

/// Collects the library's groups while it is read once; `finish` reads the names.
#[derive(Default)]
struct Builder {
    ids: Vec<i64>,
    song_artist: Vec<u32>,
    /// Per song: the names of its artist tag (more than one for "A; B").
    song_names: Vec<Vec<String>>,
    title_of: HashMap<String, u32>,
    title_groups: Vec<Vec<u32>>,
    artist_of: HashMap<String, u32>,
    artists: Vec<ArtistGroup>,
    album_of: HashMap<(String, String), u32>,
    albums: Vec<AlbumGroup>,
    song_album: Vec<Option<u32>>,
}

impl Builder {
    fn add(&mut self, position: u32, song: &Song) {
        self.ids.push(song.id);
        let artist_text = &song.artist;
        let group = self.artist_group(&normalize(artist_text), artist_text, position);
        self.song_artist.push(group);
        // Each name of a multi-artist tag is an artist too, and "Name title" a song.
        let mut names = vec![artist_text.trim().to_owned()];
        let pieces: Vec<&str> = artist_text.split([';', '/', '\0']).collect();
        if pieces.len() > 1 {
            for p in pieces {
                let key = normalize(p);
                if !key.is_empty() && !names.iter().any(|n| normalize(n) == key) {
                    self.artist_group(&key, p.trim(), position);
                    names.push(p.trim().to_owned());
                }
            }
        }
        self.song_names.push(names);
        let title = normalize(&song.title);
        if !title.is_empty() {
            let group = match self.title_of.get(&title) {
                Some(&g) => g,
                None => {
                    let g = u32::try_from(self.title_groups.len()).unwrap_or(u32::MAX);
                    self.title_groups.push(Vec::new());
                    self.title_of.insert(title, g);
                    g
                }
            };
            self.title_groups[group as usize].push(position);
        }
        let album = self.album_group(song, position);
        self.song_album.push(album);
    }

    /// The group of an artist name, with this song added to it.
    fn artist_group(&mut self, key: &str, display: &str, position: u32) -> u32 {
        let group = match self.artist_of.get(key) {
            Some(&g) => g,
            None => {
                let g = u32::try_from(self.artists.len()).unwrap_or(u32::MAX);
                self.artists.push(ArtistGroup {
                    name: display.trim().to_string(),
                    songs: Vec::new(),
                });
                self.artist_of.insert(key.to_string(), g);
                g
            }
        };
        self.artists[group as usize].songs.push(position);
        group
    }

    /// The album of a song (its name and album artist, as the album's page groups them), with the
    /// song added to it. None without an album tag.
    fn album_group(&mut self, song: &Song, position: u32) -> Option<u32> {
        if song.album.trim().is_empty() {
            return None;
        }
        let key = (song.album_artist.clone(), song.album.clone());
        let group = match self.album_of.get(&key) {
            Some(&g) => g,
            None => {
                let g = u32::try_from(self.albums.len()).unwrap_or(u32::MAX);
                let shown = if song.album_artist.trim().is_empty() {
                    &song.artist
                } else {
                    &song.album_artist
                };
                self.albums.push(AlbumGroup {
                    name: song.album.clone(),
                    album_artist: song.album_artist.clone(),
                    shown_artist: shown.trim().to_owned(),
                    // Found in `finish`, when every artist is known.
                    artist: None,
                    songs: Vec::new(),
                });
                self.album_of.insert(key, g);
                g
            }
        };
        self.albums[group as usize].songs.push(position);
        Some(group)
    }

    fn finish(mut self, songs: &[&Song], reader: &mut Reader) -> Index {
        let mut b = Entries::default();
        // The language each artist's names give away together, for the names that do not tell it
        // on their own ("1984").
        let artist_lang: Vec<Option<Lang>> = self
            .artists
            .iter()
            .map(|group| {
                let own = group.songs.iter().map(|&s| songs[s as usize]);
                language_of(
                    std::iter::once(group.name.as_str())
                        .chain(own.flat_map(|s| [s.title.as_str(), s.album.as_str()])),
                )
            })
            .collect();
        let lang_of_song = |position: usize| artist_lang[self.song_artist[position] as usize];
        // Songs: "artist title", once for each artist and title as said.
        let mut seen: HashSet<(String, String)> = HashSet::new();
        for (position, song) in songs.iter().enumerate() {
            let lang = lang_of_song(position);
            let title = reader.readings_as(&song.title, lang);
            let at = u32::try_from(position).unwrap_or(u32::MAX);
            for name in &self.song_names[position] {
                if !seen.insert((normalize(name), normalize(&song.title))) {
                    continue;
                }
                let artist = reader.readings_as(name, lang);
                let both = if artist.is_empty() {
                    title.iter().map(|r| r.sounds.clone()).collect()
                } else {
                    pairs(&artist, &title)
                };
                for sounds in both {
                    b.push(&sounds, Kind::Track, at);
                }
            }
        }
        for (key, &group) in &self.title_of {
            let songs_of = &self.title_groups[group as usize];
            let Some(&first) = songs_of.first() else {
                continue;
            };
            debug_assert!(!key.is_empty());
            let lang = lang_of_song(first as usize);
            for r in reader.readings_as(&songs[first as usize].title, lang) {
                b.push(&r.sounds, Kind::Title, group);
            }
        }
        for (key, &group) in &self.artist_of {
            if key.is_empty() {
                continue;
            }
            let lang = artist_lang[group as usize];
            for r in reader.readings_as(&self.artists[group as usize].name, lang) {
                b.push(&r.sounds, Kind::Artist, group);
            }
        }
        // An album of one song is that song: not offered beside it.
        for (group, album) in self.albums.iter().enumerate() {
            if album.songs.len() < 2 {
                for &s in &album.songs {
                    self.song_album[s as usize] = None;
                }
                continue;
            }
            let group = u32::try_from(group).unwrap_or(u32::MAX);
            // The album artist's language; for an album of many artists, its own names'.
            let lang = match self.artist_of.get(&normalize(&album.shown_artist)) {
                Some(&artist) => artist_lang[artist as usize],
                None => language_of(
                    std::iter::once(album.name.as_str()).chain(
                        album
                            .songs
                            .iter()
                            .map(|&s| songs[s as usize].title.as_str()),
                    ),
                ),
            };
            let name = reader.readings_as(&album.name, lang);
            for r in &name {
                b.push(&r.sounds, Kind::Album, group);
            }
            for sounds in pairs(&reader.readings_as(&album.shown_artist, lang), &name) {
                b.push(&sounds, Kind::Album, group);
            }
        }
        // An artist's songs and an album's songs in album order: album, disc, track, file name.
        let order = |s: &u32| {
            let s = &songs[*s as usize];
            (s.album.clone(), s.disc, s.track, s.filename.clone())
        };
        for group in &mut self.artists {
            group.songs.sort_by_key(order);
            group.songs.dedup();
        }
        for album in &mut self.albums {
            album.songs.sort_by_key(order);
            album.artist = self.artist_of.get(&normalize(&album.shown_artist)).copied();
        }
        let title_artists = self
            .title_groups
            .iter()
            .map(|group| {
                let mut artists: Vec<u32> = group
                    .iter()
                    .map(|&s| self.song_artist[s as usize])
                    .collect();
                artists.sort_unstable();
                artists.dedup();
                u32::try_from(artists.len()).unwrap_or(u32::MAX)
            })
            .collect();
        Index {
            ids: self.ids,
            song_artist: self.song_artist,
            song_album: self.song_album,
            title_artists,
            title_groups: self.title_groups,
            artists: self.artists,
            albums: self.albums,
            arena: b.arena,
            entries: b.entries,
        }
    }
}

/// The sounds of every entry in one string, and where each starts.
#[derive(Default)]
struct Entries {
    arena: String,
    entries: Vec<Entry>,
}

impl Entries {
    fn push(&mut self, sounds: &str, kind: Kind, target: u32) {
        if sounds.is_empty() {
            return;
        }
        // The codes are ASCII: any byte is a boundary.
        let text = &sounds[..sounds.len().min(usize::from(u16::MAX))];
        let start = u32::try_from(self.arena.len()).unwrap_or(u32::MAX);
        self.arena.push_str(text);
        self.entries.push(Entry {
            start,
            len: u16::try_from(text.len()).unwrap_or(u16::MAX),
            kind,
            target,
        });
    }
}

#[cfg(test)]
#[path = "voice_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "voice_heard_tests.rs"]
mod heard_tests;
