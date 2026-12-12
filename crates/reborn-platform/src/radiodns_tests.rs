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
        let found = logo(khz, pi, &eccs);
        eprintln!("{khz} {pi:04x}: {found:?}");
        logos += usize::from(matches!(found, Ok(Found::Logo(..))));
    }
    eprintln!("{logos} of {} stations have a logo", stations.len());
}
