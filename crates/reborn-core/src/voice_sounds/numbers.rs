//! Numbers in names, as they are said in each language Voice Search reads: "505" is "five oh five"
//! in English and "pět set pět" in Czech; "1984" is "nineteen eighty four" and "neunzehn hundert
//! vier und achtzig". The words are written as the language spells them, one word per part ("vier
//! und achtzig", not "vierundachtzig", so that the spelling rules see where a word ends), and read
//! by its spelling rules; `said` has the few that the rules read wrong (French "six", "vingt").
//!
//! Every language but English says a number below 10 000 in full and a longer one, or one with a
//! leading zero, digit by digit. English says three digits one by one ("five oh five") and a year
//! in two halves.
use super::Lang;
use std::iter::once;

/// `digits` in words of `lang`, separated by spaces.
pub(super) fn spoken(lang: Lang, digits: &str) -> String {
    if lang == Lang::English {
        return english(digits);
    }
    let leading_zero = digits.len() > 1 && digits.starts_with('0');
    match digits.parse::<u32>() {
        Ok(n) if !leading_zero && n < 10_000 => cardinal(lang, n).join(" "),
        _ => {
            let words: Vec<String> = digits
                .chars()
                .filter_map(|c| c.to_digit(10))
                .map(|d| cardinal(lang, d).join(" "))
                .collect();
            words.join(" ")
        }
    }
}

/// How a number word that the spelling rules of `lang` read wrong is said, in IPA.
pub(super) fn said(lang: Lang, word: &str) -> Option<&'static str> {
    if lang != Lang::French {
        return None;
    }
    // A final consonant that is said, and the letters of "vingt" and "mille" that are not.
    Some(match word {
        "six" => "sis",
        "sept" => "sɛt",
        "huit" => "ɥit",
        "dix" => "dis",
        "vingt" | "vingts" => "vɛ̃",
        "soixante" => "swasɑ̃t",
        "mille" => "mil",
        _ => return None,
    })
}

/// `n` (below 10 000) in full, in words of `lang`.
fn cardinal(lang: Lang, n: u32) -> Vec<&'static str> {
    match lang {
        Lang::English => english_cardinal(n),
        Lang::Czech => czech(n),
        Lang::Slovak => slovak(n),
        Lang::Polish => polish(n),
        Lang::German => german(n),
        Lang::Spanish => spanish(n),
        Lang::French => french(n),
        Lang::Italian => italian(n),
        Lang::Russian => russian(n),
        Lang::Ukrainian => ukrainian(n),
    }
}

/// A number below 10 000 put together from its parts: the thousands, the hundreds, then the rest
/// below 100. Zero is `zero`.
fn compose(
    n: u32,
    zero: &'static str,
    thousands: impl Fn(u32) -> Vec<&'static str>,
    hundreds: impl Fn(u32) -> Vec<&'static str>,
    below_100: impl Fn(u32) -> Vec<&'static str>,
) -> Vec<&'static str> {
    if n == 0 {
        return vec![zero];
    }
    let mut words = Vec::new();
    if n >= 1000 {
        words.extend(thousands(n / 1000));
    }
    if n % 1000 >= 100 {
        words.extend(hundreds(n % 1000 / 100));
    }
    if !n.is_multiple_of(100) {
        words.extend(below_100(n % 100));
    }
    words
}

