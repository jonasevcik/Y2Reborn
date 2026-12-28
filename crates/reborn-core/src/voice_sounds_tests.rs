use super::*;

/// The sounds of one name, every reading.
fn sounds(reader: &mut Reader, name: &str) -> Vec<String> {
    reader
        .readings(name)
        .into_iter()
        .map(|r| r.sounds)
        .collect()
}

/// The reading of `name` closest to what ZIPA heard, scored as the matcher scores.
fn best(reader: &mut Reader, name: &str, heard: &str) -> u32 {
    let heard = fold(heard);
    sounds(reader, name)
        .iter()
        .map(|s| {
            let lcs = lcs(s.as_bytes(), heard.as_bytes());
            u32::try_from(200 * lcs / (s.len() + heard.len())).unwrap_or(0)
        })
        .max()
        .unwrap_or(0)
}

fn lcs(a: &[u8], b: &[u8]) -> usize {
    let mut row = vec![0usize; b.len() + 1];
    for &x in a {
        let mut diagonal = 0;
        for (j, &y) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = if x == y { diagonal + 1 } else { up.max(row[j]) };
            diagonal = up;
        }
    }
    row[b.len()]
}

#[test]
fn fold_writes_one_code_per_sound_and_drops_marks() {
    // What ZIPA wrote for "Karel Gott": the weak vowel and the voicing go.
    assert_eq!(fold("kaɾeəlgot"), "KARELKOT");
    // The word-start mark, length, stress, the nasal and the tie bar are not compared.
    assert_eq!(fold("▁ˈʃiː"), "CI");
    assert_eq!(fold("ɔ̃t͡ʃ"), "OTC");
    // Doubled sounds are one, so "Gott" and "got" are alike.
    assert_eq!(fold("gott"), fold("got"));
    // An r-coloured vowel is an r; "j" is an "i".
    assert_eq!(fold("wɪ˞"), "FIR");
    assert_eq!(fold("jɛ"), "IE");
    assert_eq!(fold(""), "");
    assert_eq!(fold("123 ?!"), "");
}

#[test]
fn sounds_that_accents_mix_up_share_a_code() {
    for (a, b) in [
        ("p", "b"),
        ("t", "d"),
        ("k", "g"),
        ("v", "w"),
        ("s", "z"),
        ("ʃ", "ʒ"),
        ("ʂ", "ɕ"),
        ("x", "h"),
        ("n", "ŋ"),
        ("r", "ɹ"),
        ("i", "ɪ"),
        ("e", "ɛ"),
        ("a", "æ"),
        ("o", "ɔ"),
        ("u", "ʊ"),
    ] {
        assert_eq!(fold(a), fold(b), "{a} {b}");
    }
    assert_ne!(fold("p"), fold("t"));
    assert_ne!(fold("s"), fold("ʃ"));
    assert_ne!(fold("i"), fold("e"));
}

#[test]
fn czech_names_read_close_to_what_zipa_heard() {
    let words = Words::default();
    let mut reader = Reader::new(&words);
    // Heard with the macOS Czech voice (2026-12-17).
    for (name, heard) in [
        ("Karel Gott", "kaɾeəlgot"),
        ("Lucie Bílá", "lutsejabila"),
        ("Jaromír Nohavica", "jaromirnohavetsa"),
        ("Řeka lásky", "ʒɛkalaski"),
        ("Tři sestry", "trisestre"),
        ("Holky z naší školky", "holkisnɑʃijʃkolke"),
        ("Čechomor", "tʃɛxolmɔrə"),
    ] {
        let score = best(&mut reader, name, heard);
        assert!(
            score >= 80,
            "{name}: {score} {:?}",
            sounds(&mut reader, name)
        );
    }
}

