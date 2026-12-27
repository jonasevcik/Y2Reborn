use super::*;
use crate::fm::StationId;

/// A temporary storage root with a `Radio/Logos` folder and a cache folder.
fn roots(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("reborn-fm-logos-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let logos = root.join("Radio/Logos");
    std::fs::create_dir_all(&logos).expect("folder");
    let cache = root.join("cache");
    (root, logos, cache)
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really a picture, only a signature";

fn saved(codes: &[(u32, u16)]) -> Saved {
    Saved {
        ids: codes
            .iter()
            .map(|&(khz, pi)| {
                let id = StationId {
                    pi,
                    ..StationId::default()
                };
                (khz, id)
            })
            .collect(),
        ..Saved::default()
    }
}

#[test]
fn a_picture_by_code_or_by_frequency_becomes_the_stations_logo() {
    let (root, logos, cache) = roots("names");
    std::fs::write(logos.join("A1B2.PNG"), PNG).unwrap();
    std::fs::write(logos.join("98100.png"), PNG).unwrap();
    std::fs::write(logos.join("notes.txt"), b"not a station").unwrap();
    std::fs::write(logos.join("c3d4.png"), b"not a picture").unwrap();
    let saved = saved(&[(103_300, 0xa1b2), (93_500, 0xc3d4)]);
    let own = own_logos(std::slice::from_ref(&logos), &saved, &cache);
    // By code, whatever its case; by frequency without a code; a non-picture is no logo.
    assert!(own[&103_300].starts_with("fm-logo:a1b2:"), "{own:?}");
    assert!(own[&98_100].starts_with("fm-logo:98100:"), "{own:?}");
    assert_eq!(own.len(), 2, "{own:?}");
    // A picture named like no station is not even read into the cache.
    std::fs::write(logos.join("holiday.png"), PNG).unwrap();
    own_logos(std::slice::from_ref(&logos), &saved, &cache);
    let cached = std::fs::read_dir(cache.join("radio-logos"))
        .unwrap()
        .count();
    assert_eq!(cached, 2);
    // The picture is in the cache, where the app looks for the logo of that address.
    let file = radio::logo_file(&cache, reborn_core::logo_key(&own[&103_300]));
    assert_eq!(std::fs::read(file).unwrap(), PNG);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_code_wins_over_the_frequency_and_a_missing_folder_is_no_trouble() {
    let (root, logos, cache) = roots("order");
    std::fs::write(logos.join("a1b2.png"), PNG).unwrap();
    std::fs::write(logos.join("103300.jpg"), [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]).unwrap();
    let saved = saved(&[(103_300, 0xa1b2)]);
    let own = own_logos(&[root.join("missing"), logos], &saved, &cache);
    assert!(own[&103_300].starts_with("fm-logo:a1b2:"), "{own:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_replaced_picture_is_another_logo() {
    let (root, logos, cache) = roots("replaced");
    let file = logos.join("103300.png");
    std::fs::write(&file, PNG).unwrap();
    let saved = Saved::default();
    let first = own_logos(std::slice::from_ref(&logos), &saved, &cache)[&103_300].clone();
    // The same name an hour later.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(later)
        .unwrap();
    let second = own_logos(&[logos], &saved, &cache)[&103_300].clone();
    assert_ne!(first, second);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_folders_lie_below_each_root() {
    let roots = [
        PathBuf::from("/media/internal/music"),
        PathBuf::from("/media/sd"),
    ];
    assert_eq!(
        folders(&roots),
        [
            PathBuf::from("/media/internal/music/Radio/Logos"),
            PathBuf::from("/media/sd/Radio/Logos")
        ]
    );
}

#[test]
fn a_station_shows_the_owners_logo_before_the_broadcasters() {
    let mut saved = saved(&[(103_300, 0xa1b2)]);
    saved.ids.get_mut(&103_300).unwrap().logo = Some("https://x/logo.png".to_owned());
    assert_eq!(saved.station(103_300).favicon, "https://x/logo.png");
    saved.own.insert(103_300, "fm-logo:a1b2:5".to_owned());
    assert_eq!(saved.station(103_300).favicon, "fm-logo:a1b2:5");
    assert_eq!(saved.station(98_100).favicon, "", "no code, no logo");
}

#[test]
fn a_picture_too_big_for_a_logo_is_left_out() {
    let (root, logos, cache) = roots("size");
    let picture = |bytes: u64| {
        let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
        data.resize(bytes as usize, 0);
        data
    };
    std::fs::write(logos.join("103300.png"), picture(MAX_BYTES)).unwrap();
    std::fs::write(logos.join("97900.png"), picture(MAX_BYTES + 1)).unwrap();
    let own = own_logos(std::slice::from_ref(&logos), &Saved::default(), &cache);
    assert_eq!(own.keys().copied().collect::<Vec<_>>(), [103_300]);
    let _ = std::fs::remove_dir_all(root);
}
