//! Spelling rules: how a word is said in a language, in IPA.
//!
//! Written from Epitran's tables (MIT; `assets/voice/SOURCES.md`) for Czech, Polish, Spanish,
//! Italian, Russian and Ukrainian, and by hand for Slovak, German, French and English words that
//! CMUdict lacks. Simplified where Voice Search does not need the detail: `fold` drops vowel
//! length, stress and the weak vowel, and merges voiced and voiceless pairs and the soft
//! consonants with the hard ones (Czech "di" and "dy" both end up as `TI`).
use super::Lang;
use std::collections::HashMap;
use std::sync::OnceLock;

/// When a rule applies, besides its letters being there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    Any,
    /// At the start of the word.
    Start,
    /// At the end of the word.
    End,
    /// Before e, i or y (Italian "ce", Spanish "gi").
    Front,
    /// Before a vowel.
    Vowel,
    /// Not before a vowel (French nasals: "an" in "chanson", not in "ananas").
    NotVowel,
    /// Between two vowels (French "s" in "rose").
    Between,
    /// At the start or after a vowel, a hard or soft sign or an apostrophe (Cyrillic "я" as
    /// "ja").
    Iotated,
    /// Before one consonant and a final e (English "time", "rose").
    MagicE,
}

use When::*;

type Rule = (&'static str, &'static str, When);

const VOWELS: &str = concat!("aeiouyáéíóúýàèìòùâêîôûäëïöüěůąęœæøå", "аеёиоуыэюяєії");
const FRONT: &str = "eiyéèêëíìîïěýæœ";

const CZECH: &[Rule] = &[
    ("ch", "x", Any),
    ("dž", "dʒ", Any),
    ("mě", "mɲɛ", Any),
    ("ě", "jɛ", Any),
    ("á", "a", Any),
    ("é", "ɛ", Any),
    ("í", "i", Any),
    ("ó", "o", Any),
    ("ú", "u", Any),
    ("ů", "u", Any),
    ("ý", "i", Any),
    ("y", "ɪ", Any),
    ("i", "ɪ", Any),
    ("e", "ɛ", Any),
    ("c", "ts", Any),
    ("č", "tʃ", Any),
    ("ď", "ɟ", Any),
    ("h", "ɦ", Any),
    ("ň", "ɲ", Any),
    ("q", "k", Any),
    // ZIPA writes Czech "ř" as ʒ, ʃ or r: both halves, so either costs one sound.
    ("ř", "rʒ", Any),
    ("š", "ʃ", Any),
    ("ť", "c", Any),
    ("w", "v", Any),
    ("x", "ks", Any),
    ("ž", "ʒ", Any),
];

const SLOVAK: &[Rule] = &[
    ("ch", "x", Any),
    ("dž", "dʒ", Any),
    ("dz", "dz", Any),
    ("ä", "ɛ", Any),
    ("ô", "uo", Any),
    ("á", "a", Any),
    ("é", "ɛ", Any),
    ("í", "i", Any),
    ("ó", "o", Any),
    ("ú", "u", Any),
    ("ý", "i", Any),
    ("y", "i", Any),
    ("e", "ɛ", Any),
    ("c", "ts", Any),
    ("č", "tʃ", Any),
    ("ď", "ɟ", Any),
    ("h", "ɦ", Any),
    ("ĺ", "l", Any),
    ("ľ", "ʎ", Any),
    ("ň", "ɲ", Any),
    ("ŕ", "r", Any),
    ("q", "k", Any),
    ("š", "ʃ", Any),
    ("ť", "c", Any),
    ("w", "v", Any),
    ("x", "ks", Any),
    ("ž", "ʒ", Any),
];

