//! RadioDNS: a station's logo from its broadcaster, found by what RDS gives.
//!
//! A station on `khz` with programme identification `pi` and country code `gcc` (the first nibble
//! of the PI and the extended country code, `de0` for Germany) is looked up in three steps:
//!
//! 1. `CNAME <khz/10 in five digits>.<pi>.<gcc>.fm.radiodns.org` names the broadcaster's host,
//! 2. `SRV _radiospi._tcp.<host>` names a server of its station information that requires TLS,
//!    `SRV _radioepg._tcp.<host>` one that does not (both are asked, the TLS one first),
//! 3. `<server>/radiodns/spi/3.1/SI.xml` lists its services; the one with the bearer
//!    `fm:<gcc>.<pi>.<khz/10>` carries its logos, square ones among them. The next server is asked
//!    when one does not answer or has no logo for the station.
//!
//! The DNS questions go to the system's `nslookup` (the player has no resolver library for
//! CNAME or SRV), the download to the same `curl` the radio directory uses. Everything here blocks
//! and belongs in a worker thread.
use crate::radio;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Station information larger than this is not read (a national broadcaster's, with a hundred
/// services, is 240 kB).
const SI_MAX_BYTES: usize = 600_000;
/// A name server or a station information server that takes longer is given up on.
const STEP_TIMEOUT: Duration = Duration::from_secs(12);
/// The logo is the square one closest to this many pixels (the list shows 38, Now Playing 176).
const LOGO_SIDE: u32 = 128;
/// Where a country code is not known, every code of the standard is tried (most stations send none).
/// A wrong guess is only a name that does not exist: frequency, programme code and country together
/// name one station in the world.
pub fn guessed_ecc() -> Vec<u8> {
    // The standard assigns the extended country codes in blocks A, B, D, E and F by region; the second
    // digit counts up from 0.
    [(0xa, 6), (0xb, 6), (0xd, 3), (0xe, 5), (0xf, 4)]
        .into_iter()
        .flat_map(|(block, last)| (0..=last).map(move |n| block << 4 | n))
        .collect()
}

/// "de0": the first nibble of the PI and the extended country code.
pub fn country(pi: u16, ecc: u8) -> String {
    format!("{:x}{ecc:02x}", pi >> 12)
}

/// The frequency as RadioDNS writes it: tens of kHz, five digits ("09790").
fn frequency(khz: u32) -> String {
    format!("{:05}", khz / 10)
}

/// The name that holds a station's broadcaster.
pub fn fqdn(khz: u32, pi: u16, country: &str) -> String {
    format!("{}.{pi:04x}.{country}.fm.radiodns.org", frequency(khz))
}

/// The station as the bearer of its service (`fm:de0.d5a1.09790`).
fn bearer(khz: u32, pi: u16, country: &str) -> String {
    format!("fm:{country}.{pi:04x}.{}", frequency(khz))
}

/// What came of looking a station up.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    /// Its logo, and the country code that found it.
    Logo(String, u8),
    /// The broadcaster is registered; its information has no square logo for the station.
    NoLogo,
    /// No broadcaster registered under any country code tried.
    Unknown,
}

/// Look a station up. `eccs`: the country codes to try, the likeliest first. An error is a network
/// that did not answer (try again later); `Found::Unknown` is an answer.
pub fn logo(khz: u32, pi: u16, eccs: &[u8]) -> Result<Found, String> {
    let mut registered = false;
    for &ecc in eccs {
        let country = country(pi, ecc);
        let Some(host) = canonical_name(&fqdn(khz, pi, &country))? else {
            continue;
        };
        registered = true;
        let servers = spi_servers(&host)?;
        if servers.is_empty() {
            continue;
        }
        let bearer = bearer(khz, pi, &country);
        let first = first_logo(&servers, &bearer, |s| service_information(&spi_url(s)))?;
        return Ok(match first {
            Some(logo) => Found::Logo(logo, ecc),
            None => Found::NoLogo,
        });
    }
    Ok(if registered {
        Found::NoLogo
    } else {
        Found::Unknown
    })
}

