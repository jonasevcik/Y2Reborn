//! Voice Search, the sounds: what the recognizer heard and every name in the library, written in
//! one short code so the two can be compared.
//!
//! The recognizer (ZIPA) writes the sounds it heard in the phonetic alphabet (IPA), with no word
//! boundaries. A name in the library is read the way a speaker of its language says it
//! (`Reader::readings`), in IPA too, and both go through `fold`: one capital letter per sound,
//! with the sounds that languages and accents mix up sharing a letter. Measured with ZIPA on
//! spoken names (2026-12-17): `ř` comes out as `ʒ`, `ʃ` or `r`; a Czech short `i` or `y` often
//! as `e`; `w` and `v` swap; a voiced consonant at the end of a word is often voiceless.
//!
//! The spelling rules are written from Epitran's tables (MIT, `assets/voice/SOURCES.md`); English
//! words come from CMUdict (`Words`), with rules for the words it lacks. Numbers are said in the
//! words of each language (`numbers`).
//!
//! A name's spelling often does not tell its language ("1984", "Intro"); the other names of its
//! artist usually do (`language_of`), and the name is then read in that language too.
use std::collections::{HashMap, HashSet};

mod numbers;
mod rules;

/// The sounds of IPA text in the matcher's code: one capital letter per sound, two equal letters
/// in a row as one. Marks (length, stress, tone, the word-start mark) and the weak vowel `ə` are
/// dropped: ZIPA writes them unevenly.
pub fn fold(ipa: &str) -> String {
    let mut out = String::with_capacity(ipa.len());
    for c in ipa.chars() {
        if let Some(code) = code(c) {
            if !out.ends_with(code) {
                out.push(code);
            }
        }
    }
    out
}

/// The code of one IPA sound; None for what is not compared.
fn code(c: char) -> Option<char> {
    Some(match c {
        // A voiced consonant at the end of a word is voiceless in Czech, Polish, German, Russian:
        // the pairs share a code.
        'p' | 'b' | 'ɓ' | 'ʙ' => 'P',
        't' | 'd' | 'ʈ' | 'ɖ' | 'ɗ' | 'c' | 'ɟ' | 'ʄ' | 'θ' | 'ð' | 'ᶑ' => 'T',
        'k' | 'g' | 'ɡ' | 'q' | 'ɢ' | 'ɠ' | 'ʛ' => 'K',
        // "w" said as "v", and Polish "ł".
        'f' | 'v' | 'β' | 'ʋ' | 'ɸ' | 'w' | 'ʍ' | 'ⱱ' => 'F',
        's' | 'z' => 'S',
        'ʃ' | 'ʒ' | 'ɕ' | 'ʑ' | 'ʂ' | 'ʐ' | 'ɧ' => 'C',
        'x' | 'h' | 'ɦ' | 'ɣ' | 'χ' | 'ħ' | 'ç' | 'ʜ' | 'ʕ' | 'ʢ' => 'H',
        'm' | 'ɱ' => 'M',
        'n' | 'ɲ' | 'ŋ' | 'ɳ' | 'ɴ' => 'N',
        'l' | 'ʎ' | 'ɭ' | 'ʟ' | 'ɬ' | 'ɮ' | 'ɫ' | 'ɺ' => 'L',
        // The hook of an r-coloured vowel (ə˞) is an r.
        'r' | 'ɹ' | 'ɾ' | 'ɻ' | 'ɽ' | 'ʀ' | 'ʁ' | '˞' | 'ɚ' | 'ɝ' => 'R',
        // "j" is the second half of "aj" and "ej" as often as a consonant.
        'i' | 'y' | 'ɪ' | 'ʏ' | 'ɨ' | 'j' | 'ɥ' | 'ʝ' => 'I',
        'e' | 'ɛ' | 'ø' | 'œ' | 'ɘ' | 'ɜ' | 'ɞ' => 'E',
        'a' | 'ɑ' | 'ɐ' | 'ʌ' | 'æ' | 'ɶ' => 'A',
        'o' | 'ɔ' | 'ɒ' | 'ɤ' | 'ɵ' => 'O',
        'u' | 'ʊ' | 'ɯ' | 'ʉ' | 'ɰ' => 'U',
        _ => return None,
    })
}

/// The language a name is read in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lang {
    English,
    Czech,
    Slovak,
    Polish,
    German,
    Spanish,
    French,
    Italian,
    Russian,
    Ukrainian,
}

impl Lang {
    fn cyrillic(self) -> bool {
        matches!(self, Lang::Russian | Lang::Ukrainian)
    }
}

