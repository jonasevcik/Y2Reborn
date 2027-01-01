use super::{avrcp_to_percent, percent_to_avrcp, takeover_level};

#[test]
fn levels_round_trip_and_a_takeover_never_gets_louder() {
    for percent in 0..=100 {
        assert_eq!(avrcp_to_percent(percent_to_avrcp(percent)), percent);
    }
    assert_eq!((percent_to_avrcp(0), percent_to_avrcp(100)), (0, 127));
    // Software at 100 % (the #22 report): the headphones' own level stays.
    assert_eq!(takeover_level(40, 100, 100), 40);
    // Software at 30 % with the headphones at full: 30 % on the headphones.
    assert_eq!(takeover_level(127, 30, 30), 38);
    assert_eq!(takeover_level(0, 100, 100), 0);
    assert!((0..=127).all(|r| takeover_level(r, 55, 55) <= r));
}

#[test]
fn a_later_takeover_starts_no_louder_than_the_level_last_used() {
    // No software level is added any more (100): headphones reporting full,
    // as after pairing, would start at full without the ceiling.
    assert_eq!(takeover_level(127, 100, 32), percent_to_avrcp(32));
    // Their own lower level stays.
    assert_eq!(takeover_level(10, 100, 32), 10);
    // Reconnecting at the level last used changes nothing, also for a level
    // that is not a whole percent (59 is shown as 46 %, which alone is 58).
    for reported in 0..=127 {
        let last = avrcp_to_percent(reported);
        assert_eq!(takeover_level(reported, 100, last), reported);
    }
    // The first takeover, where the ceiling is the software level, is unchanged.
    for software in 0..=100 {
        for reported in 0..=127 {
            assert_eq!(
                takeover_level(reported, software, software),
                takeover_level(reported, software, 100)
            );
        }
    }
}

#[test]
fn the_name_keyboard_stops_where_the_radio_daemon_does() {
    // reborn-ui has no contract types: its limit for the player's name is a copy (#217).
    assert_eq!(
        reborn_ui::keyboard::DEVICE_NAME_MAX_BYTES,
        reborn_platform::bluetooth::NAME_MAX_BYTES
    );
}