#[test]
fn ř_is_both_of_the_ways_zipa_hears_it() {
    let words = Words::default();
    let mut reader = Reader::new(&words);
    let czech = |r: &mut Reader, n: &str| {
        r.readings(n)
            .into_iter()
            .find(|r| r.lang == Lang::Czech)
            .map(|r| r.sounds)
    };
    assert_eq!(czech(&mut reader, "řeka").as_deref(), Some("RCEKA"));
    assert!(best(&mut reader, "Řeka", "ʒɛka") >= 88);
    assert!(best(&mut reader, "Řeka", "rɛka") >= 88);
}

#[test]
fn english_names_come_from_the_word_list() {
    let words = Words::parse("monkeys\tM AH NG K IY Z\narctic\tAA R K T IH K\nqueen\tK W IY N\n");
    assert_eq!(words.len(), 3);
    let mut reader = Reader::new(&words);
    let english = reader
        .readings("Arctic Monkeys")
        .into_iter()
        .find(|r| r.lang == Lang::English)
        .map(|r| r.sounds);
    assert_eq!(english.as_deref(), Some("ARKTIKMANKIS"));
    // "Queen" by the list, not as spelled.
    assert!(sounds(&mut reader, "Queen").contains(&"KFIN".to_owned()));
}

#[test]
fn the_built_in_word_list_unpacks() {
    let words = Words::english();
    assert!(words.len() > 100_000, "{}", words.len());
    let mut reader = Reader::new(&words);
    // Heard with the macOS English voice.
    for (name, heard) in [
        ("Pink Floyd Wish You Were Here", "pɪŋkflɔɪdwɪʃjuwɪ˞hiɹ"),
        ("Queen Bohemian Rhapsody", "kwinboʊhimiənɹæpsədi"),
        ("Muse", "mjuz"),
    ] {
        let score = best(&mut reader, name, heard);
        assert!(
            score >= 80,
            "{name}: {score} {:?}",
            sounds(&mut reader, name)
        );
    }
}

#[test]
fn english_words_missing_from_the_list_are_spelled_out() {
    let words = Words::default();
    let mut reader = Reader::new(&words);
    let english = |r: &mut Reader, n: &str| {
        r.readings(n)
            .into_iter()
            .find(|r| r.lang == Lang::English)
            .map(|r| r.sounds)
    };
    // Rules: "th", "sh", a final silent e and the long vowel before it.
    assert_eq!(english(&mut reader, "time").as_deref(), Some("TAIM"));
    assert_eq!(english(&mut reader, "shine").as_deref(), Some("CAIN"));
    assert_eq!(english(&mut reader, "night").as_deref(), Some("NAIT"));
}

