use super::*;
use std::cell::RefCell;
use std::rc::Rc;

/// A fake controller: its frame, and the mode writes it got.
#[derive(Default)]
struct Chip {
    frame: [u8; 9],
    writes: Vec<u8>,
    refuse: bool,
}

struct Fake(Rc<RefCell<Chip>>);

impl Bus for Fake {
    fn transfer(&mut self, out: &[u8], into: &mut [u8]) -> bool {
        let mut chip = self.0.borrow_mut();
        if let [5, mode] = out {
            if chip.refuse {
                return false;
            }
            chip.frame[5] = *mode;
            chip.writes.push(*mode);
        } else {
            into.copy_from_slice(&chip.frame);
        }
        true
    }
}

/// A frame after a rotation, in normal mode.
fn chip() -> Rc<RefCell<Chip>> {
    Rc::new(RefCell::new(Chip {
        frame: [0xAA, 0x55, 3, 0, 1, 0, 1, 0, 0],
        ..Chip::default()
    }))
}

fn own(chip: &Rc<RefCell<Chip>>, name: &str) -> OwnWheel<Fake> {
    let dir = std::env::temp_dir().join(format!("reborn-own-wheel-{}-{name}", std::process::id()));
    let wheel = Wheel::new(Fake(Rc::clone(chip)), dir.join("marker"));
    OwnWheel::new(wheel, dir.join("config"))
}

/// Short travel, so the tests of the counting need few events.
const FINE: Thresholds = Thresholds {
    first: 2,
    next: 1,
    reverse: 2,
};

/// The mask of a finger at position 0..30: one pad on even positions, two on odd ones.
fn at(position: i32) -> u16 {
    let pad = (position.rem_euclid(30) / 2) as u16;
    let one = 1u16 << pad;
    if position.rem_euclid(2) == 0 {
        one
    } else {
        one | 1 << ((pad + 1) % 15)
    }
}

/// The finger moves through `positions`, 40 ms apart, lifting nowhere.
fn walk(steps: &mut Steps, positions: &[i32], from_us: u64) -> Vec<Option<bool>> {
    positions
        .iter()
        .zip(0..)
        .map(|(&p, i)| steps.update(at(p), from_us + i * 40_000, FINE))
        .collect()
}

#[test]
fn every_mask_gives_its_position_back_and_two_fingers_give_none() {
    for p in 0..30 {
        assert_eq!(position(at(p)), Some(p), "{p}");
    }
    assert_eq!(position(0), None);
    assert_eq!(position(1 | 1 << 7), None, "two fingers");
    assert_eq!(position(0x7FFF), None, "the whole ring");
}

#[test]
fn the_first_step_takes_two_positions_and_each_further_one_takes_one() {
    let mut steps = Steps::default();
    assert_eq!(
        walk(&mut steps, &[28, 29, 0, 1], 0),
        [None, None, Some(true), Some(true)]
    );
    steps.update(0, 200_000, FINE);
    assert_eq!(
        walk(&mut steps, &[10, 9, 8], 240_000),
        [None, None, Some(false)],
        "a lift starts over"
    );
}

#[test]
fn a_finger_between_two_pads_does_not_flicker() {
    let mut steps = Steps::default();
    assert_eq!(
        walk(&mut steps, &[0, 2, 1, 2, 1, 0], 0),
        [None, Some(true), None, None, None, Some(false)]
    );
}

#[test]
fn steps_are_no_closer_than_the_firmware_sends_them() {
    let mut steps = Steps::default();
    let t = FINE;
    steps.update(at(0), 0, t);
    assert_eq!(steps.update(at(2), 10_000, t), Some(true));
    assert_eq!(steps.update(at(3), 20_000, t), None);
    assert_eq!(steps.update(at(4), 45_000, t), Some(true));
}

#[test]
fn the_config_is_off_or_three_numbers() {
    assert_eq!(parse("off\n"), None);
    assert_eq!(
        parse("3 2 4\n"),
        Some(Thresholds {
            first: 3,
            next: 2,
            reverse: 4
        })
    );
    assert_eq!(parse(""), Some(Thresholds::default()));
    assert_eq!(parse("0 1 1"), Some(Thresholds::default()));
}

#[test]
fn a_turn_gives_ten_steps_after_the_first_two_positions() {
    let mut steps = Steps::default();
    let got = (0..=30).zip(0..).filter_map(|(p, i)| {
        let step = steps.update(at(p), i * 40_000, Thresholds::default());
        step.map(|_| p)
    });
    assert_eq!(
        got.collect::<Vec<_>>(),
        [2, 5, 8, 11, 14, 17, 20, 23, 26, 29]
    );
}

