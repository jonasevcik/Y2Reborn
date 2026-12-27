//! FM radio (Y2Linux Beta 8).
//!
//! The kernel owns the tuner, which the platform names (`crate::hardware`:
//! `power`, `frequency` in kHz, `signal`, `scan`, `state`, and on newer kernels `rds`, `mono` and
//! `band`); the tuner's sound
//! arrives as the ALSA capture "Y2 FM Capture" (48 kHz stereo). Like internet
//! radio, a [`Stream`] hands the decoder a pipe: `arecord` writes a streaming
//! WAV into it, so FM plays through the same path as everything else (wired
//! headphones or Bluetooth, volume, pause). The wired headphone cable is the
//! aerial. Stations are found by the tuner's own quality decision (soft-mute
//! tune). Station names and radio text are decoded in [`crate::rds`].
use crate::fm_info;
pub use crate::fm_info::Programme;
use crate::hardware;
use crate::radiodns::About;
use crate::rds;
pub use reborn_core::mhz;
use reborn_core::RadioStation;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

/// Station addresses: `fm:98100` is 98.1 MHz.
pub const SCHEME: &str = "fm:";
pub const KHZ_MIN: u32 = 87_500;
/// The lower limit of the wide band (Japan).
pub const KHZ_MIN_WIDE: u32 = 76_000;
pub const KHZ_MAX: u32 = 108_000;
/// Scan raster (kHz). 100 kHz is the European/US grid of the stock Y2.
pub const SCAN_STEP: u32 = 100;
const ARECORD: &str = "/usr/bin/arecord";
const CAPTURE_NAME: &str = "Y2 FM Capture";
/// The tuner stays on this long after a stream ends, so moving to the next
/// station does not power-cycle it.
const POWER_GRACE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// No FM tuner interface (an older Y2Linux kernel).
    NoTuner,
    /// The tuner's firmware files from the owner's system.img are missing.
    NeedsFirmware,
    Ready,
}

#[derive(Debug, Clone)]
pub struct Paths {
    pub sysfs: PathBuf,
    /// Where the platform names the files the tuner needs.
    pub hardware: PathBuf,
    pub pcm: PathBuf,
    pub arecord: PathBuf,
}
impl Default for Paths {
    fn default() -> Self {
        Self {
            sysfs: hardware::path(hardware::FM),
            hardware: hardware::DIRECTORY.into(),
            pcm: "/proc/asound/pcm".into(),
            arecord: ARECORD.into(),
        }
    }
}

pub fn khz_valid(khz: u32) -> bool {
    (KHZ_MIN_WIDE..=KHZ_MAX).contains(&khz) && khz.is_multiple_of(50)
}

/// The FM station for a frequency, as the radio screens show it: by the name it sent over RDS,
/// else by its frequency.
pub fn station(khz: u32, name: Option<&str>) -> RadioStation {
    RadioStation {
        name: name.map_or_else(|| format!("FM {}", mhz(khz)), str::to_owned),
        url: format!("{SCHEME}{khz}"),
        ..RadioStation::default()
    }
}

/// The frequency of an `fm:` station address.
pub fn station_khz(url: &str) -> Option<u32> {
    url.strip_prefix(SCHEME)?
        .parse()
        .ok()
        .filter(|k| khz_valid(*k))
}

pub fn is_fm(url: &str) -> bool {
    url.starts_with(SCHEME)
}

/// Saved scan result (`/data/reborn/state/fm.json`): the stations and whether
/// a scan ever completed, so a player that receives nothing hides FM; also the
/// names heard and the FM page's two choices. Older versions skip what they
/// do not know.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub scanned: bool,
    pub stations: Vec<u32>,
    /// The frequencies the owner saved by tuning by hand (`keep`): a search leaves them in the list.
    #[serde(default)]
    pub manual: BTreeSet<u32>,
    /// Station names heard over RDS, by kHz.
    #[serde(default)]
    pub names: BTreeMap<u32, String>,
    /// Forced mono.
    #[serde(default)]
    pub mono: bool,
    /// Search from 76 MHz.
    #[serde(default)]
    pub wide: bool,
    /// What the stations' codes told, by kHz: their logo's address.
    #[serde(default)]
    pub ids: BTreeMap<u32, StationId>,
    /// The extended country code last known for a station of that first PI nibble (most send
    /// none): what one of them without its own is taken to have.
    #[serde(default)]
    pub ecc: BTreeMap<u8, u8>,
    /// What the stations' RDS said of their programmes, by kHz.
    #[serde(default)]
    pub programme: BTreeMap<u32, Programme>,
    /// The owner's own logos (`own_logo`), by kHz: the name of the logo they are kept under.
    #[serde(skip)]
    pub own: BTreeMap<u32, String>,
}

