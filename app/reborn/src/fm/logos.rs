//! FM station logos: what RDS says about a station (its programme code and, now and then, its
//! country) is the question to its broadcaster (`reborn_platform::radiodns`), whose answer is a
//! picture address. The owner's own pictures (`reborn_platform::fm_logos`) come first. A station
//! carries the address as its logo, so the lists, Now Playing and the cache treat it like the
//! logo of an internet station.
use super::*;
use reborn_platform::fm::StationId;
use reborn_platform::radiodns::{self, Found};

/// A lookup runs in its worker; its answer arrives here.
pub(super) struct Lookup {
    khz: u32,
    pi: u16,
    answer: Receiver<Result<Found, String>>,
}

/// A lookup that failed on the network is tried again after this long (not after days).
const NETWORK_RETRY_SECONDS: u64 = 10 * 60;

fn seconds_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Take in the code a tuned station sends; true when something worth saving changed. Another
/// code than the one known for the frequency means another station: its logo is not this one's.
fn note_code(saved: &mut fm::Saved, khz: u32, pi: u16, ecc: Option<u8>) -> bool {
    let mut changed = false;
    if saved.ids.get(&khz).is_none_or(|id| id.pi != pi) {
        saved.programme.remove(&khz);
        saved.ids.insert(
            khz,
            StationId {
                pi,
                ..StationId::default()
            },
        );
        changed = true;
    }
    if let Some(ecc) = ecc {
        if let Some(id) = saved.ids.get_mut(&khz) {
            changed |= id.ecc.replace(ecc) != Some(ecc);
        }
        changed |= saved.ecc.insert((pi >> 12) as u8, ecc) != Some(ecc);
    }
    changed
}

/// The country codes to ask under, the likeliest first: the one the station sent, the one other
/// stations of its first code digit sent, then all of the standard's.
fn country_codes(saved: &fm::Saved, pi: u16, own: Option<u8>) -> Vec<u8> {
    let mut codes: Vec<u8> = own
        .into_iter()
        .chain(saved.ecc.get(&((pi >> 12) as u8)).copied())
        .collect();
    for guess in radiodns::guessed_ecc() {
        if !codes.contains(&guess) {
            codes.push(guess);
        }
    }
    codes
}

/// The station's broadcaster is to be asked: it has a code, nobody asked for the interval of its
/// answer (3 days without a logo, a month with one), and the owner has not put a picture of their
/// own there. (With their picture the broadcaster is asked once, for what it says about the
/// station, and not again: its words may be a month old, the owner's picture is not asked about.)
fn lookup_due(saved: &fm::Saved, khz: u32, now: u64) -> Option<u16> {
    let id = saved.ids.get(&khz)?;
    let own = saved.own.contains_key(&khz) && id.about.is_some();
    (id.wants_lookup(now) && !own).then_some(id.pi)
}

/// Keep what a lookup found. The station may have changed under it: only its own code counts.
fn lookup_done(
    saved: &mut fm::Saved,
    khz: u32,
    pi: u16,
    found: &Result<Found, String>,
    now: u64,
) -> bool {
    let Some(id) = saved.ids.get_mut(&khz).filter(|id| id.pi == pi) else {
        return false;
    };
    match found {
        Ok(Found::Station(service, ecc)) => {
            // A logo already held stays when the broadcaster has none for the station today.
            if service.logo.is_some() {
                id.logo.clone_from(&service.logo);
            }
            id.about = Some(service.about.clone());
            id.tried = now.max(1);
            // What the station itself sent stands over what found its broadcaster.
            id.ecc.get_or_insert(*ecc);
            saved.ecc.insert((pi >> 12) as u8, *ecc);
        }
        // A logo already held stays: a broadcaster whose information is empty for a day is not a
        // station without a logo. It is asked again when its interval is up.
        Ok(Found::Empty | Found::Unknown) => {
            id.about.get_or_insert_with(Default::default);
            id.tried = now.max(1);
        }
        // The network failed: soon again, not in days or weeks.
        Err(_) => {
            id.tried = now.saturating_sub(id.retry_interval()) + NETWORK_RETRY_SECONDS;
        }
    }
    true
}

