use super::*;
use std::sync::atomic::AtomicU32;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, SetLastError};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

const NONE: [u32; PLACES] = [0; PLACES];

fn wait(thread: u32, kind: Kind, [begin, end]: [u64; 2], [by, by_at]: [u64; 2]) -> Wait {
    Wait { thread, kind, begin, end, by: by as u32, by_at, places: NONE, by_places: NONE, timed_out: false, by_ran: None }
}

/// The presenting thread (1) stood for the updating one (2), that for a worker (3), and the worker
/// had been given its job late, by nobody we know.
#[test]
fn the_way_back_goes_to_who_ended_each_wait() {
    let taken = Taken {
        begin: 10_000,
        end: 40_000,
        from: 1,
        threads: [2, 0, 1, 0, 0],
        waits: vec![
            // Over before the frame began, and one of a thread that has no part in it.
            wait(3, Kind::Object, [2_000, 9_000], [0, 0]),
            wait(4, Kind::Object, [11_000, 30_000], [0, 0]),
            wait(3, Kind::Sleep, [15_000, 19_000], [0, 0]),
            wait(2, Kind::Object, [12_000, 34_000], [3, 33_800]),
            wait(1, Kind::Submissions, [9_000, 38_000], [2, 37_000]),
            // Later than the thread was left: it says nothing of that time.
            wait(3, Kind::Object, [35_000, 39_000], [0, 0]),
        ],
        ran: None,
        ..Taken::default()
    };
    let step = |thread, what, us| Step { thread, what, us, ran: None };
    assert_eq!(
        path(&taken),
        [
            step(1, Then::Ran, 2_000),
            step(1, Then::Woke, 1_000),
            step(2, Then::Ran, 3_000),
            step(2, Then::Woke, 200),
            step(3, Then::Ran, 14_800),
            step(3, Then::Waited(Kind::Sleep), 4_000),
            step(3, Then::Ran, 5_000),
        ]
    );
    // All of the frame is accounted for.
    assert_eq!(path(&taken).iter().map(|s| s.us).sum::<u64>(), 30_000);
    // Two that end each other's waits at the same moment lead nowhere, and it ends.
    let round = Taken {
        waits: vec![wait(1, Kind::Object, [10_000, 40_000], [2, 40_000]), wait(2, Kind::Object, [10_000, 40_000], [1, 40_000])],
        ..taken.clone()
    };
    assert!(path(&round).iter().map(|s| s.us).sum::<u64>() <= 30_000);
}

#[test]
fn the_longest_waits_are_told_by_their_part_of_the_frame() {
    let taken = Taken {
        begin: 10_000,
        end: 40_000,
        from: 1,
        threads: [2, 0, 1, 0, 0],
        waits: vec![
            // Long, but only 500 us of it here.
            wait(2, Kind::Object, [0, 10_500], [0, 0]),
            wait(2, Kind::Sleep, [11_000, 13_000], [0, 0]),
            wait(2, Kind::Fence, [14_000, 24_000], [0, 0]),
            wait(2, Kind::Lock, [25_000, 26_500], [0, 0]),
            wait(2, Kind::Object, [27_000, 45_000], [0, 0]),
            wait(1, Kind::Object, [10_000, 40_000], [0, 0]),
        ],
        ran: None,
        ..Taken::default()
    };
    let told: Vec<_> = longest(&taken, 2, 3).into_iter().map(|(w, us)| (w.kind, us)).collect();
    assert_eq!(told, [(Kind::Sleep, 2_000), (Kind::Fence, 10_000), (Kind::Object, 13_000)]);
}

#[test]
fn every_kind_stands_in_its_place_and_has_a_name_of_its_own() {
    let names: std::collections::HashSet<_> = Kind::ALL.iter().map(|k| k.name()).collect();
    assert_eq!(names.len(), Kind::ALL.len());
    assert!(Kind::ALL.iter().enumerate().all(|(i, &k)| k as usize == i));
    // Work of the layer's is no wait.
    assert_eq!(Kind::of(Doing::PipelineMake), None);
    assert_eq!(Kind::of(Doing::CardWait), Some(Kind::Card));
}

/// Without the switch nothing is noted, and nobody is found to wait.
#[test]
fn nothing_is_noted_unless_asked() {
    assert!(!on());
    assert!(waits(Kind::Object, 0x1000).0.is_none() && noted(Doing::CardWait).0.is_none());
    assert_eq!(place_of(0x1000).key.load(Relaxed), 0);
    releasing(0x1000);
    sleeps(5, || ());
    took(Kind::Present, Duration::from_millis(5));
    assert!(held(&WAITS).is_empty());
}

