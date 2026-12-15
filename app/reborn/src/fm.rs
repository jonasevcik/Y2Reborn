//! FM radio: the player's own tuner under Radio.
//!
//! The tuner sits in the radio chip (`reborn_platform::fm`); its sound arrives as a capture stream
//! through the decoder like any station, so the queue, the outputs and Now Playing treat an FM
//! station as a radio station whose address is `fm:<kHz>`. This file is what the Radio screens need
//! around it: whether FM shows at all, the saved stations, the search over the band, the FM page's
//! choices, the Stereo/Mono line of Now Playing and the names and radio text of RDS. Its state lives beside the runtime (as the film player's does)
//! so that a player without a tuner pays nothing for it.
use crate::*;
use reborn_platform::fm::{self, Availability};
use reborn_platform::fm_info::Programme;
use reborn_platform::rds;
use reborn_platform::rds_switch::RdsSwitch;
use reborn_ui::FmView;
use std::cell::RefCell;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

mod logos;

/// How often the tuner is asked (its signal line is a command to the chip).
const EVERY: Duration = Duration::from_secs(2);
/// How often the received RDS groups are collected (the kernel holds about five seconds of them).
const RDS_EVERY: Duration = Duration::from_secs(1);
/// RDS is switched on again after this long without a group: a tuner that was off forgot it.
const RDS_SILENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct State {
    paths: fm::Paths,
    /// The last search's stations (`state/fm.json`), read when first needed.
    saved: Option<fm::Saved>,
    /// A search running in its worker, and where its answer arrives.
    search: Option<Receiver<Result<Vec<u32>, String>>>,
    /// The kernel has begun the running search: its progress is this search's, not the 100 % the
    /// one before left (it resets the count only when the scan itself starts, after the tuner is
    /// powered up, a few seconds in).
    scanning: bool,
    checked: Option<Instant>,
    /// RDS of the station playing, while it is received.
    rds: Option<Rds>,
    /// RDS on and off, written by a worker: the tuner may hold the write for a whole search.
    rds_switch: RdsSwitch,
    /// The question to a station's broadcaster for its logo, while it is out.
    logo: Option<logos::Lookup>,
    /// The owner's logo folders were read this session.
    own_read: bool,
}

struct Rds {
    khz: u32,
    decoder: rds::Decoder,
    /// When the last group came, or RDS was last switched on.
    heard: Instant,
    read: Instant,
    /// The first collection is passed over: it may still hold the station before.
    first: bool,
}

/// What the Radio screens show of a tuner that is there, searched or not, and with the stations it
/// holds: frequencies saved by hand make a list even before the first search.
fn listed(availability: Availability, scanned: bool, found: usize) -> FmView {
    match availability {
        Availability::NoTuner => FmView::Hidden,
        Availability::NeedsFirmware => FmView::NeedsFirmware,
        Availability::Ready if !scanned && found == 0 => FmView::NotScanned,
        Availability::Ready => FmView::Ready { stations: found },
    }
}

/// Percent of the running search. Until the kernel reports less than 100 the count is still the
/// last search's, and counts as 0.
fn search_progress(state: &mut State) -> u8 {
    let raw = state.paths.progress().unwrap_or(0);
    state.scanning |= raw < 100;
    if state.scanning {
        raw
    } else {
        0
    }
}

/// The saved stations, read when first needed; the tuner then gets the sound choice.
fn saved<'a>(state: &'a mut State, file: &Path) -> &'a mut fm::Saved {
    let paths = &state.paths;
    state.saved.get_or_insert_with(|| {
        let saved = fm::load(file);
        if saved.mono {
            let _ = paths.set_mono(true);
        }
        saved
    })
}

thread_local! {
    static FM: RefCell<State> = RefCell::new(State::default());
}

