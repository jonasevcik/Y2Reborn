//! The station information under `testdata/radiodns` is made up in the two shapes broadcasters
//! publish it in: a small one with every tag on a line, and a large one whose tags run over several
//! lines in another order, with logos of the provider ahead of the service's own.
use super::*;

const SMALL: &str = include_str!("../testdata/radiodns/small-broadcaster.xml");
const LARGE: &str = include_str!("../testdata/radiodns/large-broadcaster.xml");

#[test]
fn a_station_has_the_names_radiodns_asks_for() {
    assert_eq!(country(0x5b21, 0xa3), "5a3");
    assert_eq!(country(0xd5a1, 0xe0), "de0");
    assert_eq!(country(0x0a3a, 0xe0), "0e0");
    assert_eq!(
        fqdn(97_900, 0x5b21, "5a3"),
        "09790.5b21.5a3.fm.radiodns.org"
    );
    assert_eq!(
        fqdn(88_300, 0x5c40, "5a3"),
        "08830.5c40.5a3.fm.radiodns.org"
    );
    assert_eq!(bearer(97_900, 0x5b21, "5a3"), "fm:5a3.5b21.09790");
    assert_eq!(bearer(107_950, 0x0abc, "5a3"), "fm:5a3.0abc.10795");
}

#[test]
fn the_answers_of_nslookup_are_read() {
    // As the player's own nslookup prints them.
    let cname = "Server:\t\t192.0.2.1\nAddress:\t192.0.2.1:53\n\nNon-authoritative answer:\n\
                 09790.5b21.5a3.fm.radiodns.org\tcanonical name = rdns.example.org\n\n";
    assert_eq!(parse_canonical(cname).as_deref(), Some("rdns.example.org"));
    // Other versions end names with a dot.
    let dotted = "09070.5c40.5a3.fm.radiodns.org\tcanonical name = static.example.net.\n";
    assert_eq!(
        parse_canonical(dotted).as_deref(),
        Some("static.example.net")
    );
    assert_eq!(parse_canonical("Server:\t192.0.2.1\n"), None);
    let srv = "_radioepg._tcp.rdns.example.org\tservice = 0 100 80 epg.example.org\n";
    assert_eq!(parse_service(srv), Some(("epg.example.org".to_owned(), 80)));
    let two = "x\tservice = 20 0 80 later.example.\nx\tservice = 10 0 443 first.example.\n";
    assert_eq!(parse_service(two), Some(("first.example".to_owned(), 443)));
    assert_eq!(parse_service("x\tservice = 0 0 0 .\n"), None);
}

fn server(host: &str, port: u16, tls: bool) -> SpiServer {
    SpiServer {
        host: host.to_owned(),
        port,
        tls,
    }
}

#[test]
fn a_broadcaster_that_requires_tls_is_asked_over_https_and_first() {
    let spi = "_radiospi._tcp.rdns.example.org\tservice = 0 100 8443 secure.example.org.\n";
    let epg = "_radioepg._tcp.rdns.example.org\tservice = 0 100 80 epg.example.org\n";
    // Only radiospi: before, this broadcaster had no logo at all.
    assert_eq!(
        spi_candidates(Some(spi), None),
        [server("secure.example.org", 8443, true)]
    );
    assert_eq!(
        spi_candidates(None, Some(epg)),
        [server("epg.example.org", 80, false)]
    );
    // Both: TLS first, the plain server after it.
    assert_eq!(
        spi_candidates(Some(spi), Some(epg)),
        [
            server("secure.example.org", 8443, true),
            server("epg.example.org", 80, false)
        ]
    );
    // radioepg on 443 was always https.
    let epg_tls = "x\tservice = 0 0 443 epg.example.org.\n";
    assert_eq!(
        spi_candidates(None, Some(epg_tls)),
        [server("epg.example.org", 443, true)]
    );
    // Neither, or a name that says "no such service" (target "."): nobody to ask.
    assert!(spi_candidates(None, None).is_empty());
    assert!(spi_candidates(Some("x\tservice = 0 0 0 .\n"), Some("Server: x\n")).is_empty());
}