fn event() -> usize {
    // SAFETY: an event of our own, reset by the wait it ends.
    unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) as usize }
}

fn wait_for(event: usize) {
    let _noted = waits(Kind::Object, event);
    // SAFETY: a live event.
    unsafe { WaitForSingleObject(event as HANDLE, 20_000) };
}

fn end(event: usize) {
    releasing(event);
    // SAFETY: a live event.
    unsafe { SetEvent(event as HANDLE) };
}

fn this_program_is_the_title() {
    // SAFETY: this program's own image, its headers as Windows mapped them.
    unsafe {
        let base = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()) as usize;
        let headers = base + ((base + 0x3C) as *const u32).read() as usize;
        title_at(base, ((headers + 0x50) as *const u32).read_unaligned() as usize);
    }
}

/// Until somebody stands at `event`.
fn stands(event: usize) {
    let until = Instant::now() + Duration::from_secs(20);
    while place_of(event).key.load(Relaxed) != event {
        assert!(Instant::now() < until);
        std::thread::yield_now();
    }
}

/// The whole way, in a process of its own. The frame's end waits for the updating thread, which
/// waits for a worker, which slept: the log says so, with the names, and adds the waits up.
#[test]
fn a_long_frame_says_who_waited_for_whom() {
    const HERE: &str = "titlewaits::tests::a_long_frame_says_who_waited_for_whom";
    if std::env::var_os("JAXE_TEST_WAITS").is_none() {
        let run = |trace: &str| {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--nocapture", HERE])
                .envs([("JAXE_TEST_WAITS", "1"), ("JAXE_LOG", "info"), ("NO_COLOR", "1"), ("JAXE_FRAME_TRACE", trace)])
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{log}");
            log
        };
        let log = run("22");
        let of = |what: &str| -> Vec<&str> { log.lines().filter(|l| l.contains(what)).collect() };
        // Each frame has its way, as the one with the worker's shows what is usual.
        let ways = of("frame path frame=");
        assert_eq!(ways.len(), of("frame trace frame=").len() - 1, "{log}");
        let way: Vec<_> = ways.iter().filter(|l| l.contains("the_worker")).collect();
        assert_eq!(way.len(), 1, "{log}");
        let steps: Vec<_> = way[0].split("way=\"").nth(1).unwrap().trim_end_matches('"').split(" < ").collect();
        let names: Vec<_> = steps.iter().map(|s| s.rsplit_once(' ').unwrap().0).filter(|s| !s.ends_with(" woke")).collect();
        let last = names.iter().position(|&s| s == "the_worker sleep").expect(&log);
        assert_eq!(names[..last], ["submit ran", "update ran", "the_worker ran"], "{log}");
        // Ahead of the way stands what each that ran for long did: the one that ends the frame too.
        let told: Vec<_> = log.lines().take_while(|l| l != way[0]).collect();
        let mine: Vec<_> = told.rsplit(|l| l.contains("frame path")).next().unwrap().iter().filter(|l| l.contains("frame ran")).collect();
        let ran: Vec<_> = mine.iter().map(|l| l.split("thread=\"").nth(1).unwrap().split('"').next().unwrap()).collect();
        assert_eq!(ran, ["submit", "update", "the_worker"], "{log}");
        let worker = mine[2];
        assert!(worker.contains(" commands=2 ") && worker.contains(" phases=1 phase=78 phase_ms="), "{worker}");
        let update = of("frame wait").into_iter().find(|l| l.contains("thread=\"update\"")).expect(&log);
        assert!(update.contains("kind=object") && update.contains("by=\"the_worker\" by_ran_ms=\""), "{update}");
        // Where it waited and where that was ended, in the image given as the title's.
        assert!(update.contains(" places=\"0x") && update.contains(" by_places=\"0x"), "{update}");
        let submit = of("frame wait").into_iter().find(|l| l.contains("thread=\"submit\"")).expect(&log);
        assert!(submit.contains("by=\"update\""), "{submit}");
        // Its waits add up; the frames beside it have but little of them.
        let sum = |l: &str| l.split(" update_waited_us=").nth(1).and_then(|v| v.split(' ').next()?.parse::<u64>().ok());
        let sums: Vec<_> = of("frame begin").into_iter().filter_map(sum).collect();
        assert_eq!(sums.iter().filter(|&&us| us >= 20_000).count(), 1, "{sums:?} {log}");
        // Asked for in another way there is none of it.
        let every = run("1");
        assert!(every.contains("frame trace") && !every.contains("frame path") && !every.contains("frame ran") && !every.contains("waited"), "{every}");
        return;
    }
    jaxe_core::logging::init();
    let asked = wanted();
    this_program_is_the_title();
    let mut trace = crate::frame_trace::Trace::open().expect("a trace");
    trace.baseline(0);
    let [updated, worked] = [event(), event()];
    let stop = AtomicU32::new(0);
    std::thread::scope(|s| {
        let named = |name: &str| std::thread::Builder::new().name(name.into());
        let update = || {
            crate::freeze::i_am(crate::freeze::Role::Update);
            wait_for(worked);
            std::thread::sleep(Duration::from_millis(3));
            end(updated);
            stop.fetch_add(1, Relaxed);
        };
        named("the title").spawn_scoped(s, update).unwrap();
        crate::freeze::i_am(crate::freeze::Role::Submit);
        // (The thread is known, and waits, by the frame before.)
        if asked {
            stands(worked);
        }
        for _ in 0..3 {
            trace.record(14_000, Instant::now(), 0, 0, 0, false);
        }
        let began = Instant::now();
        named("the worker")
            .spawn_scoped(s, || {
                sleeps(0x25a, || std::thread::sleep(Duration::from_millis(15)));
                {
                    let _recorded = records(78);
                    command();
                    command();
                    std::thread::sleep(Duration::from_millis(5));
                }
                end(worked);
                // (Its name is asked for later.)
                while stop.load(Relaxed) < 2 {
                    std::thread::sleep(Duration::from_millis(1));
                }
            })
            .unwrap();
        wait_for(updated);
        std::thread::sleep(Duration::from_millis(2));
        trace.record(began.elapsed().as_micros() as u32, Instant::now(), 0, 0, 0, false);
        std::thread::sleep(Duration::from_millis(14));
        trace.record(14_000, Instant::now(), 0, 0, 0, false);
        std::thread::sleep(Duration::from_millis(300));
        stop.fetch_add(1, Relaxed);
    });
    trace.drain();
    jaxe_core::logging::flush();
    // SAFETY: events of ours that nobody waits for.
    unsafe {
        CloseHandle(updated as HANDLE);
        CloseHandle(worked as HANDLE);
    }
}