/// Switch RDS on for the station and take in what arrived: its name and text, if either is known.
fn collect_rds(
    state: &mut State,
    file: &Path,
    khz: u32,
) -> Option<(u32, Option<String>, Option<String>)> {
    // The decoder starts once the tuner is on that station.
    if state.rds.as_ref().is_none_or(|r| r.khz != khz) {
        state.rds = None;
        if state.paths.frequency() != Some(khz) {
            return None;
        }
        // The switch-on is on its way, not done: a tuner that refuses it (not powered yet) is
        // asked again below.
        state.rds_switch.take_failed();
        state.rds_switch.set(&state.paths, true);
        let known = saved(state, file).names.get(&khz).cloned();
        let now = Instant::now();
        state.rds = Some(Rds {
            khz,
            decoder: rds::Decoder::knowing(known.as_deref()),
            heard: now,
            read: now,
            first: true,
        });
        return Some((khz, known, None));
    }
    let (paths, switch) = (&state.paths, &mut state.rds_switch);
    let rds = state.rds.as_mut()?;
    if rds.read.elapsed() < RDS_EVERY {
        return None;
    }
    rds.read = Instant::now();
    let groups = paths.rds();
    if std::mem::take(&mut rds.first) {
        rds.decoder.skip(&groups);
        return None;
    }
    if rds.decoder.feed(&groups) {
        rds.heard = Instant::now();
    } else if switch.take_failed() || rds.heard.elapsed() >= RDS_SILENCE {
        rds.heard = Instant::now();
        switch.set(paths, true);
    }
    let name = rds.decoder.name().map(str::to_owned);
    let text = rds.decoder.line();
    Some((khz, name, text))
}

impl Runtime {
    fn fm_file(&self) -> PathBuf {
        self.root.join("state/fm.json")
    }

    /// FM as the Radio screens show it.
    pub(crate) fn fm_view(&self) -> FmView {
        if !self.model.settings.fm_radio {
            return FmView::Hidden;
        }
        let file = self.fm_file();
        FM.with_borrow_mut(|state| {
            if state.search.is_some() {
                return FmView::Scanning {
                    progress: search_progress(state),
                };
            }
            let scanned = saved(state, &file).scanned;
            let found = state.saved.as_ref().map_or(0, |s| s.stations.len());
            listed(state.paths.availability(), scanned, found)
        })
    }

    pub(crate) fn fm_stations(&mut self) -> Vec<reborn_core::RadioStation> {
        // The owner's own logos may have come over USB since the list was last built.
        self.fm_own_logos();
        let file = self.fm_file();
        FM.with_borrow_mut(|state| {
            let saved = saved(state, &file);
            saved.stations.iter().map(|&k| saved.station(k)).collect()
        })
    }

    /// A finished search shows the list from its first station: the page it replaced had focus on
    /// its Stop row, and the list's first row is the tuner's.
    fn fm_list_focus(&mut self) {
        if self.model.screen == reborn_core::Screen::RadioStations
            && self.model.navigation.focus == 0
            && !self.ui.radio.stations.is_empty()
        {
            self.model.navigation.focus = self.ui.radio.fm_first_station_row();
        }
    }

    /// The FM page's choices as the tuner offers them.
    fn fm_choices(&mut self) {
        let file = self.fm_file();
        let (mono, wide) = FM.with_borrow_mut(|state| {
            let (mono, wide) = (saved(state, &file).mono, saved(state, &file).wide);
            (
                state.paths.has("mono").then_some(mono),
                state.paths.has("band").then_some(wide),
            )
        });
        if (self.ui.radio.fm_mono, self.ui.radio.fm_wide) != (mono, wide) {
            self.ui.radio.fm_mono = mono;
            self.ui.radio.fm_wide = wide;
            self.dirty.mark_render();
        }
        self.fm_marks();
    }

