//! RDS: a station's name and radio text out of the tuner's raw groups.
//!
//! The kernel hands over what the tuner received (`fm/rds`: "sequence A B C D good-blocks"). At weak
//! signal blocks arrive damaged and still marked good (20 to 40 % of them on three stations of a
//! later-revision Y2), so nothing is believed once: only groups that carry the station's identity,
//! and only characters that arrived twice alike. Some stations also scroll song titles through the
//! name field, so the name shown is the one confirmed most.

/// One received group: four 16-bit blocks, and which of them passed their check (A 8 … D 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group {
    pub sequence: u32,
    pub blocks: [u16; 4],
    pub good: u8,
}

const A: u8 = 8;
const B: u8 = 4;
const C: u8 = 2;
const D: u8 = 1;
/// A name heard in an earlier session counts as confirmed this often.
const REMEMBERED: u32 = 3;
/// Names told apart at a time (a scrolling station sends many).
const NAMES: usize = 24;

/// The lines of `fm/rds`.
pub fn parse(text: &str) -> Vec<Group> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let sequence = parts.next()?.parse().ok()?;
            let mut blocks = [0; 4];
            for block in &mut blocks {
                *block = u16::from_str_radix(parts.next()?, 16).ok()?;
            }
            let good = u8::from_str_radix(parts.next()?, 16).ok()?;
            Some(Group {
                sequence,
                blocks,
                good,
            })
        })
        .collect()
}

/// What one station has told so far. A new station needs a new decoder.
#[derive(Debug, Default)]
pub struct Decoder {
    /// The first sequence number not yet read.
    next: u32,
    identity: Identity,
    country: Country,
    name: Name,
    text: Text,
}

impl Decoder {
    /// A decoder for a station whose name is already known.
    pub fn knowing(name: Option<&str>) -> Self {
        let mut decoder = Self::default();
        if let Some(name) = name {
            decoder.name.counted.push((name.to_owned(), REMEMBERED));
            decoder.name.shown = Some(name.to_owned());
        }
        decoder
    }
    /// Leave out everything received up to now (it may be the station before).
    pub fn skip(&mut self, groups: &[Group]) {
        if let Some(last) = groups.last() {
            self.next = last.sequence.wrapping_add(1);
        }
    }
    /// Take in the groups not seen yet; true when there was one.
    pub fn feed(&mut self, groups: &[Group]) -> bool {
        let mut new = false;
        for group in groups {
            if group.sequence < self.next {
                continue;
            }
            self.next = group.sequence.wrapping_add(1);
            self.group(group);
            new = true;
        }
        new
    }
    pub fn name(&self) -> Option<&str> {
        self.name.shown.as_deref()
    }
    pub fn text(&self) -> Option<&str> {
        self.text.shown.as_deref()
    }
    /// The station's programme identification (PI), once it arrived twice in a row.
    pub fn pi(&self) -> Option<u16> {
        self.identity.station
    }
    /// The extended country code (ECC) the station sends in group 1A, once heard twice alike.
    /// Few stations send it: a station that does not has none.
    pub fn ecc(&self) -> Option<u8> {
        self.country.sure
    }
    fn group(&mut self, group: &Group) {
        let [a, b, c, d] = group.blocks;
        if group.good & A == 0 {
            return;
        }
        match self.identity.check(a) {
            Check::Other => return,
            Check::Changed => {
                self.country = Country::default();
                self.name = Name::default();
                self.text = Text::default();
            }
            Check::Same => {}
        }
        if group.good & B == 0 {
            return;
        }
        let version_b = b & 0x0800 != 0;
        match b >> 12 {
            0 if group.good & D != 0 => self.name.segment(usize::from(b & 3), d),
            // 1A, variant 0 (bits 14 to 12 of block C; bit 15 is the linkage actuator): the extended
            // country code in the low byte of block C.
            1 if !version_b && group.good & C != 0 && (c >> 12) & 7 == 0 => {
                self.country.heard(c as u8)
            }
            2 => {
                let flag = b & 0x10 != 0;
                let segment = usize::from(b & 0xf);
                if version_b && group.good & D != 0 {
                    self.text.segment(flag, segment, &d.to_be_bytes());
                } else if !version_b && group.good & (C | D) == C | D {
                    let [c0, c1] = c.to_be_bytes();
                    let [d0, d1] = d.to_be_bytes();
                    self.text.segment(flag, segment, &[c0, c1, d0, d1]);
                }
            }
            _ => {}
        }
    }
}

/// The extended country code: 0 means the station has not set it.
#[derive(Debug, Default)]
struct Country {
    last: Option<u8>,
    sure: Option<u8>,
}

impl Country {
    fn heard(&mut self, ecc: u8) {
        if ecc != 0 && self.last == Some(ecc) {
            self.sure = Some(ecc);
        }
        self.last = Some(ecc);
    }
}

enum Check {
    Same,
    /// Another station answers on this frequency now.
    Changed,
    /// Not (yet) the station's identity: the group is dropped.
    Other,
}

/// The programme identification of block A: taken once it arrives twice in a row, given up for
/// another only after four in a row.
#[derive(Debug, Default)]
struct Identity {
    station: Option<u16>,
    other: u16,
    times: u8,
}

impl Identity {
    fn check(&mut self, code: u16) -> Check {
        if self.station == Some(code) {
            self.times = 0;
            return Check::Same;
        }
        self.times = if self.other == code {
            self.times.saturating_add(1)
        } else {
            1
        };
        self.other = code;
        let needed = if self.station.is_some() { 4 } else { 2 };
        if self.times < needed {
            return Check::Other;
        }
        self.times = 0;
        match self.station.replace(code) {
            Some(_) => Check::Changed,
            None => Check::Same,
        }
    }
}

