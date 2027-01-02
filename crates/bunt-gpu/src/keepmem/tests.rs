use super::*;
use windows_sys::Win32::System::Memory::*;

const PAGE: usize = 64 << 10;
const MEM_WRITE_WATCH: u32 = 0x20_0000;

/// A reservation of the test's.
struct Room(usize);

impl Room {
    fn new(len: usize) -> Room {
        // SAFETY: a new reservation, watched for writes as the arena is.
        let at = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_WRITE_WATCH, PAGE_READWRITE) };
        assert!(!at.is_null());
        Room(at as usize)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        // SAFETY: the test's reservation, which nothing uses any more.
        unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
    }
}

fn commit(at: usize, len: usize) -> Result<(), ()> {
    // SAFETY: pages of a test's reservation.
    if unsafe { VirtualAlloc(at as *const _, len, MEM_COMMIT, PAGE_READWRITE) }.is_null() { Err(()) } else { Ok(()) }
}

fn decommit(at: usize, len: usize) {
    // SAFETY: as above; whoever asks says that nobody holds them.
    assert_ne!(unsafe { VirtualFree(at as *mut _, len, MEM_DECOMMIT) }, 0);
}

fn committed(at: usize) -> bool {
    // SAFETY: a question about the test's own memory.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
    info.State == MEM_COMMIT
}

#[test]
fn the_switch_names_parts_and_says_what_it_does_not_know() {
    let all = ARENA | PAGES | READS | HEAP;
    let most = |i: usize, mib: u64| std::array::from_fn(|at| (at == i).then_some(mib * MIB));
    let parts = |parts| Asked { parts, ..Asked::default() };
    let counted = |parts| Asked { parts, count: true, ..Asked::default() };
    // Windows tells a little less than is built in.
    let (small, large) = (Some(15_900 * MIB), Some(31_900 * MIB));
    for (value, installed, asked, unknown) in [
        ("1", small, parts(all), vec![]),
        (" on ", small, parts(all), vec![]),
        ("0", large, parts(0), vec![]),
        ("arena", small, parts(ARENA), vec![]),
        ("Pages, arena", small, parts(ARENA | PAGES), vec![]),
        ("reads,heap", small, parts(READS | HEAP), vec![]),
        ("pages=300,arena", small, Asked { most: most(1, 300), ..parts(ARENA | PAGES) }, vec![]),
        ("arena = 0", small, Asked { most: most(0, 0), ..parts(ARENA) }, vec![]),
        ("1,heap=5", small, Asked { most: most(3, 5), ..parts(all) }, vec![]),
        ("arena=much,pages,all", small, parts(PAGES), vec!["arena=much", "all"]),
        // Only `count` counts, alone too.
        ("count", small, counted(0), vec![]),
        ("arena,count", small, counted(ARENA), vec![]),
        // What may be the default: only where there is memory to spare, and without a line.
        ("auto", large, parts(ARENA | PAGES), vec![]),
        ("auto", small, parts(0), vec![]),
        ("auto", None, parts(0), vec![]),
        ("auto,heap,count", large, counted(ARENA | PAGES | HEAP), vec![]),
    ] {
        assert_eq!(parse(value, installed), (asked, unknown), "{value} {installed:?}");
    }
}

#[test]
fn how_much_stays_goes_by_what_is_free_and_does_not_swing_at_a_step() {
    let (small, large) = (Some(15_900 * MIB), Some(31_900 * MIB));
    let half = GIB / 2;
    for (installed, spare, by_level) in [
        // The level from below, from between, from above and at the start.
        (large, 20 * GIB, [2, 2, 2, 2]),
        (large, 8 * GIB + half, [2, 2, 2, 2]),
        (large, 8 * GIB + half - 1, [1, 1, 2, 2]),
        (large, 8 * GIB, [1, 1, 2, 2]),
        (large, 8 * GIB - 1, [1, 1, 1, 1]),
        (large, 4 * GIB + half - 1, [0, 1, 1, 1]),
        (large, 4 * GIB, [0, 1, 1, 1]),
        (large, 4 * GIB - 1, [0, 0, 0, 0]),
        (small, 12 * GIB, [1, 1, 1, 1]),
        (small, 4 * GIB - 1, [0, 0, 0, 0]),
        (None, 20 * GIB, [1, 1, 1, 1]),
    ] {
        let found = std::array::from_fn(|was| level(installed, Some(spare), was));
        assert_eq!(found, by_level, "{installed:?} {spare}");
    }
    assert_eq!(level(large, None, 2), 0);
    assert_eq!(BOUNDS[0], [0; 4]);
    assert_eq!(BOUNDS[1][1], 0, "no textures' pages on a small PC");
}