    /// The tuner of Now Playing marks the listed stations and starts at the band's low end.
    fn fm_marks(&mut self) {
        let file = self.fm_file();
        let (marks, low) = FM.with_borrow_mut(|state| {
            let wide = state.paths.has("band") && saved(state, &file).wide;
            let low = if wide { fm::KHZ_MIN_WIDE } else { fm::KHZ_MIN };
            (saved(state, &file).stations.clone(), low)
        });
        if (&self.ui.radio.fm_marks, self.ui.radio.fm_low) != (&marks, low) {
            self.ui.radio.fm_marks = marks;
            self.ui.radio.fm_low = low;
            self.dirty.mark_render();
        }
    }

    /// Now Playing's tuner: the wheel rested on a frequency, so the tuner goes there. The station
    /// starts as one chosen from the list does, with the name and logo it is known by.
    fn fm_tune_to(&mut self, khz: u32) -> Result<(), String> {
        // A search holds the tuner.
        if FM.with_borrow(|state| state.search.is_some()) {
            self.ui.flash("Searching…");
            return Ok(());
        }
        let file = self.fm_file();
        let station = FM.with_borrow_mut(|state| saved(state, &file).station(khz));
        // The signal on screen is the station before's until the tuner is asked again.
        self.ui.radio.fm_signal = None;
        // A station the user paused (or paused in the 400 ms the wheel rested) stays paused: the
        // next Play starts the frequency the tuner showed.
        let start = self.model.playback != reborn_core::PlaybackState::Paused;
        self.set_radio(station, start)
    }

    /// Radio > FM Radio > Tune Manually: the tuner of Now Playing, at the station playing, else at
    /// the first one listed, else at the band's low end.
    fn fm_open_tuner(&mut self) -> Result<(), String> {
        if FM.with_borrow(|state| state.search.is_some()) {
            return Err("Wait for the search to finish".into());
        }
        let playing = self.model.current().filter(|t| t.is_radio());
        if playing.is_none_or(|t| !fm::is_fm(&t.path.to_string_lossy())) {
            let file = self.fm_file();
            let station = FM.with_borrow_mut(|state| {
                let wide = state.paths.has("band") && saved(state, &file).wide;
                let low = if wide { fm::KHZ_MIN_WIDE } else { fm::KHZ_MIN };
                let saved = saved(state, &file);
                saved.station(saved.stations.first().copied().unwrap_or(low))
            });
            self.play_radio(station)?;
        }
        self.fm_marks();
        self.ui.start_tune(&self.model);
        Ok(())
    }

    /// Change what `state/fm.json` holds and write it.
    fn fm_save(&mut self, change: impl FnOnce(&mut fm::Saved)) -> Result<(), String> {
        let file = self.fm_file();
        FM.with_borrow_mut(|state| {
            let saved = saved(state, &file);
            change(saved);
            fm::save(&file, saved)
        })
        .map_err(|e| format!("Couldn't save FM settings: {e}"))
    }