const POLISH: &[Rule] = &[
    ("ch", "x", Any),
    ("cz", "tʂ", Any),
    ("dź", "dʑ", Any),
    ("dż", "dʐ", Any),
    ("dzi", "dʑ", Vowel),
    ("dz", "dz", Any),
    ("rz", "ʐ", Any),
    ("sz", "ʂ", Any),
    ("ci", "tɕ", Vowel),
    ("si", "ɕ", Vowel),
    ("zi", "ʑ", Vowel),
    ("ni", "ɲ", Vowel),
    ("ą", "ɔ̃", Any),
    ("ć", "tɕ", Any),
    ("ę", "ɛ̃", Any),
    ("ł", "w", Any),
    ("ń", "ɲ", Any),
    ("ó", "u", Any),
    ("ś", "ɕ", Any),
    ("ź", "ʑ", Any),
    ("ż", "ʐ", Any),
    ("c", "ts", Any),
    ("e", "ɛ", Any),
    ("h", "x", Any),
    ("o", "ɔ", Any),
    ("w", "v", Any),
    ("y", "ɨ", Any),
    ("x", "ks", Any),
    ("q", "k", Any),
];

const GERMAN: &[Rule] = &[
    ("tsch", "tʃ", Any),
    ("sch", "ʃ", Any),
    ("chs", "ks", Any),
    ("ch", "x", Any),
    ("ck", "k", Any),
    ("dt", "t", Any),
    ("ph", "f", Any),
    ("qu", "kv", Any),
    ("sp", "ʃp", Start),
    ("st", "ʃt", Start),
    ("tz", "ts", Any),
    ("th", "t", Any),
    ("ß", "s", Any),
    ("v", "f", Any),
    ("w", "v", Any),
    ("z", "ts", Any),
    ("ei", "aɪ", Any),
    ("ey", "aɪ", Any),
    ("ai", "aɪ", Any),
    ("ay", "aɪ", Any),
    ("eu", "ɔʏ", Any),
    ("äu", "ɔʏ", Any),
    ("au", "aʊ", Any),
    ("ie", "i", Any),
    ("er", "ɐ", End),
    ("ig", "ɪç", End),
    ("ah", "a", Any),
    ("eh", "e", Any),
    ("ih", "i", Any),
    ("oh", "o", Any),
    ("uh", "u", Any),
    ("äh", "ɛ", Any),
    ("öh", "ø", Any),
    ("üh", "y", Any),
    ("ä", "ɛ", Any),
    ("ö", "ø", Any),
    ("ü", "y", Any),
    ("y", "y", Any),
    ("e", "ə", End),
    ("e", "ɛ", Any),
    ("i", "ɪ", Any),
    ("r", "ʁ", Any),
    ("c", "k", Any),
    ("x", "ks", Any),
];

const SPANISH: &[Rule] = &[
    ("ch", "tʃ", Any),
    ("ll", "ʝ", Any),
    ("rr", "r", Any),
    ("qu", "k", Any),
    ("gue", "ge", Any),
    ("gui", "gi", Any),
    ("gü", "gw", Any),
    ("c", "s", Front),
    ("c", "k", Any),
    ("g", "x", Front),
    ("h", "", Any),
    ("j", "x", Any),
    ("ñ", "ɲ", Any),
    ("v", "b", Any),
    ("z", "s", Any),
    ("x", "ks", Any),
    ("y", "ʝ", Vowel),
    ("y", "i", Any),
    ("r", "ɾ", Any),
    ("á", "a", Any),
    ("é", "e", Any),
    ("í", "i", Any),
    ("ó", "o", Any),
    ("ú", "u", Any),
    ("ü", "u", Any),
];

