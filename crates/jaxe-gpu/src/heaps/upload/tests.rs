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
    assert!(gives_way_for(Some(0), 0) && !gives_way_for(Some(0), 1000));
    for as_before in [None, Some(60_000)] {
        assert!(gives_way_for(as_before, 1000) && gives_way_for(as_before, 0));
    }
}

/// Both ways back together are the heaps as they were.
#[test]
fn the_ways_back_give_one_large_heap_that_goes_after_a_minute() {
    if apart_with(&[("JAXE_UPLOAD_HEAP_MB", "128"), ("JAXE_UPLOAD_SPARE_S", "60")]) {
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
    assert_eq!(trim_empty(crate::host::now_ms() + 1_001, Some(1_000), false).0, 1);
}

/// With little memory in the PC they go as soon as before, one at a look.
#[test]
fn a_pc_that_saves_memory_gives_them_back_as_before() {
    if apart_with(&[("JAXE_MEMORY_SAVER", "1")]) {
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
    if apart_with(&[("JAXE_UPLOAD_SPARE_S", "60")]) {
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
    if apart_with(&[("JAXE_MEMORY_SAVER", "0")]) {
        return;
    }
    let bench = Bench::new();
    let short: [(&str, fn(u64)); 3] = [
        ("the PC's memory", |now| release_idle(now, Some((1 << 30, 12 << 30)))),
        ("the commit", |now| release_idle(now, Some((12 << 30, 100 << 20)))),
        // (Past the card's budget, or a creation refused.)
        ("the card's", |now| assert_eq!(trim_empty(now, Some(0), false).0, 4)),
    ];
    for (n, (what, short)) in short.into_iter().enumerate() {
        swing(&bench, 2);
        let later = crate::host::now_ms() + 10 * 3_600_000;
        release_idle(later, PLENTY);
        trim_empty(later, Some(1_000), false);
        trim_empty(later, None, true);
        assert_eq!((calls(), empties()), ((4 * n + 4, 4 * n), 4), "{what}: not made again, however long");
        short(later);
        assert_eq!((calls(), empties()), ((4 * n + 4, 4 * n + 4), 0), "{what} is short");
    }
}

/// A heap that is long to make is told with the last one of its kind that went.
#[test]
fn a_long_heap_is_told_with_the_last_that_went() {
    if let Some(log) = apart_log(&[("JAXE_LOG", "info"), ("NO_COLOR", "1")]) {
        let told: Vec<_> = log.lines().filter(|l| l.contains("a heap was long to make")).collect();
        assert_eq!(told.len(), 2, "{log}");
        assert!(told[0].contains("released=0") && !told[0].contains("released_by"), "{log}");
        assert!(told[1].contains("released_by=\"the sweeper\" released=1"), "{log}");
        assert!(told[1].contains("last_released_ms_ago="), "{log}");
        return;
    }
    let bench = Bench::new();
    jaxe_core::logging::init();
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
    jaxe_core::logging::flush();
}

#[test]
fn every_kind_is_found_by_its_number() {
    for (n, kind) in Kind::ALL.into_iter().enumerate() {
        assert_eq!(kind as usize, n);
    }
}