/// Below 100 in the languages that say the tens first, then the ones: `ones` up to 19, `tens`
/// from 20.
fn tens_then_ones(
    r: u32,
    ones: &[&'static str; 20],
    tens: &[&'static str; 10],
) -> Vec<&'static str> {
    if r < 20 {
        return vec![ones[r as usize]];
    }
    let mut words = vec![tens[(r / 10) as usize]];
    if !r.is_multiple_of(10) {
        words.push(ones[(r % 10) as usize]);
    }
    words
}

/// A word said alone, as "tausend" for a thousand.
fn one_word(word: &'static str) -> Vec<&'static str> {
    vec![word]
}

// ---- English

const EN_ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const EN_TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

/// One by one, as a person says a code or a long number: zero as "oh".
fn english_digits(digits: &str) -> String {
    let words: Vec<&str> = digits
        .chars()
        .filter_map(|c| c.to_digit(10))
        .map(|d| if d == 0 { "oh" } else { EN_ONES[d as usize] })
        .collect();
    words.join(" ")
}

fn english(digits: &str) -> String {
    let Ok(n) = digits.parse::<u32>() else {
        return english_digits(digits);
    };
    let leading_zero = digits.len() > 1 && digits.starts_with('0');
    match digits.len() {
        _ if leading_zero => english_digits(digits),
        1 | 2 => english_cardinal(n).join(" "),
        3 if n % 100 != 0 => english_digits(digits),
        3 => english_cardinal(n).join(" "),
        4 if (1100..2000).contains(&n) || (2010..2100).contains(&n) => {
            // A year: "nineteen eighty four", "nineteen oh five", "nineteen hundred".
            let mut words = english_cardinal(n / 100);
            match n % 100 {
                0 => words.push("hundred"),
                low @ 1..=9 => words.extend(["oh", EN_ONES[low as usize]]),
                low => words.extend(english_cardinal(low)),
            }
            words.join(" ")
        }
        4 => english_cardinal(n).join(" "),
        _ => english_digits(digits),
    }
}

fn english_cardinal(n: u32) -> Vec<&'static str> {
    compose(
        n,
        EN_ONES[0],
        |t| vec![EN_ONES[t as usize], "thousand"],
        |h| vec![EN_ONES[h as usize], "hundred"],
        |r| tens_then_ones(r, &EN_ONES, &EN_TENS),
    )
}

// ---- Czech

const CS_ONES: [&str; 20] = [
    "nula",
    "jedna",
    "dva",
    "tři",
    "čtyři",
    "pět",
    "šest",
    "sedm",
    "osm",
    "devět",
    "deset",
    "jedenáct",
    "dvanáct",
    "třináct",
    "čtrnáct",
    "patnáct",
    "šestnáct",
    "sedmnáct",
    "osmnáct",
    "devatenáct",
];
const CS_TENS: [&str; 10] = [
    "",
    "",
    "dvacet",
    "třicet",
    "čtyřicet",
    "padesát",
    "šedesát",
    "sedmdesát",
    "osmdesát",
    "devadesát",
];
const CS_HUNDREDS: [&str; 10] = [
    "",
    "sto",
    "dvě stě",
    "tři sta",
    "čtyři sta",
    "pět set",
    "šest set",
    "sedm set",
    "osm set",
    "devět set",
];

fn czech(n: u32) -> Vec<&'static str> {
    compose(
        n,
        CS_ONES[0],
        |t| match t {
            1 => vec!["tisíc"],
            2..=4 => vec![CS_ONES[t as usize], "tisíce"],
            _ => vec![CS_ONES[t as usize], "tisíc"],
        },
        |h| CS_HUNDREDS[h as usize].split_whitespace().collect(),
        |r| tens_then_ones(r, &CS_ONES, &CS_TENS),
    )
}

// ---- Slovak

const SK_ONES: [&str; 20] = [
    "nula",
    "jeden",
    "dva",
    "tri",
    "štyri",
    "päť",
    "šesť",
    "sedem",
    "osem",
    "deväť",
    "desať",
    "jedenásť",
    "dvanásť",
    "trinásť",
    "štrnásť",
    "pätnásť",
    "šestnásť",
    "sedemnásť",
    "osemnásť",
    "devätnásť",
];
const SK_TENS: [&str; 10] = [
    "",
    "",
    "dvadsať",
    "tridsať",
    "štyridsať",
    "päťdesiat",
    "šesťdesiat",
    "sedemdesiat",
    "osemdesiat",
    "deväťdesiat",
];
const SK_HUNDREDS: [&str; 10] = [
    "",
    "sto",
    "dvesto",
    "tristo",
    "štyristo",
    "päťsto",
    "šesťsto",
    "sedemsto",
    "osemsto",
    "deväťsto",
];

