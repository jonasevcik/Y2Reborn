//! RDS: a station's name and radio text out of the tuner's raw groups.
//!
//! The kernel hands over what the tuner received (`fm/rds`: "sequence A B C D good-blocks"). At weak
//! signal blocks arrive damaged and still marked good (20 to 40 % of them on three stations of a
//! later-revision Y2), so nothing is believed once: only groups that carry the station's identity,
//! and only characters that arrived twice alike. Some stations also scroll song titles through the
//! name field, so the name shown is the one confirmed most.
//!
//! The programme type (PTY, in every group) and the programme type name (PTYN, group 10A) say what kind
//! of station it is; both are believed once heard twice alike.
//!
//! Radio text is free text and often an ad. Stations that send RT+ (AID 0x4BD7) tag which characters of
//! it are the item's title and artist; that, once confirmed, is shown in its place.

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
/// The application identification of RT+ (RadioText Plus), sent in group 3A.
const RT_PLUS: u16 = 0x4bd7;
/// RT+ content types: the item's title and its artist.
const TITLE: u8 = 1;
const ARTIST: u8 = 4;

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
    rt_plus: RtPlus,
    kind: Kind,
    kind_name: KindName,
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
    /// The song the station tags in its radio text (RT+): its title and, mostly, its artist. Only
    /// while the station says the item runs, and only with tags confirmed for this very text.
    pub fn song(&self) -> Option<(String, Option<String>)> {
        let text = &self.text;
        let tags = self.rt_plus.confirmed(text.epoch)?;
        if text.raw_epoch != text.epoch {
            return None;
        }
        let part = |range: Option<(usize, usize)>| {
            let (start, length) = range?;
            let part = decode(text.raw.get(start..start + length)?);
            (!part.is_empty()).then_some(part)
        };
        Some((part(tags.title)?, part(tags.artist)))
    }
    /// What to show of the station: "Artist – Title" from RT+, else its radio text.
    pub fn line(&self) -> Option<String> {
        match self.song() {
            Some((title, Some(artist))) => Some(format!("{artist} – {title}")),
            Some((title, None)) => Some(title),
            None => self.text().map(str::to_owned),
        }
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
    /// The programme type (PTY) the station sends, 1 to 31 (0 is "none"), once heard twice in a row.
    /// Which list names it depends on the country (`fm_info::pty_name`).
    pub fn pty(&self) -> Option<u8> {
        self.kind.sure.filter(|&pty| pty != 0)
    }
    /// The programme type name (PTYN) the station sends: a finer description than the type
    /// ("Jazz Rock").
    pub fn pty_name(&self) -> Option<&str> {
        self.kind_name.shown.as_deref()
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
                self.rt_plus = RtPlus::default();
                self.kind = Kind::default();
                self.kind_name = KindName::default();
            }
            Check::Same => {}
        }
        if group.good & B == 0 {
            return;
        }
        let version_b = b & 0x0800 != 0;
        // Bits 9 to 5 of block B, in every group.
        self.kind.heard((b >> 5 & 0x1f) as u8);
        match b >> 12 {
            0 if group.good & D != 0 => self.name.segment(usize::from(b & 3), d),
            // 1A, variant 0 (bits 14 to 12 of block C; bit 15 is the linkage actuator): the extended
            // country code in the low byte of block C.
            1 if !version_b && group.good & C != 0 && (c >> 12) & 7 == 0 => {
                self.country.heard(c as u8)
            }
            // 10A: the programme type name, two characters in each of blocks C and D, two segments.
            10 if !version_b && group.good & (C | D) == C | D && !self.rt_plus.carried_by(b) => {
                self.kind_name
                    .segment(b & 0x10 != 0, usize::from(b & 1), [c, d])
            }
            // 3A naming the group type that carries RT+.
            3 if !version_b && group.good & D != 0 && d == RT_PLUS => {
                self.rt_plus.announced(b as u8 & 0x1f)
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
            // The group type 3A announced: B bits 4 to 0 are the item toggle and running flags and
            // the top of the first content type.
            _ if group.good & (C | D) == C | D && self.rt_plus.carried_by(b) => {
                self.rt_plus.tags(Tags::of(b, c, d), self.text.epoch)
            }
            _ => {}
        }
    }
}

/// RT+: which characters of the radio text are the title and the artist of the item that runs.
#[derive(Debug, Default)]
struct RtPlus {
    /// The group type (type and version, 5 bits) the station announced, and one heard before it.
    group: Option<u8>,
    candidate: Option<u8>,
    /// The last tags, and those heard twice alike for the text of this epoch.
    last: Option<Tags>,
    sure: Option<Tags>,
    /// Confirmed tags marked other characters than the confirmed ones before them, for the same
    /// text: the station moved on to the next item and its new text is not here yet, so these
    /// would cut the old one. Nothing is read from RT+ until the text changes.
    held: bool,
    epoch: u32,
}

