//! The owner's own logos for FM stations: pictures put into a `Radio/Logos` folder (over USB, on
//! the card or on internal storage), named by the station's programme identification (`a1b2.png`)
//! or its frequency in kHz (`103000.png`). They need no network, serve a station its broadcaster
//! does not register, and win over what a broadcaster publishes.
//!
//! A picture is copied into the logo cache under the key of a made-up address
//! (`fm-logo:<name>:<modified>`), which the station then carries as its logo: the app finds the
//! file there and decodes it like any logo it has downloaded, and a picture that is replaced
//! under the same name is a new logo (another modified time, another key).
use crate::fm::Saved;
use crate::radio;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Pictures bigger than this are left alone (the logos of the internet are a few kilobytes).
const MAX_BYTES: u64 = 2_000_000;

/// The folders the owner's logos are looked for in, below a storage root.
pub fn folders(roots: &[PathBuf]) -> Vec<PathBuf> {
    roots
        .iter()
        .map(|r| r.join("Radio").join("Logos"))
        .collect()
}

/// A station's own logos: by kHz, the address its station carries. Pictures are copied into
/// `cache`; a file that is not a picture, or is too big, is left out.
pub fn own_logos(folders: &[PathBuf], saved: &Saved, cache: &Path) -> BTreeMap<u32, String> {
    let mut by_khz: BTreeMap<u32, String> = BTreeMap::new();
    let mut by_pi: BTreeMap<u16, String> = BTreeMap::new();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        files.sort();
        for path in files {
            let Some((stem, address)) = adopt(&path, cache) else {
                continue;
            };
            if stem.len() == 4 {
                if let Ok(pi) = u16::from_str_radix(&stem, 16) {
                    by_pi.entry(pi).or_insert(address);
                }
            } else if let Ok(khz) = stem.parse::<u32>() {
                by_khz.entry(khz).or_insert(address);
            }
        }
    }
    // By code first, then by frequency, for the stations known by either.
    let mut own = BTreeMap::new();
    for (khz, id) in &saved.ids {
        if let Some(address) = by_pi.get(&id.pi) {
            own.insert(*khz, address.clone());
        }
    }
    for (khz, address) in by_khz {
        own.entry(khz).or_insert(address);
    }
    own
}

/// A name a station can have: its programme code (four hex digits) or its frequency in kHz. Other
/// pictures in the folder are left unread.
fn is_station_name(stem: &str) -> bool {
    if stem.len() == 4 {
        return stem.chars().all(|c| c.is_ascii_hexdigit());
    }
    stem.parse::<u32>()
        .is_ok_and(|khz| (crate::fm::KHZ_MIN_WIDE..=crate::fm::KHZ_MAX).contains(&khz))
}

/// One file of the folder: its lower-case name without the extension, and the address of its
/// picture, copied into the cache if that is not done yet.
fn adopt(path: &Path, cache: &Path) -> Option<(String, String)> {
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    if !is_station_name(&stem) {
        return None;
    }
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let address = format!("fm-logo:{stem}:{modified}");
    let file = radio::logo_file(cache, reborn_core::logo_key(&address));
    if !file.exists() {
        let bytes = std::fs::read(path).ok()?;
        let picture = radio::logo_picture(&bytes)?;
        std::fs::create_dir_all(file.parent()?).ok()?;
        reborn_core::atomic_write(&file, picture).ok()?;
    }
    Some((stem, address))
}

#[cfg(test)]
#[path = "fm_logos_tests.rs"]
mod tests;
