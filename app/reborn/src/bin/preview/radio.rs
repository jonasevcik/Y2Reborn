//! Radio and Wi-Fi Share fixtures of the preview renderer: the internet stations of its lists, the
//! FM pages and the share page.
use super::Setup;
use reborn_core::{AppModel, Screen};

/// Three stations of the directory, as the lists show them.
pub fn stations() -> Vec<reborn_core::RadioStation> {
    vec![
        reborn_core::RadioStation {
            uuid: "a".into(),
            name: "Radio Swiss Jazz".into(),
            url: "http://a/".into(),
            country: "Switzerland".into(),
            codec: "MP3".into(),
            bitrate: 128,
            tags: "jazz,smooth jazz,swiss".into(),
            favicon: "http://a/logo.png".into(),
            homepage: "https://www.radioswissjazz.ch".into(),
            language: "german,english".into(),
            countrycode: "CH".into(),
            votes: 4210,
            clicks: 2380,
            description: String::new(),
        },
        reborn_core::RadioStation {
            uuid: "b".into(),
            name: "FIP".into(),
            url: "http://b/".into(),
            country: "France".into(),
            codec: "AAC".into(),
            bitrate: 192,
            tags: "eclectic,jazz,world music".into(),
            favicon: "http://b/logo.png".into(),
            homepage: "https://www.radiofrance.fr/fip".into(),
            language: "french".into(),
            countrycode: "FR".into(),
            votes: 9120,
            clicks: 5021,
            description: String::new(),
        },
        reborn_core::RadioStation {
            uuid: "c".into(),
            name: "SomaFM Groove Salad".into(),
            url: "http://c/".into(),
            country: "USA".into(),
            codec: "MP3".into(),
            bitrate: 128,
            tags: "ambient,chillout".into(),
            favicon: String::new(),
            homepage: "https://somafm.com".into(),
            language: "english".into(),
            countrycode: "US".into(),
            votes: 15400,
            clicks: 3900,
            description: String::new(),
        },
        reborn_core::RadioStation {
            uuid: "d".into(),
            name: "BBC World Service".into(),
            url: "http://d/".into(),
            country: "UK".into(),
            codec: "MP3".into(),
            bitrate: 56,
            tags: "news".into(),
            favicon: String::new(),
            homepage: "https://www.bbc.co.uk/worldservice".into(),
            language: "english".into(),
            countrycode: "GB".into(),
            votes: 7300,
            clicks: 8800,
            description: String::new(),
        },
    ]
}

fn case(
    name: &'static str,
    model: AppModel,
    setup: impl Fn(&mut reborn_ui::Ui, &mut AppModel) + 'static,
) -> (&'static str, AppModel, Setup) {
    (name, model, Box::new(setup))
}

/// Radio's two kinds, the internet stations' menu below them, FM's pages, and the Wi-Fi Share
/// pages after them.
pub fn fm_cases(at: fn(Screen, &str) -> AppModel) -> Vec<(&'static str, AppModel, Setup)> {
    let mut cases = fm_pages(at);
    cases.extend(fm_logo_cases(at));
    cases.extend(share_cases(at));
    cases
}

