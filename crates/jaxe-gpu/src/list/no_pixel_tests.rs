//! Draws under a scissor of nothing, by the title's own calls.

use std::sync::atomic::Ordering::Relaxed;

use super::*;
use windows::Win32::Foundation::RECT;
use crate::draw::{dropped_now, mesh_tests};
use crate::gpu_cost::{DRAWS, NO_PIXELS};
use crate::host::test_card;

const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT { left, top, right, bottom }
}
const WHOLE: RECT = rect(0, 0, 64, 64);
const NOTHING: RECT = rect(8, 8, 8, 40);

/// A list whose pipeline has these stages, and whether each stores.
fn list_of(stages: &'static [(&'static str, bool)]) -> This {
    mesh_tests::BOUND.set(Some(stages));
    a_list_of_stand_ins()
}

fn scissors(list: This, rects: &[RECT]) {
    state::scissors(list, rects.len() as u32, rects.as_ptr());
}

/// What each kind of draw came to: whether it went on to be recorded. (There it is dropped or counted, for the list
/// has no pipeline.)
fn went_on(list: This) -> [bool; 5] {
    let ran = || mesh_tests::RAN.with_borrow_mut(std::mem::take).len() == 1;
    let asked = || mesh_tests::COUNTED.with_borrow_mut(std::mem::take).len() == 1;
    let dropped = |draw: &dyn Fn()| {
        let before = dropped_now();
        draw();
        dropped_now() == before + 1
    };
    let indirect = || {
        let mut ended = Ok(());
        with_state(list, |host, s| ended = s.execute_indirect(host, (1, 20, 1), 0x1000, None));
        ended.is_err()
    };
    [
        dropped(&|| state::draw(list, 3, 1, 0, 0)),
        dropped(&|| state::draw_indexed(list, 3, 1, 0, 0, 0)),
        (state::dispatch_mesh(list, 4, 1, 1), ran()).1,
        (state::dispatch_mesh_x(list, 4, 0, 0x1000, 0), asked()).1,
        indirect(),
    ]
}

const ALL: [bool; 5] = [true; 5];
const NONE: [bool; 5] = [false; 5];
const PLAIN: &[(&str, bool)] = &[("vertex", false), ("pixel", true)];

#[test]
fn draws_under_a_scissor_of_nothing_are_left_out_if_asked() {
    if test_card::apart_with(&[("JAXE_NO_PIXELS", "1")]) {
        return;
    }
    // (That the pixels would store is nothing to it: there are none.)
    let list = list_of(PLAIN);
    assert_eq!(went_on(list), ALL, "no scissor is set");
    scissors(list, &[WHOLE]);
    assert_eq!((went_on(list), NO_PIXELS.load(Relaxed)), (ALL, 0));
    for (n, nothing) in [NOTHING, rect(0, 40, 64, 40), rect(0, 0, 0, 0), rect(9, 0, 8, 64)].into_iter().enumerate() {
        scissors(list, &[nothing]);
        assert_eq!((went_on(list), NO_PIXELS.load(Relaxed)), (NONE, 5 * (n as u64 + 1)), "{nothing:?}");
    }
    // One of two that lets pixels through, which a stage may choose.
    let before = NO_PIXELS.load(Relaxed);
    scissors(list, &[NOTHING, rect(0, 0, 1, 1)]);
    assert_eq!(went_on(list), ALL);
    scissors(list, &[NOTHING, NOTHING]);
    assert_eq!(went_on(list), NONE);
    // A query looks at them: each is recorded.
    host_list(list).unwrap().queries().open_for_test(true);
    assert_eq!(went_on(list), ALL);
    host_list(list).unwrap().queries().open_for_test(false);
    assert_eq!((went_on(list), NO_PIXELS.load(Relaxed)), (NONE, before + 10));
    // Dispatches have no scissor. (Not counted as draws of nothing either.)
    with_state(list, |host, s| assert!(s.execute_indirect(host, (2, 12, 1), 0x1000, None).is_err()));
    assert_eq!((NO_PIXELS.load(Relaxed), DRAWS.load(Relaxed)), (before + 10, 0));
}

#[test]
fn a_draw_that_stores_before_its_pixels_is_recorded() {
    if test_card::apart_with(&[("JAXE_NO_PIXELS", "1")]) {
        return;
    }
    const STORES: [&[(&str, bool)]; 2] = [&[("vertex", true), ("pixel", false)], &[("vertex", false), ("pixel", false), ("geometry", true)]];
    for stages in STORES {
        let list = list_of(stages);
        scissors(list, &[NOTHING]);
        assert_eq!((went_on(list), NO_PIXELS.load(Relaxed)), (ALL, 0), "{stages:?}");
    }
    // Nor one of a pipeline that is not made yet: what it stores is not known.
    let list = list_of(PLAIN);
    scissors(list, &[NOTHING]);
    mesh_tests::BOUND.set(None);
    assert_eq!((went_on(list), NO_PIXELS.load(Relaxed)), (ALL, 0));
}

#[test]
fn they_are_only_counted_if_asked_to_be() {
    if test_card::apart_with(&[("JAXE_NO_PIXELS", "count")]) {
        return;
    }
    let list = list_of(PLAIN);
    scissors(list, &[NOTHING]);
    assert_eq!((went_on(list), NO_PIXELS.load(Relaxed)), (ALL, 5));
    scissors(list, &[WHOLE]);
    assert_eq!((went_on(list), NO_PIXELS.load(Relaxed)), (ALL, 5));
}

#[test]
fn they_are_recorded_and_not_counted_unless_asked() {
    if test_card::apart_with(&[("JAXE_NO_PIXELS", "")]) {
        return;
    }
    let list = list_of(PLAIN);
    scissors(list, &[NOTHING]);
    assert_eq!((went_on(list), NO_PIXELS.load(Relaxed)), (ALL, 0));
}