/// The eight characters of the name, two per group.
#[derive(Debug, Default)]
struct Name {
    heard: [Option<u16>; 4],
    sure: [Option<u16>; 4],
    counted: Vec<(String, u32)>,
    shown: Option<String>,
}

impl Name {
    fn segment(&mut self, at: usize, pair: u16) {
        self.sure[at] = (self.heard[at] == Some(pair)).then_some(pair);
        self.heard[at] = Some(pair);
        if at != 3 {
            return;
        }
        let [Some(a), Some(b), Some(c), Some(d)] = self.sure else {
            return;
        };
        let bytes: Vec<u8> = [a, b, c, d].iter().flat_map(|p| p.to_be_bytes()).collect();
        self.count(decode(&bytes));
    }
    fn count(&mut self, name: String) {
        // Scrolled text passes through dashes and single letters.
        if name.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
            return;
        }
        let at = match self.counted.iter().position(|(n, _)| *n == name) {
            Some(at) => at,
            None => {
                if self.counted.len() >= NAMES {
                    self.forget_one();
                }
                self.counted.push((name, 0));
                self.counted.len() - 1
            }
        };
        self.counted[at].1 = self.counted[at].1.saturating_add(1);
        let (name, times) = &self.counted[at];
        let held = self
            .counted
            .iter()
            .find(|(n, _)| Some(n) == self.shown.as_ref());
        // A rival takes over only when clearly ahead, so two names that take turns do not flip.
        let enough = match held {
            Some((_, held)) => *times >= held.saturating_mul(2).saturating_add(2),
            None => *times >= 2,
        };
        if enough {
            self.shown = Some(name.clone());
        }
    }
    /// Room for another name: the oldest of those heard least goes, never the one shown.
    fn forget_one(&mut self) {
        let shown = self.shown.as_ref();
        let least = self
            .counted
            .iter()
            .enumerate()
            .filter(|(_, (name, _))| Some(name) != shown)
            .min_by_key(|(_, (_, times))| *times)
            .map(|(at, _)| at);
        if let Some(at) = least {
            self.counted.remove(at);
        }
    }
}

/// Radio text: up to sixteen segments of four (or two) characters.
#[derive(Debug, Default)]
struct Text {
    /// The A/B flag a station flips for a new text, and the characters per segment.
    form: Option<(bool, usize)>,
    /// Another form the last group claimed.
    claimed: Option<(bool, usize)>,
    heard: [Option<[u8; 4]>; 16],
    sure: [Option<[u8; 4]>; 16],
    /// The highest segment confirmed.
    last: usize,
    shown: Option<String>,
}

impl Text {
    fn segment(&mut self, flag: bool, at: usize, characters: &[u8]) {
        let form = (flag, characters.len());
        if self.form != Some(form) {
            // A damaged group can claim another form: believed once the next one does too.
            if self.form.is_some() && self.claimed.replace(form) != Some(form) {
                return;
            }
            self.restart(form);
        }
        self.claimed = None;
        let mut part = [0; 4];
        part[..characters.len()].copy_from_slice(characters);
        if self.heard[at] == Some(part) {
            // A confirmed segment that changes without the flag: a new text all the same.
            if self.sure[at].is_some_and(|old| old != part) {
                self.sure = [None; 16];
                self.last = 0;
            }
            self.sure[at] = Some(part);
            self.last = self.last.max(at);
        }
        self.heard[at] = Some(part);
        self.assemble(at);
    }
    fn restart(&mut self, form: (bool, usize)) {
        self.form = Some(form);
        self.heard = [None; 16];
        self.sure = [None; 16];
        self.last = 0;
    }
    /// Whole once a carriage return ends it, or the station starts over (segment 0 after a later
    /// one) with no gap among the confirmed segments. Segment 0 confirmed first is only the
    /// beginning of a text, not all of it.
    fn assemble(&mut self, at: usize) {
        let mut bytes = vec![];
        let mut segments = 0;
        let width = self.form.map_or(4, |(_, width)| width);
        for part in self.sure.iter().map_while(|p| p.as_ref()) {
            bytes.extend_from_slice(&part[..width]);
            segments += 1;
        }
        let end = bytes.iter().position(|&b| b == b'\r');
        let started_over = at == 0 && self.last > 0;
        let complete = segments > self.last && (started_over || segments == 16);
        if end.is_none() && !complete {
            return;
        }
        bytes.truncate(end.unwrap_or(bytes.len()));
        let text = decode(&bytes);
        self.shown = (!text.is_empty()).then_some(text);
    }
}

/// The RDS character set (IEC 62106 table E.1) from 0x80 on; below it is ASCII in practice.
const HIGH: &str = "áàéèíìóòúùÑÇŞß¡Ĳâäêëîïôöûüñçşǧıĳªα©‰Ǧěňőπ€£$←↑→↓º¹²³±İńűµ¿÷°¼½¾§\
                    ÁÀÉÈÍÌÓÒÚÙŘČŠŽÐĿÂÄÊËÎÏÔÖÛÜřčšžđŀÃÅÆŒŷÝÕØÞŊŔĆŚŹŦðãåæœŵýõøþŋŕćśźŧ";

/// Characters with runs of blanks (and control codes) made one space, and none at the ends.
fn decode(bytes: &[u8]) -> String {
    let characters: String = bytes
        .iter()
        .map(|&b| match b {
            0x20..=0x7e => char::from(b),
            0x80.. => HIGH.chars().nth(usize::from(b - 0x80)).unwrap_or(' '),
            _ => ' ',
        })
        .collect();
    characters.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
#[path = "rds_tests.rs"]
mod tests;
