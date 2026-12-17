//! Voice Search: which song or artist did the recognizer hear?
//!
//! Pure code, no I/O. The recognizer (a speech-to-text program, see `app/reborn/src/voice.rs`)
//! hands back what it thinks was said ("Arctic Monkeys, 5.05."); this module compares that with
//! the library and decides: play it, ask which of a few, or give up. Names are compared by
//! sound-alike text (`normalize`), not by exact spelling, because the recognizer writes what it
//! heard.
//!
//! The score of a pair of texts is 200 x LCS / (length of both): 100 for the same text, 0 for
//! none in common. The longest common subsequence is found with the bit-parallel method (one
//! machine word holds 64 positions of the heard text), so a 120 000-song library is searched in a
//! fraction of a second on the player.
use crate::Track;
use std::collections::{HashMap, HashSet};

/// A pair below this does not count at all.
const MIN_SCORE: u32 = 55;
/// A hit at or above this may be offered in a list.
const CHOOSE_SCORE: u32 = 62;
/// With the screen off nobody can read a list: only a hit at or above this plays.
const BLIND_SCORE: u32 = 72;
/// A hit at or above this plays at once, when no other hit comes within `PLAY_MARGIN`.
const PLAY_SCORE: u32 = 80;
const PLAY_MARGIN: u32 = 6;
/// Rows a list offers.
pub const MAX_CHOICES: usize = 5;
/// Longest heard text compared, in bytes (three machine words of the bit-parallel search).
const MAX_QUERY: usize = 192;
const WORDS: usize = MAX_QUERY / 64;

/// Text as the matcher compares it: lower case, accents folded, punctuation gone, parentheses and
/// "feat." parts cut, digits spelled the way they are spoken ("505" is "five o five"), "and" is
/// "&", "mister" is "mr". The same function reads the library and the recognizer's answer.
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

/// "5.05" and "1,000" are one number; the recognizer writes "505" that way.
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

/// What the person said, as the texts to compare with: the normalized words, and for "X by Y" also
/// "Y X" (the library writes the artist first).
fn variants(heard: &str) -> Vec<String> {
    let mut text = normalize(heard);
    if let Some(rest) = text.strip_prefix("play ") {
        text = rest.to_string();
    }
    let mut out = vec![text.clone()];
    if let Some((title, artist)) = text.split_once(" by ") {
        if !title.is_empty() && !artist.is_empty() {
            out.push(format!("{artist} {title}"));
        }
    }
    for v in &mut out {
        if v.len() > MAX_QUERY {
            let mut cut = MAX_QUERY;
            while !v.is_char_boundary(cut) {
                cut -= 1;
            }
            v.truncate(cut);
        }
    }
    out.retain(|v| !v.is_empty());
    out
}

/// The heard text in the form the bit-parallel search wants: for each byte value the positions it
/// has in the text.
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

    /// Length of the longest common subsequence with `text` (bytes `skip` is not counted in).
    fn lcs(&self, text: &[u8], skip: Option<u8>) -> usize {
        let mut v = [!0u64; WORDS];
        for &b in text {
            if Some(b) == skip {
                continue;
            }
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

/// Scores one library text against the heard variants, with and without the spaces (a recognizer
/// that hears "dead mouse" for "deadmau5" still lands close).
fn best_score(heard: &[(Pattern, usize)], text: &[u8], spaceless_len: usize) -> u32 {
    let mut best = 0;
    for (pattern, heard_spaceless) in heard {
        let plain = pattern.len + text.len();
        let spaced_most = score_of(pattern.len.min(text.len()), plain);
        if spaced_most >= MIN_SCORE {
            best = best.max(score_of(pattern.lcs(text, None), plain));
        }
        let (a, b) = (*heard_spaceless, spaceless_len);
        if score_of(a.min(b), a + b) >= MIN_SCORE {
            // The text's spaces are skipped and the pattern's match nothing, so this is the
            // longest common subsequence of the two space-less texts.
            let l = pattern.lcs(text, Some(b' '));
            best = best.max(score_of(l, a + b));
        }
    }
    best
}

#[derive(Clone, Copy)]
enum Kind {
    /// "artist title" of one song.
    Track,
    /// The title alone (for the songs that share it).
    Title,
    /// The artist alone.
    Artist,
}

struct Entry {
    start: u32,
    len: u16,
    spaceless: u16,
    kind: Kind,
    /// Track: first song position; Title: its group; Artist: its group.
    target: u32,
}

struct ArtistGroup {
    name: String,
    /// Song positions in album order.
    songs: Vec<u32>,
}

/// One answer of the matcher, naming a song or an artist of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// A song (library track id).
    Song(i64),
    /// An artist: all songs, from the first.
    Artist(String),
}

/// The songs a pick plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queue {
    /// The artist, as the queue's name.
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
    /// Not sure, or several artists share the title: ask (at most `MAX_CHOICES`).
    Choose(Vec<Pick>),
    /// Nothing in the library sounds like it.
    NoMatch,
}