/// What is kept counts as free, but a texture's pages only as memory: giving them back frees no commit.
#[test]
fn textures_pages_are_no_free_commit() {
    if crate::host::test_card::apart() {
        return;
    }
    let of = |streamed, textures, reads| {
        STREAMED.held.store(streamed, Relaxed);
        TEXTURES.held.store(textures, Relaxed);
        IDLE_READS.store(reads, Relaxed);
    };
    of(100, 50, 7);
    assert_eq!(spare(Some((1000, 2000))), Some(1157));
    assert_eq!(spare(Some((2000, 1000))), Some(1107));
    assert_eq!(spare(None), None);
}

/// Against a list of pages kept by hand: 40,000 random hand-outs, returns and pieces given back.
#[test]
fn a_set_knows_what_is_there_and_what_is_nobodys() {
    const PAGES: usize = 700;
    let n = PAGES.div_ceil(64);
    let mut set = Set { base: 0, there: vec![0; n], kept: vec![0; n], held: 0, top: 0, leaving: (0, 0), left: 0 };
    // 0 not committed, 1 somebody's, 2 nobody's.
    let mut by_hand = [0u8; PAGES];
    let mut seed = 7u64;
    let mut next = |below: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below
    };
    for _ in 0..40_000 {
        let a = next(PAGES);
        let b = (a + 1 + next(150)).min(PAGES);
        match next(3) {
            0 => {
                let mut missing = vec![false; PAGES];
                for (from, to) in set.take(a, b) {
                    assert!(from < to && (to == b || by_hand[to] != 0), "runs are whole");
                    missing[from..to].fill(true);
                    words(from, to).for_each(|(w, bits)| set.there[w] |= bits);
                }
                for page in 0..PAGES {
                    assert_eq!(missing[page], (a..b).contains(&page) && by_hand[page] == 0, "{page}");
                }
                by_hand[a..b].fill(1);
            }
            1 => {
                set.keep(a, b);
                by_hand[a..b].iter_mut().filter(|p| **p == 1).for_each(|p| *p = 2);
            }
            _ => {
                let most = 1 + next(80);
                let last = by_hand.iter().rposition(|&p| p == 2);
                let run = set.highest(most);
                assert_eq!(run.map(|(_, b)| b - 1), last);
                if let Some((a, b)) = run {
                    assert!(a < b && b - a <= most && by_hand[a..b].iter().all(|&p| p == 2));
                    by_hand[a..b].fill(0);
                }
            }
        }
        assert_eq!(set.held, by_hand.iter().filter(|&&p| p == 2).count());
    }
    assert_eq!(words(64, 64).count() + words(70, 70).count() + words(9, 3).count(), 0);
}

#[test]
fn what_stays_is_handed_out_as_it_is_and_only_the_excess_goes_back() {
    let area = Area::new(PAGE, decommit);
    let room = Room::new(64 * PAGE);
    area.open(room.0, 64 * PAGE);
    area.allow_all();
    area.take(room.0, 40 * PAGE, commit).unwrap();
    // SAFETY: committed above.
    unsafe { (room.0 as *mut u8).write_bytes(7, 40 * PAGE) };
    // Pages 0 to 7 stay somebody's.
    area.keep(room.0 + 8 * PAGE, 32 * PAGE);
    assert_eq!(area.held(), 32 * PAGE as u64);
    // The next one finds what is there, and asks only for the rest.
    let asked = Mutex::new(Vec::new());
    let ask = |at, len| {
        lock(&asked).push(((at - room.0) / PAGE, len / PAGE));
        commit(at, len)
    };
    area.take(room.0 + 36 * PAGE, 8 * PAGE, ask).unwrap();
    assert_eq!(*lock(&asked), [(40, 4)]);
    // SAFETY: committed.
    assert_eq!(unsafe { ((room.0 + 36 * PAGE) as *const u8).read() }, 7);
    // Down to a bound of 10 pages, in pieces of at most four.
    let mut pieces = 0;
    while area.step(10 * PAGE as u64).is_some() {
        pieces += 1;
    }
    assert_eq!((pieces, area.held()), (5, 10 * PAGE as u64));
    let there: Vec<usize> = (0..64).filter(|p| committed(room.0 + p * PAGE)).collect();
    assert_eq!(there, (0..18).chain(36..44).collect::<Vec<_>>());
    assert!(area.step(10 * PAGE as u64).is_none());
}