/// One tag group: a (start, length) range of the radio text for each kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tags {
    running: bool,
    title: Option<(usize, usize)>,
    artist: Option<(usize, usize)>,
}

impl Tags {
    /// Neither a title nor an artist is tagged.
    fn empty(&self) -> bool {
        self.title.is_none() && self.artist.is_none()
    }
    /// Block B bit 3: item running; bits 2 to 0 and block C bits 15 to 13: first content type;
    /// C 12 to 7 and 6 to 1: its start and length - 1; C 0 and D 15 to 11: second type; D 10 to 5
    /// and 4 to 0: its start and length - 1. The toggle (B bit 4) is not needed.
    fn of(b: u16, c: u16, d: u16) -> Self {
        let first = (((b & 7) << 3 | c >> 13) as u8, c >> 7 & 63, c >> 1 & 63);
        let second = (((c & 1) << 5 | d >> 11) as u8, d >> 5 & 63, d & 31);
        let mut tags = Self {
            running: b & 8 != 0,
            title: None,
            artist: None,
        };
        for (kind, start, length) in [first, second] {
            let range = Some((usize::from(start), usize::from(length) + 1));
            match kind {
                TITLE => tags.title = range,
                ARTIST => tags.artist = range,
                _ => {}
            }
        }
        tags
    }
}

impl RtPlus {
    /// The announcement counts once two in a row agree.
    fn announced(&mut self, code: u8) {
        if self.candidate == Some(code) {
            self.group = Some(code);
        }
        self.candidate = Some(code);
    }
    /// Is the group with this block B the one the station announced?
    fn carried_by(&self, b: u16) -> bool {
        self.group == Some((b >> 11) as u8)
    }
    /// Tags count once two in a row are alike, and only for the text they were heard with: a new
    /// text (another epoch) starts over.
    fn tags(&mut self, tags: Tags, epoch: u32) {
        if self.epoch != epoch {
            self.epoch = epoch;
            self.last = None;
            self.sure = None;
            self.held = false;
        }
        // A group that tags neither (a station's name or homepage) says nothing of the song.
        if tags.running && tags.empty() {
            return;
        }
        if self.last == Some(tags) {
            // Whether the item runs may change as it likes; where its words are may not.
            let moved =
                |old: Tags| !old.empty() && (old.title != tags.title || old.artist != tags.artist);
            self.held |= self.sure.is_some_and(moved);
            self.sure = Some(tags);
        }
        self.last = Some(tags);
    }
    /// The confirmed tags of a running item for the text of this epoch.
    fn confirmed(&self, epoch: u32) -> Option<Tags> {
        self.sure
            .filter(|t| t.running && self.epoch == epoch && !self.held)
    }
}

/// The programme type: believed once heard twice in a row.
#[derive(Debug, Default)]
struct Kind {
    last: Option<u8>,
    sure: Option<u8>,
}

impl Kind {
    fn heard(&mut self, pty: u8) {
        if self.last == Some(pty) {
            self.sure = Some(pty);
        }
        self.last = Some(pty);
    }
}

/// The programme type name: eight characters, two segments of two blocks each, with an A/B flag the
/// station flips when the name changes.
#[derive(Debug, Default)]
struct KindName {
    flag: Option<bool>,
    heard: [Option<[u16; 2]>; 2],
    sure: [Option<[u16; 2]>; 2],
    shown: Option<String>,
}

impl KindName {
    fn segment(&mut self, flag: bool, at: usize, pair: [u16; 2]) {
        if self.flag.is_some_and(|old| old != flag) {
            *self = Self::default();
        }
        self.flag = Some(flag);
        self.sure[at] = (self.heard[at] == Some(pair)).then_some(pair);
        self.heard[at] = Some(pair);
        let [Some(first), Some(second)] = self.sure else {
            return;
        };
        let bytes: Vec<u8> = first
            .iter()
            .chain(&second)
            .flat_map(|block| block.to_be_bytes())
            .collect();
        let name = decode(&bytes);
        self.shown = (name.chars().filter(|c| c.is_alphanumeric()).count() >= 2).then_some(name);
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
    /// The shown text as received (blanks kept: RT+ counts characters), and the epoch it is of.
    raw: Vec<u8>,
    raw_epoch: u32,
    /// Counts the starts over, so what refers to an older text can be told.
    epoch: u32,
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
                self.epoch = self.epoch.wrapping_add(1);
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
        self.epoch = self.epoch.wrapping_add(1);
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
        self.raw = bytes;
        self.raw_epoch = self.epoch;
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