/// One way a name is said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub lang: Lang,
    /// In the code of `fold`.
    pub sounds: String,
}

/// Readings a name gets at most: the language its spelling gives away, English, as written
/// (Czech), and Cyrillic.
pub const MAX_READINGS: usize = 4;

/// English words and how they are said (CMUdict), opened while the library is indexed.
#[derive(Default)]
pub struct Words {
    ipa: HashMap<Box<str>, Box<str>>,
}

impl Words {
    /// Lines of `word<TAB>PHONES`: the word in lower case without apostrophes, the phones in
    /// CMUdict's ARPAbet without stress marks, a weak "AH" written "AX"
    /// (`tools/voice/make_words.py`).
    pub fn parse(text: &str) -> Self {
        let ipa = text
            .lines()
            .filter_map(|line| {
                let (word, phones) = line.split_once('\t')?;
                let ipa: String = phones.split_whitespace().map(arpabet).collect();
                Some((word.into(), ipa.into()))
            })
            .collect();
        Words { ipa }
    }

    /// The list built into the program (`assets/voice/english-words.gz`, about 120 000 words).
    /// Empty if it cannot be unpacked: names are then read by the English spelling rules alone.
    pub fn english() -> Self {
        use std::io::Read;
        static PACKED: &[u8] = include_bytes!("../../../assets/voice/english-words.gz");
        let mut text = String::new();
        match flate2::read::GzDecoder::new(PACKED).read_to_string(&mut text) {
            Ok(_) => Words::parse(&text),
            Err(_) => Words::default(),
        }
    }

    fn get(&self, word: &str) -> Option<&str> {
        self.ipa.get(word).map(|s| &**s)
    }

    pub fn len(&self) -> usize {
        self.ipa.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ipa.is_empty()
    }
}

/// One ARPAbet phone in IPA.
fn arpabet(phone: &str) -> &'static str {
    match phone {
        "AA" => "ɑ",
        "AE" => "æ",
        "AH" => "ʌ",
        "AX" => "ə",
        "AO" => "ɔ",
        "AW" => "aʊ",
        "AY" => "aɪ",
        "B" => "b",
        "CH" => "tʃ",
        "D" => "d",
        "DH" => "ð",
        "EH" => "ɛ",
        "ER" => "ɝ",
        "EY" => "eɪ",
        "F" => "f",
        "G" => "g",
        "HH" => "h",
        "IH" => "ɪ",
        "IY" => "i",
        "JH" => "dʒ",
        "K" => "k",
        "L" => "l",
        "M" => "m",
        "N" => "n",
        "NG" => "ŋ",
        "OW" => "oʊ",
        "OY" => "ɔɪ",
        "P" => "p",
        "R" => "ɹ",
        "S" => "s",
        "SH" => "ʃ",
        "T" => "t",
        "TH" => "θ",
        "UH" => "ʊ",
        "UW" => "u",
        "V" => "v",
        "W" => "w",
        "Y" => "j",
        "Z" => "z",
        "ZH" => "ʒ",
        _ => "",
    }
}

/// Reads names. Keeps what it read: a library repeats its artists, albums and words.
pub struct Reader<'w> {
    words: &'w Words,
    names: HashMap<(String, Option<Lang>), Vec<Reading>>,
    said: HashMap<(Lang, String), String>,
}

impl<'w> Reader<'w> {
    pub fn new(words: &'w Words) -> Self {
        Reader {
            words,
            names: HashMap::new(),
            said: HashMap::new(),
        }
    }

    /// The ways `name` is said, most likely first, at most `MAX_READINGS`, none the same. Empty
    /// for a name with nothing to read (only punctuation, or a script without rules).
    pub fn readings(&mut self, name: &str) -> Vec<Reading> {
        self.readings_as(name, None)
    }

    /// `readings`, with `artist` the language of the artist's names (`language_of`) when they
    /// give one away: the name is read in it too.
    pub fn readings_as(&mut self, name: &str, artist: Option<Lang>) -> Vec<Reading> {
        let key = (name.to_owned(), artist);
        if let Some(known) = self.names.get(&key) {
            return known.clone();
        }
        let text = clean(name);
        let tokens = tokens(&text);
        let mut out: Vec<Reading> = Vec::new();
        for lang in langs_with(&text, artist) {
            let ipa: String = tokens.iter().map(|t| self.say(lang, t)).collect();
            let sounds = fold(&ipa);
            if !sounds.is_empty() && out.iter().all(|r| r.sounds != sounds) {
                out.push(Reading { lang, sounds });
            }
            if out.len() == MAX_READINGS {
                break;
            }
        }
        self.names.insert(key, out.clone());
        out
    }