fn slovak(n: u32) -> Vec<&'static str> {
    compose(
        n,
        SK_ONES[0],
        |t| match t {
            1 => vec!["tisíc"],
            2 => vec!["dve", "tisíc"],
            _ => vec![SK_ONES[t as usize], "tisíc"],
        },
        |h| vec![SK_HUNDREDS[h as usize]],
        |r| tens_then_ones(r, &SK_ONES, &SK_TENS),
    )
}

// ---- Polish

const PL_ONES: [&str; 20] = [
    "zero",
    "jeden",
    "dwa",
    "trzy",
    "cztery",
    "pięć",
    "sześć",
    "siedem",
    "osiem",
    "dziewięć",
    "dziesięć",
    "jedenaście",
    "dwanaście",
    "trzynaście",
    "czternaście",
    "piętnaście",
    "szesnaście",
    "siedemnaście",
    "osiemnaście",
    "dziewiętnaście",
];
const PL_TENS: [&str; 10] = [
    "",
    "",
    "dwadzieścia",
    "trzydzieści",
    "czterdzieści",
    "pięćdziesiąt",
    "sześćdziesiąt",
    "siedemdziesiąt",
    "osiemdziesiąt",
    "dziewięćdziesiąt",
];
const PL_HUNDREDS: [&str; 10] = [
    "",
    "sto",
    "dwieście",
    "trzysta",
    "czterysta",
    "pięćset",
    "sześćset",
    "siedemset",
    "osiemset",
    "dziewięćset",
];

fn polish(n: u32) -> Vec<&'static str> {
    compose(
        n,
        PL_ONES[0],
        |t| match t {
            1 => vec!["tysiąc"],
            2..=4 => vec![PL_ONES[t as usize], "tysiące"],
            _ => vec![PL_ONES[t as usize], "tysięcy"],
        },
        |h| vec![PL_HUNDREDS[h as usize]],
        |r| tens_then_ones(r, &PL_ONES, &PL_TENS),
    )
}

// ---- German

const DE_ONES: [&str; 20] = [
    "null",
    "eins",
    "zwei",
    "drei",
    "vier",
    "fünf",
    "sechs",
    "sieben",
    "acht",
    "neun",
    "zehn",
    "elf",
    "zwölf",
    "dreizehn",
    "vierzehn",
    "fünfzehn",
    "sechzehn",
    "siebzehn",
    "achtzehn",
    "neunzehn",
];
const DE_TENS: [&str; 10] = [
    "", "", "zwanzig", "dreißig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig", "neunzig",
];

/// One to nine in front of another word: "ein und zwanzig", "zwei hundert".
fn de_in_front(d: u32) -> &'static str {
    if d == 1 {
        "ein"
    } else {
        DE_ONES[d as usize]
    }
}

/// Below 100 the German way: the ones first, "acht und vierzig".
fn de_below_100(r: u32) -> Vec<&'static str> {
    if r < 20 {
        return vec![DE_ONES[r as usize]];
    }
    let tens = DE_TENS[(r / 10) as usize];
    match r % 10 {
        0 => vec![tens],
        d => vec![de_in_front(d), "und", tens],
    }
}

fn german(n: u32) -> Vec<&'static str> {
    // A year before 2000 in hundreds: "neunzehn hundert vier und achtzig".
    if (1100..2000).contains(&n) {
        let mut words = de_below_100(n / 100);
        words.push("hundert");
        if !n.is_multiple_of(100) {
            words.extend(de_below_100(n % 100));
        }
        return words;
    }
    compose(
        n,
        DE_ONES[0],
        |t| match t {
            1 => one_word("tausend"),
            _ => vec![de_in_front(t), "tausend"],
        },
        |h| match h {
            1 => one_word("hundert"),
            _ => vec![de_in_front(h), "hundert"],
        },
        de_below_100,
    )
}

// ---- Spanish