const FRENCH: &[Rule] = &[
    ("eaux", "o", End),
    ("eau", "o", Any),
    ("aux", "o", End),
    ("oux", "u", End),
    ("eux", "ø", End),
    ("ain", "ɛ̃", NotVowel),
    ("aim", "ɛ̃", NotVowel),
    ("ein", "ɛ̃", NotVowel),
    ("oin", "wɛ̃", NotVowel),
    ("ille", "ij", Any),
    ("ill", "ij", Any),
    ("ou", "u", Any),
    ("où", "u", Any),
    ("oû", "u", Any),
    ("oi", "wa", Any),
    ("oy", "waj", Any),
    ("au", "o", Any),
    ("ai", "ɛ", Any),
    ("ei", "ɛ", Any),
    ("eu", "ø", Any),
    ("œu", "ø", Any),
    ("an", "ɑ̃", NotVowel),
    ("am", "ɑ̃", NotVowel),
    ("en", "ɑ̃", NotVowel),
    ("em", "ɑ̃", NotVowel),
    ("in", "ɛ̃", NotVowel),
    ("im", "ɛ̃", NotVowel),
    ("on", "ɔ̃", NotVowel),
    ("om", "ɔ̃", NotVowel),
    ("un", "œ̃", NotVowel),
    ("gn", "ɲ", Any),
    ("ch", "ʃ", Any),
    ("ph", "f", Any),
    ("th", "t", Any),
    ("qu", "k", Any),
    ("gu", "g", Front),
    ("ç", "s", Any),
    ("c", "s", Front),
    ("c", "k", Any),
    ("g", "ʒ", Front),
    ("j", "ʒ", Any),
    ("h", "", Any),
    ("ll", "l", Any),
    ("er", "e", End),
    ("ez", "e", End),
    ("et", "ɛ", End),
    ("es", "", End),
    ("e", "", End),
    ("s", "", End),
    ("t", "", End),
    ("d", "", End),
    ("x", "", End),
    ("z", "", End),
    ("p", "", End),
    ("s", "z", Between),
    ("é", "e", Any),
    ("è", "ɛ", Any),
    ("ê", "ɛ", Any),
    ("ë", "ɛ", Any),
    ("à", "a", Any),
    ("â", "a", Any),
    ("î", "i", Any),
    ("ï", "i", Any),
    ("ô", "o", Any),
    ("û", "y", Any),
    ("ù", "y", Any),
    ("u", "y", Any),
    ("e", "ə", Any),
    ("y", "i", Any),
    ("r", "ʁ", Any),
    ("x", "ks", Any),
    ("o", "ɔ", Any),
];

const ITALIAN: &[Rule] = &[
    ("gli", "ʎ", Any),
    ("gn", "ɲ", Any),
    ("sch", "sk", Any),
    ("sci", "ʃ", Vowel),
    ("sc", "ʃ", Front),
    ("ch", "k", Any),
    ("gh", "g", Any),
    ("ci", "tʃ", Vowel),
    ("gi", "dʒ", Vowel),
    ("c", "tʃ", Front),
    ("c", "k", Any),
    ("g", "dʒ", Front),
    ("qu", "kw", Any),
    ("z", "ts", Any),
    ("h", "", Any),
    ("à", "a", Any),
    ("è", "ɛ", Any),
    ("é", "e", Any),
    ("ì", "i", Any),
    ("ò", "ɔ", Any),
    ("ó", "o", Any),
    ("ù", "u", Any),
    ("y", "i", Any),
    ("x", "ks", Any),
    ("w", "v", Any),
];

const RUSSIAN: &[Rule] = &[
    ("е", "je", Iotated),
    ("ё", "jo", Iotated),
    ("ю", "ju", Iotated),
    ("я", "ja", Iotated),
    ("е", "e", Any),
    ("ё", "o", Any),
    ("ю", "u", Any),
    ("я", "a", Any),
    ("а", "a", Any),
    ("б", "b", Any),
    ("в", "v", Any),
    ("г", "g", Any),
    ("д", "d", Any),
    ("ж", "ʐ", Any),
    ("з", "z", Any),
    ("и", "i", Any),
    ("й", "j", Any),
    ("к", "k", Any),
    ("л", "l", Any),
    ("м", "m", Any),
    ("н", "n", Any),
    ("о", "o", Any),
    ("п", "p", Any),
    ("р", "r", Any),
    ("с", "s", Any),
    ("т", "t", Any),
    ("у", "u", Any),
    ("ф", "f", Any),
    ("х", "x", Any),
    ("ц", "ts", Any),
    ("ч", "tɕ", Any),
    ("ш", "ʂ", Any),
    ("щ", "ɕ", Any),
    ("ъ", "", Any),
    ("ы", "ɨ", Any),
    ("ь", "", Any),
    ("э", "e", Any),
];