#[test]
fn turning_back_is_measured_from_where_the_finger_turned() {
    let mut steps = Steps::default();
    let t = Thresholds::default();
    let got: Vec<_> = [0, 1, 2, 3, 4, 3, 2, 1]
        .into_iter()
        .zip(0..)
        .map(|(p, i)| steps.update(at(p), i * 40_000, t))
        .collect();
    let back = Some(false);
    assert_eq!(got, [None, None, Some(true), None, None, None, None, back]);
}

#[test]
fn a_fast_spin_behind_a_slow_frame_keeps_its_steps() {
    let mut steps = Steps::default();
    let t = Thresholds::default();
    steps.update(at(0), 0, t);
    // Five events 40 ms apart, all read after the finger is at position 12.
    let got: Vec<_> = (1..=5)
        .map(|i| steps.update(at(12), i * 40_000, t))
        .collect();
    assert_eq!(got, [Some(true), Some(true), Some(true), Some(true), None]);
}

#[test]
fn a_large_threshold_still_steps_when_turning_slowly() {
    let mut steps = Steps::default();
    let t = Thresholds {
        first: 3,
        next: 5,
        reverse: 5,
    };
    let got = (0..=13).zip(0..).filter_map(|(p, i)| {
        let step = steps.update(at(p), i * 250_000, t);
        step.map(|_| p)
    });
    assert_eq!(got.collect::<Vec<_>>(), [3, 8, 13]);
}

#[test]
fn the_screen_on_takes_the_wheel_and_off_gives_it_back() {
    let chip = chip();
    let mut wheel = own(&chip, "lit");
    wheel.set_lit(true);
    wheel.set_lit(true);
    assert_eq!(chip.borrow().writes, [2]);
    wheel.set_lit(false);
    assert_eq!(chip.borrow().writes, [2, 0]);
    assert_eq!(wheel.translate(false, 0), Some(false), "screen off");
}

#[test]
fn in_test_mode_the_driver_events_only_say_that_the_mask_changed() {
    let chip = chip();
    let mut wheel = own(&chip, "test");
    wheel.set_lit(true);
    let mut at_mask = |p: i32, us: u64| {
        chip.borrow_mut().frame[7..9].copy_from_slice(&at(p).to_le_bytes());
        // The driver repeats the old direction; the fingers go the other way.
        wheel.translate(true, us)
    };
    assert_eq!(at_mask(10, 0), None);
    assert_eq!(at_mask(9, 40_000), None);
    assert_eq!(at_mask(8, 80_000), Some(false));
    assert_eq!(at_mask(7, 120_000), None);
    assert_eq!(at_mask(5, 160_000), Some(false));
}

#[test]
fn a_controller_fresh_from_reset_sends_the_first_step_itself() {
    let chip = chip();
    chip.borrow_mut().frame[2] = 0;
    let mut wheel = own(&chip, "reset");
    wheel.set_lit(true);
    assert!(chip.borrow().writes.is_empty(), "no events would follow");
    chip.borrow_mut().frame[2] = 3;
    assert_eq!(wheel.translate(true, 0), Some(true));
    assert_eq!(chip.borrow().writes, [2]);
}

#[test]
fn events_queued_behind_a_slow_frame_each_get_their_step() {
    let mut steps = Steps::default();
    let t = FINE;
    steps.update(at(0), 0, t);
    // Five events 40 ms apart, all read after the finger is at position 5.
    let got: Vec<_> = (1..=5)
        .map(|i| steps.update(at(5), i * 40_000, t))
        .collect();
    assert_eq!(got, [Some(true), Some(true), Some(true), Some(true), None]);
}

#[test]
fn a_touch_elsewhere_after_an_unseen_lift_is_not_a_step() {
    let mut steps = Steps::default();
    let t = FINE;
    steps.update(at(10), 0, t);
    assert_eq!(steps.update(at(22), 500_000, t), None);
    assert_eq!(steps.update(at(23), 540_000, t), None, "a first step again");
    assert_eq!(steps.update(at(24), 580_000, t), Some(true));
}

#[test]
fn a_refused_write_is_tried_again_and_its_events_are_no_steps() {
    let chip = chip();
    let mut wheel = own(&chip, "refused");
    wheel.set_lit(true);
    chip.borrow_mut().refuse = true;
    wheel.set_lit(false);
    assert_eq!(wheel.translate(true, 0), None);
    chip.borrow_mut().refuse = false;
    wheel.set_lit(false);
    assert_eq!(chip.borrow().writes, [2, 0]);
    assert_eq!(wheel.translate(true, 0), Some(true));
}