    /// One word (or number, or "&") in IPA, as a speaker of `lang` says it.
    fn say(&mut self, lang: Lang, token: &str) -> String {
        let key = (lang, token.to_owned());
        if let Some(known) = self.said.get(&key) {
            return known.clone();
        }
        let ipa = if token == "&" {
            and_word(lang).to_owned()
        } else if token.chars().all(|c| c.is_ascii_digit()) {
            let spoken = numbers::spoken(lang, token);
            spoken
                .split(' ')
                .map(|w| match numbers::said(lang, w) {
                    Some(ipa) => ipa.to_owned(),
                    None => self.word(lang, w),
                })
                .collect()
        } else {
            self.word(lang, token)
        };
        self.said.insert(key, ipa.clone());
        ipa
    }

    fn word(&self, lang: Lang, word: &str) -> String {
        let cyrillic = word.chars().any(is_cyrillic);
        if cyrillic != lang.cyrillic() {
            return String::new();
        }
        if lang == Lang::English {
            if let Some(ipa) = self.words.get(word) {
                return ipa.to_owned();
            }
        }
        rules::read(lang, word)
    }
}

/// "&" in each language.
fn and_word(lang: Lang) -> &'static str {
    match lang {
        Lang::English => "ænd",
        Lang::Czech | Lang::Slovak => "a",
        Lang::German => "ʊnt",
        Lang::French | Lang::Italian => "e",
        Lang::Polish | Lang::Spanish | Lang::Russian | Lang::Ukrainian => "i",
    }
}

fn is_cyrillic(c: char) -> bool {
    ('\u{400}'..='\u{4ff}').contains(&c)
}

/// A letter of the Latin script (not the apostrophe `ʼ` that Ukrainian writes inside a word).
fn is_latin(c: char) -> bool {
    c.is_alphabetic() && !is_cyrillic(c) && c != 'ʼ'
}

/// Letters only Ukrainian of the two Cyrillic languages has.
fn has_ukrainian(text: &str) -> bool {
    text.chars().any(|c| matches!(c, 'і' | 'ї' | 'є' | 'ґ'))
}

/// The languages a name is read in, most likely first. Every name in Latin letters is read in
/// English and as written (the Czech rules, which also suit names tagged without accents); one
/// more language when the spelling gives it away.
pub fn langs(text: &str) -> Vec<Lang> {
    langs_with(text, None)
}

/// `langs`, with `artist` the language of the artist's names, if they give one away. A name in
/// Latin letters is read in it after the languages of its own spelling; a name in Cyrillic is
/// Ukrainian when its artist is; a name of digits alone ("1984") is said in the artist's
/// language, before English and Czech.
pub fn langs_with(text: &str, artist: Option<Lang>) -> Vec<Lang> {
    let cyrillic = text.chars().any(is_cyrillic);
    let latin = text.chars().any(is_latin);
    let digits = text.chars().any(|c| c.is_ascii_digit());
    let mut out = Vec::new();
    if cyrillic {
        let ukrainian = has_ukrainian(text) || artist == Some(Lang::Ukrainian);
        out.push(if ukrainian {
            Lang::Ukrainian
        } else {
            Lang::Russian
        });
    }
    if latin {
        let mut hints = latin_hints(text);
        if let Some(lang) = artist.filter(|l| !l.cyrillic()) {
            if hints.len() < 2 && !hints.contains(&lang) {
                hints.push(lang);
            }
        }
        out.extend(hints);
        out.push(Lang::English);
        out.push(Lang::Czech);
    } else if digits && !cyrillic {
        out.extend(artist);
        out.push(Lang::English);
        out.push(Lang::Czech);
    }
    let mut seen = Vec::new();
    out.retain(|l| {
        let new = !seen.contains(l);
        seen.push(*l);
        new
    });
    out
}