/// What would come to more than may wait goes back where it is let go of, all of that range and nothing else, as it does
/// before the thread runs or without it.
#[test]
fn what_is_too_much_goes_back_at_once() {
    let area = Area::new(PAGE, decommit);
    let room = Room::new(64 * PAGE);
    area.open(room.0, 64 * PAGE);
    let there = || (0..64).filter(|p| committed(room.0 + p * PAGE)).count();
    area.take(room.0, 40 * PAGE, commit).unwrap();
    area.keep(room.0, 4 * PAGE);
    assert_eq!((area.held(), there()), (0, 36), "nobody has said that anything may stay");
    area.most.store(10 * PAGE as u64, Relaxed);
    area.keep(room.0 + 4 * PAGE, 10 * PAGE);
    assert_eq!((area.held(), there()), (10 * PAGE as u64, 36));
    area.keep(room.0 + 20 * PAGE, 3 * PAGE);
    assert_eq!((area.held(), there()), (10 * PAGE as u64, 33));
    assert!(!committed(room.0 + 20 * PAGE) && committed(room.0 + 19 * PAGE) && committed(room.0 + 23 * PAGE));
    // Taken over again, all of it is there.
    area.take(room.0 + 18 * PAGE, 6 * PAGE, commit).unwrap();
    assert_eq!(there(), 36);
}

#[test]
fn the_thread_rests_for_as_long_as_it_worked_but_not_behind_every_call() {
    let (mut pace, mut rests, mut rested) = (Pace::default(), 0, Duration::ZERO);
    let piece = Duration::from_micros(60);
    for _ in 0..1000 {
        if let Some(rest) = pace.rest(piece) {
            assert!(rest >= Duration::from_millis(1), "no sleep is as short as {rest:?}");
            rests += 1;
            rested += rest;
        }
    }
    assert_eq!(rests, 1000 / 17);
    assert!(piece * 1000 - rested < Duration::from_millis(1));
    // A long call has its rest at once.
    assert!(pace.rest(Duration::from_millis(5)).is_some_and(|rest| rest >= Duration::from_millis(5)));
}