#[test]
fn one_server_is_not_asked_twice_and_a_failing_name_does_not_hide_the_other() {
    let both = "x\tservice = 0 0 443 si.example.org.\n";
    assert_eq!(
        spi_candidates(Some(both), Some(both)),
        [server("si.example.org", 443, true)]
    );
    let epg = "x\tservice = 0 0 80 epg.example.org.\n";
    let timeout = || Err::<Option<String>, _>("the name server did not answer".to_owned());
    // radiospi times out, radioepg answers: the plain server is still asked.
    assert_eq!(
        spi_from(timeout(), Ok(Some(epg.to_owned()))),
        Ok(vec![server("epg.example.org", 80, false)])
    );
    // Nobody to ask, and a name that failed: try again later, not "no logo".
    assert!(spi_from(timeout(), Ok(None)).is_err());
    assert!(spi_from(Ok(None), timeout()).is_err());
    assert_eq!(spi_from(Ok(None), Ok(None)), Ok(vec![]));
}

#[test]
fn the_first_logo_of_the_servers_wins_and_a_server_that_failed_is_tried_again_soon() {
    let logo = "https://epg.example.org/radiodns/example_128x128.png";
    let bearer = "fm:5a3.5b21.09790";
    let servers = [
        server("a.example", 443, true),
        server("b.example", 80, false),
    ];
    // What the two servers answer, and how many of them were asked.
    let run = |a: Result<&str, ()>, b: Result<&str, ()>| {
        let answers = [a, b];
        let mut asked = 0;
        let found = first_service(&servers, bearer, |_| {
            asked += 1;
            answers[asked - 1]
                .map(str::to_owned)
                .map_err(|()| "station information not available".to_owned())
        });
        (found.map(|s| s.map(|s| s.logo)), asked)
    };
    let with_logo = Ok(Some(Some(logo.to_owned())));
    // The first has it: the second is not asked.
    assert_eq!(run(Ok(SMALL), Err(())), (with_logo.clone(), 1));
    // The first is down, the second has it.
    assert_eq!(run(Err(()), Ok(SMALL)), (with_logo.clone(), 2));
    // The first has no logo for the station, the second does.
    assert_eq!(run(Ok(""), Ok(SMALL)), (with_logo, 2));
    // Neither has the station: the broadcaster's answer.
    assert_eq!(run(Ok(""), Ok(LARGE)), (Ok(None), 2));
    // One answered without a logo but the other failed: it may have had it, ask again soon.
    assert!(run(Err(()), Ok("")).0.is_err());
    assert!(run(Ok(""), Err(())).0.is_err());
    assert!(run(Err(()), Err(())).0.is_err());
}

#[test]
fn a_service_without_a_logo_is_kept_for_what_it_says_unless_another_server_has_a_logo() {
    let bearer = "fm:5a3.5b21.09790";
    let servers = [
        server("a.example", 443, true),
        server("b.example", 80, false),
    ];
    let without = SMALL.replace("multimedia", "unrelated");
    let ask = |a: &str, b: &str| {
        let answers = [a.to_owned(), b.to_owned()];
        let mut asked = 0;
        first_service(&servers, bearer, |_| {
            asked += 1;
            Ok(answers[asked - 1].clone())
        })
    };
    // Nobody has a logo: the first server's service, with its facts.
    let kept = ask(&without, &without).unwrap().unwrap();
    assert_eq!(kept.logo, None);
    assert_eq!(
        kept.about.website.as_deref(),
        Some("https://radio.example.org/?a=1&b=2")
    );
    // The second has the logo: its service wins.
    let better = ask(&without, SMALL).unwrap().unwrap();
    assert!(better.logo.is_some());
}