/// Up to 29: "veintiuno" to "veintinueve" are one word each.
const ES_ONES: [&str; 30] = [
    "cero",
    "uno",
    "dos",
    "tres",
    "cuatro",
    "cinco",
    "seis",
    "siete",
    "ocho",
    "nueve",
    "diez",
    "once",
    "doce",
    "trece",
    "catorce",
    "quince",
    "dieciséis",
    "diecisiete",
    "dieciocho",
    "diecinueve",
    "veinte",
    "veintiuno",
    "veintidós",
    "veintitrés",
    "veinticuatro",
    "veinticinco",
    "veintiséis",
    "veintisiete",
    "veintiocho",
    "veintinueve",
];
const ES_TENS: [&str; 10] = [
    "",
    "",
    "",
    "treinta",
    "cuarenta",
    "cincuenta",
    "sesenta",
    "setenta",
    "ochenta",
    "noventa",
];
const ES_HUNDREDS: [&str; 10] = [
    "",
    "ciento",
    "doscientos",
    "trescientos",
    "cuatrocientos",
    "quinientos",
    "seiscientos",
    "setecientos",
    "ochocientos",
    "novecientos",
];

fn spanish(n: u32) -> Vec<&'static str> {
    compose(
        n,
        ES_ONES[0],
        |t| match t {
            1 => one_word("mil"),
            _ => vec![ES_ONES[t as usize], "mil"],
        },
        // A hundred alone is "cien", with more after it "ciento".
        |h| match h {
            1 if n.is_multiple_of(100) => one_word("cien"),
            _ => vec![ES_HUNDREDS[h as usize]],
        },
        |r| {
            if r < 30 {
                return vec![ES_ONES[r as usize]];
            }
            let tens = ES_TENS[(r / 10) as usize];
            match r % 10 {
                0 => vec![tens],
                d => vec![tens, "y", ES_ONES[d as usize]],
            }
        },
    )
}

// ---- French

const FR_ONES: [&str; 17] = [
    "zéro", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze",
    "douze", "treize", "quatorze", "quinze", "seize",
];
const FR_TENS: [&str; 7] = [
    "",
    "",
    "vingt",
    "trente",
    "quarante",
    "cinquante",
    "soixante",
];

/// Below 20: from 17 on "dix sept", "dix huit", "dix neuf".
fn fr_below_20(r: u32) -> Vec<&'static str> {
    if r <= 16 {
        vec![FR_ONES[r as usize]]
    } else {
        vec!["dix", FR_ONES[(r - 10) as usize]]
    }
}

/// Below 100 the French way: 70 is "soixante dix", 80 "quatre vingts", 91 "quatre vingt onze".
fn fr_below_100(r: u32) -> Vec<&'static str> {
    match r {
        0..=19 => fr_below_20(r),
        20..=69 => {
            let tens = FR_TENS[(r / 10) as usize];
            match r % 10 {
                0 => vec![tens],
                1 => vec![tens, "et", "un"],
                d => vec![tens, FR_ONES[d as usize]],
            }
        }
        71 => vec!["soixante", "et", "onze"],
        70..=79 => once("soixante").chain(fr_below_20(r - 60)).collect(),
        80 => vec!["quatre", "vingts"],
        _ => [vec!["quatre", "vingt"], fr_below_20(r - 80)].concat(),
    }
}

fn french(n: u32) -> Vec<&'static str> {
    compose(
        n,
        FR_ONES[0],
        |t| match t {
            1 => one_word("mille"),
            _ => vec![FR_ONES[t as usize], "mille"],
        },
        |h| match h {
            1 => one_word("cent"),
            _ => vec![FR_ONES[h as usize], "cent"],
        },
        fr_below_100,
    )
}

// ---- Italian

const IT_ONES: [&str; 20] = [
    "zero",
    "uno",
    "due",
    "tre",
    "quattro",
    "cinque",
    "sei",
    "sette",
    "otto",
    "nove",
    "dieci",
    "undici",
    "dodici",
    "tredici",
    "quattordici",
    "quindici",
    "sedici",
    "diciassette",
    "diciotto",
    "diciannove",
];
/// The tens, and the same without their last vowel, before "uno" and "otto" ("ventuno").
const IT_TENS: [(&str, &str); 10] = [
    ("", ""),
    ("", ""),
    ("venti", "vent"),
    ("trenta", "trent"),
    ("quaranta", "quarant"),
    ("cinquanta", "cinquant"),
    ("sessanta", "sessant"),
    ("settanta", "settant"),
    ("ottanta", "ottant"),
    ("novanta", "novant"),
];
const IT_HUNDREDS: [&str; 10] = [
    "",
    "cento",
    "duecento",
    "trecento",
    "quattrocento",
    "cinquecento",
    "seicento",
    "settecento",
    "ottocento",
    "novecento",
];
const IT_THOUSANDS: [&str; 10] = [
    "",
    "mille",
    "duemila",
    "tremila",
    "quattromila",
    "cinquemila",
    "seimila",
    "settemila",
    "ottomila",
    "novemila",
];