#[test]
fn the_spelling_gives_the_language_away() {
    let langs = |name: &str| langs(&clean(name));
    assert_eq!(langs("Łódź"), [Lang::Polish, Lang::English, Lang::Czech]);
    assert_eq!(
        langs("Trzy Korony"),
        [Lang::Polish, Lang::English, Lang::Czech]
    );
    assert_eq!(
        langs("Die Ärzte schrei"),
        [Lang::German, Lang::English, Lang::Czech]
    );
    assert_eq!(langs("Mañana"), [Lang::Spanish, Lang::English, Lang::Czech]);
    assert_eq!(
        langs("Ça plane pour moi"),
        [Lang::French, Lang::English, Lang::Czech]
    );
    assert_eq!(
        langs("Figli delle stelle"),
        [Lang::Italian, Lang::English, Lang::Czech]
    );
    assert_eq!(langs("Ľudová"), [Lang::Slovak, Lang::English, Lang::Czech]);
    assert_eq!(langs("Kino"), [Lang::English, Lang::Czech]);
    // English has "ll", "ou" and "oi" too.
    assert_eq!(
        langs("Hello Sorry Soul Point"),
        [Lang::English, Lang::Czech]
    );
    // Words tell what letters do not.
    assert_eq!(
        langs("La vie en rose"),
        [Lang::French, Lang::English, Lang::Czech]
    );
    assert_eq!(
        langs("Ne me quitte pas"),
        [Lang::French, Lang::English, Lang::Czech]
    );
    assert_eq!(
        langs("L'aventurier"),
        [Lang::French, Lang::Italian, Lang::English, Lang::Czech]
    );
    assert_eq!(
        langs("Désenchantée"),
        [Lang::French, Lang::English, Lang::Czech]
    );
    assert_eq!(
        langs("Hijo de la luna"),
        [Lang::Spanish, Lang::English, Lang::Czech]
    );
    assert_eq!(
        langs("Il cielo"),
        [Lang::French, Lang::Italian, Lang::English, Lang::Czech]
    );
    assert_eq!(langs("Don't stop"), [Lang::English, Lang::Czech]);
    // Digits alone are read as Latin letters.
    assert_eq!(langs("505"), [Lang::English, Lang::Czech]);
    // Czech letters say Czech, even with a Polish-looking "cz".
    assert_eq!(langs("Řeka"), [Lang::English, Lang::Czech]);
    assert_eq!(langs("кино"), [Lang::Russian]);
    assert_eq!(langs("океан ельзи"), [Lang::Russian]);
    assert_eq!(langs("їжак"), [Lang::Ukrainian]);
    assert_eq!(
        langs("кино Kino"),
        [Lang::Russian, Lang::English, Lang::Czech]
    );
    assert!(langs("!!!").is_empty());
    // Czech words and letters, and English words, give away no other language.
    assert_eq!(langs("Je to tak"), [Lang::English, Lang::Czech]);
    assert_eq!(langs("V nebi je trůn"), [Lang::English, Lang::Czech]);
    assert_eq!(langs("Bílou cestou malé"), [Lang::English, Lang::Czech]);
    assert_eq!(langs("Schůzka"), [Lang::English, Lang::Czech]);
    assert_eq!(langs("Brzké ráno"), [Lang::English, Lang::Czech]);
    for name in [
        "The ugliest part",
        "All that jazz",
        "Accident",
        "Maggie May",
        "English",
    ] {
        assert_eq!(langs(name), [Lang::English, Lang::Czech], "{name}");
    }
    for name in [
        "Figli",
        "La famiglia",
        "Pizza",
        "Faccia",
        "Maggio",
        "Oggi",
        "Occhi",
    ] {
        assert_eq!(langs(name)[0], Lang::Italian, "{name}");
    }
    // Digits beside Cyrillic are said in Russian or Ukrainian, not in English or Czech.
    assert_eq!(langs("5 минут"), [Lang::Russian]);
}

