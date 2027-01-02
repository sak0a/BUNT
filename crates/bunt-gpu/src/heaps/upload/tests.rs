use super::super::stand_in::{ASKED, Bench, GONE, MADE, next};
use super::super::*;
use super::*;
use crate::host::test_card::{apart_log, apart_with};

const KIND: usize = Kind::Upload as usize;
const MIB: u64 = 1 << 20;
const PLENTY: Option<(u64, u64)> = Some((12 << 30, 12 << 30));

/// The largest buffer that is cut from a heap: what the textures' uploads take at a time.
fn arena(bench: &Bench) -> (usize, u64) {
    let (_, number, at) = take(&bench.device, Kind::Upload, MOST, &ahead::OTHERS).expect("upload memory");
    (number, at)
}

fn back((number, at): (usize, u64)) {
    put_back(KIND, number, at, MOST);
}

fn calls() -> (usize, usize) {
    (MADE.load(Ordering::Relaxed), GONE.load(Ordering::Relaxed))
}

fn empties() -> usize {
    pools()[KIND].empties()
}

/// Four arenas are taken and given back, again and again.
fn swing(bench: &Bench, times: usize) {
    for _ in 0..times {
        let taken: Vec<_> = (0..4).map(|_| arena(bench)).collect();
        taken.into_iter().for_each(back);
    }
}

#[test]
fn a_heap_is_small_unless_another_size_that_fits_is_named() {
    for usual in [None, Some("32"), Some(""), Some("0"), Some("16"), Some("33"), Some("-128"), Some("x")] {
        assert_eq!(heap_of(usual), 32 * MIB, "{usual:?}");
    }
    assert_eq!([Some("128"), Some(" 64 ")].map(heap_of), [128 * MIB, 64 * MIB]);
    // The largest buffer fits each, and as much stays empty.
    for size in [32, 64, 128].map(|n| n * MIB) {
        assert!(size >= MOST && size.is_multiple_of(MOST));
        assert_eq!(spares_of(size) as u64 * size, HEAP);
    }
}

#[test]
fn an_empty_heap_stays_as_asked_only_with_enough_memory() {
    assert_eq!([None, Some("x"), Some("-1"), Some("")].map(asked_of), [None; 4]);
    assert_eq!([Some("0"), Some(" 600 ")].map(asked_of), [Some(0), Some(600_000)]);
    // For the run, but on a PC that saves memory as before; and what is asked for on either.
    assert_eq!([false, true].map(|saver| stay_of(None, saver)), [Some(0), None]);
    for asked in [0, 60_000] {
        assert_eq!([false, true].map(|saver| stay_of(Some(asked), saver)), [Some(asked); 2]);
    }
    // (What the others have now, what they have with enough.)
    for (ram_ms, normal_ms) in [(60_000, 60_000), (10_000, 60_000), (2_000, 60_000), (0, 60_000), (20_000, 20_000)] {
        assert_eq!(idle_for(None, ram_ms, normal_ms), Some(ram_ms));
        let enough = ram_ms == normal_ms;
        assert_eq!(idle_for(Some(0), ram_ms, normal_ms), if enough { None } else { Some(ram_ms) });
        assert_eq!(idle_for(Some(600_000), ram_ms, normal_ms), Some(if enough { 600_000 } else { ram_ms }));
    }
    // A card that runs short takes only those that are asked for as they were.
    for (mib, stay, stays) in [
        (32, Some(0), true),
        (32, None, true),
        (32, Some(60_000), true),
        (64, None, true),
        (128, Some(0), true),
        (128, Some(60_000), false),
        (128, None, false),
    ] {
        assert_eq!(stay_beside_a_card_of(mib * MIB, stay), stays, "{mib} {stay:?}");
    }
}

/// Both ways back together are the heaps as they were.
#[test]
fn the_ways_back_give_one_large_heap_that_goes_after_a_minute() {
    if apart_with(&[("BUNT_UPLOAD_HEAP_MB", "128"), ("BUNT_UPLOAD_SPARE_S", "60")]) {
        return;
    }
    let bench = Bench::new();
    swing(&bench, 3);
    assert_eq!((calls(), empties()), ((1, 0), 1));
    assert_eq!(ASKED.lock().unwrap().iter().map(|a| a.1).collect::<Vec<_>>(), [128 * MIB]);
    let now = crate::host::now_ms();
    release_idle(now + 59_000, PLENTY);
    assert_eq!(empties(), 1);
    release_idle(now + 60_001, PLENTY);
    assert_eq!((calls(), empties()), ((1, 1), 0));
    // The sweep of a card that runs short takes one that was empty for a second.
    swing(&bench, 1);
    assert_eq!(trim_for_card(crate::host::now_ms() + 1_001, Some(1_000), false, true).0, 1);
}