/// One row of the list Voice Search offers when it is not sure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// The song's title, or the artist's name.
    pub title: String,
    /// "Artist" for a song, "All songs" for an artist.
    pub detail: String,
}

/// What the downloads weigh, in whole MB, for the question before they start (the exact sizes are
/// pinned in the platform crate): the recognizer program, and the speech model's archive and files.
pub const PROGRAM_MB: u32 = 26;
pub const MODEL_DOWNLOAD_MB: u32 = 30;
pub const MODEL_DISK_MB: u32 = 44;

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
    pub disc: u32,
    pub track: u32,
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
            disc: t.disc,
            track: t.track,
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
    title_groups: Vec<Vec<u32>>,
    /// Per title group: how many artists have that title.
    title_artists: Vec<u32>,
    artists: Vec<ArtistGroup>,
    arena: String,
    entries: Vec<Entry>,
}

impl Index {
    pub fn build(songs: &[Song]) -> Self {
        let mut b = Builder::default();
        for (position, song) in songs.iter().enumerate() {
            b.add(u32::try_from(position).unwrap_or(u32::MAX), song);
        }
        b.finish(songs)
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// What `heard` means. `blind`: the screen is off, nobody can read a list, so only a sure hit
    /// plays.
    pub fn decide(&self, heard: &str, blind: bool) -> Outcome {
        let hits = self.hits(heard);
        let Some(best) = hits.first() else {
            return Outcome::NoMatch;
        };
        let rival = hits.get(1).map_or(0, |h| h.score);
        let clear = best.score >= rival + PLAY_MARGIN;
        // A title several artists have is never played blind: which one?
        let one_answer = clear && self.artists_sharing(best) <= 1;
        let sure = best.score >= if blind { BLIND_SCORE } else { PLAY_SCORE };
        if sure && one_answer {
            return match self.picks(best).into_iter().next() {
                Some(pick) => Outcome::Play(pick),
                None => Outcome::NoMatch,
            };
        }
        if blind || best.score < CHOOSE_SCORE {
            return Outcome::NoMatch;
        }
        let mut choices: Vec<Pick> = Vec::new();
        for h in hits.iter().take_while(|h| h.score >= CHOOSE_SCORE) {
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

    /// The songs to queue for a pick: the artist's songs, to start from the one heard (or the first
    /// when an artist was picked).
    pub fn queue(&self, pick: &Pick) -> Option<Queue> {
        let (group, from) = match pick {
            Pick::Song(id) => {
                let position = self.ids.iter().position(|i| i == id)?;
                let group = &self.artists[self.song_artist[position] as usize];
                let from = group
                    .songs
                    .iter()
                    .position(|&s| s as usize == position)
                    .unwrap_or(0);
                (group, from)
            }
            Pick::Artist(name) => (self.artists.iter().find(|g| &g.name == name)?, 0),
        };
        Some(Queue {
            name: group.name.clone(),
            songs: group.songs.iter().map(|&s| self.ids[s as usize]).collect(),
            from,
        })
    }

    fn hits(&self, heard: &str) -> Vec<Hit> {
        let heard: Vec<(Pattern, usize)> = variants(heard)
            .iter()
            .map(|v| {
                let spaceless = v.bytes().filter(|&b| b != b' ').count();
                (Pattern::new(v.as_bytes()), spaceless)
            })
            .collect();
        if heard.is_empty() {
            return Vec::new();
        }
        let mut hits: HashMap<(u8, u32), u32> = HashMap::new();
        for e in &self.entries {
            let start = e.start as usize;
            let text = &self.arena.as_bytes()[start..start + usize::from(e.len)];
            let score = best_score(&heard, text, usize::from(e.spaceless));
            if score < MIN_SCORE {
                continue;
            }
            let key = (e.kind as u8, e.target);
            let slot = hits.entry(key).or_insert(0);
            *slot = (*slot).max(score);
        }
        let mut out: Vec<Hit> = hits
            .into_iter()
            .map(|((kind, target), score)| Hit {
                kind: match kind {
                    0 => Kind::Track,
                    1 => Kind::Title,
                    _ => Kind::Artist,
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

    /// The picks a hit offers: its song or artist; for a title several artists share, one song
    /// each.
    fn picks(&self, h: &Hit) -> Vec<Pick> {
        match h.kind {
            Kind::Track => vec![Pick::Song(self.ids[h.target as usize])],
            Kind::Artist => vec![Pick::Artist(self.artists[h.target as usize].name.clone())],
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

/// Collects the entries while the library is read once.
#[derive(Default)]
struct Builder {
    ids: Vec<i64>,
    song_artist: Vec<u32>,
    arena: String,
    entries: Vec<Entry>,
    title_of: HashMap<String, u32>,
    title_groups: Vec<Vec<u32>>,
    artist_of: HashMap<String, u32>,
    artists: Vec<ArtistGroup>,
    seen_tracks: HashSet<String>,
}

impl Builder {
    fn add(&mut self, position: u32, song: &Song) {
        self.ids.push(song.id);
        let artist_text = &song.artist;
        let artist = normalize(artist_text);
        let title = normalize(&song.title);
        let group = self.artist_group(&artist, artist_text, position);
        self.song_artist.push(group);
        // Each name of a multi-artist tag is an artist too, and "Name title" a song.
        let pieces: Vec<&str> = artist_text.split([';', '/', '\0']).collect();
        let mut names = vec![artist.clone()];
        if pieces.len() > 1 {
            for p in pieces {
                let n = normalize(p);
                if !n.is_empty() && !names.contains(&n) {
                    self.artist_group(&n, p.trim(), position);
                    names.push(n);
                }
            }
        }
        if title.is_empty() {
            return;
        }
        for name in &names {
            let both = if name.is_empty() {
                title.clone()
            } else {
                format!("{name} {title}")
            };
            if self.seen_tracks.insert(both.clone()) {
                self.push(&both, Kind::Track, position);
            }
        }
        let group = match self.title_of.get(&title) {
            Some(&g) => g,
            None => {
                let g = u32::try_from(self.title_groups.len()).unwrap_or(u32::MAX);
                self.title_groups.push(Vec::new());
                self.title_of.insert(title.clone(), g);
                self.push(&title, Kind::Title, g);
                g
            }
        };
        self.title_groups[group as usize].push(position);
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
                if !key.is_empty() {
                    self.push(key, Kind::Artist, g);
                }
                g
            }
        };
        self.artists[group as usize].songs.push(position);
        group
    }

    fn push(&mut self, text: &str, kind: Kind, target: u32) {
        let text = if text.len() > usize::from(u16::MAX) {
            &text[..text.floor_char_boundary(usize::from(u16::MAX))]
        } else {
            text
        };
        let start = u32::try_from(self.arena.len()).unwrap_or(u32::MAX);
        self.arena.push_str(text);
        let spaceless = text.bytes().filter(|&b| b != b' ').count();
        self.entries.push(Entry {
            start,
            len: u16::try_from(text.len()).unwrap_or(u16::MAX),
            spaceless: u16::try_from(spaceless).unwrap_or(u16::MAX),
            kind,
            target,
        });
    }

    fn finish(mut self, songs: &[Song]) -> Index {
        // An artist's songs in album order: album, disc, track number, title.
        for group in &mut self.artists {
            group.songs.sort_by(|&a, &b| {
                let (a, b) = (&songs[a as usize], &songs[b as usize]);
                (&a.album, a.disc, a.track, &a.title).cmp(&(&b.album, b.disc, b.track, &b.title))
            });
            group.songs.dedup();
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
            title_artists,
            title_groups: self.title_groups,
            artists: self.artists,
            arena: self.arena,
            entries: self.entries,
        }
    }
}

#[cfg(test)]
#[path = "voice_tests.rs"]
mod tests;