    /// The FM requests of the Radio screens.
    pub(crate) fn fm_request(&mut self, request: reborn_core::RadioRequest) -> Result<(), String> {
        use reborn_core::RadioRequest;
        match request {
            RadioRequest::FmScan => self.fm_search()?,
            RadioRequest::FmShow(on) => self.set_fm_radio(on),
            RadioRequest::FmMono(mono) => {
                // A search holds the tuner: the write would wait for it, the screen with it.
                if FM.with_borrow(|state| state.search.is_some()) {
                    self.ui.flash("Searching…");
                    return Ok(());
                }
                FM.with_borrow(|state| state.paths.set_mono(mono))
                    .map_err(|e| format!("Couldn't change the FM sound: {e}"))?;
                self.fm_save(|saved| saved.mono = mono)?;
                self.fm_choices();
            }
            RadioRequest::FmBand(wide) => {
                self.fm_save(|saved| saved.wide = wide)?;
                self.fm_choices();
                self.ui.flash("Search Again to list this band");
            }
            RadioRequest::FmKeep(khz) => {
                if !fm::khz_valid(khz) {
                    return Err("Not an FM frequency".into());
                }
                let mut kept = false;
                self.fm_save(|saved| kept = saved.keep(khz))?;
                self.ui.flash(if kept {
                    "Saved to the FM list"
                } else {
                    "Removed from the FM list"
                });
                self.ui.radio.fm = self.fm_view();
                self.fm_marks();
                self.fm_forget_list();
                if self.ui.radio.last_request == Some(RadioRequest::Fm) {
                    let stations = self.fm_stations();
                    self.ui.radio.set_stations_in_order(stations);
                }
            }
            RadioRequest::FmTuner => self.fm_open_tuner()?,
            RadioRequest::FmCancel => {
                let _ = FM.with_borrow(|state| state.paths.cancel_scan());
            }
            _ => {
                self.ui.radio.fm = self.fm_view();
                self.fm_choices();
                let stations = self.fm_stations();
                self.ui.radio.set_stations_in_order(stations);
                self.ui.radio.loading = false;
                self.ui.radio.error = None;
                // The list opens on the first station below the tuner's row; a list without
                // stations has other rows there (Hide FM Radio), so focus stays on the first.
                if self.model.screen == reborn_core::Screen::RadioStations {
                    self.model.navigation.focus = if self.ui.radio.stations.is_empty() {
                        0
                    } else {
                        self.ui.radio.fm_first_station_row()
                    };
                }
            }
        }
        Ok(())
    }

    /// Settings > Customize > Browsing > FM Radio: whether Radio shows FM.
    fn set_fm_radio(&mut self, on: bool) {
        self.model.settings.fm_radio = on;
        self.ui.radio.fm = self.fm_view();
        self.checkpoint();
    }

    /// Previous and Next rebuild their list from the FM list, which changed. A list with internet
    /// stations in it (Favorites) is not that list and stays.
    fn fm_forget_list(&mut self) {
        if self.radio_list.iter().all(|s| s.is_fm()) {
            self.radio_list.clear();
        }
    }

    /// The station of a frequency, with what is known of it.
    pub(crate) fn fm_station(&self, khz: u32) -> reborn_core::RadioStation {
        let file = self.fm_file();
        FM.with_borrow_mut(|state| saved(state, &file).station(khz))
    }

    /// Search the band in a worker. FM playing stops first: the search turns the tuner's sound off
    /// while it runs.
    fn fm_search(&mut self) -> Result<(), String> {
        if FM.with_borrow(|state| state.search.is_some()) {
            return Ok(());
        }
        if FM.with_borrow(|state| state.paths.availability()) != Availability::Ready {
            self.ui.radio.fm = self.fm_view();
            return Err("FM needs the tuner firmware".into());
        }
        let playing = self.model.current();
        if playing.is_some_and(|t| t.is_radio() && fm::is_fm(&t.path.to_string_lossy())) {
            self.pause();
            self.model.playback = PlaybackState::Stopped;
        }
        let (answer, done) = channel();
        let file = self.fm_file();
        let (paths, wide) =
            FM.with_borrow_mut(|state| (state.paths.clone(), saved(state, &file).wide));
        std::thread::Builder::new()
            .name("fm-search".into())
            .spawn(move || {
                let result = paths.scan(wide).map_err(|e| match e.raw_os_error() {
                    Some(125) => "Search stopped".to_owned(), // ECANCELED
                    _ => format!("FM search failed: {e}"),
                });
                let _ = answer.send(result);
            })
            .map_err(|e| e.to_string())?;
        FM.with_borrow_mut(|state| {
            state.search = Some(done);
            state.scanning = false;
        });
        self.ui.radio.fm = self.fm_view();
        let fields = json!({});
        self.log.emit(
            Level::Info,
            "radio",
            "fm_scan_started",
            "FM search started",
            None,
            fields,
        );
        Ok(())
    }