#[test]
fn the_artist_tells_the_language_of_names_that_do_not() {
    let langs = |name: &str, artist: Option<Lang>| langs_with(&clean(name), artist);
    // The artist's language after the name's own, before English and Czech.
    assert_eq!(
        langs("Tempelhof", Some(Lang::German)),
        [Lang::German, Lang::English, Lang::Czech]
    );
    assert_eq!(
        langs("Mañana", Some(Lang::German)),
        [Lang::Spanish, Lang::German, Lang::English, Lang::Czech]
    );
    assert_eq!(
        langs("1984", Some(Lang::German)),
        [Lang::German, Lang::English, Lang::Czech]
    );
    assert_eq!(
        langs("1944", Some(Lang::Ukrainian)),
        [Lang::Ukrainian, Lang::English, Lang::Czech]
    );
    assert_eq!(langs("кино", Some(Lang::Ukrainian)), [Lang::Ukrainian]);
    // A Cyrillic language says nothing about Latin letters.
    assert_eq!(
        langs("Kino", Some(Lang::Ukrainian)),
        [Lang::English, Lang::Czech]
    );
    assert_eq!(langs("1984", None), [Lang::English, Lang::Czech]);
    // What the names of one artist give away together.
    assert_eq!(
        language_of([
            "Die Ärzte",
            "Schrei nach Liebe",
            "Männer sind Schweine",
            "Westerland",
            "Junge"
        ]),
        Some(Lang::German)
    );
    assert_eq!(
        language_of(["Die Ärzte", "Intro", "1984", "2000"]),
        Some(Lang::German)
    );
    // One hint among many names is not enough; nor are two languages hinted equally.
    assert_eq!(
        language_of([
            "Queen",
            "Bohemian Rhapsody",
            "Radio Ga Ga",
            "Innuendo",
            "Mustapha",
            "Liebe"
        ]),
        None
    );
    assert_eq!(language_of(["Mañana", "Ça va"]), None);
    assert_eq!(language_of(["Karel Gott", "Lady Carneval"]), None);
    assert_eq!(
        language_of([
            "Kapela",
            "Je to tak",
            "Ne a ne",
            "Je pozdě",
            "Bílou cestou malé"
        ]),
        None
    );
    assert_eq!(
        language_of(["Джамала", "1944", "Пісня"]),
        Some(Lang::Ukrainian)
    );
    assert_eq!(language_of(["Кино", "Intro", "45"]), Some(Lang::Russian));
    assert_eq!(
        language_of(["Lucio Dalla", "4 marzo 1943"]),
        None,
        "marzo is Spanish and Italian"
    );
    assert_eq!(
        language_of(["Equipe 84", "29 settembre"]),
        Some(Lang::Italian)
    );
    assert_eq!(language_of([]), None);
    // A German artist's "1984" is said in German too.
    let words = Words::default();
    let mut reader = Reader::new(&words);
    let german = reader
        .readings_as("1984", Some(Lang::German))
        .into_iter()
        .find(|r| r.lang == Lang::German)
        .map(|r| r.sounds);
    assert_eq!(german.as_deref(), Some("NOINTSENHUNTERTFIRUNTAHTSIH"));
    assert!(reader
        .readings("1984")
        .iter()
        .all(|r| r.lang != Lang::German));
}

#[test]
fn each_language_reads_its_own_spelling() {
    let words = Words::default();
    let mut reader = Reader::new(&words);
    let read = |r: &mut Reader, n: &str, lang: Lang| {
        r.readings(n)
            .into_iter()
            .find(|r| r.lang == lang)
            .map(|r| r.sounds)
    };
    // Heard with the macOS voices (2026-12-17).
    assert!(best(&mut reader, "Kino Grupa Krovi", "kinʌgruppɑkrovʲɛ") >= 80);
    assert_eq!(
        read(&mut reader, "кино", Lang::Russian).as_deref(),
        Some("KINO")
    );
    // Iotated vowels at the start and after a vowel.
    assert_eq!(
        read(&mut reader, "яма", Lang::Russian).as_deref(),
        Some("IAMA")
    );
    assert_eq!(
        read(&mut reader, "мама", Lang::Russian).as_deref(),
        Some("MAMA")
    );
    assert_eq!(
        read(&mut reader, "szczęście", Lang::Polish).as_deref(),
        Some("CTCECTCE")
    );
    assert_eq!(
        read(&mut reader, "schön", Lang::German).as_deref(),
        Some("CEN")
    );
    assert_eq!(
        read(&mut reader, "Mecano", Lang::Czech).as_deref(),
        Some("METSANO")
    );
    assert_eq!(
        read(&mut reader, "Gente", Lang::English).as_deref(),
        Some("TCENT")
    );
    assert_eq!(
        read(&mut reader, "chanson française", Lang::French).as_deref(),
        Some("CASOFRASES")
    );
    assert_eq!(
        read(&mut reader, "Ciao", Lang::English).as_deref(),
        Some("SIAO")
    );
    assert_eq!(
        read(&mut reader, "Figli", Lang::Italian).as_deref(),
        Some("FIL")
    );
}