/// Textures' pages let go of as fast as streets go by at 220 km/h (600 MiB a second is assumed, in runs of 16 to 256 KiB),
/// then as fast as a thread can, and then with the thread that gives back held off, as one without a processor is: with
/// nothing to stay, never more than [`SLACK`] waits, what is more goes back here, and it is gone once the thread goes on.
#[test]
fn a_burst_never_piles_up_past_what_may_wait() {
    if crate::host::test_card::apart_with(&[("BUNT_KEEP_MEMORY", "pages=0,count")]) {
        return;
    }
    const LEN: usize = 512 << 20;
    let room = Room::new(LEN);
    commit(room.0, LEN).unwrap();
    TEXTURES.open(room.0, LEN);
    start();
    while !RUNS.load(Relaxed) {
        std::thread::yield_now();
    }
    // The calls of the thread and of the one that lets go.
    let calls = || [THREAD, 2].map(|who| COUNTS[Call::Texture as usize][who][0].load(Relaxed));
    let mut at = 0;
    let mut burst = |bytes: usize, a_second: Option<f64>| {
        let (began, before) = (Instant::now(), calls());
        let (mut done, mut most) = (0, 0);
        for i in 0.. {
            if done >= bytes {
                break;
            }
            let run = (16 << 10) << (i % 5);
            at = if at + run > LEN { 0 } else { at };
            // SAFETY: the test's memory, which nobody reads.
            unsafe { ((room.0 + at) as *mut u8).write_bytes(1, run) };
            hold(room.0 + at, run);
            at += run;
            done += run;
            most = most.max(TEXTURES.held());
            while a_second.is_some_and(|rate| (done as f64 / rate) > began.elapsed().as_secs_f64()) {
                std::thread::yield_now();
            }
        }
        let after = calls();
        println!("{} MiB in {:?}: {} MiB waited at most, calls of the thread and here {:?}", done >> 20, began.elapsed(), most / MIB, [0, 1].map(|i| after[i] - before[i]));
        assert!(most <= SLACK, "{} MiB", most / MIB);
        after[1] - before[1]
    };
    burst(900 << 20, Some(600.0 * MIB as f64));
    burst(2 << 30, None);
    let held_off = lock(&TEXTURES.stepping);
    let at_once = burst(400 << 20, None);
    assert!(at_once > 0, "nobody else gave anything back");
    // (Less than a run is missing to what may wait.)
    assert!((SLACK - (256 << 10)..=SLACK).contains(&TEXTURES.held()), "{} MiB wait", TEXTURES.held() / MIB);
    drop(held_off);
    let began = Instant::now();
    while TEXTURES.held() > 0 {
        assert!(began.elapsed() < Duration::from_secs(60), "{} MiB still wait", TEXTURES.held() / MIB);
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("the rest gone after {:?}", began.elapsed());
    std::mem::forget(room);
}

/// Windows refuses more: what stays elsewhere goes back, then it is asked once more.
#[test]
fn a_refused_commit_gives_back_what_stays_and_is_tried_again() {
    if crate::host::test_card::apart() {
        return;
    }
    let area = Area::new(PAGE, decommit);
    let (room, streamed) = (Room::new(8 * PAGE), Room::new(8 * PAGE));
    area.open(room.0, 8 * PAGE);
    STREAMED.open(streamed.0, 8 * PAGE);
    STREAMED.allow_all();
    area.allow_all();
    STREAMED.take(streamed.0, 8 * PAGE, commit).unwrap();
    STREAMED.keep(streamed.0, 8 * PAGE);
    let full = |at, len| if committed(streamed.0) { Err(()) } else { commit(at, len) };
    assert_eq!(area.take(room.0, 2 * PAGE, full), Ok(()));
    assert!(!committed(streamed.0) && committed(room.0));
    // So do read buffers that wait to be freed.
    let buffer = Room::new(8 * PAGE);
    commit(buffer.0, 8 * PAGE).unwrap();
    lock(&BUFFERS).push((buffer.0, 8 * PAGE));
    let full = |at, len| if committed(buffer.0) { Err(()) } else { commit(at, len) };
    assert_eq!(area.take(room.0 + 2 * PAGE, PAGE, full), Ok(()));
    std::mem::forget(buffer);
    // Refused for good: said so, and only what is committed can stay.
    assert_eq!(area.take(room.0, 4 * PAGE, |_, _| Err(())), Err(()));
    area.keep(room.0, 4 * PAGE);
    assert_eq!(area.held(), 3 * PAGE as u64);
}

/// A loaded texture's pages stay while nothing takes them over; behind that they are never touched again.
#[test]
fn a_loaded_textures_pages_go_back_unless_their_chunk_does_first() {
    if crate::host::test_card::apart_with(&[("BUNT_KEEP_MEMORY", "pages")]) {
        return;
    }
    let room = Room::new(16 * PAGE);
    commit(room.0, 16 * PAGE).unwrap();
    TEXTURES.open(room.0, 16 * PAGE);
    TEXTURES.allow_all();
    let byte = |page: usize| (room.0 + page * 4096) as *mut u8;
    // SAFETY: the test's memory, committed.
    unsafe { byte(0).write_bytes(9, 16 * PAGE) };
    hold(room.0 + 4096, 40 * 4096);
    assert_eq!(TEXTURES.held(), 40 * 4096);
    // The chunk of pages 20 to 99 is released and written anew.
    released(room.0 + 20 * 4096, 80 * 4096);
    assert_eq!(TEXTURES.held(), 19 * 4096);
    // SAFETY: as above.
    unsafe { byte(20).write_bytes(5, 80 * 4096) };
    let before = crate::mips::given_up_bytes();
    assert!(TEXTURES.step(0).is_some() && TEXTURES.step(0).is_none());
    assert_eq!(crate::mips::given_up_bytes() - before, 19 * 4096);
    // SAFETY: as above.
    let read = |page| unsafe { byte(page).read_volatile() };
    assert_eq!([0, 20, 40, 99, 100].map(read), [9, 5, 5, 5, 9]);
    // What went back is still there to write to, and stays written.
    assert!((0..256).all(|p| committed(room.0 + p * 4096)));
    // SAFETY: as above.
    unsafe { byte(1).write_bytes(3, 19 * 4096) };
    assert_eq!([1, 19].map(read), [3, 3]);
}

/// Only a run in one chunk that goes back through the pager waits; the tiny slab hands its bytes on without a word.
#[test]
fn pages_wait_only_where_their_release_is_heard() {
    if crate::host::test_card::apart_with(&[("BUNT_KEEP_MEMORY", "pages")]) {
        return;
    }
    let room = Room::new(4 * PAGE);
    commit(room.0, 4 * PAGE).unwrap();
    TEXTURES.open(room.0, 4 * PAGE);
    TEXTURES.allow_all();
    let at = |page: usize| room.0 + page * 4096;
    for (pages, chunks, waits) in [
        ((1, 3), vec![(at(1), 2 * 4096)], 2),
        ((1, 3), vec![(at(0), 4 * 4096)], 2),
        // Across two chunks, and of the slab's (under 0x801 bytes each).
        ((1, 3), vec![(at(1), 4096), (at(2), 4096)], 0),
        ((1, 2), vec![(at(1), 2048), (at(1) + 2048, 2048)], 0),
        ((1, 3), vec![], 0),
    ] {
        let before = crate::mips::given_up_bytes();
        crate::streamed::give_up(&[(at(pages.0), at(pages.1))], &chunks);
        assert_eq!(TEXTURES.held(), waits * 4096, "{chunks:?}");
        let at_once = ((pages.1 - pages.0) as u64 - waits) * 4096;
        assert_eq!(crate::mips::given_up_bytes() - before, at_once, "{chunks:?}");
        released(room.0, 4 * PAGE);
    }
}

/// Six threads take, write, read and return ranges of their own while two others give back all that is nobody's. A page
/// given back under its holder faults or reads zeros.
#[test]
fn a_page_somebody_holds_never_goes_back() {
    const BLOCK: usize = 6 * PAGE;
    fn slowly(at: usize, len: usize) {
        std::thread::yield_now();
        decommit(at, len);
    }
    let area = &Area::new(PAGE, slowly);
    let room = Room::new(64 * BLOCK);
    area.open(room.0, 64 * BLOCK);
    // Every other release or so is over it, and gives back itself.
    area.most.store(8 * PAGE as u64, Relaxed);
    let owned = &Mutex::new((0..64usize).collect::<Vec<_>>());
    let done = &std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        let givers = [(); 2].map(|()| scope.spawn(move || while !done.load(Acquire) { area.step(0); }));
        let base = room.0;
        let holders: Vec<_> = (1..=6u8)
            .map(|own| scope.spawn(move || {
                for round in 0..4000usize {
                    let block = lock(owned).pop().unwrap();
                    let at = base + block * BLOCK;
                    let len = PAGE * (1 + (round * 7 + own as usize) % 6);
                    area.take(at, len, commit).unwrap();
                    for page in (at..at + len).step_by(4096) {
                        // SAFETY: this thread's until it returns it.
                        unsafe { (page as *mut u8).write_volatile(own) };
                    }
                    std::hint::spin_loop();
                    for page in (at..at + len).step_by(4096) {
                        // SAFETY: as above.
                        assert_eq!(unsafe { (page as *const u8).read_volatile() }, own);
                    }
                    area.keep(at, len);
                    lock(owned).push(block);
                }
            }))
            .collect();
        let ended: Vec<_> = holders.into_iter().map(|h| h.join()).collect();
        done.store(true, Release);
        givers.into_iter().for_each(|g| g.join().unwrap());
        assert!(ended.iter().all(Result::is_ok));
    });
    while area.step(0).is_some() {}
    assert!((0..64 * 6).all(|p| !committed(room.0 + p * PAGE)));
}