    fn fm_search_done(&mut self, result: Result<Vec<u32>, String>) {
        match result {
            Ok(stations) => {
                let fields = json!({"stations": stations.len()});
                self.log.emit(
                    Level::Info,
                    "radio",
                    "fm_scan_done",
                    "FM search finished",
                    None,
                    fields,
                );
                if stations.is_empty() {
                    self.ui.flash("No FM stations found here");
                }
                // The names and choices stay: only the search result is new.
                let found = self.fm_save(|saved| saved.found(stations));
                if let Err(e) = found {
                    self.ui.flash(e);
                }
                self.fm_forget_list();
            }
            Err(error) => {
                let fields = json!({"error": error});
                self.log.emit(
                    Level::Warn,
                    "radio",
                    "fm_scan_failed",
                    "FM search failed",
                    None,
                    fields,
                );
                self.ui.flash(error);
            }
        }
        self.ui.radio.fm = self.fm_view();
        self.fm_marks();
        if self.ui.radio.last_request == Some(reborn_core::RadioRequest::Fm) {
            let stations = self.fm_stations();
            self.ui.radio.set_stations_in_order(stations);
            self.fm_list_focus();
        }
        self.dirty.mark_render();
    }

    /// Once a tick: a finished search, the Radio row, and (true) the Stereo/Mono line of an FM
    /// station that is playing, which has no song titles to look for.
    pub(crate) fn fm_tick(&mut self) -> bool {
        self.share_tick();
        // A start is finished by `poll_pending_reconfiguration`, which only a model action
        // registers: the retune runs as one, and waits (still due) while the last start is open.
        if self.pending_reconfiguration.is_none() && !self.model.screen_off {
            if let Some(khz) = self.ui.tune_due(&self.model) {
                if let Err(error) = self.with_model_action(|runtime| runtime.fm_tune_to(khz)) {
                    self.ui.flash(error);
                }
            }
        }
        let finished = FM.with_borrow_mut(|state| {
            let answer = state.search.as_ref().map(Receiver::try_recv);
            match answer {
                Some(Ok(result)) => Some(result),
                Some(Err(TryRecvError::Disconnected)) => Some(Err("FM search failed".into())),
                _ => None,
            }
        });
        if let Some(result) = finished {
            FM.with_borrow_mut(|state| state.search = None);
            self.fm_search_done(result);
        }
        // The tuner of Now Playing shows the signal: asked more often while it is up.
        let every = if self.ui.tuning(&self.model) {
            Duration::from_secs(1)
        } else {
            EVERY
        };
        let due = FM.with_borrow_mut(|state| {
            let due = state.checked.is_none_or(|at| at.elapsed() >= every);
            if due {
                state.checked = Some(Instant::now());
            }
            due
        });
        if due {
            let view = self.fm_view();
            if view != self.ui.radio.fm {
                self.ui.radio.fm = view;
                self.dirty.mark_render();
            }
            // The sound and band choices too: Now Playing offers them before any list is opened.
            self.fm_choices();
        }
        self.fm_logo_tick();
        let playing = self.model.current().filter(|t| t.is_radio());
        let khz = playing.and_then(|t| fm::station_khz(&t.path.to_string_lossy()));
        self.rds_tick(khz);
        let Some(khz) = khz else {
            return false;
        };
        if self.ui.radio.now.is_none() {
            self.fm_own_logos();
            let file = self.fm_file();
            let station = FM.with_borrow_mut(|state| saved(state, &file).station(khz));
            self.ui.radio.now = Some(station);
        }
        if !due && self.radio_live.is_some() {
            return true;
        }
        // The tuner answers only after a search: asking during one stalls the screen for all of it.
        let signal = FM.with_borrow(|state| match state.search {
            Some(_) => None,
            None => state.paths.signal(),
        });
        // Only the playing frequency's: right after a retune the chip may still answer for the one
        // before.
        let shown = signal.filter(|_| FM.with_borrow(|state| state.paths.frequency()) == Some(khz));
        if self.ui.radio.fm_signal != shown {
            self.ui.radio.fm_signal = shown;
            self.dirty.mark_render();
        }
        let line = match (self.model.playback, signal) {
            (PlaybackState::Playing, Some((_, true))) => "Stereo",
            (PlaybackState::Playing, Some((_, false))) => "Mono",
            _ => "FM",
        };
        if self.radio_live.as_deref() != Some(line) {
            let position = self.model.queue_position;
            if let Some(track) = self.model.queue.get_mut(position) {
                track.artist = line.to_owned();
            }
            self.radio_live = Some(line.to_owned());
            self.dirty.mark_render();
        }
        true
    }

