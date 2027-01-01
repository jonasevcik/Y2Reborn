use super::{
    avrcp_to_percent, level_under_headphones, percent_to_avrcp, takeover_level, volume_given_back,
};

#[test]
fn levels_round_trip_and_a_takeover_never_gets_louder() {
    for percent in 0..=100 {
        assert_eq!(avrcp_to_percent(percent_to_avrcp(percent)), percent);
    }
    assert_eq!((percent_to_avrcp(0), percent_to_avrcp(100)), (0, 127));
    // Software at 100 % (the #22 report): the headphones' own level stays.
    assert_eq!(takeover_level(40, 100), 40);
    // Software at 30 % with the headphones at full: 30 % on the headphones.
    assert_eq!(takeover_level(127, 30), 38);
    assert_eq!(takeover_level(0, 100), 0);
    assert!((0..=127).all(|r| takeover_level(r, 55) <= r));
}

#[test]
fn the_player_lowers_headphones_further_near_the_bottom_of_the_range() {
    assert!((30..=100).all(|v| level_under_headphones(v) == 100));
    assert_eq!(level_under_headphones(20), 80);
    assert_eq!(level_under_headphones(10), 60);
    assert_eq!(level_under_headphones(0), 0);
    // Every step down is quieter, none jumps back up.
    assert!((1..=30).all(|v| level_under_headphones(v - 1) < level_under_headphones(v)));
}

#[test]
fn headphones_refusing_their_volume_are_never_made_louder() {
    // Unplugged or switched away: the wired volume comes back as it was.
    assert_eq!(volume_given_back(70, None), 70);
    // Still playing, at the software level of a volume under the quiet range.
    let playing = level_under_headphones(10);
    assert_eq!(volume_given_back(70, Some(playing)), playing);
    assert_eq!(volume_given_back(30, Some(playing)), 30);
}

#[test]
fn the_name_keyboard_stops_where_the_radio_daemon_does() {
    // reborn-ui has no contract types: its limit for the player's name is a copy (#217).
    assert_eq!(
        reborn_ui::keyboard::DEVICE_NAME_MAX_BYTES,
        reborn_platform::bluetooth::NAME_MAX_BYTES
    );
}