#[test]
fn a_busy_server_is_no_answer_and_a_missing_page_is() {
    let read = |text: &str| page(text.as_bytes());
    assert_eq!(read("<xml/>\n200"), Ok("<xml/>".to_owned()));
    assert_eq!(read("a\nb\n200"), Ok("a\nb".to_owned()));
    // Not there, refused, moved: the broadcaster's answer, no logo.
    for status in ["404", "410", "403", "301"] {
        assert_eq!(
            read(&format!("whatever\n{status}")),
            Ok(String::new()),
            "{status}"
        );
    }
    // Busy, rate-limited, failing, or nothing said: again in minutes.
    for status in ["408", "429", "500", "503", "000", ""] {
        assert!(read(&format!("whatever\n{status}")).is_err(), "{status}");
    }
    assert!(read("").is_err());
    // Too big a page is no logo, not an error.
    let big = format!("{}\n200", "x".repeat(SI_MAX_BYTES + 1));
    assert_eq!(read(&big), Ok(String::new()));
}

#[test]
fn the_station_information_is_asked_for_at_the_port_the_broadcaster_names() {
    let url = |host, port, tls| spi_url(&server(host, port, tls));
    assert_eq!(
        url("a.example", 80, false),
        "http://a.example/radiodns/spi/3.1/SI.xml"
    );
    assert_eq!(
        url("a.example", 443, true),
        "https://a.example/radiodns/spi/3.1/SI.xml"
    );
    assert_eq!(
        url("a.example", 8080, false),
        "http://a.example:8080/radiodns/spi/3.1/SI.xml"
    );
    assert_eq!(
        url("a.example", 8443, true),
        "https://a.example:8443/radiodns/spi/3.1/SI.xml"
    );
    // TLS on the plain port is not the default port of https.
    assert_eq!(
        url("a.example", 80, true),
        "https://a.example:80/radiodns/spi/3.1/SI.xml"
    );
}

#[test]
fn only_a_real_answer_is_a_verdict_on_the_name() {
    let found = "Address:\t192.0.2.1:53\n\nx.fm.radiodns.org\tcanonical name = rdns.example.org\n";
    assert_eq!(answer(found.to_owned()), Ok(Some(found.to_owned())));
    let none = "** server can't find x.fm.radiodns.org: NXDOMAIN\n";
    assert_eq!(answer(none.to_owned()), Ok(None));
    // BusyBox says "can't find" of a server that failed too, under the server's address.
    let header = "Server:\t\t192.0.2.1\nAddress:\t192.0.2.1:53\n\n";
    for failed in ["SERVFAIL", "REFUSED"] {
        let text = format!("{header}** server can't find x.fm.radiodns.org: {failed}\n");
        assert!(answer(text).is_err(), "{failed}");
    }
    let garbled = format!("{header}*** Can't find x.fm.radiodns.org: Parse error\n");
    assert!(answer(garbled).is_err());
    let nothing = format!("{header}*** Can't find x.fm.radiodns.org: No answer\n");
    assert_eq!(answer(nothing), Ok(None));
    // No network or no resolver: try again later, do not take the station for unregistered.
    for failure in [
        "nslookup: can't resolve 'x'\n",
        "nslookup: write to '192.0.2.1': Network is unreachable\n",
        "",
        ";; connection timed out; no servers could be reached\n",
    ] {
        assert!(answer(failure.to_owned()).is_err(), "{failure:?}");
    }
}

#[test]
fn a_service_gives_its_own_128_pixel_logo() {
    let logo = "https://epg.example.org/radiodns/example_128x128.png";
    assert_eq!(
        square_logo(SMALL, "fm:5a3.5b21.09790").as_deref(),
        Some(logo)
    );
    // Bearers are matched whole: another frequency or another code is another station.
    assert_eq!(square_logo(SMALL, "fm:5a3.5b21.09770"), None);
    assert_eq!(square_logo(SMALL, "fm:5a3.5b22.09790"), None);
    assert_eq!(square_logo(SMALL, "fm:5a4.5b21.09790"), None);
    assert_eq!(
        square_logo(SMALL, "FM:5A3.5B21.09790").as_deref(),
        Some(logo)
    );
}