/// Words names in one of the hinted languages often have, and the other languages seldom (not
/// French "je" and "ne", which Czech has too). The months too, which names with numbers often
/// have ("4 marzo 1943"); those English writes the same ("april", "november") are left out.
const HINT_WORDS: &[(Lang, &[&str])] = &[
    (
        Lang::French,
        &[
            "le",
            "les",
            "des",
            "du",
            "pas",
            "une",
            "qui",
            "avec",
            "pour",
            "sur",
            "dans",
            "mon",
            "moi",
            "toi",
            "vous",
            "nous",
            "est",
            "et",
            "au",
            "aux",
            "vie",
            "amour",
            "alors",
            "rien",
            "coeur",
            "il",
            "janvier",
            "février",
            "juin",
            "juillet",
            "août",
            "septembre",
            "octobre",
            "novembre",
            "décembre",
        ],
    ),
    (
        Lang::Spanish,
        &[
            "el",
            "los",
            "las",
            "del",
            "y",
            "por",
            "sin",
            "corazón",
            "amor",
            "luna",
            "noche",
            "enero",
            "febrero",
            "marzo",
            "abril",
            "mayo",
            "junio",
            "julio",
            "agosto",
            "septiembre",
            "octubre",
            "noviembre",
            "diciembre",
        ],
    ),
    (
        Lang::Italian,
        &[
            "il",
            "gli",
            "della",
            "di",
            "che",
            "per",
            "amore",
            "cuore",
            "sole",
            "notte",
            "bella",
            "gennaio",
            "febbraio",
            "marzo",
            "aprile",
            "maggio",
            "giugno",
            "luglio",
            "agosto",
            "settembre",
            "ottobre",
            "novembre",
            "dicembre",
        ],
    ),
    (
        Lang::German,
        &[
            "der", "das", "und", "ich", "nicht", "nacht", "liebe", "mit", "auf", "ein", "eine",
            "ist", "von", "wir", "wie", "noch", "januar", "februar", "juni", "juli", "oktober",
            "dezember",
        ],
    ),
];

/// The language an artist's names give away together: the artist's own, its songs' titles and
/// its albums' names (or an album's name and its songs' titles). It is the language the most of
/// them hint at, if at least one name in five does; None when two languages are hinted equally
/// often. A name in Latin letters hints by its letters or words (`latin_hints`); every name in
/// Cyrillic hints Russian, or Ukrainian when one in five of them has its letters. English and
/// Czech are never the answer: every name is read in them anyway.
pub fn language_of<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<Lang> {
    let texts: HashSet<String> = names
        .into_iter()
        .map(clean)
        .filter(|t| !t.is_empty())
        .collect();
    let mut counts: HashMap<Lang, usize> = HashMap::new();
    let cyrillic = texts.iter().filter(|t| t.chars().any(is_cyrillic)).count();
    let ukrainian = texts.iter().filter(|t| has_ukrainian(t)).count();
    if cyrillic > 0 {
        let lang = if ukrainian > 0 && ukrainian * 5 >= cyrillic {
            Lang::Ukrainian
        } else {
            Lang::Russian
        };
        counts.insert(lang, cyrillic);
    }
    for text in &texts {
        if text.chars().any(is_latin) {
            for lang in latin_hints(text) {
                *counts.entry(lang).or_default() += 1;
            }
        }
    }
    let best = counts.values().copied().max()?;
    let mut leaders = counts.iter().filter(|&(_, &n)| n == best);
    let (&lang, _) = leaders.next()?;
    let alone = leaders.next().is_none();
    (alone && best * 5 >= texts.len()).then_some(lang)
}

/// French and Italian cut a vowel before another: "l'aventurier", "l'italiano".
const ELISIONS: &[(Lang, &[&str])] = &[
    (
        Lang::French,
        &["l", "d", "j", "qu", "n", "c", "m", "s", "t"],
    ),
    (Lang::Italian, &["l", "un", "dell", "nell", "sull"]),
];

/// Letters Czech and Slovak write and the other hinted languages do not.
const CZECH_LETTERS: &str = "ěřůčšžýňťď";

/// The languages a name in Latin letters (lower case) gives away, at most two: by its letters
/// first, then by its words. A name with Czech letters gives away no other language by its words
/// ("V nebi je trůn" is not French).
fn latin_hints(text: &str) -> Vec<Lang> {
    let mut out: Vec<Lang> = latin_hint(text).into_iter().collect();
    if text.chars().any(|c| CZECH_LETTERS.contains(c)) {
        return out;
    }
    let mut add = |lang: Lang| {
        if out.len() < 2 && !out.contains(&lang) {
            out.push(lang);
        }
    };
    let apostrophe = |c: char| c == '\'' || c == '\u{2019}';
    for word in text.split(|c: char| !c.is_alphanumeric() && !apostrophe(c)) {
        if let Some((cut, rest)) = word.split_once(apostrophe) {
            if !rest.is_empty() {
                for (lang, starts) in ELISIONS {
                    if starts.contains(&cut) {
                        add(*lang);
                    }
                }
            }
        }
        for (lang, words) in HINT_WORDS {
            if words.contains(&word) {
                add(*lang);
            }
        }
    }
    out
}