impl Runtime {
    /// The folders of the owner's own logos: below internal storage's music folder and the card.
    fn fm_logo_folders(&self) -> Vec<PathBuf> {
        let roots = [
            self.model.settings.music_directory.clone(),
            PathBuf::from("/media/sd"),
        ];
        reborn_platform::fm_logos::folders(&roots)
    }

    /// Read the owner's logo folders; true when what the stations carry changed.
    pub(super) fn fm_own_logos(&mut self) -> bool {
        let file = self.fm_file();
        let folders = self.fm_logo_folders();
        let cache = self.root.join("cache");
        let changed = FM.with_borrow_mut(|state| {
            state.own_read = true;
            let saved = saved(state, &file);
            let own = reborn_platform::fm_logos::own_logos(&folders, saved, &cache);
            let changed = own != saved.own;
            saved.own = own;
            changed
        });
        if changed {
            self.fm_show_facts();
        }
        changed
    }

    /// What a tuned station sent of its code: remember it, and ask its broadcaster for the logo
    /// when the player is online and nobody has lately.
    pub(super) fn fm_code(&mut self, khz: u32, pi: u16, ecc: Option<u8>) {
        // The owner's pictures are known before anything is compared with what is on screen.
        if !FM.with_borrow(|state| state.own_read) {
            self.fm_own_logos();
        }
        let file = self.fm_file();
        // Another station's words do not stay under this one.
        let another = FM.with_borrow_mut(|state| {
            let id = saved(state, &file).ids.get(&khz);
            id.is_some_and(|id| id.pi != pi)
        });
        if another && self.ui.radio.fm_text.take().is_some() {
            self.dirty.mark_render();
        }
        let changed = FM.with_borrow_mut(|state| note_code(saved(state, &file), khz, pi, ecc));
        if changed {
            let saved = self.fm_save(|_| {});
            if let Err(e) = saved {
                self.ui.flash(e);
            }
            // The owner's picture may be named by this code.
            self.fm_own_logos();
        }
        // The station on screen carries the logo its frequency has now.
        let stale = FM.with_borrow(|state| {
            let logo = state.saved.as_ref()?.station(khz).favicon;
            let now = self.ui.radio.now.as_ref()?;
            Some(fm::station_khz(&now.url) == Some(khz) && now.favicon != logo)
        });
        if changed || stale == Some(true) {
            self.fm_show_facts();
        }
        let now = seconds_now();
        let start = FM.with_borrow(|state| {
            let saved = state.saved.as_ref()?;
            // One question at a time, and never while the tuner is searching.
            if state.logo.is_some() || state.search.is_some() || !self.ui.online() {
                return None;
            }
            lookup_due(saved, khz, now).map(|pi| (pi, country_codes(saved, pi, ecc)))
        });
        let Some((pi, codes)) = start else {
            return;
        };
        let (answer, done) = channel();
        let spawned = std::thread::Builder::new()
            .name("fm-logo".into())
            .spawn(move || {
                let _ = answer.send(radiodns::lookup(khz, pi, &codes));
            });
        if spawned.is_ok() {
            // Marked asked now: a lookup that never comes back is not started over and over.
            let _ = self.fm_save(|saved| {
                if let Some(id) = saved.ids.get_mut(&khz) {
                    id.tried = now.max(1);
                }
            });
            FM.with_borrow_mut(|state| {
                state.logo = Some(Lookup {
                    khz,
                    pi,
                    answer: done,
                })
            });
        }
    }