#[test]
fn numbers_are_read_as_they_are_said() {
    use numbers::spoken;
    assert_eq!(spoken(Lang::English, "505"), "five oh five");
    assert_eq!(spoken(Lang::English, "22"), "twenty two");
    assert_eq!(spoken(Lang::English, "7"), "seven");
    assert_eq!(spoken(Lang::English, "1984"), "nineteen eighty four");
    assert_eq!(spoken(Lang::English, "1905"), "nineteen oh five");
    assert_eq!(spoken(Lang::English, "1900"), "nineteen hundred");
    assert_eq!(spoken(Lang::English, "2024"), "twenty twenty four");
    assert_eq!(spoken(Lang::English, "2000"), "two thousand");
    assert_eq!(spoken(Lang::English, "300"), "three hundred");
    assert_eq!(spoken(Lang::English, "007"), "oh oh seven");
    assert_eq!(
        spoken(Lang::English, "123456"),
        "one two three four five six"
    );
    assert_eq!(spoken(Lang::Czech, "505"), "pět set pět");
    assert_eq!(spoken(Lang::Czech, "200"), "dvě stě");
    assert_eq!(spoken(Lang::Czech, "2024"), "dva tisíce dvacet čtyři");
    assert_eq!(spoken(Lang::Czech, "1000"), "tisíc");
    assert_eq!(spoken(Lang::Czech, "0"), "nula");
    assert_eq!(spoken(Lang::Czech, "007"), "nula nula sedm");
    assert_eq!(spoken(Lang::Czech, "12345"), "jedna dva tři čtyři pět");
}