fn fm_pages(at: fn(Screen, &str) -> AppModel) -> Vec<(&'static str, AppModel, Setup)> {
    use reborn_core::RadioRequest::Fm;
    use reborn_ui::FmView;
    let fm = "FM Radio";
    vec![
        case("67-radio-with-fm", at(Screen::Radio, ""), |ui, _| {
            ui.radio.online = true;
            ui.radio.fm = FmView::Ready { stations: 4 };
        }),
        case(
            "67b-radio-internet",
            at(Screen::Radio, reborn_ui::RADIO_INTERNET),
            |ui, _| {
                ui.radio.online = true;
                ui.radio.fm = FmView::Ready { stations: 4 };
                ui.radio.favorites = vec!["a".into(), "b".into()];
            },
        ),
        case("68-fm-stations", at(Screen::RadioStations, fm), |ui, m| {
            ui.radio.fm = FmView::Ready { stations: 4 };
            ui.radio.last_request = Some(Fm);
            ui.radio.set_stations_in_order(fm_found());
            ui.radio.now = Some(fm_found().remove(2));
            ui.radio.favorites = vec!["fm:99400".into()];
            ui.radio.fm_mono = Some(false);
            ui.radio.fm_wide = Some(false);
            m.navigation.focus = 1;
        }),
        // The tuner's page: the search opens a page, Mono and the wide band are switches.
        case(
            "68a-fm-tuner",
            at(Screen::Customize, "fm_tuner"),
            |ui, m| {
                ui.radio.fm = FmView::Ready { stations: 4 };
                ui.radio.fm_mono = Some(false);
                ui.radio.fm_wide = Some(false);
                m.navigation.focus = 1;
            },
        ),
        case(
            "68f-fm-tuner-mono",
            at(Screen::Customize, "fm_tuner"),
            |ui, m| {
                ui.radio.fm = FmView::Ready { stations: 4 };
                ui.radio.fm_mono = Some(true);
                ui.radio.fm_wide = Some(true);
                m.navigation.focus = 2;
            },
        ),
        // The empty state with the tuner's row below the search.
        case(
            "68g-fm-no-stations-yet",
            at(Screen::RadioStations, fm),
            |ui, _| {
                ui.radio.fm = FmView::NotScanned;
                ui.radio.last_request = Some(Fm);
                ui.radio.fm_mono = Some(false);
                ui.radio.fm_wide = Some(false);
            },
        ),
        // Now Playing's menu with the Mono row.
        case("68i-fm-station-info", at(Screen::RadioInfo, ""), |ui, _| {
            let mut station = fm_found().remove(2);
            station.tags = "Jazz Rock,Rock music".into();
            station.country = "Finland".into();
            station.homepage = "https://www.radio.example.org/live".into();
            station.description =
                "Music from all over the world, all day long, and the news at the hour.".into();
            ui.radio.info = Some(station);
        }),
        case(
            "68j-fm-station-info-bare",
            at(Screen::RadioInfo, ""),
            |ui, _| {
                // A station that sent no RDS: a frequency and nothing made up.
                ui.radio.info = Some(reborn_platform::fm::station(103_000, None));
            },
        ),
        case(
            "68h-fm-now-playing-menu",
            at(Screen::NowPlaying, ""),
            |ui, m| {
                let station = fm_found().remove(2);
                let mut track = reborn_core::Track::radio(&station);
                track.artist = "Stereo".into();
                let _ = m.replace_queue(vec![track], 0);
                ui.radio.now = Some(station);
                ui.radio.fm_mono = Some(false);
                ui.radio.fm_wide = Some(false);
                m.playback = reborn_core::PlaybackState::Playing;
                ui.model_action(m, reborn_core::Action::ContextMenu);
                m.navigation.modal_focus = 2;
            },
        ),
        case("68e-fm-long-text", at(Screen::NowPlaying, ""), |ui, m| {
            let station = reborn_platform::fm::station(103_000, Some("TESTFM"));
            let mut track = reborn_core::Track::radio(&station);
            track.artist = "Stereo".into();
            let _ = m.replace_queue(vec![track], 0);
            ui.radio.now = Some(station);
            // A radio text of the longest kind: 64 characters.
            ui.radio.fm_text =
                Some("EXAMPLE MOTORS, sales + service = example.com, call us on 555 0100".into());
            m.playback = reborn_core::PlaybackState::Playing;
        }),
        case("68d-fm-now-playing", at(Screen::NowPlaying, ""), |ui, m| {
            let station = fm_found().remove(2);
            let mut track = reborn_core::Track::radio(&station);
            track.artist = "Stereo".into();
            let _ = m.replace_queue(vec![track], 0);
            ui.radio.now = Some(station);
            ui.radio.fm_text =
                Some("CHARLIE Radio - Music from all over the world - all day long".into());
            m.position_ms = 74_000;
            m.playback = reborn_core::PlaybackState::Playing;
        }),
        case("68k-fm-tuner", at(Screen::NowPlaying, ""), tuner(0)),
        // The wheel is one fast detent on: a frequency no search listed, not tuned yet.
        case("68l-fm-tuner-moved", at(Screen::NowPlaying, ""), tuner(1)),
        case(
            "68b-fm-searching",
            at(Screen::RadioStations, fm),
            |ui, _| {
                ui.radio.fm = FmView::Scanning { progress: 40 };
                ui.radio.last_request = Some(Fm);
            },
        ),
        case(
            "68c-fm-nothing-found",
            at(Screen::RadioStations, fm),
            |ui, _| {
                ui.radio.fm = FmView::Ready { stations: 0 };
                ui.radio.last_request = Some(Fm);
            },
        ),
    ]
}