    /// The answer of a lookup, when it has come.
    pub(super) fn fm_logo_tick(&mut self) {
        let arrived = FM.with_borrow_mut(|state| {
            let lookup = state.logo.as_ref()?;
            match lookup.answer.try_recv() {
                Ok(found) => Some((lookup.khz, lookup.pi, found)),
                Err(TryRecvError::Disconnected) => {
                    Some((lookup.khz, lookup.pi, Err("lookup stopped".to_owned())))
                }
                Err(TryRecvError::Empty) => None,
            }
        });
        let Some((khz, pi, found)) = arrived else {
            return;
        };
        FM.with_borrow_mut(|state| state.logo = None);
        let now = seconds_now();
        let mut kept = false;
        let saved = self.fm_save(|saved| kept = lookup_done(saved, khz, pi, &found, now));
        if let Err(e) = saved {
            self.ui.flash(e);
        }
        let (event, fields) = match &found {
            Ok(Found::Station(service, _)) => (
                "fm_logo_found",
                json!({
                    "khz": khz,
                    "url": service.logo,
                    "description": service.about.description.is_some(),
                    "website": service.about.website.is_some(),
                    "genres": service.about.genres.len(),
                }),
            ),
            Ok(Found::Empty) => ("fm_logo_none", json!({"khz": khz, "registered": true})),
            Ok(Found::Unknown) => ("fm_logo_none", json!({"khz": khz, "registered": false})),
            Err(error) => ("fm_logo_failed", json!({"khz": khz, "error": error})),
        };
        self.log
            .emit(Level::Info, "radio", event, "FM station logo", None, fields);
        if kept {
            self.fm_show_facts();
        }
    }

    /// Put the logos and facts the saved stations have on the stations shown, played and favorited.
    pub(super) fn fm_show_facts(&mut self) {
        let Some(saved) = FM.with_borrow(|state| state.saved.clone()) else {
            return;
        };
        let update = |s: &mut reborn_core::RadioStation| saved.refresh(s);
        let picture = self.ui.radio.now.as_ref().map(|s| s.favicon.clone());
        let mut shown = self.ui.radio.now.as_mut().is_some_and(update);
        // The playing station's logo changed or went: Now Playing loads it anew.
        let now = self.ui.radio.now.as_ref();
        let playing = self.model.current().filter(|t| t.is_radio());
        if now.map(|s| &s.favicon) != picture.as_ref()
            && now
                .zip(playing)
                .is_some_and(|(s, t)| t.path.to_string_lossy() == s.url)
        {
            self.drop_station_picture();
        }
        shown |= self.ui.radio.info.as_mut().is_some_and(update);
        shown |= self.radio_current.as_mut().is_some_and(update);
        for list in [&mut self.ui.radio.stations, &mut self.radio_list] {
            for s in list {
                shown |= update(s);
            }
        }
        if self
            .radio_favorites
            .iter_mut()
            .map(update)
            .fold(false, |a, b| a | b)
        {
            let file = self.root.join("state/radio.json");
            if let Err(e) = reborn_platform::radio::save_favorites(&file, &self.radio_favorites) {
                self.ui.flash(format!("Couldn't save favorites: {e}"));
            }
            shown = true;
        }
        if shown {
            self.dirty.mark_render();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A broadcaster's answer: a station with this logo, and a sentence about it.
    fn answer(logo: &str) -> Result<Found, String> {
        let about = radiodns::About {
            description: Some("Music for the day".into()),
            ..radiodns::About::default()
        };
        let logo = (!logo.is_empty()).then(|| logo.to_owned());
        Ok(Found::Station(radiodns::Service { logo, about }, 0xa3))
    }

    fn saved(khz: u32, pi: u16) -> fm::Saved {
        let mut saved = fm::Saved::default();
        note_code(&mut saved, khz, pi, None);
        saved
    }

    #[test]
    fn a_heard_code_is_new_once_and_a_changed_code_drops_the_logo() {
        let mut saved = fm::Saved::default();
        assert!(note_code(&mut saved, 97_900, 0x5b21, None));
        assert!(!note_code(&mut saved, 97_900, 0x5b21, None));
        saved.ids.get_mut(&97_900).unwrap().logo = Some("https://x/a.png".into());
        // Another station answers on the frequency now.
        assert!(note_code(&mut saved, 97_900, 0x5c40, None));
        assert_eq!(saved.ids[&97_900].logo, None);
        assert_eq!(saved.station(97_900).favicon, "");
        // A country is kept once, by the first digit of the code.
        assert!(note_code(&mut saved, 97_900, 0x5c40, Some(0xa3)));
        assert!(!note_code(&mut saved, 97_900, 0x5c40, Some(0xa3)));
        assert_eq!(saved.ecc[&5], 0xa3);
        // It is the station's own too, and what finds a broadcaster does not replace it.
        assert_eq!(saved.ids[&97_900].ecc, Some(0xa3));
        let elsewhere = Ok(Found::Station(radiodns::Service::default(), 0xa1));
        assert!(lookup_done(&mut saved, 97_900, 0x5c40, &elsewhere, 1));
        assert_eq!(saved.ids[&97_900].ecc, Some(0xa3));
    }

    #[test]
    fn the_country_of_one_station_serves_the_others_with_the_same_first_digit() {
        let mut saved = fm::Saved::default();
        saved.ecc.insert(5, 0xa3);
        let all = radiodns::guessed_ecc();
        let rest = |first: &[u8]| -> Vec<u8> {
            first
                .iter()
                .copied()
                .chain(all.iter().copied().filter(|c| !first.contains(c)))
                .collect()
        };
        assert_eq!(country_codes(&saved, 0x5b21, None), rest(&[0xa3]));
        // Its own wins, then the other's; no code twice.
        assert_eq!(
            country_codes(&saved, 0x5b21, Some(0xa1)),
            rest(&[0xa1, 0xa3])
        );
        // Another first digit has not been heard: all of them.
        assert_eq!(country_codes(&saved, 0x34f8, None), all);
    }

    #[test]
    fn every_block_of_the_standard_is_tried_and_none_twice() {
        let all = radiodns::guessed_ecc();
        assert_eq!(&all[..3], [0xa0, 0xa1, 0xa2]);
        for code in [0xe5, 0xf0, 0xf4, 0xa0, 0xa6, 0xd0, 0xd3, 0xb0, 0xb6] {
            assert!(all.contains(&code), "{code:x}");
        }
        let mut unique = all.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), all.len());
    }