/// A station's programme identification and what looking up its logo came to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StationId {
    pub pi: u16,
    /// The station's own extended country code: sent by it, or the one that found its
    /// broadcaster.
    #[serde(default)]
    pub ecc: Option<u8>,
    /// The logo's address, from the station's broadcaster (RadioDNS).
    #[serde(default)]
    pub logo: Option<String>,
    /// What the broadcaster says about the station; none until it was asked for it (a file from
    /// before this was kept asks again once).
    #[serde(default)]
    pub about: Option<About>,
    /// When the broadcaster was last asked (seconds since 1970); 0 never. An old file may hold a
    /// logo with 0: it is asked once more.
    #[serde(default)]
    pub tried: u64,
}

/// How long a station that had no logo is left alone before its broadcaster is asked again.
pub const LOGO_RETRY_SECONDS: u64 = 3 * 24 * 3600;
/// How long a logo found is trusted before its broadcaster is asked again (the old one stays on
/// screen meanwhile and when the answer does not come).
pub const LOGO_REFRESH_SECONDS: u64 = 30 * 24 * 3600;

impl StationId {
    /// How long after the last question the broadcaster is worth asking again.
    pub fn retry_interval(&self) -> u64 {
        if self.logo.is_some() {
            LOGO_REFRESH_SECONDS
        } else {
            LOGO_RETRY_SECONDS
        }
    }

    /// The broadcaster is worth asking: never asked, or not asked for the interval of its answer.
    pub fn wants_lookup(&self, now: u64) -> bool {
        self.tried == 0 || now.saturating_sub(self.tried) >= self.retry_interval()
    }
}

impl Saved {
    /// Put a frequency into the list of stations, or take it out; true when it is in the list now.
    /// One put in is kept over searches, one taken out comes back when a search finds it.
    pub fn keep(&mut self, khz: u32) -> bool {
        if let Some(at) = self.stations.iter().position(|&k| k == khz) {
            self.stations.remove(at);
            self.manual.remove(&khz);
            return false;
        }
        if !khz_valid(khz) {
            return false;
        }
        self.stations.push(khz);
        self.stations.sort_unstable();
        self.manual.insert(khz);
        true
    }

    /// What a search found, with the frequencies saved by hand in the list.
    pub fn found(&mut self, mut stations: Vec<u32>) {
        stations.extend(self.manual.iter().copied());
        stations.sort_unstable();
        stations.dedup();
        self.stations = stations;
        self.scanned = true;
    }

    /// The station as lists and Station Info show it: its name once heard, its logo once known (the
    /// owner's own before its broadcaster's), and what its codes and broadcaster say about it.
    pub fn station(&self, khz: u32) -> RadioStation {
        let mut station = station(khz, self.names.get(&khz).map(String::as_str));
        let id = self.ids.get(&khz);
        let broadcaster = id.and_then(|id| id.logo.clone());
        if let Some(logo) = self.own.get(&khz).cloned().or(broadcaster) {
            station.favicon = logo;
        }
        let ecc = id.and_then(|id| {
            let shared = || self.ecc.get(&((id.pi >> 12) as u8)).copied();
            id.ecc.or_else(shared)
        });
        fm_info::describe(
            &mut station,
            id.map(|id| id.pi),
            ecc,
            self.programme.get(&khz),
            id.and_then(|id| id.about.as_ref()),
        );
        station
    }
}
impl Saved {
    /// Bring a station shown (in a list, on Now Playing, a favorite) up to date with what is known
    /// of its frequency: its logo and what Station Info tells. Its name is not touched. True when
    /// something changed.
    pub fn refresh(&self, shown: &mut RadioStation) -> bool {
        let Some(khz) = station_khz(&shown.url) else {
            return false;
        };
        let fresh = self.station(khz);
        let mut changed = false;
        for (old, new) in [
            (&mut shown.favicon, fresh.favicon),
            (&mut shown.country, fresh.country),
            (&mut shown.tags, fresh.tags),
            (&mut shown.homepage, fresh.homepage),
            (&mut shown.description, fresh.description),
        ] {
            if *old != new {
                *old = new;
                changed = true;
            }
        }
        changed
    }
}