    /// RDS while an FM station is heard with the screen on (it keeps the chip talking, so not in
    /// the dark): collect the groups, show the text, remember the name.
    fn rds_tick(&mut self, playing: Option<u32>) {
        let wanted = playing.filter(|_| {
            self.model.playback == PlaybackState::Playing
                && !self.model.screen_off
                && FM.with_borrow(|state| state.search.is_none() && state.paths.has("rds"))
        });
        let wanted = wanted.map(|khz| (khz, self.fm_file()));
        let heard = FM.with_borrow_mut(|state| match wanted {
            Some((khz, file)) => collect_rds(state, &file, khz),
            None => {
                // A search drops RDS itself, and holds the tuner until it ends.
                if state.rds.take().is_some() && state.search.is_none() {
                    state.rds_switch.set(&state.paths, false);
                }
                None
            }
        });
        // The last text stays while the screen is off or the radio is paused; another station
        // starts without one (play_radio).
        if playing.is_none() {
            self.ui.radio.fm_text = None;
        }
        let Some((khz, name, text)) = heard else {
            return;
        };
        if let Some(name) = name {
            self.fm_name(khz, &name);
        }
        let code = FM.with_borrow(|state| {
            let rds = state.rds.as_ref().filter(|r| r.khz == khz)?;
            Some((rds.decoder.pi()?, rds.decoder.ecc()))
        });
        if let Some((pi, ecc)) = code {
            self.fm_code(khz, pi, ecc);
        }
        let kind = FM.with_borrow(|state| {
            let rds = state.rds.as_ref().filter(|r| r.khz == khz)?;
            Some((rds.decoder.pty(), rds.decoder.pty_name().map(str::to_owned)))
        });
        if let Some((pty, name)) = kind {
            self.fm_programme(khz, pty, name);
        }
        if text.is_some() && self.ui.radio.fm_text != text {
            self.ui.radio.fm_text = text;
            self.dirty.mark_render();
        }
    }

    /// A station told what kind of programme it has: remember it, and show it on Station Info. What
    /// it did not say this time stays as it was.
    fn fm_programme(&mut self, khz: u32, pty: Option<u8>, name: Option<String>) {
        let file = self.fm_file();
        let before = FM.with_borrow_mut(|state| saved(state, &file).programme.get(&khz).cloned());
        let mut now = before.clone().unwrap_or_default();
        // The news or a travel report is not what the station is: it is not kept over the type
        // it had, unless it had none.
        if let Some(pty) = pty.filter(|&p| reborn_platform::fm_info::lasting(p) || now.pty == 0) {
            now.pty = pty;
        }
        if name.is_some() {
            now.name = name;
        }
        if now == Programme::default() || before.as_ref() == Some(&now) {
            return;
        }
        let saved = self.fm_save(|saved| {
            saved.programme.insert(khz, now);
        });
        if let Err(e) = saved {
            self.ui.flash(e);
        }
        self.fm_show_facts();
    }