    #[test]
    fn a_station_is_asked_for_its_logo_only_while_it_has_none() {
        let now = 5_000_000;
        let mut saved = saved(97_900, 0x5b21);
        assert_eq!(lookup_due(&saved, 97_900, now), Some(0x5b21));
        assert_eq!(lookup_due(&saved, 98_100, now), None, "no code heard");
        // The owner's own picture needs no question to a broadcaster for a logo: it is asked once,
        // for what it says about the station.
        saved.own.insert(97_900, "fm-logo:97900:1".into());
        assert_eq!(lookup_due(&saved, 97_900, now), Some(0x5b21));
        saved.ids.get_mut(&97_900).unwrap().about = Some(radiodns::About::default());
        assert_eq!(lookup_due(&saved, 97_900, now), None);
        saved.own.clear();
        saved.ids.get_mut(&97_900).unwrap().about = None;
        // Nothing found: not again for three days.
        let none = Ok(Found::Unknown);
        assert!(lookup_done(&mut saved, 97_900, 0x5b21, &none, now));
        assert_eq!(lookup_due(&saved, 97_900, now + 3600), None);
        assert_eq!(
            lookup_due(&saved, 97_900, now + 3 * 24 * 3600),
            Some(0x5b21)
        );
        // A network failure: again in minutes.
        let down = Err("the name server did not answer".to_owned());
        assert!(lookup_done(&mut saved, 97_900, 0x5b21, &down, now));
        assert_eq!(lookup_due(&saved, 97_900, now + 5 * 60), None);
        assert_eq!(lookup_due(&saved, 97_900, now + 11 * 60), Some(0x5b21));
    }

    #[test]
    fn a_found_logo_is_the_stations_and_an_answer_for_another_station_is_not() {
        let now = 5_000_000;
        let mut saved = saved(97_900, 0x5b21);
        let found = answer("https://x/a.png");
        // The frequency has another station by the time the answer comes.
        assert!(!lookup_done(&mut saved, 97_900, 0x5c40, &found, now));
        assert_eq!(saved.station(97_900).favicon, "");
        assert!(lookup_done(&mut saved, 97_900, 0x5b21, &found, now));
        assert_eq!(saved.station(97_900).favicon, "https://x/a.png");
        assert_eq!(saved.ecc[&5], 0xa3);
    }