pub fn load(path: &Path) -> Saved {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Saved>(&b).ok())
        .map(|mut s| {
            s.manual.retain(|k| khz_valid(*k));
            s.stations.retain(|k| khz_valid(*k));
            s.stations.extend(s.manual.iter().copied());
            s.stations.sort_unstable();
            s.stations.dedup();
            // A broadcaster asked before it was asked for more than the logo is asked once more.
            for id in s.ids.values_mut().filter(|id| id.about.is_none()) {
                id.tried = 0;
            }
            s
        })
        .unwrap_or_default()
}
pub fn save(path: &Path, saved: &Saved) -> io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&tmp, serde_json::to_vec(saved).map_err(io::Error::other)?)?;
    fs::rename(tmp, path)
}

/// Strongest of neighbours: a strong transmitter can also pass the quality
/// decision one raster step beside its own frequency.
pub fn strongest(found: &[(u32, i32)], step: u32) -> Vec<u32> {
    let mut out: Vec<(u32, i32)> = vec![];
    for &(khz, dbm) in found {
        match out.last_mut() {
            Some(last) if khz - last.0 <= step => {
                if dbm > last.1 {
                    *last = (khz, dbm);
                }
            }
            _ => out.push((khz, dbm)),
        }
    }
    out.into_iter().map(|(k, _)| k).collect()
}

impl Paths {
    pub fn availability(&self) -> Availability {
        if !self.sysfs.join("power").exists() {
            return Availability::NoTuner;
        }
        let present = hardware::fm_firmware(&self.hardware)
            .iter()
            .all(|file| fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() > 0));
        if present {
            Availability::Ready
        } else {
            Availability::NeedsFirmware
        }
    }
    fn write(&self, name: &str, value: &str) -> io::Result<()> {
        fs::write(self.sysfs.join(name), value)
    }
    pub fn powered(&self) -> bool {
        fs::read_to_string(self.sysfs.join("power")).is_ok_and(|s| s.trim() == "1")
    }
    pub fn power(&self, on: bool) -> io::Result<()> {
        if on == self.powered() {
            return Ok(());
        }
        self.write("power", if on { "1" } else { "0" })
    }
    pub fn tune(&self, khz: u32) -> io::Result<()> {
        if !khz_valid(khz) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not an FM frequency",
            ));
        }
        if khz < KHZ_MIN {
            self.set_wide(true)?;
        }
        self.write("frequency", &khz.to_string())
    }
    /// Whether the kernel has this control (older ones lack `rds`, `mono` and `band`).
    pub fn has(&self, control: &str) -> bool {
        self.sysfs.join(control).exists()
    }
    pub fn set_mono(&self, mono: bool) -> io::Result<()> {
        if !self.has("mono") {
            return Ok(());
        }
        self.write("mono", if mono { "1" } else { "0" })
    }
    pub fn set_wide(&self, wide: bool) -> io::Result<()> {
        if !self.has("band") {
            return Ok(());
        }
        let low = if wide { KHZ_MIN_WIDE } else { KHZ_MIN };
        self.write("band", &low.to_string())
    }
    /// RDS reception on or off; the tuner must be on.
    pub fn set_rds(&self, on: bool) -> io::Result<()> {
        self.write("rds", if on { "1" } else { "0" })
    }
    /// The RDS groups the kernel holds for the station tuned now.
    pub fn rds(&self) -> Vec<rds::Group> {
        fs::read_to_string(self.sysfs.join("rds")).map_or_else(|_| vec![], |t| rds::parse(&t))
    }
    /// The frequency tuned now, in kHz.
    pub fn frequency(&self) -> Option<u32> {
        let text = fs::read_to_string(self.sysfs.join("frequency")).ok()?;
        text.trim().parse().ok()
    }
    /// dBm and stereo of the station tuned now.
    pub fn signal(&self) -> Option<(i32, bool)> {
        let text = fs::read_to_string(self.sysfs.join("signal")).ok()?;
        let mut dbm = None;
        let mut stereo = None;
        for part in text.split_whitespace() {
            if let Some(v) = part.strip_prefix("rssi_dbm=") {
                dbm = v.parse().ok();
            } else if let Some(v) = part.strip_prefix("stereo=") {
                stereo = Some(v == "1");
            }
        }
        Some((dbm?, stereo?))
    }
    /// Percent of a scan that is running (lock-free kernel state).
    pub fn progress(&self) -> Option<u8> {
        let text = fs::read_to_string(self.sysfs.join("state")).ok()?;
        text.split_whitespace()
            .find_map(|p| p.strip_prefix("progress="))
            .and_then(|v| v.parse::<i32>().ok())
            .map(|v| v.clamp(0, 100) as u8)
    }
    /// Search the band (blocks for the whole scan, ~10–30 s). The search holds the tuner as a
    /// stream does: else the power-off still pending from the station it stopped cuts it short.
    pub fn scan(&self, wide: bool) -> io::Result<Vec<u32>> {
        STREAMS.lock().unwrap_or_else(|e| e.into_inner()).0 += 1;
        let result = self
            .set_wide(wide)
            .and_then(|_| self.power(true))
            .and_then(|_| self.write("scan", &SCAN_STEP.to_string()))
            .and_then(|_| fs::read_to_string(self.sysfs.join("scan")));
        release(self);
        result.map(|text| strongest(&parse_scan(&text), SCAN_STEP))
    }
    pub fn cancel_scan(&self) -> io::Result<()> {
        self.write("scan", "0")
    }
    /// The ALSA device of the tuner's capture, from /proc/asound/pcm
    /// ("00-02: Y2 FM Capture … : capture 1").
    pub fn capture_device(&self) -> Option<String> {
        let text = fs::read_to_string(&self.pcm).ok()?;
        text.lines().find_map(|line| {
            let (id, rest) = line.split_once(':')?;
            if !rest.contains(CAPTURE_NAME) || !rest.contains("capture") {
                return None;
            }
            let (card, device) = id.trim().split_once('-')?;
            Some(format!(
                "hw:{},{}",
                card.parse::<u32>().ok()?,
                device.parse::<u32>().ok()?
            ))
        })
    }
}