#[test]
fn every_language_says_numbers_in_its_own_words() {
    use numbers::spoken;
    assert_eq!(spoken(Lang::Slovak, "12"), "dvanásť");
    assert_eq!(spoken(Lang::Slovak, "22"), "dvadsať dva");
    assert_eq!(spoken(Lang::Slovak, "2000"), "dve tisíc");
    assert_eq!(
        spoken(Lang::Slovak, "1984"),
        "tisíc deväťsto osemdesiat štyri"
    );
    assert_eq!(spoken(Lang::Polish, "5"), "pięć");
    assert_eq!(
        spoken(Lang::Polish, "2024"),
        "dwa tysiące dwadzieścia cztery"
    );
    assert_eq!(spoken(Lang::Polish, "5000"), "pięć tysięcy");
    assert_eq!(spoken(Lang::Polish, "345"), "trzysta czterdzieści pięć");
    // German: the ones before the tens, a year in hundreds, "eins" alone and "ein" in front.
    assert_eq!(spoken(Lang::German, "48"), "acht und vierzig");
    assert_eq!(spoken(Lang::German, "21"), "ein und zwanzig");
    assert_eq!(spoken(Lang::German, "1"), "eins");
    assert_eq!(spoken(Lang::German, "101"), "hundert eins");
    assert_eq!(spoken(Lang::German, "99"), "neun und neunzig");
    assert_eq!(
        spoken(Lang::German, "1984"),
        "neunzehn hundert vier und achtzig"
    );
    assert_eq!(spoken(Lang::German, "2006"), "zwei tausend sechs");
    assert_eq!(spoken(Lang::German, "1000"), "tausend");
    assert_eq!(spoken(Lang::German, "100"), "hundert");
    assert_eq!(
        spoken(Lang::German, "4630"),
        "vier tausend sechs hundert dreißig"
    );
    // Spanish: one word up to 29, "y" after the tens, "cien" alone and "ciento" with more.
    assert_eq!(spoken(Lang::Spanish, "19"), "diecinueve");
    assert_eq!(spoken(Lang::Spanish, "24"), "veinticuatro");
    assert_eq!(spoken(Lang::Spanish, "84"), "ochenta y cuatro");
    assert_eq!(spoken(Lang::Spanish, "100"), "cien");
    assert_eq!(spoken(Lang::Spanish, "101"), "ciento uno");
    assert_eq!(spoken(Lang::Spanish, "500"), "quinientos");
    assert_eq!(
        spoken(Lang::Spanish, "1984"),
        "mil novecientos ochenta y cuatro"
    );
    // French: counting by twenties from 60 on.
    assert_eq!(spoken(Lang::French, "17"), "dix sept");
    assert_eq!(spoken(Lang::French, "21"), "vingt et un");
    assert_eq!(spoken(Lang::French, "71"), "soixante et onze");
    assert_eq!(spoken(Lang::French, "100"), "cent");
    assert_eq!(spoken(Lang::French, "75"), "soixante quinze");
    assert_eq!(spoken(Lang::French, "80"), "quatre vingts");
    assert_eq!(spoken(Lang::French, "99"), "quatre vingt dix neuf");
    assert_eq!(
        spoken(Lang::French, "1987"),
        "mille neuf cent quatre vingt sept"
    );
    // Italian: the tens lose their vowel before "uno" and "otto".
    assert_eq!(spoken(Lang::Italian, "21"), "vent uno");
    assert_eq!(spoken(Lang::Italian, "28"), "vent otto");
    assert_eq!(spoken(Lang::Italian, "29"), "venti nove");
    assert_eq!(
        spoken(Lang::Italian, "1943"),
        "mille novecento quaranta tre"
    );
    assert_eq!(spoken(Lang::Italian, "2000"), "duemila");
    assert_eq!(spoken(Lang::Russian, "45"), "сорок пять");
    assert_eq!(spoken(Lang::Russian, "2000"), "две тысячи");
    assert_eq!(spoken(Lang::Russian, "5000"), "пять тысяч");
    assert_eq!(
        spoken(Lang::Ukrainian, "1944"),
        "тисяча девʼятсот сорок чотири"
    );
    assert_eq!(spoken(Lang::Ukrainian, "2"), "два");
    for lang in [Lang::German, Lang::French, Lang::Italian, Lang::Russian] {
        assert_eq!(spoken(lang, "007").split(' ').count(), 3, "{lang:?}");
    }
    // The words as said: French final letters, Ukrainian "пʼять" with its "j", German "ß".
    let words = Words::default();
    let said = |lang: Lang, digits: &str| fold(&Reader::new(&words).say(lang, digits));
    assert_eq!(said(Lang::French, "6"), "SIS");
    assert_eq!(said(Lang::French, "20"), "FE");
    assert_eq!(said(Lang::French, "8"), "IT");
    assert_eq!(said(Lang::French, "1000"), "MIL");
    assert_eq!(said(Lang::French, "4"), "KATR");
    assert_eq!(said(Lang::Ukrainian, "5"), "PIAT");
    assert_eq!(said(Lang::Russian, "5"), "PAT");
    assert_eq!(said(Lang::German, "30"), "TRAISIH");
    assert_eq!(said(Lang::German, "48"), "AHTUNTFIRTSIH");
    assert_eq!(said(Lang::Spanish, "5"), "SINKO");
    assert_eq!(said(Lang::Italian, "18"), "TITCOTO");
    assert_eq!(said(Lang::Polish, "9"), "TCEFIETC");
    // A number in a name gets the reading of its language: "one eight two", "sto osmdesát dva".
    let words = Words::default();
    let mut reader = Reader::new(&words);
    let all = sounds(&mut reader, "Blink-182");
    assert!(all.iter().any(|s| s.ends_with("EITFO")), "{all:?}");
    assert!(all.iter().any(|s| s.ends_with("STOSMTESATFA")), "{all:?}");
    assert_eq!(sounds(&mut reader, "505")[0], "FAIFOUFAIF");
}

#[test]
fn and_is_read_in_each_language() {
    let words = Words::default();
    let mut reader = Reader::new(&words);
    let all = sounds(&mut reader, "Simon & Garfunkel");
    // English "and", Czech "a".
    assert!(all.iter().any(|s| s.contains("NANTK")), "{all:?}");
    assert!(all.iter().any(|s| s.contains("NAK")), "{all:?}");
}