/// `nslookup`'s answer, or `None` when the name does not exist.
fn nslookup(kind: &str, name: &str) -> Result<Option<String>, String> {
    let mut child = Command::new("nslookup")
        .arg(format!("-type={kind}"))
        .arg(name)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("nslookup unavailable: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < STEP_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the name server did not answer".into());
            }
        }
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    answer(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What `nslookup` printed: an answer, no such name, or no verdict.
fn answer(text: String) -> Result<Option<String>, String> {
    // A name that does not exist and a server that could not be reached both end the command
    // without an answer; only the second is worth another try later.
    // ("can't find" also opens a server's failure, SERVFAIL or REFUSED: no verdict.)
    if text.contains("NXDOMAIN") || text.contains("No answer") {
        return Ok(None);
    }
    if text.contains("connection timed out") || text.contains("no servers could be reached") {
        return Err("the name server did not answer".into());
    }
    // Anything else that is no answer (a resolver error, no route) is no verdict on the name.
    let lower = text.to_ascii_lowercase();
    // (An "Address:" line says nothing: every output names the server asked that way.)
    if lower.contains("canonical name") || lower.contains("service =") {
        Ok(Some(text))
    } else {
        Err("the name server gave no usable answer".into())
    }
}

fn canonical_name(name: &str) -> Result<Option<String>, String> {
    Ok(nslookup("CNAME", name)?.and_then(|text| parse_canonical(&text)))
}

/// A server of the broadcaster's station information.
#[derive(Debug, PartialEq, Eq)]
pub struct SpiServer {
    host: String,
    port: u16,
    /// It is asked over HTTPS.
    tls: bool,
}

/// The servers to ask for the station information, the one that requires TLS first: what
/// `nslookup` printed for the broadcaster's `_radiospi._tcp` (HTTPS) and `_radioepg._tcp` (HTTP,
/// or HTTPS on port 443) names, `None` for a name that does not exist. One server is not asked twice.
fn spi_candidates(radiospi: Option<&str>, radioepg: Option<&str>) -> Vec<SpiServer> {
    let tls = radiospi
        .and_then(parse_service)
        .map(|(host, port)| SpiServer {
            host,
            port,
            tls: true,
        });
    let plain = radioepg
        .and_then(parse_service)
        .map(|(host, port)| SpiServer {
            host,
            port,
            tls: port == 443,
        })
        .filter(|plain| tls.as_ref() != Some(plain));
    tls.into_iter().chain(plain).collect()
}

/// The servers of a broadcaster. A name server that fails on one of the two names does not hide
/// the other's servers; only when it leaves nobody to ask is that an error to try again later.
fn spi_servers(host: &str) -> Result<Vec<SpiServer>, String> {
    let ask = |service: &str| nslookup("SRV", &format!("{service}.{host}"));
    spi_from(ask("_radiospi._tcp"), ask("_radioepg._tcp"))
}

fn spi_from(
    radiospi: Result<Option<String>, String>,
    radioepg: Result<Option<String>, String>,
) -> Result<Vec<SpiServer>, String> {
    let servers = spi_candidates(
        radiospi.as_ref().ok().and_then(|t| t.as_deref()),
        radioepg.as_ref().ok().and_then(|t| t.as_deref()),
    );
    match (servers.is_empty(), radiospi.err().or(radioepg.err())) {
        (true, Some(e)) => Err(e),
        _ => Ok(servers),
    }
}

/// The first logo the servers give, asked in order through `fetch` (the station information of a
/// server, or why not). A server that does not answer, or whose information has no logo for the
/// station, leaves the next to try. With no logo anywhere, a server that failed makes it an error
/// to try again soon (another's answer does not settle what the failed one would have said).
fn first_logo(
    servers: &[SpiServer],
    bearer: &str,
    mut fetch: impl FnMut(&SpiServer) -> Result<String, String>,
) -> Result<Option<String>, String> {
    let mut failure = None;
    for server in servers {
        match fetch(server) {
            Ok(xml) => {
                if let Some(logo) = square_logo(&xml, bearer) {
                    return Ok(Some(logo));
                }
            }
            Err(e) => failure = Some(e),
        }
    }
    failure.map_or(Ok(None), Err)
}

/// Where a server keeps the station information (the port is left out when it is the scheme's).
fn spi_url(server: &SpiServer) -> String {
    let SpiServer { host, port, tls } = server;
    let scheme = if *tls { "https" } else { "http" };
    let default = if *tls { 443 } else { 80 };
    if *port == default {
        format!("{scheme}://{host}/radiodns/spi/3.1/SI.xml")
    } else {
        format!("{scheme}://{host}:{port}/radiodns/spi/3.1/SI.xml")
    }
}

/// "…\tcanonical name = rdns.example.org" -> "rdns.example.org".
fn parse_canonical(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let name = line.split("canonical name =").nth(1)?;
        let name = name.trim().trim_end_matches('.');
        (!name.is_empty()).then(|| name.to_owned())
    })
}

/// "…\tservice = 0 100 80 epg.example.org" -> ("epg.example.org", 80): the lowest priority's.
fn parse_service(text: &str) -> Option<(String, u16)> {
    text.lines()
        .filter_map(|line| {
            let record = line.split("service =").nth(1)?;
            let mut parts = record.split_whitespace();
            let priority: u32 = parts.next()?.parse().ok()?;
            let _weight = parts.next()?;
            let port: u16 = parts.next()?.parse().ok()?;
            let host = parts.next()?.trim_end_matches('.');
            (!host.is_empty() && host != ".").then(|| (priority, host.to_owned(), port))
        })
        .min_by_key(|(priority, _, _)| *priority)
        .map(|(_, host, port)| (host, port))
}