    #[test]
    fn a_logo_found_is_asked_again_after_a_month_and_kept_unless_the_broadcaster_names_another() {
        let day = 24 * 3600;
        let now = 5_000_000;
        let mut saved = saved(97_900, 0x5b21);
        let found = answer("https://x/a.png");
        assert!(lookup_done(&mut saved, 97_900, 0x5b21, &found, now));
        assert_eq!(lookup_due(&saved, 97_900, now + 29 * day), None);
        assert_eq!(lookup_due(&saved, 97_900, now + 30 * day), Some(0x5b21));
        // The broadcaster has nothing to say, or is not registered any more: the logo stays,
        // and it is a month until the next question.
        for none in [Ok(Found::Empty), Ok(Found::Unknown)] {
            let later = now + 31 * day;
            assert!(lookup_done(&mut saved, 97_900, 0x5b21, &none, later));
            assert_eq!(saved.station(97_900).favicon, "https://x/a.png");
            assert_eq!(lookup_due(&saved, 97_900, later + 29 * day), None);
            assert_eq!(lookup_due(&saved, 97_900, later + 30 * day), Some(0x5b21));
        }
        // The network is down for the question: the logo stays, and it is tried again in minutes.
        let later = now + 100 * day;
        let down = Err("the name server did not answer".to_owned());
        assert!(lookup_done(&mut saved, 97_900, 0x5b21, &down, later));
        assert_eq!(saved.station(97_900).favicon, "https://x/a.png");
        assert_eq!(lookup_due(&saved, 97_900, later + 5 * 60), None);
        assert_eq!(lookup_due(&saved, 97_900, later + 11 * 60), Some(0x5b21));
        // A moved logo is the new address.
        let moved = answer("https://x/b.png");
        assert!(lookup_done(
            &mut saved,
            97_900,
            0x5b21,
            &moved,
            later + 11 * 60
        ));
        assert_eq!(saved.station(97_900).favicon, "https://x/b.png");
        assert_eq!(lookup_due(&saved, 97_900, later + 12 * 60), None);
    }

    #[test]
    fn what_the_broadcaster_says_reaches_the_station_and_goes_with_its_code() {
        let now = 5_000_000;
        let mut saved = saved(97_900, 0x5b21);
        assert_eq!(saved.station(97_900).description, "");
        // A broadcaster without a logo for the station still says what it says.
        assert!(lookup_done(&mut saved, 97_900, 0x5b21, &answer(""), now));
        let station = saved.station(97_900);
        assert_eq!(
            (station.description.as_str(), station.favicon.as_str()),
            ("Music for the day", "")
        );
        // A logo held before stays when the broadcaster has none today.
        saved.ids.get_mut(&97_900).unwrap().logo = Some("https://x/a.png".into());
        let silent = Ok(Found::Station(radiodns::Service::default(), 0xa3));
        assert!(lookup_done(&mut saved, 97_900, 0x5b21, &silent, now));
        let station = saved.station(97_900);
        assert_eq!(
            (station.description.as_str(), station.favicon.as_str()),
            ("", "https://x/a.png")
        );
        // A broadcaster that answered with nothing is a question asked: nothing is asked for at the
        // next start.
        saved.ids.get_mut(&97_900).unwrap().about = None;
        assert!(lookup_done(
            &mut saved,
            97_900,
            0x5b21,
            &Ok(Found::Unknown),
            now
        ));
        assert!(saved.ids[&97_900].about.is_some());
        // Another station on the frequency has neither the words nor the programme of the first.
        saved.ids.get_mut(&97_900).unwrap().about = Some(radiodns::About {
            website: Some("https://radio.example.org/".into()),
            ..radiodns::About::default()
        });
        saved.programme.insert(
            97_900,
            fm::Programme {
                pty: 11,
                name: None,
            },
        );
        assert_eq!(saved.station(97_900).homepage, "https://radio.example.org/");
        assert!(note_code(&mut saved, 97_900, 0x5c40, None));
        assert_eq!(saved.station(97_900).homepage, "");
        assert!(saved.programme.is_empty());
    }
}