fn italian(n: u32) -> Vec<&'static str> {
    compose(
        n,
        IT_ONES[0],
        |t| vec![IT_THOUSANDS[t as usize]],
        |h| vec![IT_HUNDREDS[h as usize]],
        |r| {
            if r < 20 {
                return vec![IT_ONES[r as usize]];
            }
            let (tens, cut) = IT_TENS[(r / 10) as usize];
            match r % 10 {
                0 => vec![tens],
                d @ (1 | 8) => vec![cut, IT_ONES[d as usize]],
                // "ventitré": the stress moves to the end, the sound stays.
                d => vec![tens, IT_ONES[d as usize]],
            }
        },
    )
}

// ---- Russian

const RU_ONES: [&str; 20] = [
    "ноль",
    "один",
    "два",
    "три",
    "четыре",
    "пять",
    "шесть",
    "семь",
    "восемь",
    "девять",
    "десять",
    "одиннадцать",
    "двенадцать",
    "тринадцать",
    "четырнадцать",
    "пятнадцать",
    "шестнадцать",
    "семнадцать",
    "восемнадцать",
    "девятнадцать",
];
const RU_TENS: [&str; 10] = [
    "",
    "",
    "двадцать",
    "тридцать",
    "сорок",
    "пятьдесят",
    "шестьдесят",
    "семьдесят",
    "восемьдесят",
    "девяносто",
];
const RU_HUNDREDS: [&str; 10] = [
    "",
    "сто",
    "двести",
    "триста",
    "четыреста",
    "пятьсот",
    "шестьсот",
    "семьсот",
    "восемьсот",
    "девятьсот",
];

fn russian(n: u32) -> Vec<&'static str> {
    compose(
        n,
        RU_ONES[0],
        |t| match t {
            1 => vec!["тысяча"],
            2 => vec!["две", "тысячи"],
            3 | 4 => vec![RU_ONES[t as usize], "тысячи"],
            _ => vec![RU_ONES[t as usize], "тысяч"],
        },
        |h| vec![RU_HUNDREDS[h as usize]],
        |r| tens_then_ones(r, &RU_ONES, &RU_TENS),
    )
}

// ---- Ukrainian

const UK_ONES: [&str; 20] = [
    "нуль",
    "один",
    "два",
    "три",
    "чотири",
    "пʼять",
    "шість",
    "сім",
    "вісім",
    "девʼять",
    "десять",
    "одинадцять",
    "дванадцять",
    "тринадцять",
    "чотирнадцять",
    "пʼятнадцять",
    "шістнадцять",
    "сімнадцять",
    "вісімнадцять",
    "девʼятнадцять",
];
const UK_TENS: [&str; 10] = [
    "",
    "",
    "двадцять",
    "тридцять",
    "сорок",
    "пʼятдесят",
    "шістдесят",
    "сімдесят",
    "вісімдесят",
    "девʼяносто",
];
const UK_HUNDREDS: [&str; 10] = [
    "",
    "сто",
    "двісті",
    "триста",
    "чотириста",
    "пʼятсот",
    "шістсот",
    "сімсот",
    "вісімсот",
    "девʼятсот",
];

fn ukrainian(n: u32) -> Vec<&'static str> {
    compose(
        n,
        UK_ONES[0],
        |t| match t {
            1 => vec!["тисяча"],
            2 => vec!["дві", "тисячі"],
            3 | 4 => vec![UK_ONES[t as usize], "тисячі"],
            _ => vec![UK_ONES[t as usize], "тисяч"],
        },
        |h| vec![UK_HUNDREDS[h as usize]],
        |r| tens_then_ones(r, &UK_ONES, &UK_TENS),
    )
}