#[test]
fn brackets_guests_and_punctuation_are_not_read() {
    assert_eq!(clean("Song (Live) [2011 Remaster]"), "song");
    assert_eq!(clean("Song feat. Guest"), "song");
    assert_eq!(clean("Song ft Guest"), "song");
    // A name that is all brackets is what it is called.
    assert_eq!(clean("[Intro]"), "[intro]");
    assert_eq!(clean("5.05"), "505");
    assert_eq!(tokens("ac/dc"), ["ac", "dc"]);
    assert_eq!(tokens("don't stop"), ["dont", "stop"]);
    assert_eq!(tokens("blink-182"), ["blink", "182"]);
    assert_eq!(tokens("simon & garfunkel"), ["simon", "&", "garfunkel"]);
    assert_eq!(tokens("u2"), ["u", "2"]);
    // Ukrainian keeps its apostrophe: the "я" after it is "ja".
    assert_eq!(tokens("п'ять хвилин"), ["пʼять", "хвилин"]);
    assert_eq!(tokens("пʼять"), ["пʼять"]);
    let words = Words::default();
    let mut reader = Reader::new(&words);
    assert!(reader.readings("!!!").is_empty());
    assert!(reader.readings("").is_empty());
}

#[test]
fn readings_are_few_and_different() {
    let words = Words::default();
    let mut reader = Reader::new(&words);
    for name in ["Karel Gott", "Łódź", "кино Kino", "Mañana", "a", "Ça va"] {
        let all = sounds(&mut reader, name);
        assert!(
            !all.is_empty() && all.len() <= MAX_READINGS,
            "{name}: {all:?}"
        );
        let mut unique = all.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), all.len(), "{name}: {all:?}");
    }
    // Asked again, the same answer from what was kept.
    assert_eq!(
        sounds(&mut reader, "Karel Gott"),
        sounds(&mut reader, "Karel Gott")
    );
}

#[test]
fn every_ipa_symbol_of_the_model_is_known() {
    // ZIPA's tokens.txt: 124 symbols besides <blk>, <sos/eos> and <unk>. Every one is compared or
    // dropped on purpose; none falls through by accident.
    let tokens =
        "▁ a b c d e f g h i j k l m n o p q r s t u v w x y z æ ç ð ø ħ ŋ œ ǀ ǁ ǂ ǃ ɐ ɑ ɒ \
                  ɓ ɔ ɕ ɖ ɗ ɘ ə ɛ ɜ ɞ ɟ ɠ ɢ ɣ ɤ ɥ ɦ ɧ ɨ ɪ ɬ ɭ ɮ ɯ ɰ ɱ ɲ ɳ ɴ ɵ ɶ ɸ ɹ ɺ ɻ ɽ ɾ ʀ ʁ \
                  ʂ ʃ ʄ ʈ ʉ ʊ ʋ ʌ ʍ ʎ ʏ ʐ ʑ ʒ ʔ ʕ ʘ ʙ ʛ ʜ ʝ ʟ ʡ ʢ ʰ ʲ ʷ ʼ ː ˞ ˠ ˤ β θ χ ᶑ ⱱ \
                  \u{303} \u{31a} \u{325} \u{329} \u{32a} \u{334} \u{33a}";
    // Clicks, the glottal and epiglottal stops, and marks of length, release, voice, place.
    let dropped = "▁əǀǁǂǃʘʔʡʰʲʷʼːˠˤ\u{303}\u{31a}\u{325}\u{329}\u{32a}\u{334}\u{33a}";
    for c in tokens.chars().filter(|c| !c.is_whitespace()) {
        let known = code(c).is_some() || dropped.contains(c);
        assert!(known, "{c} U+{:04X}", u32::from(c));
    }
}