const UKRAINIAN: &[Rule] = &[
    ("є", "jɛ", Any),
    ("ї", "ji", Any),
    ("ю", "ju", Iotated),
    ("я", "ja", Iotated),
    ("ю", "u", Any),
    ("я", "a", Any),
    ("щ", "ʃtʃ", Any),
    ("а", "ɑ", Any),
    ("б", "b", Any),
    ("в", "v", Any),
    ("г", "ɦ", Any),
    ("ґ", "g", Any),
    ("д", "d", Any),
    ("е", "ɛ", Any),
    ("ж", "ʒ", Any),
    ("з", "z", Any),
    ("и", "ɪ", Any),
    ("і", "i", Any),
    ("й", "j", Any),
    ("к", "k", Any),
    ("л", "l", Any),
    ("м", "m", Any),
    ("н", "n", Any),
    ("о", "ɔ", Any),
    ("п", "p", Any),
    ("р", "r", Any),
    ("с", "s", Any),
    ("т", "t", Any),
    ("у", "u", Any),
    ("ф", "f", Any),
    ("х", "x", Any),
    ("ц", "ts", Any),
    ("ч", "tʃ", Any),
    ("ш", "ʃ", Any),
    ("ь", "", Any),
    ("ъ", "", Any),
];

/// English words that CMUdict lacks (names, mostly): the common spellings.
const ENGLISH: &[Rule] = &[
    ("tch", "tʃ", Any),
    ("sch", "sk", Any),
    ("igh", "aɪ", Any),
    ("ough", "oʊ", Any),
    ("augh", "ɔ", Any),
    ("eigh", "eɪ", Any),
    ("tion", "ʃən", Any),
    ("sion", "ʒən", Any),
    ("th", "θ", Any),
    ("sh", "ʃ", Any),
    ("ch", "tʃ", Any),
    ("ph", "f", Any),
    ("wh", "w", Any),
    ("ck", "k", Any),
    ("ng", "ŋ", Any),
    ("qu", "kw", Any),
    ("kn", "n", Start),
    ("wr", "ɹ", Start),
    ("gh", "", Any),
    ("mb", "m", End),
    ("ee", "i", Any),
    ("ea", "i", Any),
    ("oo", "u", Any),
    ("ai", "eɪ", Any),
    ("ay", "eɪ", Any),
    ("oa", "oʊ", Any),
    ("ow", "oʊ", End),
    ("ow", "aʊ", Any),
    ("ou", "aʊ", Any),
    ("oi", "ɔɪ", Any),
    ("oy", "ɔɪ", Any),
    ("au", "ɔ", Any),
    ("aw", "ɔ", Any),
    ("ew", "ju", Any),
    ("ey", "i", End),
    ("oh", "oʊ", End),
    ("ie", "aɪ", End),
    ("le", "əl", End),
    ("e", "", End),
    ("a", "eɪ", MagicE),
    ("i", "aɪ", MagicE),
    ("o", "oʊ", MagicE),
    ("u", "ju", MagicE),
    ("e", "i", MagicE),
    ("c", "s", Front),
    ("c", "k", Any),
    ("g", "dʒ", Front),
    ("x", "ks", Any),
    ("y", "j", Start),
    ("y", "i", End),
    ("y", "ɪ", Any),
    ("j", "dʒ", Any),
    ("r", "ɹ", Any),
    ("q", "k", Any),
    ("a", "æ", Any),
    ("e", "ɛ", Any),
    ("i", "ɪ", Any),
    ("o", "ɒ", Any),
    ("u", "ʌ", Any),
];