/// In a process of its own, where waits are noted.
#[test]
fn a_wait_inside_another_is_part_of_it_and_a_loop_of_sleeps_is_one() {
    if crate::host::test_card::apart_with(&[("JAXE_FRAME_TRACE", "22"), ("JAXE_LOG", "info")]) {
        return;
    }
    jaxe_core::logging::init();
    assert!(wanted());
    crate::freeze::i_am(crate::freeze::Role::Render);
    let ms = Duration::from_millis;
    let begin = now_us();
    {
        let _outer = crate::stall::doing(Doing::CardWait, 0);
        let _inner = waits(Kind::Lock, 0);
        std::thread::sleep(ms(5));
    }
    for _ in 0..5 {
        sleeps(0x25a, || std::thread::sleep(ms(2)));
    }
    sleeps(0x111, || std::thread::sleep(ms(2)));
    let mut late = waits(Kind::Object, 0x4000);
    std::thread::sleep(ms(2));
    late.timed_out(true);
    // The error of the call it stood around stays.
    // SAFETY: this thread's own state.
    unsafe { SetLastError(1234) };
    drop(late);
    // SAFETY: as above.
    assert_eq!(unsafe { GetLastError() }, 1234);
    let end = now_us();
    let taken = taken(begin, end);
    let told: Vec<_> = taken.waits.iter().map(|w| (w.kind, w.places[0], w.timed_out)).collect();
    assert_eq!(
        told,
        [(Kind::Card, 0, false), (Kind::Sleep, 0x25a, false), (Kind::Sleep, 0x111, false), (Kind::Object, 0, true)]
    );
    assert!(taken.waits[1].end - taken.waits[1].begin >= 10_000);
    // The sum has each moment once.
    let all = waited(end)[crate::freeze::Role::Render as usize];
    assert!((19_000..=end - begin).contains(&all), "{all} of {}", end - begin);
    // The clock's events (0: a frame's begin) and the presents, by the calls that wait for them.
    for _ in 0..3 {
        let mut token = 0;
        crate::frame::wait(std::ptr::null(), 0, 1000, std::ptr::null(), 0, &mut token);
    }
    assert_eq!(long_ones(me()).last().map(|w| w.0), Some(Kind::FrameEvent));
    crate::host::presented(windows::core::HRESULT(0), true, Instant::now() - ms(3));
    assert_eq!(long_ones(me()).last().map(|w| w.0), Some(Kind::Present));
    // A second one that waits in the same place of the table does not take the first one's name.
    let other = (1..).map(|n| 0x4000 + n * 4).find(|&k| std::ptr::eq(place_of(k), place_of(0x4000))).unwrap();
    let _first = Waiting(Some(Begun { kind: Kind::Object, key: 0x4000, keyed: false, role: None, at: end, timed_out: false }));
    let place = place_of(0x4000);
    *held(&place.held) = Awaited { waiting: 1, since: end, ..Awaited::default() };
    place.key.store(0x4000, Relaxed);
    releasing(other);
    assert_eq!(held(&place.held).by, 0);
    releasing(0x4000);
    assert_eq!(held(&place.held).by, me());
}