/// The thread itself, on more than any PC keeps: down to the bound by the highest pages, and what is held is left alone.
#[test]
fn the_thread_brings_what_stays_down_to_the_bound() {
    if crate::host::test_card::apart_with(&[("BUNT_KEEP_MEMORY", "arena=300")]) {
        return;
    }
    const LEN: usize = 400 << 20;
    let room = Room::new(LEN);
    STREAMED.open(room.0, LEN);
    STREAMED.take(room.0, LEN, commit).unwrap();
    start();
    while !RUNS.load(Relaxed) {
        std::thread::yield_now();
    }
    STREAMED.keep(room.0, LEN - PAGE);
    let began = Instant::now();
    while STREAMED.held() > 300 * MIB {
        assert!(began.elapsed() < Duration::from_secs(60), "{} MiB still there", STREAMED.held() / MIB);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(committed(room.0 + LEN - PAGE) && !committed(room.0 + LEN - 2 * PAGE));
    std::mem::forget(room);
}

/// A read buffer let go of is freed by the thread, a piece at a time from its end, and no more than 64 MiB of them wait.
#[test]
fn a_read_buffer_is_freed_in_pieces_by_the_thread() {
    if crate::host::test_card::apart_with(&[("BUNT_KEEP_MEMORY", "reads")]) {
        return;
    }
    let (first, second) = (Room::new(10 * PAGE), Room::new(4 * PAGE));
    assert!(!free_later(first.0, 10 * PAGE), "nobody would free it");
    RUNS.store(true, Relaxed);
    commit(first.0, 10 * PAGE).unwrap();
    commit(second.0, 4 * PAGE).unwrap();
    assert!(!free_later(first.0, (64 << 20) + 1));
    assert!(free_later(first.0, 10 * PAGE) && free_later(second.0, 4 * PAGE));
    let there = |at: usize| (0..10).filter(|p| committed(at + p * PAGE)).count();
    assert!(free_piece().is_some());
    assert_eq!((there(second.0).min(4), there(first.0)), (0, 10), "one piece is all of the second");
    for left in [6, 2, 0] {
        assert!(free_piece().is_some());
        assert_eq!(there(first.0), left);
    }
    assert!(free_piece().is_none());
    // Both reservations are gone.
    std::mem::forget((first, second));
}

/// Two allocations of the write-combined heap share a page: with one freed the other's bytes stay, whatever the thread
/// gives back, and what stays is found again.
#[test]
fn a_freed_part_of_the_heap_stays_and_its_neighbours_pages_are_never_given_back() {
    if crate::host::test_card::apart_with(&[("BUNT_KEEP_MEMORY", "heap")]) {
        return;
    }
    use crate::wcdemand::{allocated, arm, freeing, reserved};
    const HEAP: usize = 0x77;
    let room = Room::new(16 * PAGE);
    arm(HEAP);
    reserved(room.0, 16 * PAGE, PAGE_READWRITE);
    WC_HEAP.allow_all();
    // Pages 0 to 2.5, and 2.5 to 4.
    let (first, second) = (room.0, room.0 + 2 * 4096 + 2048);
    assert!(allocated(HEAP, first, 2 * 4096 + 2048) && allocated(HEAP, second, 4096 + 2048));
    // SAFETY: allocated above.
    unsafe {
        (first as *mut u8).write_bytes(1, 2 * 4096 + 2048);
        (second as *mut u8).write_bytes(2, 4096 + 2048);
    }
    freeing(HEAP, first);
    assert_eq!(WC_HEAP.held(), 2 * 4096);
    assert!(allocated(HEAP, first, 4096));
    // SAFETY: allocated again, and still so.
    assert_eq!(unsafe { (first as *const u8).read() }, 1, "found as it was");
    while WC_HEAP.step(0).is_some() {}
    let there: Vec<bool> = (0..5).map(|p| committed(room.0 + p * 4096)).collect();
    assert_eq!(there, [true, false, true, true, false]);
    // SAFETY: as above.
    assert!((0..4096 + 2048).all(|i| unsafe { ((second + i) as *const u8).read() } == 2));
    // What cannot be committed is no allocation, and leaves nothing behind but what is there.
    let end = room.0 + 16 * PAGE - 4096;
    assert!(!allocated(HEAP, end, 2 * 4096));
    assert_eq!(WC_HEAP.held(), 0);
    assert!(allocated(HEAP, end + 2048, 1024));
    freeing(HEAP, end + 2048);
    assert_eq!(WC_HEAP.held(), 4096);
    freeing(HEAP, second);
    freeing(HEAP, first);
    assert_eq!(WC_HEAP.held(), 4 * 4096);
}

/// Neighbours of two and a half pages each, allocated, written, read and freed by six threads while two others give back
/// all that stays: a shared page never goes while either lives.
#[test]
fn allocations_that_share_pages_keep_their_bytes() {
    if crate::host::test_card::apart_with(&[("BUNT_KEEP_MEMORY", "heap")]) {
        return;
    }
    use crate::wcdemand::{allocated, arm, freeing, reserved};
    const HEAP: usize = 0x77;
    const LEN: usize = 2 * 4096 + 2048;
    let room = Room::new(PAGE);
    arm(HEAP);
    reserved(room.0, PAGE, PAGE_READWRITE);
    WC_HEAP.most.store(5 * 4096, Relaxed);
    let done = &std::sync::atomic::AtomicBool::new(false);
    let base = room.0;
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(move || while !done.load(Acquire) { WC_HEAP.step(0); });
        }
        let owners: Vec<_> = (0..6usize)
            .map(|i| scope.spawn(move || {
                let at = base + i * LEN;
                for round in 0..6000usize {
                    let byte = (round % 251 + 1) as u8;
                    assert!(allocated(HEAP, at, LEN));
                    // SAFETY: this thread's from the hand-out to its return.
                    unsafe { (at as *mut u8).write_bytes(byte, LEN) };
                    std::thread::yield_now();
                    for k in (0..LEN).step_by(512).chain([LEN - 1]) {
                        // SAFETY: as above.
                        assert_eq!(unsafe { ((at + k) as *const u8).read_volatile() }, byte, "{i} {round} {k}");
                    }
                    freeing(HEAP, at);
                }
            }))
            .collect();
        let ended: Vec<_> = owners.into_iter().map(|o| o.join()).collect();
        done.store(true, Release);
        assert!(ended.iter().all(Result::is_ok));
    });
}