/// The language a name in Latin letters (lower case) gives away by its letters, if any. Czech
/// needs no hint: it is read anyway, and its letters rule the others out ("schůzka" is not
/// German). Letters and pairs that English or Czech use too ("ll", "ou" with "é") are not a hint
/// on their own.
fn latin_hint(text: &str) -> Option<Lang> {
    let has = |set: &str| text.chars().any(|c| set.contains(c));
    let part = |parts: &[&str]| parts.iter().any(|p| text.contains(p));
    if has("ľĺŕô") || has("ä") && has("čšžýáíéťďň") {
        return Some(Lang::Slovak);
    }
    if has(CZECH_LETTERS) {
        return None;
    }
    if has("ßöüä") || part(&["sch", "tz", "pf"]) {
        return Some(Lang::German);
    }
    // Polish writes no "á", "é", "í" or "ú": "brzké ráno" is Czech.
    let polish = has("ąęłńśźżć") || part(&["sz", "cz", "rz", "wsk", "ów"]);
    if polish && !has("áéíú") {
        return Some(Lang::Polish);
    }
    if has("ñ¿¡") || text.contains("ción") || text.contains("ll") && has("áéíóú") {
        return Some(Lang::Spanish);
    }
    if has("çèêëîïâœûù") || part(&["eau", "aux", "eux", "ée"]) {
        return Some(Lang::French);
    }
    if italian_pairs(text) {
        return Some(Lang::Italian);
    }
    None
}

/// Letter pairs Italian writes where English seldom does: "gli" at the end of a word or before
/// "a" or "o" ("figli", "famiglia", not "ugliest"); "zz", "cci" and "ggi" before a vowel
/// ("pizza", "faccia", "maggio", not "jazz", "accident", "Maggie"), "ggi" at the end ("oggi");
/// "cch" and "zione".
fn italian_pairs(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|w| {
        let before = |pair: &str, next: &str| {
            w.match_indices(pair).any(|(i, _)| {
                w[i + pair.len()..]
                    .chars()
                    .next()
                    .is_some_and(|c| next.contains(c))
            })
        };
        w.ends_with("gli")
            || w.ends_with("ggi")
            || before("gli", "ao")
            || before("zz", "aeiou")
            || before("cci", "aeou")
            || before("ggi", "aou")
            || w.contains("cch")
            || w.contains("zione")
    })
}

/// A name as it is read: lower case, the parts in brackets and from "feat." on cut ("Song (Live)",
/// "Song feat. Guest"), "5.05" one number. A name that is all brackets keeps them.
pub(crate) fn clean(name: &str) -> String {
    let lower = name.to_lowercase();
    let cut = crate::voice::drop_brackets(&lower);
    let text = if tokens(&cut).is_empty() { lower } else { cut };
    let text = crate::voice::drop_digit_separators(&text);
    let words: Vec<&str> = text.split_whitespace().collect();
    let guest = words
        .iter()
        .skip(1)
        .position(|w| matches!(w.trim_matches('.'), "feat" | "featuring" | "ft"));
    match guest {
        Some(at) => words[..=at].join(" "),
        None => words.join(" "),
    }
}

/// The words of a name: letters and digits, every number on its own, "&" a word; apostrophes are
/// dropped ("don't" is "dont"), but kept as `ʼ` in a Cyrillic word, where the letter after one is
/// said with a "j" before it (Ukrainian "пʼять", "pjatʲ").
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut digits = String::new();
    for c in text.chars() {
        if matches!(c, '\'' | '\u{2019}' | 'ʼ') {
            if word.chars().last().is_some_and(is_cyrillic) {
                word.push('ʼ');
            }
            continue;
        }
        if c.is_ascii_digit() {
            take(&mut word, &mut out);
            digits.push(c);
            continue;
        }
        take(&mut digits, &mut out);
        if c.is_alphanumeric() {
            word.push(c);
        } else {
            take(&mut word, &mut out);
            if c == '&' || c == '+' {
                out.push("&".to_owned());
            }
        }
    }
    take(&mut word, &mut out);
    take(&mut digits, &mut out);
    out
}

fn take(part: &mut String, out: &mut Vec<String>) {
    if !part.is_empty() {
        out.push(std::mem::take(part));
    }
}

#[cfg(test)]
#[path = "voice_sounds_tests.rs"]
mod tests;