fn service_information(url: &str) -> Result<String, String> {
    // The HTTP status follows the page on a line of its own: curl's `--fail` would not tell a page
    // that is not there from a server that is busy.
    let output = radio::curl_command()
        .args(["--connect-timeout", "8", "--max-time", "20"])
        .args(["--write-out", "\n%{http_code}"])
        .args(["--max-filesize", &SI_MAX_BYTES.to_string(), "--", url])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("network tool unavailable: {e}"))?;
    // A page that is too big (curl 63) is the broadcaster's answer, not a network failure: no logo.
    if output.status.code() == Some(63) {
        return Ok(String::new());
    }
    if !output.status.success() {
        return Err("station information not available".into());
    }
    page(&output.stdout)
}

/// The page of a curl answer that ends with its HTTP status line. A page that is not there (404),
/// refused, moved or too big is the broadcaster's answer: no logo, asked again after the pause. A
/// server that is busy or failing (408, 429, 5xx) or sends no status is no answer: try again soon.
fn page(answer: &[u8]) -> Result<String, String> {
    let at = answer.iter().rposition(|b| *b == b'\n').unwrap_or(0);
    let (body, status) = answer.split_at(at);
    let status: u16 = String::from_utf8_lossy(status).trim().parse().unwrap_or(0);
    match status {
        200..=299 if body.len() <= SI_MAX_BYTES => Ok(String::from_utf8_lossy(body).into_owned()),
        0 | 408 | 429 | 500..=599 => {
            Err(format!("station information not available (HTTP {status})"))
        }
        _ => Ok(String::new()),
    }
}

/// The attributes of one tag, in any order and over any number of lines.
fn attributes(tag: &str) -> Vec<(&str, &str)> {
    let mut found = vec![];
    let mut rest = tag;
    while let Some(at) = rest.find('=') {
        let name = rest[..at]
            .rsplit(|c: char| c.is_whitespace() || c == '<')
            .next()
            .unwrap_or_default();
        let after = &rest[at + 1..];
        let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            rest = after;
            continue;
        };
        let value = &after[1..];
        let Some(end) = value.find(quote) else {
            break;
        };
        found.push((name, &value[..end]));
        rest = &value[end + 1..];
    }
    found
}

fn attribute<'a>(attributes: &[(&str, &'a str)], name: &str) -> Option<&'a str> {
    attributes.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

/// The tags of one name (`bearer`, `multimedia`) in a piece of XML, each as its attributes.
fn tags<'a>(xml: &'a str, name: &'a str) -> impl Iterator<Item = Vec<(&'a str, &'a str)>> {
    let open = format!("<{name}");
    let mut rest = xml;
    std::iter::from_fn(move || loop {
        let at = rest.find(&open)?;
        let tag = &rest[at..];
        rest = &tag[open.len()..];
        // `<bearer` but not `<bearers`, `<multimediaGroup`.
        if !tag[open.len()..].starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
            continue;
        }
        // A tag ends at its `>`; one that has none ends where the next begins (no tag holds a
        // raw `<`), so unfinished tags are not each read to the end of the page.
        let end = tag[1..].find(['<', '>']).map_or(tag.len(), |at| at + 1);
        return Some(attributes(&tag[..end]));
    })
}

/// The square PNG or JPEG logo, nearest `LOGO_SIDE`, of the service that has the bearer. A
/// provider's logo (outside any service of the bearer) is not the station's and is not used.
pub fn square_logo(xml: &str, bearer: &str) -> Option<String> {
    let mut rest = xml;
    // Services are `<service>` (not `<services>`, `<serviceProvider>`).
    while let Some(at) = rest.find("<service") {
        let block = &rest[at..];
        let after = &block["<service".len()..];
        if !after.starts_with(|c: char| c.is_whitespace() || c == '>') {
            rest = after;
            continue;
        }
        let end = block.find("</service>").unwrap_or(block.len());
        let service = &block[..end];
        rest = &block[end..];
        let has_bearer = tags(service, "bearer")
            .any(|a| attribute(&a, "id").is_some_and(|id| id.eq_ignore_ascii_case(bearer)));
        if !has_bearer {
            continue;
        }
        return tags(service, "multimedia")
            .filter_map(|a| {
                let url = attribute(&a, "url")?;
                let width: u32 = attribute(&a, "width")?.parse().ok()?;
                let height: u32 = attribute(&a, "height")?.parse().ok()?;
                let mime = attribute(&a, "mimeValue").unwrap_or_default();
                let lower = url.to_ascii_lowercase();
                let picture = matches!(mime, "image/png" | "image/jpeg")
                    || lower.ends_with(".png")
                    || lower.ends_with(".jpg")
                    || lower.ends_with(".jpeg");
                (width == height && picture && url.starts_with("http"))
                    .then(|| (width.abs_diff(LOGO_SIDE), url.to_owned()))
            })
            .min_by_key(|(distance, _)| *distance)
            .map(|(_, url)| url);
    }
    None
}

#[cfg(test)]
#[path = "radiodns_tests.rs"]
mod tests;