fn rules(lang: Lang) -> &'static [Rule] {
    match lang {
        Lang::English => ENGLISH,
        Lang::Czech => CZECH,
        Lang::Slovak => SLOVAK,
        Lang::Polish => POLISH,
        Lang::German => GERMAN,
        Lang::Spanish => SPANISH,
        Lang::French => FRENCH,
        Lang::Italian => ITALIAN,
        Lang::Russian => RUSSIAN,
        Lang::Ukrainian => UKRAINIAN,
    }
}

/// One rule, ready to match.
struct Ready {
    letters: Vec<char>,
    ipa: &'static str,
    when: When,
}

/// A language's rules by their first letter, the longest first.
type Table = HashMap<char, Vec<Ready>>;

fn table(lang: Lang) -> &'static Table {
    static TABLES: OnceLock<HashMap<Lang, Table>> = OnceLock::new();
    let tables = TABLES.get_or_init(|| {
        let all = [
            Lang::English,
            Lang::Czech,
            Lang::Slovak,
            Lang::Polish,
            Lang::German,
            Lang::Spanish,
            Lang::French,
            Lang::Italian,
            Lang::Russian,
            Lang::Ukrainian,
        ];
        all.into_iter().map(|l| (l, build(rules(l)))).collect()
    });
    static EMPTY: OnceLock<Table> = OnceLock::new();
    tables
        .get(&lang)
        .unwrap_or_else(|| EMPTY.get_or_init(Table::new))
}

fn build(rules: &[Rule]) -> Table {
    let mut table = Table::new();
    for &(letters, ipa, when) in rules {
        let letters: Vec<char> = letters.chars().collect();
        if let Some(&first) = letters.first() {
            table
                .entry(first)
                .or_default()
                .push(Ready { letters, ipa, when });
        }
    }
    // Longest first; equal lengths keep the table's order (a rule with a condition before the
    // plain one).
    for list in table.values_mut() {
        list.sort_by_key(|r| std::cmp::Reverse(r.letters.len()));
    }
    table
}

/// `word` (lower case) as a speaker of `lang` says it, in IPA.
pub(super) fn read(lang: Lang, word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let table = table(lang);
    let mut out = String::with_capacity(word.len() * 2);
    let mut at = 0;
    while at < chars.len() {
        let rule = table
            .get(&chars[at])
            .and_then(|list| list.iter().find(|r| applies(&chars, at, r)));
        match rule {
            Some(rule) => {
                out.push_str(rule.ipa);
                at += rule.letters.len();
            }
            None => {
                plain(chars[at], &mut out);
                at += 1;
            }
        }
    }
    out
}

fn applies(chars: &[char], at: usize, rule: &Ready) -> bool {
    let end = at + rule.letters.len();
    if end > chars.len() || chars[at..end] != rule.letters[..] {
        return false;
    }
    let is = |set: &str, i: Option<&char>| i.is_some_and(|c| set.contains(*c));
    let next = chars.get(end);
    let before = at.checked_sub(1).and_then(|i| chars.get(i));
    match rule.when {
        Any => true,
        Start => at == 0,
        End => end == chars.len(),
        Front => is(FRONT, next),
        Vowel => is(VOWELS, next),
        NotVowel => !is(VOWELS, next),
        Between => is(VOWELS, before) && is(VOWELS, next),
        Iotated => before.is_none_or(|c| VOWELS.contains(*c) || matches!(c, 'ь' | 'ъ' | 'ʼ')),
        MagicE => {
            let consonant = chars
                .get(end)
                .is_some_and(|c| c.is_alphabetic() && !VOWELS.contains(*c));
            consonant && chars.get(end + 1) == Some(&'e') && end + 2 == chars.len()
        }
    }
}

/// A letter no rule takes: a Latin letter is said as itself (without its accent), anything else
/// not at all.
fn plain(c: char, out: &mut String) {
    let mut base = String::new();
    crate::voice::fold_accent(c, &mut base);
    for b in base.chars() {
        match b {
            'c' | 'q' => out.push('k'),
            'x' => out.push_str("ks"),
            'y' => out.push('i'),
            'a'..='z' => out.push(b),
            _ => {}
        }
    }
}