/// In a process of its own: a thread that finds the table of geometry or of streamed memory taken
/// is noted with the one that had it, and one that finds it free is not.
#[test]
fn a_wait_for_a_table_names_who_had_it() {
    if crate::host::test_card::apart_with(&[("JAXE_FRAME_TRACE", "22"), ("JAXE_LOG", "info")]) {
        return;
    }
    jaxe_core::logging::init();
    assert!(wanted());
    static TABLE: Mutex<u32> = Mutex::new(0);
    crate::pieces::unmade(1);
    crate::pager::with_table(&|| {});
    drop(lock(Kind::Lock, &TABLE));
    assert!(long_ones(me()).is_empty());
    let there = AtomicU32::new(0);
    crate::watch::with_lock(0, &|| {});
    crate::watch::with_lock(1, &|| {});
    let looks: [(Kind, &(dyn Fn() + Sync), &dyn Fn(&dyn Fn())); 5] = [
        (Kind::GuardsLock, &|| crate::watch::with_lock(0, &|| {}), &|while_held| crate::watch::with_lock(0, while_held)),
        (Kind::JournalLock, &|| crate::watch::with_lock(1, &|| {}), &|while_held| crate::watch::with_lock(1, while_held)),
        (Kind::GeometryTable, &|| crate::pieces::unmade(1), &|while_held| crate::pieces::with_table(while_held)),
        (Kind::StreamedMemory, &|| crate::pager::with_table(&|| {}), &|while_held| crate::pager::with_table(while_held)),
        (Kind::Lock, &|| *lock(Kind::Lock, &TABLE) += 1, &|while_held| {
            let _table = lock(Kind::Lock, &TABLE);
            while_held();
        }),
    ];
    for (kind, look, hold) in looks {
        std::thread::scope(|s| {
            let waiter = std::cell::Cell::new(None);
            hold(&|| {
                waiter.set(Some(s.spawn(|| {
                    there.store(1, Relaxed);
                    look();
                    me()
                })));
                while there.swap(0, Relaxed) == 0 {
                    std::thread::yield_now();
                }
                std::thread::sleep(Duration::from_millis(100));
            });
            assert_eq!(long_ones(waiter.take().unwrap().join().unwrap()), [(kind, me())]);
        });
    }
    assert_eq!(*lock(Kind::Lock, &TABLE), 1);
}

/// The render thread is looked at as a worker is, though it got its part in the frame long after its
/// first waits. A thread with no part is not.
#[test]
fn the_threads_of_the_frame_are_looked_at_as_the_workers_are() {
    if crate::host::test_card::apart_with(&[("JAXE_FRAME_TRACE", "22"), ("JAXE_LOG", "info")]) {
        return;
    }
    jaxe_core::logging::init();
    assert!(wanted());
    workers::job_workers_by(|event| (event == 0x7700).then_some(3));
    let [go, done] = [const { std::sync::Barrier::new(3) }; 2];
    let render = AtomicU32::new(0);
    std::thread::scope(|s| {
        let waits_often = |role: Option<crate::freeze::Role>| {
            for _ in 0..200 {
                let _short = waits(Kind::Object, 0x7708);
            }
            if let Some(role) = role {
                crate::freeze::i_am(role);
                render.store(me(), Relaxed);
            }
            {
                let _long = waits(Kind::Condition, 0x7708);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            go.wait();
            done.wait();
        };
        s.spawn(move || waits_often(Some(crate::freeze::Role::Render)));
        s.spawn(move || waits_often(None));
        go.wait();
        let up: Vec<_> = workers::awake().iter().map(|a| (a.number, a.thread)).collect();
        // (First they end: a thread that stays would hold the failure back.)
        done.wait();
        assert_eq!(up, [(workers::FRAME + 1, render.load(Relaxed))]);
    });
}