fn parse_scan(text: &str) -> Vec<(u32, i32)> {
    let mut found: Vec<(u32, i32)> = text
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let khz = parts.next()?.parse().ok().filter(|k| khz_valid(*k))?;
            let dbm = parts.next()?.parse().ok()?;
            Some((khz, dbm))
        })
        .collect();
    found.sort();
    found
}

/// Streams alive now, and a generation that a late power-off checks.
static STREAMS: Mutex<(u64, u64)> = Mutex::new((0, 0));
/// One FM station playing: the tuner on and tuned, `arecord` writing the
/// tuner's sound as a WAV stream into the pipe the decoder reads.
pub struct Stream {
    out: ChildStdout,
    child: Child,
    paths: Paths,
}
impl Stream {
    pub fn start(url: &str) -> io::Result<Self> {
        Self::start_with(Paths::default(), url)
    }
    pub fn start_with(paths: Paths, url: &str) -> io::Result<Self> {
        let khz = station_khz(url)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not an FM station"))?;
        match paths.availability() {
            Availability::NoTuner => return Err(io::Error::other("this player has no FM tuner")),
            Availability::NeedsFirmware => {
                return Err(io::Error::other("FM needs the tuner firmware"))
            }
            Availability::Ready => {}
        }
        let device = paths
            .capture_device()
            .ok_or_else(|| io::Error::other("FM sound input missing"))?;
        {
            let mut s = STREAMS.lock().unwrap_or_else(|e| e.into_inner());
            s.0 += 1;
            s.1 += 1;
        }
        let started = paths
            .power(true)
            .and_then(|_| paths.tune(khz))
            .and_then(|_| {
                Command::new(&paths.arecord)
                    .args([
                        "-q", "-D", &device, "-f", "S16_LE", "-c", "2", "-r", "48000",
                    ])
                    .args(["-t", "wav"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
            });
        let piped = started.and_then(|mut child| match child.stdout.take() {
            Some(out) => Ok((child, out)),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                Err(io::Error::other("FM capture has no output"))
            }
        });
        match piped {
            Ok((child, out)) => Ok(Self { out, child, paths }),
            Err(error) => {
                release(&paths);
                Err(error)
            }
        }
    }
    pub fn reader(&self) -> BorrowedFd<'_> {
        self.out.as_fd()
    }
    pub fn khz(url: &str) -> Option<u32> {
        station_khz(url)
    }
    /// Signal of the station playing, for Now Playing.
    pub fn signal(&self) -> Option<(i32, bool)> {
        self.paths.signal()
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        // Killed first, so a full pipe cannot keep wait() from returning; the pipe closes with
        // the stream.
        let _ = self.child.kill();
        let _ = self.child.wait();
        release(&self.paths);
    }
}