/// The title's threads by themselves, the one it starts with in a row of its own, though it has a name in Rust.
#[test]
fn threads_are_told_apart() {
    use windows_sys::Win32::System::Threading::{CreateThread, GetExitCodeThread, INFINITE, WaitForSingleObject};
    unsafe extern "system" fn of_the_title(_: *mut std::ffi::c_void) -> u32 {
        who() as u32
    }
    // SAFETY: a thread as the title makes them, waited for here.
    let titles = unsafe {
        let thread = CreateThread(std::ptr::null(), 0, Some(of_the_title), std::ptr::null(), 0, std::ptr::null_mut());
        WaitForSingleObject(thread, INFINITE);
        let mut code = 9;
        GetExitCodeThread(thread, &mut code);
        code as usize
    };
    let named = |name: &str| std::thread::Builder::new().name(name.into()).spawn(who).unwrap().join().unwrap();
    let found = [titles, named("title-main"), named("dstorage 0")].map(|i| WHO[i]);
    assert_eq!(found, ["the title's threads", "its main thread", "ours"]);
}

/// Asked for by its own word; the parts alone bring no line.
#[test]
fn nothing_is_counted_with_the_parts_alone() {
    if crate::host::test_card::apart_with(&[("BUNT_KEEP_MEMORY", "1")]) {
        return;
    }
    count(Call::Commit, 4096, Duration::from_micros(10));
    assert_eq!((counting(), said()), (false, String::new()));
}

#[test]
fn the_line_tells_calls_by_thread_and_starts_anew() {
    if crate::host::test_card::apart_with(&[("BUNT_KEEP_MEMORY", "count")]) {
        return;
    }
    count(Call::Commit, 3 << 20, Duration::from_micros(2500));
    count(Call::Commit, 1 << 20, Duration::from_micros(500));
    WHO_AM_I.set(Some(THREAD));
    count(Call::Decommit, 1 << 18, Duration::from_micros(40));
    // SAFETY: a plain query.
    let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    assert_eq!(
        said(),
        format!(
            "streamed memory committed: ours 2 times under the pager's two locks, 4.0 MiB, 3.00 ms, longest 2.50 ms \
             (thread {me}); streamed memory given back: the thread for it 1 times under none, 0.2 MiB, 0.04 ms, longest \
             0.04 ms (thread {me})"
        )
    );
    assert_eq!(said(), "");
}