    /// A station told its name: remember it, and show it wherever the station stands.
    fn fm_name(&mut self, khz: u32, name: &str) {
        let station = fm::station(khz, Some(name));
        let known = FM.with_borrow(|state| {
            let names = state.saved.as_ref().map(|s| &s.names);
            names.is_some_and(|n| n.get(&khz).is_some_and(|n| n == name))
        });
        if !known {
            let saved = self.fm_save(|saved| {
                saved.names.insert(khz, name.to_owned());
            });
            if let Err(e) = saved {
                self.ui.flash(e);
            }
        }
        let url = station.url.clone();
        let rename = |s: &mut reborn_core::RadioStation| {
            let old = s.url == url && s.name != station.name;
            if old {
                s.name.clone_from(&station.name);
            }
            old
        };
        let position = self.model.queue_position;
        if let Some(track) = self.model.queue.get_mut(position) {
            if track.path.to_string_lossy() == url && track.title != station.name {
                track.title.clone_from(&station.name);
                self.dirty.mark_render();
            }
        }
        let mut shown = self.ui.radio.now.as_mut().is_some_and(rename);
        shown |= self.radio_current.as_mut().is_some_and(rename);
        for list in [&mut self.ui.radio.stations, &mut self.radio_list] {
            for s in list {
                shown |= rename(s);
            }
        }
        let favorites = self.radio_favorites.iter_mut();
        if favorites.map(rename).fold(false, |a, b| a | b) {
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

    /// A tuner interface of plain files, on 98.1 MHz.
    fn tuner(name: &str) -> (PathBuf, State) {
        let root = std::env::temp_dir().join(format!("reborn-rds-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("fm")).expect("temporary directory");
        let state = State {
            paths: fm::Paths {
                sysfs: root.join("fm"),
                ..fm::Paths::default()
            },
            ..State::default()
        };
        std::fs::write(state.paths.sysfs.join("frequency"), "98100\n").expect("frequency");
        std::fs::write(state.paths.sysfs.join("rds"), "").expect("rds");
        (root, state)
    }

    /// `fm/rds` lines naming a station, numbered from `from`.
    fn named(name: &[u8; 8], from: u32) -> String {
        (0..16)
            .map(|i| {
                let at = i % 4;
                let (a, b) = (name[at as usize * 2], name[at as usize * 2 + 1]);
                format!("{} 5201 {at:04x} 0000 {a:02x}{b:02x} f\n", from + i)
            })
            .collect()
    }

    /// The switch-on has reached the tuner (its worker writes it, a moment after the first
    /// collection); what a test writes to the file after that is not overwritten.
    fn switched_on(state: &State) {
        let rds = state.paths.sysfs.join("rds");
        let end = Instant::now() + Duration::from_secs(2);
        while std::fs::read_to_string(&rds).is_ok_and(|t| t != "1") && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(std::fs::read_to_string(&rds).expect("rds"), "1");
    }

    /// The next collection, as if its second had passed.
    fn collect(state: &mut State, file: &Path) -> Option<(u32, Option<String>, Option<String>)> {
        if let Some(rds) = state.rds.as_mut() {
            rds.read -= RDS_EVERY;
        }
        collect_rds(state, file, 98_100)
    }

    #[test]
    fn a_frequency_saved_by_hand_makes_a_list_before_any_search() {
        let ready = |scanned, found| listed(Availability::Ready, scanned, found);
        assert_eq!(ready(false, 0), FmView::NotScanned);
        assert_eq!(ready(false, 1), FmView::Ready { stations: 1 });
        assert_eq!(ready(true, 0), FmView::Ready { stations: 0 });
        assert_eq!(listed(Availability::NoTuner, true, 3), FmView::Hidden);
        assert_eq!(
            listed(Availability::NeedsFirmware, false, 1),
            FmView::NeedsFirmware
        );
    }

    #[test]
    fn a_second_search_does_not_start_at_the_100_percent_of_the_first() {
        let (root, mut state) = tuner("progress");
        fn line(state: &State, percent: u32) {
            std::fs::write(
                state.paths.sysfs.join("state"),
                format!("powered=1 lost=0 khz=98100 chip=6627 progress={percent} error=0\n"),
            )
            .expect("state");
        }
        // The first search's end is still there while the tuner powers up.
        line(&state, 100);
        state.search = Some(std::sync::mpsc::channel().1);
        assert_eq!(search_progress(&mut state), 0);
        assert_eq!(search_progress(&mut state), 0);
        // The scan begins: its count is shown, and its real end too.
        line(&state, 0);
        assert_eq!(search_progress(&mut state), 0);
        line(&state, 40);
        assert_eq!(search_progress(&mut state), 40);
        line(&state, 100);
        assert_eq!(search_progress(&mut state), 100);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rds_waits_for_the_tuner_and_passes_over_the_station_before() {
        let (root, mut state) = tuner("before");
        let file = root.join("fm.json");
        let rds = state.paths.sysfs.join("rds");
        std::fs::write(state.paths.sysfs.join("frequency"), "90700\n").expect("frequency");
        assert_eq!(collect(&mut state, &file), None);
        assert!(state.rds.is_none());
        std::fs::write(state.paths.sysfs.join("frequency"), "98100\n").expect("frequency");
        assert_eq!(collect(&mut state, &file), Some((98_100, None, None)));
        switched_on(&state);
        // What the kernel still holds at the first collection is not this station's for certain.
        std::fs::write(&rds, named(b"BEFORE  ", 0)).expect("rds");
        assert_eq!(collect(&mut state, &file), None);
        assert_eq!(collect(&mut state, &file), Some((98_100, None, None)));
        std::fs::write(&rds, named(b"STATION ", 16)).expect("rds");
        let heard = collect(&mut state, &file).and_then(|h| h.1);
        assert_eq!(heard.as_deref(), Some("STATION"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_switch_on_the_tuner_refused_is_sent_again_at_the_next_collection() {
        let (root, mut state) = tuner("refused");
        let file = root.join("fm.json");
        let rds = state.paths.sysfs.join("rds");
        // A tuner that is not powered yet refuses the write (here: the file cannot be written).
        std::fs::remove_file(&rds).expect("rds");
        std::fs::create_dir(&rds).expect("rds");
        assert_eq!(collect(&mut state, &file), Some((98_100, None, None)));
        std::thread::sleep(Duration::from_millis(300));
        // Powered now. The first collection after the start is passed over; the next one asks
        // again at once, long before the ten seconds of silence.
        std::fs::remove_dir(&rds).expect("rds");
        std::fs::write(&rds, "").expect("rds");
        assert_eq!(collect(&mut state, &file), None);
        assert_eq!(collect(&mut state, &file), Some((98_100, None, None)));
        switched_on(&state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_code_of_the_station_is_there_for_the_logo_lookup() {
        let (root, mut state) = tuner("code");
        let file = root.join("fm.json");
        let rds = state.paths.sysfs.join("rds");
        assert_eq!(collect(&mut state, &file), Some((98_100, None, None)));
        switched_on(&state);
        assert_eq!(collect(&mut state, &file), None);
        std::fs::write(&rds, named(b"STATION ", 0)).expect("rds");
        collect(&mut state, &file);
        let decoder = &state.rds.as_ref().expect("receiving").decoder;
        assert_eq!((decoder.pi(), decoder.ecc()), (Some(0x5201), None));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_name_heard_before_is_there_at_once() {
        let (root, mut state) = tuner("known");
        let file = root.join("fm.json");
        let saved = fm::Saved {
            names: [(98_100, "CHARLIE".to_owned())].into(),
            ..fm::Saved::default()
        };
        fm::save(&file, &saved).expect("saved");
        let first = collect(&mut state, &file).and_then(|h| h.1);
        assert_eq!(first.as_deref(), Some("CHARLIE"));
        switched_on(&state);
        let _ = std::fs::remove_dir_all(root);
    }
}
