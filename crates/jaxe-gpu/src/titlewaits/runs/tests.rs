use super::super::{Kind, WAITS, releasing, waits, wanted};
use super::*;
use std::time::Duration;

/// Ten milliseconds at three thousand ticks each, of a run that began at 1,000 us.
fn ran(cycles: u64, idle: u64, run: Run) -> Ran {
    let begin = Reading {
        at: 1_000,
        ticks: 50_000,
        cycles: Some(700),
        idle: Some(9_000),
        processor: 3,
        reads: 400,
        recording: 800,
        commands: 20,
        polled: 5_000,
        polls: 90_000,
    };
    let now = Reading {
        at: 11_000,
        ticks: 50_000 + 30_000_000,
        cycles: Some(700 + cycles),
        idle: Some(9_000 + idle),
        processor: 5,
        reads: 400 + 25_000,
        recording: 800 + 33_000,
        commands: 500,
        polled: 5_000 + 3_350_000,
        polls: 90_000 + 15_350_000,
    };
    Run { begin, ..run }.until(&now, Some([12, 40]))
}

/// A thread on its processor all the time, one that was pushed off, and one the system says nothing of.
#[test]
fn the_time_on_a_processor_comes_from_its_cycles_and_the_rest_from_the_others() {
    let longest = Phase { number: 1, us: 7_000, commands: 300 };
    let run = Run { straight_from: 4_000, waited: 900, phases: 2, recorded: 8_000, longest, ..Run::default() };
    let busy = ran(30_000_000, 30_000_000 * 4 + 14_000_000, run);
    assert_eq!((busy.us, busy.on_us, busy.waited_us, busy.straight_us), (10_000, Some(10_000), 900, 7_000));
    // 4.47 processors idle; 25 ms of reads in 10; 33 ms of recording, 8 of them its own.
    assert_eq!((busy.idle, busy.reads, busy.recording), (Some(45), 25, 25));
    // 12 ms of polling by others in 10, and 3.35 of its own.
    assert_eq!((busy.polling, busy.polled_us), (12, 3_350));
    assert_eq!((busy.commands, busy.phases, busy.longest), (480, 2, longest));
    assert_eq!((busy.processors, busy.workers), ([3, 5], Some([12, 40])));
    let off = ran(18_000_000, 0, run);
    assert_eq!((off.on_us, off.idle), (Some(6_000), Some(0)));
    let untold = Run { begin: Reading { cycles: None, idle: None, ..Reading::default() }, ..run };
    let now = Reading { at: 10, ticks: 10, cycles: Some(5), idle: Some(5), ..Reading::default() };
    let untold = untold.until(&now, None);
    assert_eq!((untold.on_us, untold.idle, untold.workers), (None, None, None));
    // Two readings at the same moment divide by nothing.
    let none = Run { begin: now, ..Run::default() }.until(&now, None);
    assert_eq!((none.us, none.on_us, none.idle, none.reads), (0, None, Some(0), 0));
}

#[test]
fn a_phase_counts_as_far_as_it_lies_within() {
    let run = Run { begin: Reading { at: 5_000, commands: 40, ..Reading::default() }, ..Run::default() };
    // The first began before the thread's last long wait was over.
    let run = run.recorded_too(Some((1, 2_000, 10)), 9_000, 100);
    let run = run.recorded_too(Some((7, 9_000, 100)), 9_500, 500).recorded_too(None, 9_900, 500);
    assert_eq!((run.phases, run.recorded, run.longest), (2, 4_500, Phase { number: 1, us: 4_000, commands: 60 }));
}

/// Without the switch nothing is counted.
#[test]
fn nothing_is_counted_unless_asked() {
    assert!(!on());
    command();
    drop((records(3), reads()));
    polled(Instant::now());
    assert!(polls_ns() == 0 && POLLS.load(Relaxed) == 0 && so_far().is_none() && COMMANDS.get() == 0 && PHASE.get().is_none());
    assert_eq!([&READS, &RECORDING].map(|level| level.so_far(0)), [0, 0]);
}

/// In a process of its own. A thread that recorded ends a long wait of another's: the wait says
/// what it had recorded, and what others did beside it.
#[test]
fn who_ends_a_long_wait_leaves_what_it_did_until_then() {
    if crate::host::test_card::apart_with(&[("JAXE_FRAME_TRACE", "22"), ("JAXE_LOG", "info")]) {
        return;
    }
    jaxe_core::logging::init();
    assert!(wanted());
    let ms = |n| std::thread::sleep(Duration::from_millis(n));
    workers_by(|| Some([7, 90]));
    const KEY: usize = 0x4000;
    let mut still = None;
    std::thread::scope(|s| {
        let waiter = s.spawn(|| {
            let _noted = waits(Kind::Object, KEY);
            while held(&super::super::place_of(KEY).held).by == 0 {
                ms(1);
            }
        });
        while super::super::place_of(KEY).key.load(std::sync::atomic::Ordering::Relaxed) != KEY {
            std::thread::yield_now();
        }
        {
            let _long = waits(Kind::Lock, 0);
            ms(5);
        }
        // What it did before does not count, nor what a phase within another says.
        let _reads = reads();
        {
            let _first = records(65);
            (0..30).for_each(|_| command());
            drop(records(9));
            still = phase();
            ms(20);
        }
        {
            let _second = records(2);
            (0..4).for_each(|_| command());
            let _other = s.spawn(|| {
                let _beside = records(4);
                ms(30);
            });
            ms(40);
        }
        drop(waits(Kind::Lock, 0));
        command();
        ms(10);
        releasing(KEY);
        waiter.join().unwrap();
    });
    assert_eq!((still, phase()), (Some(65), None));
    let by_ran = held(&WAITS).iter().find(|w| w.by != 0).expect("a wait that was ended").by_ran;
    let ran = by_ran.expect("what who ended it had done");
    assert_eq!((ran.commands, ran.phases, ran.workers), (31 + 4, 2, Some([7, 90])), "{ran:?}");
    assert_eq!((ran.longest.number, ran.longest.commands), (2, 4), "{ran:?}");
    assert!(ran.us >= 70_000 && (40_000..=ran.us - 30_000).contains(&ran.longest.us), "{ran:?}");
    assert!((10_000..=ran.us - 60_000).contains(&ran.straight_us) && ran.waited_us < 1_000, "{ran:?}");
    // One storage thread all along, and the other one that recorded for a part of the time.
    assert!(ran.reads == 10 && (1..=9).contains(&ran.recording), "{ran:?}");
    // Nobody looks: nothing of it is told of a release at once, or of one nobody waits for.
    assert!(held(&WAITS).iter().filter(|w| w.by == 0).all(|w| w.by_ran.is_none()));
}