/// Now Playing on the third station with the tuner open and the wheel turned `detents` fast ones.
fn tuner(detents: u8) -> impl Fn(&mut reborn_ui::Ui, &mut AppModel) {
    move |ui, m| {
        let found = fm_found();
        let station = found[2].clone();
        let mut track = reborn_core::Track::radio(&station);
        track.artist = "Stereo".into();
        let _ = m.replace_queue(vec![track], 0);
        ui.radio.now = Some(station);
        ui.radio.fm_marks = found.iter().filter_map(|s| s.fm_khz()).collect();
        ui.radio.fm_signal = Some((-58, true));
        ui.radio.favorites = vec![found[1].key().to_owned()];
        m.playback = reborn_core::PlaybackState::Playing;
        ui.start_tune(m);
        for _ in 0..detents {
            ui.action(m, &[], reborn_core::Action::WheelClockwise(3));
        }
    }
}

/// FM stations whose broadcaster has a logo (made up here, not a real one).
fn fm_logo_cases(at: fn(Screen, &str) -> AppModel) -> Vec<(&'static str, AppModel, Setup)> {
    use reborn_core::RadioRequest::Fm;
    use reborn_ui::FmView;
    vec![
        // The same list with logos (made up here) for the stations whose broadcaster has one: the
        // frequency moves from the tile to the line below the name.
        case(
            "68i-fm-stations-with-logos",
            at(Screen::RadioStations, "FM Radio"),
            |ui, m| {
                ui.radio.fm = FmView::Ready { stations: 4 };
                ui.radio.last_request = Some(Fm);
                let mut stations = fm_found();
                stations[0].favicon = "preview-logo:alpha".into();
                stations[1].favicon = "preview-logo:bravo".into();
                ui.radio.set_stations_in_order(stations.clone());
                ui.radio.now = Some(stations.remove(1));
                ui.radio.fm_mono = Some(false);
                ui.radio.fm_wide = Some(false);
                m.navigation.focus = 2;
            },
        ),
        case(
            "68j-fm-now-playing-logo",
            at(Screen::NowPlaying, ""),
            |ui, m| {
                let mut station = fm_found().remove(2);
                station.favicon = "preview-logo:charlie".into();
                let mut track = reborn_core::Track::radio(&station);
                track.artist = "Stereo".into();
                let _ = m.replace_queue(vec![track], 0);
                ui.radio.now = Some(station);
                ui.radio.fm_text =
                    Some("CHARLIE Radio - Music from all over the world - all day long".into());
                m.position_ms = 74_000;
                m.playback = reborn_core::PlaybackState::Playing;
            },
        ),
    ]
}

/// Three stations known by their RDS names and one by its frequency.
fn fm_found() -> Vec<reborn_core::RadioStation> {
    [
        (92_600, Some("ALPHA")),
        (96_800, Some("BRAVO")),
        (99_400, Some("CHARLIE")),
        (104_500, None),
    ]
    .map(|(khz, name)| reborn_platform::fm::station(khz, name))
    .to_vec()
}

/// Settings → Library with its Wi-Fi Share row, and the share page running and without Wi-Fi.
fn share_cases(at: fn(Screen, &str) -> AppModel) -> Vec<(&'static str, AppModel, Setup)> {
    let page = || at(Screen::SettingsLibrary, reborn_ui::SHARE);
    vec![
        case("69-library", at(Screen::SettingsLibrary, ""), |_, m| {
            m.navigation.focus = 2;
        }),
        case("69b-wifi-share", page(), |ui, _| {
            ui.share.address = "http://192.168.1.23".into();
            ui.share.code = "482913".into();
            ui.share.received = 12;
        }),
        case("69c-wifi-share-no-wifi", page(), |ui, _| {
            ui.wifi.status = reborn_ui::WifiStatus::Disconnected;
        }),
    ]
}