/// With little memory in the PC they go as soon as before, one at a look.
#[test]
fn a_pc_that_saves_memory_gives_them_back_as_before() {
    if apart_with(&[("BUNT_MEMORY_SAVER", "1")]) {
        return;
    }
    let bench = Bench::new();
    swing(&bench, 3);
    assert_eq!((calls(), empties()), ((4, 0), 4));
    let now = crate::host::now_ms();
    release_idle(now + 19_000, PLENTY);
    assert_eq!(empties(), 4);
    for left in [3, 2, 1, 0] {
        release_idle(now + 20_001, PLENTY);
        assert_eq!(empties(), left);
    }
}

#[test]
fn small_heaps_hold_as_much_and_are_not_made_again_at_each_swing() {
    if apart_with(&[("BUNT_UPLOAD_SPARE_S", "60")]) {
        return;
    }
    let bench = Bench::new();
    // One spare alone would make three of them at every turn.
    swing(&bench, 50);
    assert_eq!((calls(), empties()), ((4, 0), 4));
    assert!(ASKED.lock().unwrap().iter().all(|a| a.1 == 32 * MIB));
    // No more than before stays: a fifth and a sixth go as they empty.
    let taken: Vec<_> = (0..6).map(|_| arena(&bench)).collect();
    assert_eq!(calls(), (6, 0));
    taken.into_iter().for_each(back);
    assert_eq!((calls(), empties()), ((6, 2), 4));
    // After a minute, one at a look.
    let now = crate::host::now_ms() + 60_001;
    for left in [3, 2, 1, 0, 0] {
        release_idle(now, PLENTY);
        assert_eq!(empties(), left);
        // (By this the sweep asks for the next look.)
        assert_eq!(may_have_spare(), left > 0);
    }
    assert_eq!(calls(), (6, 6));
    // Where memory is short all go at one look, as one large heap does.
    swing(&bench, 1);
    assert_eq!((calls(), empties()), ((10, 6), 4));
    release_idle(crate::host::now_ms(), Some((12 << 30, 100 << 20)));
    assert_eq!((calls(), empties(), may_have_spare()), ((10, 10), 0, false));
    // A buffer that is smaller shares one, and one in use is not empty.
    let (_, number, at) = take(&bench.device, Kind::Upload, STEP, &ahead::OTHERS).unwrap();
    let (_, same, next) = take(&bench.device, Kind::Upload, STEP, &ahead::OTHERS).unwrap();
    assert_eq!((number, next), (same, at + STEP));
    put_back(KIND, number, at, STEP);
    assert_eq!((calls(), empties()), ((11, 10), 0));
    put_back(KIND, same, next, STEP);
    assert_eq!(empties(), 1);
}

/// With no switch set: the next street makes none again.
#[test]
fn empty_heaps_stay_for_the_run_and_give_way_where_memory_is_short() {
    // (A PC with 24 GiB of memory or less saves it.)
    if apart_with(&[("BUNT_MEMORY_SAVER", "0")]) {
        return;
    }
    let bench = Bench::new();
    let short: [(&str, fn(u64)); 4] = [
        ("the PC's memory", |now| release_idle(now, Some((1 << 30, 12 << 30)))),
        ("the commit", |now| release_idle(now, Some((12 << 30, 100 << 20)))),
        ("what a creation was refused", |now| assert_eq!(trim_empty(now, Some(0), false).0, 4)),
        // (One without memory of its own.)
        ("the card's", |now| assert_eq!(trim_for_card(now, Some(0), true, false).0, 4)),
    ];
    for (n, (what, short)) in short.into_iter().enumerate() {
        swing(&bench, 2);
        let later = crate::host::now_ms() + 10 * 3_600_000;
        release_idle(later, PLENTY);
        for (idle, urgent) in [(Some(1_000), false), (Some(0), false), (Some(0), true), (None, true)] {
            assert_eq!(trim_for_card(later, idle, urgent, true).0, 0, "a card with its own memory");
        }
        assert_eq!((calls(), empties()), ((4 * n + 4, 4 * n), 4), "{what}: not made again, however long");
        short(later);
        assert_eq!((calls(), empties()), ((4 * n + 4, 4 * n + 4), 0), "{what} is short");
    }
}