/// A stream or a search ended: switch the tuner off after a grace period unless
/// another stream started meanwhile.
fn release(paths: &Paths) {
    let generation = {
        let mut s = STREAMS.lock().unwrap_or_else(|e| e.into_inner());
        s.0 = s.0.saturating_sub(1);
        s.1
    };
    let paths = paths.clone();
    let _ = std::thread::Builder::new()
        .name("fm-power-off".into())
        .spawn(move || {
            std::thread::sleep(POWER_GRACE);
            let idle = STREAMS
                .lock()
                .map(|s| s.0 == 0 && s.1 == generation)
                .unwrap_or(false);
            if idle {
                let _ = paths.power(false);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn tempdir(name: &str) -> Dir {
        let root = std::env::temp_dir().join(format!("reborn-fm-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Dir(root)
    }

    fn fake(root: &Path) -> Paths {
        let p = Paths {
            sysfs: root.join("fm"),
            hardware: root.join("hardware"),
            pcm: root.join("pcm"),
            arecord: root.join("arecord"),
        };
        fs::create_dir_all(&p.sysfs).unwrap();
        fs::create_dir_all(&p.hardware).unwrap();
        p
    }

    #[test]
    fn availability_needs_the_tuner_and_its_files() {
        let dir = tempdir("avail");
        let p = fake(dir.path());
        assert_eq!(p.availability(), Availability::NoTuner);
        fs::write(p.sysfs.join("power"), "0\n").unwrap();
        assert_eq!(p.availability(), Availability::Ready, "it asks for none");
        for name in ["patch", "coeff"] {
            let link = p.hardware.join(format!("fm-firmware-{name}"));
            std::os::unix::fs::symlink(dir.path().join(name), link).unwrap();
        }
        assert_eq!(p.availability(), Availability::NeedsFirmware);
        fs::write(dir.path().join("patch"), [1; 1028]).unwrap();
        assert_eq!(p.availability(), Availability::NeedsFirmware);
        fs::write(dir.path().join("coeff"), [1; 1092]).unwrap();
        assert_eq!(p.availability(), Availability::Ready);
    }

    #[test]
    fn only_a_station_below_the_usual_band_widens_it() {
        let dir = tempdir("edge");
        let p = fake(dir.path());
        fs::write(p.sysfs.join("band"), "87500").unwrap();
        p.tune(KHZ_MIN).unwrap();
        assert_eq!(fs::read_to_string(p.sysfs.join("band")).unwrap(), "87500");
        p.tune(KHZ_MIN - 100).unwrap();
        assert_eq!(fs::read_to_string(p.sysfs.join("band")).unwrap(), "76000");
    }

    #[test]
    fn stations_frequencies_and_names() {
        assert_eq!(mhz(98_100), "98.1 MHz");
        assert_eq!(mhz(87_500), "87.5 MHz");
        assert_eq!(mhz(104_450), "104.45 MHz");
        let s = station(98_100, None);
        assert_eq!(s.name, "FM 98.1 MHz");
        assert_eq!(s.fm_frequency(), None);
        let named = station(98_100, Some("CHARLIE"));
        assert_eq!(
            (named.name.as_str(), named.key()),
            ("CHARLIE", s.url.as_str())
        );
        assert_eq!(named.fm_frequency().as_deref(), Some("98.1 MHz"));
        // The tile keeps the frequency under a name; an internet station's tile is its name.
        assert_eq!(named.tile_name(), "FM 98.1 MHz");
        let internet = RadioStation {
            name: "Jazz".into(),
            url: "https://x".into(),
            ..RadioStation::default()
        };
        assert_eq!(internet.tile_name(), "Jazz");
        assert_eq!(station_khz(&s.url), Some(98_100));
        assert!(is_fm(&s.url) && !is_fm("https://x"));
        assert_eq!(station_khz("fm:76000"), Some(76_000));
        assert_eq!(station_khz("fm:75950"), None);
        assert_eq!(station_khz("fm:98120"), None);
        assert_eq!(station_khz("fm:108050"), None);
        assert_eq!(station_khz("fm:abc"), None);
    }

    #[test]
    fn scan_results_keep_the_strongest_neighbour() {
        let found =
            parse_scan("98100 -70\n87500 -80\n98200 -60\n98300 -75\n105000 -90\nbad\n90 1\n");
        assert_eq!(found[0], (87_500, -80));
        assert_eq!(strongest(&found, 100), vec![87_500, 98_200, 105_000]);
        assert_eq!(strongest(&[], 100), Vec::<u32>::new());
    }

    #[test]
    fn signal_progress_and_capture_device() {
        let dir = tempdir("signal");
        let p = fake(dir.path());
        fs::write(p.sysfs.join("signal"), "rssi_dbm=-62 stereo=1\n").unwrap();
        assert_eq!(p.signal(), Some((-62, true)));
        fs::write(
            p.sysfs.join("state"),
            "powered=1 lost=0 khz=98100 chip=6627 rom=0 patch=0001 progress=42 error=0\n",
        )
        .unwrap();
        assert_eq!(p.progress(), Some(42));
        let playback = "00-00: Y2 Headphone Playback (*) :  : playback 1\n";
        let capture = "00-02: Y2 FM Capture snd-soc-dummy-dai-2 :  : capture 1\n";
        fs::write(&p.pcm, format!("{playback}{capture}")).unwrap();
        assert_eq!(p.capture_device().as_deref(), Some("hw:0,2"));
        fs::write(&p.pcm, "00-00: Y2 Headphone Playback (*) :  : playback 1\n").unwrap();
        assert_eq!(p.capture_device(), None);
    }

    #[test]
    fn saved_scan_round_trips_and_drops_bad_entries() {
        let dir = tempdir("saved");
        let path = dir.path().join("state/fm.json");
        assert_eq!(load(&path), Saved::default());
        save(
            &path,
            &Saved {
                scanned: true,
                stations: vec![98_100, 98_100, 1, 104_400],
                names: [(98_100, "CHARLIE".to_owned())].into(),
                mono: true,
                ..Saved::default()
            },
        )
        .unwrap();
        assert_eq!(
            load(&path),
            Saved {
                scanned: true,
                stations: vec![98_100, 104_400],
                names: [(98_100, "CHARLIE".to_owned())].into(),
                mono: true,
                wide: false,
                ..Saved::default()
            }
        );
        // A file from before the names and choices, and one an older version wrote back.
        fs::write(&path, r#"{"scanned":true,"stations":[98100]}"#).unwrap();
        assert!(load(&path).names.is_empty() && !load(&path).mono);
        // The codes and logos of the stations are kept; the owner's own follow their folder.
        let mut saved = Saved {
            scanned: true,
            stations: vec![98_100],
            ..Saved::default()
        };
        saved.ids.insert(
            98_100,
            StationId {
                pi: 0x5c40,
                ecc: Some(0xa3),
                logo: Some("https://example.org/logo.png".to_owned()),
                about: Some(About {
                    description: Some("Music for the day".to_owned()),
                    website: Some("https://example.org/".to_owned()),
                    genres: vec!["Rock".to_owned()],
                    country: Some("fi".to_owned()),
                }),
                tried: 7,
            },
        );
        saved.ecc.insert(5, 0xa3);
        saved.own.insert(98_100, "fm-logo:98100:1".to_owned());
        save(&path, &saved).unwrap();
        let back = load(&path);
        assert_eq!((&back.ids, &back.ecc), (&saved.ids, &saved.ecc));
        assert!(back.own.is_empty());
    }

    #[test]
    fn a_frequency_kept_by_hand_stays_in_the_list_over_searches() {
        let mut saved = Saved {
            scanned: true,
            stations: vec![90_700, 98_100],
            ..Saved::default()
        };
        assert!(saved.keep(95_800));
        assert_eq!(saved.stations, [90_700, 95_800, 98_100]);
        // A frequency the tuner cannot take is not put in.
        assert!(!saved.keep(60_000));
        assert!(!saved.stations.contains(&60_000));
        // A search lists what it found and what was kept by hand.
        saved.found(vec![98_100, 101_700]);
        assert_eq!(saved.stations, [95_800, 98_100, 101_700]);
        assert!(saved.scanned);
        // Taking one out of the list takes it out for good, a found one until it is found again.
        assert!(!saved.keep(95_800));
        assert!(!saved.keep(98_100));
        saved.found(vec![98_100]);
        assert_eq!(saved.stations, [98_100]);
        assert!(saved.manual.is_empty());
    }

    #[test]
    fn what_was_kept_by_hand_survives_a_restart_and_an_old_file_loads() {
        let dir = tempdir("manual");
        let path = dir.path().join("state/fm.json");
        let mut saved = Saved::default();
        saved.keep(104_900);
        save(&path, &saved).unwrap();
        let back = load(&path);
        assert_eq!(
            (back.stations, back.manual),
            (vec![104_900], [104_900].into())
        );
        // A file from before it: the list is as it was, nothing kept by hand.
        fs::write(&path, r#"{"scanned":true,"stations":[98100]}"#).unwrap();
        let old = load(&path);
        assert_eq!((old.stations, old.manual.len()), (vec![98_100], 0));
        // A kept frequency missing from the list (an older version wrote the list back) is in it.
        fs::write(
            &path,
            r#"{"scanned":true,"stations":[98100],"manual":[104900]}"#,
        )
        .unwrap();
        assert_eq!(load(&path).stations, [98_100, 104_900]);
    }

    #[test]
    fn a_station_shows_what_its_codes_and_its_broadcaster_say() {
        let mut saved = Saved::default();
        // Nothing heard: a frequency and nothing else.
        let bare = saved.station(98_100);
        assert_eq!(
            (
                bare.country.as_str(),
                bare.tags.as_str(),
                bare.homepage.as_str()
            ),
            ("", "", "")
        );
        saved.ids.insert(
            98_100,
            StationId {
                pi: 0x6c40,
                about: Some(About {
                    description: Some("Music for the day".to_owned()),
                    website: Some("https://radio.example.org/".to_owned()),
                    genres: vec!["Talk".to_owned()],
                    country: None,
                }),
                ..StationId::default()
            },
        );
        saved.programme.insert(
            98_100,
            Programme {
                pty: 11,
                name: None,
            },
        );
        // Without a country code the station's country is not guessed.
        let station = saved.station(98_100);
        assert_eq!(station.country, "");
        assert_eq!(station.genres(3), ["Rock Music", "Talk"]);
        assert_eq!(station.homepage, "https://radio.example.org/");
        // The code another station of that first digit sent names it.
        saved.ecc.insert(6, 0xe1);
        assert_eq!(saved.station(98_100).country, "Finland");
        // Its own code stands over that.
        saved.ids.get_mut(&98_100).unwrap().ecc = Some(0xe1);
        saved.ecc.insert(6, 0xe3);
        assert_eq!(saved.station(98_100).country, "Finland");
        // A station on the screen is brought up to date, its name left alone.
        let mut shown = station_for_test(98_100, "KEPT");
        assert!(saved.refresh(&mut shown));
        assert_eq!(
            (shown.name.as_str(), shown.country.as_str()),
            ("KEPT", "Finland")
        );
        assert!(!saved.refresh(&mut shown), "nothing new the second time");
        let mut stream = RadioStation {
            url: "http://example.org/stream".into(),
            ..RadioStation::default()
        };
        assert!(!saved.refresh(&mut stream), "an internet station is not FM");
    }

    fn station_for_test(khz: u32, name: &str) -> RadioStation {
        station(khz, Some(name))
    }

    #[test]
    fn a_file_from_before_the_broadcasters_words_asks_the_broadcaster_once_more() {
        let path =
            std::env::temp_dir().join(format!("reborn-fm-about-{}.json", std::process::id()));
        fs::write(
            &path,
            r#"{"scanned":true,"stations":[98100,99200],"ids":{
                "98100":{"pi":23616,"logo":"https://example.org/a.png","tried":500},
                "99200":{"pi":23617,"tried":600,"about":{}}}}"#,
        )
        .unwrap();
        let saved = load(&path);
        // The first was asked before there was anything to ask for but a logo: its logo stays.
        assert_eq!(saved.ids[&98_100].tried, 0);
        assert!(saved.ids[&98_100].wants_lookup(1_000));
        assert_eq!(saved.station(98_100).favicon, "https://example.org/a.png");
        // The second was asked for it already.
        assert_eq!(saved.ids[&99_200].tried, 600);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn a_station_is_asked_for_its_logo_and_again_after_a_pause_that_is_longer_once_it_has_one() {
        let day = 24 * 3600;
        let mut id = StationId::default();
        assert!(id.wants_lookup(1_000));
        id.tried = 1_000_000;
        assert!(!id.wants_lookup(1_000_000 + 2 * day));
        assert!(id.wants_lookup(1_000_000 + 3 * day));
        // A logo found is trusted for a month, then asked again.
        id.logo = Some("https://example.org/logo.png".to_owned());
        assert!(!id.wants_lookup(1_000_000 + 29 * day));
        assert!(id.wants_lookup(1_000_000 + 30 * day));
        // A file from before the refresh: a logo that was never dated is asked once.
        id.tried = 0;
        assert!(id.wants_lookup(1_000));
    }

    #[test]
    fn newer_controls_are_used_only_when_the_kernel_has_them() {
        let dir = tempdir("controls");
        let p = fake(dir.path());
        p.set_mono(true).unwrap();
        p.set_wide(true).unwrap();
        p.tune(80_000).unwrap();
        assert!(!p.has("mono") && !p.has("band"));
        assert!(p.rds().is_empty());
        for control in ["mono", "band", "rds"] {
            fs::write(p.sysfs.join(control), "").unwrap();
        }
        p.set_mono(true).unwrap();
        p.tune(80_000).unwrap();
        assert_eq!(fs::read_to_string(p.sysfs.join("mono")).unwrap(), "1");
        assert_eq!(fs::read_to_string(p.sysfs.join("band")).unwrap(), "76000");
        assert_eq!(p.frequency(), Some(80_000));
        p.set_wide(false).unwrap();
        assert_eq!(fs::read_to_string(p.sysfs.join("band")).unwrap(), "87500");
        fs::write(p.sysfs.join("rds"), "7 5201 0408 e0cd 5261 f\n").unwrap();
        assert_eq!(p.rds()[0].blocks[3], 0x5261);
    }

    #[test]
    fn a_stream_powers_tunes_records_and_powers_off_after_the_grace() {
        let dir = tempdir("stream");
        let p = fake(dir.path());
        fs::write(p.sysfs.join("power"), "0\n").unwrap();
        for n in ["fm-firmware-patch", "fm-firmware-coeff"] {
            fs::write(p.hardware.join(n), [1; 8]).unwrap();
        }
        fs::write(&p.pcm, "00-02: Y2 FM Capture x :  : capture 1\n").unwrap();
        // A stand-in arecord: records its arguments, writes a few bytes.
        let args = dir.path().join("args");
        fs::write(
            &p.arecord,
            format!(
                "#!/bin/sh\necho \"$@\" > {}\nprintf RIFF\nsleep 30\n",
                args.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p.arecord, fs::Permissions::from_mode(0o755)).unwrap();
        let stream = Stream::start_with(p.clone(), "fm:98100").unwrap();
        let mut head = [0u8; 4];
        let mut file = fs::File::from(stream.reader().try_clone_to_owned().unwrap());
        use std::io::Read;
        file.read_exact(&mut head).unwrap();
        assert_eq!(&head, b"RIFF");
        assert_eq!(fs::read_to_string(p.sysfs.join("power")).unwrap(), "1");
        assert_eq!(
            fs::read_to_string(p.sysfs.join("frequency")).unwrap(),
            "98100"
        );
        let recorded = fs::read_to_string(&args).unwrap();
        assert!(
            recorded.contains("-D hw:0,2")
                && recorded.contains("-r 48000")
                && recorded.contains("-t wav")
        );
        drop(file);
        drop(stream);
        assert_eq!(fs::read_to_string(p.sysfs.join("power")).unwrap(), "1"); // grace

        // A search right after: the power-off still pending must not cut it. A pipe stands in for
        // the scan file, so the search lasts until its step is read.
        let scan = p.sysfs.join("scan");
        let _ = fs::remove_file(&scan);
        assert!(Command::new("mkfifo")
            .arg(&scan)
            .status()
            .unwrap()
            .success());
        let searching = {
            let p = p.clone();
            std::thread::spawn(move || p.scan(false))
        };
        std::thread::sleep(POWER_GRACE + Duration::from_millis(400));
        assert_eq!(fs::read_to_string(p.sysfs.join("power")).unwrap(), "1");
        assert_eq!(fs::read_to_string(&scan).unwrap(), "100");
        fs::write(&scan, "").unwrap();
        assert!(searching.join().unwrap().unwrap().is_empty());
        std::thread::sleep(POWER_GRACE + Duration::from_millis(400));
        assert_eq!(fs::read_to_string(p.sysfs.join("power")).unwrap(), "0");
        assert!(Stream::start_with(p.clone(), "https://x").is_err());
        fs::write(p.hardware.join("fm-firmware-coeff"), []).unwrap();
        assert!(Stream::start_with(p, "fm:98100").is_err());
    }
}
