//! Numbers in names, as they are said: in English ("505" is "five oh five", "1984" is "nineteen
//! eighty four", "22" is "twenty two") and in Czech ("pět set pět"). Other languages say them in
//! English words for now.
use super::Lang;

/// The language whose number words a reading uses.
pub(super) fn lang_of(lang: Lang) -> Lang {
    match lang {
        Lang::Czech | Lang::Slovak => Lang::Czech,
        _ => Lang::English,
    }
}

/// `digits` in words of `lang_of(lang)`, separated by spaces.
pub(super) fn spoken(lang: Lang, digits: &str) -> String {
    match lang_of(lang) {
        Lang::Czech => czech(digits),
        _ => english(digits),
    }
}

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
        1 | 2 => english_cardinal(n),
        3 if n % 100 != 0 => english_digits(digits),
        3 => english_cardinal(n),
        4 if (1100..2000).contains(&n) || (2010..2100).contains(&n) => {
            // A year: "nineteen eighty four", "nineteen oh five", "nineteen hundred".
            let (high, low) = (n / 100, n % 100);
            let low = match low {
                0 => "hundred".to_owned(),
                1..=9 => format!("oh {}", EN_ONES[low as usize]),
                _ => english_cardinal(low),
            };
            format!("{} {low}", english_cardinal(high))
        }
        4 => english_cardinal(n),
        _ => english_digits(digits),
    }
}

fn english_cardinal(n: u32) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut rest = n;
    if rest >= 1000 {
        words.push(english_cardinal(rest / 1000));
        words.push("thousand".into());
        rest %= 1000;
    }
    if rest >= 100 {
        words.push(EN_ONES[(rest / 100) as usize].into());
        words.push("hundred".into());
        rest %= 100;
    }
    if rest >= 20 {
        words.push(EN_TENS[(rest / 10) as usize].into());
        rest %= 10;
        if rest > 0 {
            words.push(EN_ONES[rest as usize].into());
        }
    } else if rest > 0 || words.is_empty() {
        words.push(EN_ONES[rest as usize].into());
    }
    words.join(" ")
}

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

fn czech(digits: &str) -> String {
    let leading_zero = digits.len() > 1 && digits.starts_with('0');
    match digits.parse::<u32>() {
        Ok(n) if !leading_zero && n < 10_000 => czech_cardinal(n),
        _ => {
            let words: Vec<&str> = digits
                .chars()
                .filter_map(|c| c.to_digit(10))
                .map(|d| CS_ONES[d as usize])
                .collect();
            words.join(" ")
        }
    }
}

fn czech_cardinal(n: u32) -> String {
    let mut words: Vec<&str> = Vec::new();
    let mut rest = n;
    if rest >= 1000 {
        let thousands = rest / 1000;
        match thousands {
            1 => words.push("tisíc"),
            2..=4 => words.extend([CS_ONES[thousands as usize], "tisíce"]),
            _ => words.extend([CS_ONES[thousands as usize], "tisíc"]),
        }
        rest %= 1000;
    }
    if rest >= 100 {
        words.push(CS_HUNDREDS[(rest / 100) as usize]);
        rest %= 100;
    }
    if rest >= 20 {
        words.push(CS_TENS[(rest / 10) as usize]);
        rest %= 10;
        if rest > 0 {
            words.push(CS_ONES[rest as usize]);
        }
    } else if rest > 0 || words.is_empty() {
        words.push(CS_ONES[rest as usize]);
    }
    words.join(" ")
}