/// An hour of streets, four arenas each 20 s, on a card of 8 GB that stays at its target.
fn hour_at_the_target(bench: &Bench) -> usize {
    let from = crate::host::now_ms();
    let levels = crate::cardmem::auto::levels_at_the_target();
    for (second, level) in (0..3_600u64).zip(levels) {
        let now = from + second * 1000;
        if second % 20 == 0 {
            swing(bench, 1);
        }
        // (Emptied by this clock, not the test's.)
        let mut all = pools();
        let pool = &mut all[KIND];
        for (_, since) in pool.spare.iter_mut().chain(&mut pool.ahead) {
            *since = (*since).max(now - second % 20 * 1000);
        }
        drop(all);
        release_idle(now, PLENTY);
        // (Every 2 s, as `cardmem::auto::trim_ms` has it at level 3.)
        if level != 0 && second % 2 == 0 {
            let idle = crate::cardmem::auto::empties_idle_ms(false, level);
            trim_for_card(now, Some(idle), false, true);
        }
    }
    calls().0
}

#[test]
fn a_card_at_its_target_for_an_hour_makes_no_heap_again() {
    if apart_with(&[("BUNT_MEMORY_SAVER", "0")]) {
        return;
    }
    assert_eq!(crate::cardmem::auto::levels_at_the_target().nth(10), Some(3));
    let bench = Bench::new();
    assert_eq!(hour_at_the_target(&bench), 4);
    // A refused allocation still gets them.
    assert_eq!(trim_empty(u64::MAX, Some(0), false).0, 4);
}

#[test]
fn a_pc_that_saves_memory_makes_none_again_for_a_card_at_its_target() {
    if apart_with(&[("BUNT_MEMORY_SAVER", "1")]) {
        return;
    }
    // (Each street comes before the 20 s are over in which its own time would take them.)
    assert_eq!(hour_at_the_target(&Bench::new()), 4);
}

/// The control: the heaps as they were are made anew at every street there.
#[test]
fn the_way_back_makes_them_again_at_every_street_on_a_card_at_its_target() {
    if apart_with(&[("BUNT_UPLOAD_HEAP_MB", "128"), ("BUNT_UPLOAD_SPARE_S", "60")]) {
        return;
    }
    let made = hour_at_the_target(&Bench::new());
    assert!((170..=180).contains(&made), "{made}");
}

/// A heap that is long to make is told with the last one of its kind that went.
#[test]
fn a_long_heap_is_told_with_the_last_that_went() {
    if let Some(log) = apart_log(&[("BUNT_LOG", "info"), ("NO_COLOR", "1")]) {
        let told: Vec<_> = log.lines().filter(|l| l.contains("a heap was long to make")).collect();
        assert_eq!(told.len(), 2, "{log}");
        assert!(told[0].contains("released=0") && !told[0].contains("released_by"), "{log}");
        assert!(told[1].contains("released_by=\"the sweeper\" released=1"), "{log}");
        assert!(told[1].contains("last_released_ms_ago="), "{log}");
        return;
    }
    let bench = Bench::new();
    bunt_core::logging::init();
    let slow = || {
        next(|| {
            std::thread::sleep(std::time::Duration::from_millis(30));
            windows::Win32::Foundation::S_OK
        });
        arena(&bench)
    };
    back(slow());
    std::thread::scope(|s| {
        let sweep = || assert_eq!(trim_empty(u64::MAX, Some(0), false).0, 1);
        std::thread::Builder::new().name("the sweeper".into()).spawn_scoped(s, sweep).unwrap();
    });
    // Another kind's does not count.
    drop(tiles(&bench.device, Kind::Card, crate::hostmem::Pool::Geometry, STEP));
    trim_empty(u64::MAX, Some(0), true);
    back(slow());
    bunt_core::logging::flush();
}

#[test]
fn every_kind_is_found_by_its_number() {
    for (n, kind) in Kind::ALL.into_iter().enumerate() {
        assert_eq!(kind as usize, n);
    }
}