#[test]
fn tags_over_several_lines_in_any_order_are_read() {
    // Height, width, type, url over two lines; the logo of the service, not the provider's
    // `general` one that comes first in the file.
    assert_eq!(
        square_logo(LARGE, "fm:5a3.5c40.09070").as_deref(),
        Some("https://static.example.net/radiodns/logo/a/3_128_128.png")
    );
}

#[test]
fn a_provider_logo_is_not_a_stations() {
    // The provider has logos; this service does not carry the bearer, so there is none.
    assert!(SMALL.contains("serviceProvider"));
    assert_eq!(square_logo(SMALL, "fm:5a3.0000.00000"), None);
    let no_logo =
        "<services><service><bearer id=\"fm:5a3.1111.09000\" cost=\"30\"/></service></services>";
    assert_eq!(square_logo(no_logo, "fm:5a3.1111.09000"), None);
}

/// Tags that never end, more than a server's largest page holds, are read in one pass: reading
/// the rest of the page again from each of them would keep the player busy for minutes.
#[test]
fn a_page_of_unfinished_tags_is_read_in_one_pass() {
    let ours = "<bearer id=\"fm:5a3.1111.09000\"/>";
    for (head, unit) in [("", "<bearer "), (ours, "<multimedia ")] {
        let xml = format!("<service>{head}{}/>", unit.repeat(3_000_000 / unit.len()));
        let start = std::time::Instant::now();
        assert_eq!(square_logo(&xml, "fm:5a3.1111.09000"), None);
        assert!(
            start.elapsed().as_secs() < 10,
            "{unit}: {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn only_square_png_or_jpeg_logos_count() {
    let xml = |logos: &str| format!("<service><bearer id=\"fm:5a3.1111.09000\"/>{logos}</service>");
    let wide = "<multimedia url=\"https://x/wide.png\" width=\"320\" height=\"240\"/>";
    let svg = "<multimedia url=\"https://x/logo.svg\" mimeValue=\"image/svg+xml\" \
               width=\"128\" height=\"128\"/>";
    let big = "<multimedia url=\"https://x/big.jpg\" width=\"600\" height=\"600\"/>";
    let small = "<multimedia url=\"https://x/small.png\" mimeValue=\"image/png\" \
                 width=\"32\" height=\"32\"/>";
    assert_eq!(
        square_logo(&xml(&format!("{wide}{svg}")), "fm:5a3.1111.09000"),
        None
    );
    // Nearest to 128 pixels: 32 is 96 away, 600 is 472.
    assert_eq!(
        square_logo(&xml(&format!("{wide}{big}{small}")), "fm:5a3.1111.09000").as_deref(),
        Some("https://x/small.png")
    );
    // Not a web address.
    let local = "<multimedia url=\"file:///x.png\" width=\"128\" height=\"128\"/>";
    assert_eq!(square_logo(&xml(local), "fm:5a3.1111.09000"), None);
}

#[test]
fn a_logo_address_and_a_description_are_read_as_the_xml_means_them() {
    let xml = "<service><bearer id=\"fm:5a3.1111.09000\"/>\
               <shortDescription><![CDATA[Music <all> day & night]]></shortDescription>\
               <multimedia url=\"https://x/l?w=128&amp;h=128\" mimeValue=\"image/png\" \
               width=\"128\" height=\"128\"/>\
               </service>";
    let found = service(xml, "fm:5a3.1111.09000").unwrap();
    assert_eq!(found.logo.as_deref(), Some("https://x/l?w=128&h=128"));
    assert_eq!(
        found.about.description.as_deref(),
        Some("Music <all> day & night")
    );
}

/// A service's words are read in one pass too: elements and references that never end, more
/// than a server's largest page holds.
#[test]
fn a_page_of_unfinished_words_is_read_in_one_pass() {
    let head = "<service><bearer id=\"fm:5a3.1111.09000\"/>";
    for (open, unit, close) in [
        ("", "<genre ", "/>"),
        ("<shortDescription>", "&", "</shortDescription>"),
    ] {
        let xml = format!("{head}{open}{}{close}", unit.repeat(3_000_000 / unit.len()));
        let start = std::time::Instant::now();
        assert!(service(&xml, "fm:5a3.1111.09000").is_some());
        assert!(
            start.elapsed().as_secs() < 10,
            "{unit}: {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn control_characters_of_a_broadcaster_do_not_reach_the_screen() {
    let xml = "<service><bearer id=\"fm:5a3.1111.09000\"/>\
               <shortDescription>News&#1;and&#x7;\u{1b}music&#0;</shortDescription>\
               <genre><name>Po&#8;p</name></genre>\
               <link uri=\"https://x/&#10;a\"/><link uri=\"https://x/b\n  \"/>\
               <multimedia url=\"https://x/l.png\n\" width=\"128\" height=\"128\"/>\
               </service>";
    let found = service(xml, "fm:5a3.1111.09000").unwrap();
    // A line break before the closing quote is only how the file is laid out.
    assert_eq!(found.logo.as_deref(), Some("https://x/l.png"));
    let about = found.about;
    assert_eq!(about.description.as_deref(), Some("News and music"));
    assert_eq!(about.genres, ["Po p"]);
    assert_eq!(about.website.as_deref(), Some("https://x/b"));
}

#[test]
fn a_service_listed_for_any_frequency_is_the_stations_unless_one_names_its_own() {
    let listed = |id: &str, name: &str| {
        format!(
            "<service><bearer id=\"{id}\"/>\
             <multimedia url=\"https://x/{name}.png\" width=\"128\" height=\"128\"/></service>"
        )
    };
    let any = listed("fm:5a3.1111.*", "any");
    let bearer = "fm:5a3.1111.09000";
    let logo = |xml: &str| square_logo(xml, bearer);
    assert_eq!(logo(&any).as_deref(), Some("https://x/any.png"));
    let both = format!("{any}{}", listed(bearer, "own"));
    assert_eq!(logo(&both).as_deref(), Some("https://x/own.png"));
    // Another programme code's wildcard is not this station's.
    assert_eq!(logo(&listed("fm:5a3.2222.*", "other")), None);
}

#[test]
fn a_service_tells_what_its_broadcaster_says_of_it() {
    let found = service(SMALL, "fm:5a3.5b21.09790").unwrap();
    assert_eq!(
        found.logo.as_deref(),
        Some("https://epg.example.org/radiodns/example_128x128.png")
    );
    let about = found.about;
    // The short description, with its references read.
    assert_eq!(
        about.description.as_deref(),
        Some("Example Radio plays the music of the day & the news.")
    );
    // The first address on the web, not the mail address before it; the provider's is not used.
    assert_eq!(
        about.website.as_deref(),
        Some("https://radio.example.org/?a=1&b=2")
    );
    // The genre as text or as a name inside; commas would split a genre in two; the same genre in
    // another case is one; the provider's own genre is not the station's.
    assert_eq!(about.genres, ["Rock", "News talk"]);
    assert_eq!(about.country.as_deref(), Some("fi"));
}

#[test]
fn a_long_description_over_several_lines_is_cut_after_a_word() {
    let about = service(LARGE, "fm:5a3.5c40.09070").unwrap().about;
    let text = about.description.unwrap();
    assert!(
        text.starts_with("Example-A broadcasts across the whole of Exampleland and plays nothing")
    );
    assert!(text.ends_with('…'), "{text}");
    assert!(text.chars().count() <= 180, "{}", text.chars().count());
    assert!(!text.contains('\n') && !text.contains("  "), "{text}");
    assert_eq!(about.website, None);
    assert!(about.genres.is_empty());
    assert_eq!(about.country, None);
}

#[test]
fn a_station_the_broadcaster_does_not_list_has_no_service_and_one_with_nothing_has_nothing() {
    assert_eq!(service(SMALL, "fm:5a3.5b21.09770"), None);
    let bare = service(LARGE, "fm:5a3.5c40.09630").unwrap();
    assert!(bare.logo.is_some());
    assert_eq!(bare.about.website, None);
    let empty = "<services><service><bearer id=\"fm:1.2.3\"/><genre/>\
                 <link uri=\"ftp://x\"/></service></services>";
    assert_eq!(
        service(empty, "fm:1.2.3"),
        Some(Service {
            logo: None,
            about: About::default()
        })
    );
}

#[test]
fn xml_references_are_read_and_a_stray_ampersand_stays() {
    assert_eq!(
        unescape("a &amp; b &lt;c&gt; &quot;d&quot; &apos;e&apos;"),
        "a & b <c> \"d\" 'e'"
    );
    assert_eq!(unescape("caf&#233; &#x41;&#X42;"), "café AB");
    assert_eq!(
        unescape("fish & chips &unknown; &#999999999; &"),
        "fish & chips &unknown; &#999999999; &"
    );
}

#[test]
fn a_text_is_shortened_after_a_whole_word() {
    assert_eq!(shortened("short", 10), "short");
    assert_eq!(shortened("one two three four", 12), "one two…");
    assert_eq!(shortened("one, two, three", 10), "one, two…");
    assert_eq!(shortened("nowordbreakatall", 8), "nowordb…");
}

/// Look up the stations of a list, one `kHz PI` per line (hex PI), in `REBORN_RADIODNS_STATIONS`,
/// and report how many have a logo:
/// `REBORN_RADIODNS_STATIONS=stations.txt cargo test -p reborn-platform -- --ignored --nocapture
/// live_radiodns`. It needs `nslookup` and `curl` and the internet.
#[test]
#[ignore = "needs the internet and a list of stations"]
fn live_radiodns() {
    let Ok(file) = std::env::var("REBORN_RADIODNS_STATIONS") else {
        eprintln!("REBORN_RADIODNS_STATIONS names no file; nothing to ask");
        return;
    };
    let list = std::fs::read_to_string(file).expect("the list of stations");
    let stations: Vec<(u32, u16)> = list
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let khz = parts.next()?.parse().ok()?;
            let pi = u16::from_str_radix(parts.next()?, 16).ok()?;
            Some((khz, pi))
        })
        .collect();
    let eccs = guessed_ecc();
    let mut logos = 0;
    for &(khz, pi) in &stations {
        let found = lookup(khz, pi, &eccs);
        eprintln!("{khz} {pi:04x}: {found:?}");
        logos += usize::from(matches!(
            found,
            Ok(Found::Station(Service { logo: Some(_), .. }, _))
        ));
    }
    eprintln!("{logos} of {} stations have a logo", stations.len());
}

#[test]
fn every_country_code_of_the_standard_is_tried() {
    let codes = guessed_ecc();
    let blocks: [(u8, u8); 5] = [
        (0xa0, 0xa6),
        (0xb0, 0xb6),
        (0xd0, 0xd3),
        (0xe0, 0xe5),
        (0xf0, 0xf4),
    ];
    let all: Vec<u8> = blocks.into_iter().flat_map(|(a, z)| a..=z).collect();
    assert_eq!(codes, all);
}

#[test]
fn a_logo_is_a_picture_by_its_type_or_by_its_name() {
    let logo = |url: &str, mime: &str| {
        let xml = format!(
            "<service><bearer id=\"fm:5a3.1111.09000\"/>\
             <multimedia url=\"{url}\" {mime} width=\"128\" height=\"128\"/></service>"
        );
        square_logo(&xml, "fm:5a3.1111.09000")
    };
    for name in ["a.png", "a.JPG", "a.jpeg"] {
        assert!(logo(&format!("https://x/{name}"), "").is_some(), "{name}");
    }
    assert!(logo("https://x/logo", "mimeValue=\"image/jpeg\"").is_some());
    assert_eq!(logo("https://x/logo", "mimeValue=\"image/svg+xml\""), None);
}
