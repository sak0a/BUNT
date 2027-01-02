//! Writers of the mapped graphics heap beside each other.

use super::units::{ALL, UNIT, taken};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::time::Duration;

/// One of these tests at a time: they count what writers hold and how often they waited.
static ALONE: Mutex<()> = Mutex::new(());

/// A write of `[a, b)` in one hold.
fn write_whole(keeps: Keeps, a: usize, b: usize, write: impl FnOnce(*mut u8)) {
    let mut waits = Waits::default();
    write_holding(keeps, 0, a, b, &mut waits, write);
    waits.tell(Event::WriteBack);
}

/// Whether a write of `[a, b)` gets through while one of `first` is under way.
fn through(ways: [Keeps; 2], first: (usize, usize), (a, b): (usize, usize), awaited: bool) -> bool {
    let mut through = false;
    std::thread::scope(|s| {
        let ((began, begins), (done, is_done)) = (channel(), channel());
        write_whole(ways[0], first.0, first.1, |_| {
            s.spawn(move || {
                began.send(()).unwrap();
                write_whole(ways[1], a, b, |_| {});
                let _ = done.send(());
            });
            begins.recv().unwrap();
            let time = if awaited { Duration::from_secs(10) } else { Duration::from_millis(40) };
            through = is_done.recv_timeout(time).is_ok();
        });
    });
    through
}

/// (In a process of its own: it goes by [`WAITED`], which other tests of the crate count up and take back to 0.)
#[test]
fn writers_of_other_bytes_go_side_by_side_and_of_the_same_unit_in_turn() {
    use Keeps::*;
    const CHILD: &str = "BUNT_TEST_WRITERS_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let test = std::thread::current();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        let out = child.args(["--exact", test.name().unwrap()]).env(CHILD, "1").output().unwrap();
        let told = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && told.contains("1 passed"), "{told}{}", String::from_utf8_lossy(&out.stderr));
        return;
    }
    const PAGE: usize = 1 << STRIPE_SHIFT;
    const REPEATS: usize = ALL * UNIT;
    // Two writes, whether they share 128 bytes, and whether they share a stripe.
    for (first, other, unit, stripe) in [
        // Two of the title's draw records, and one of them twice.
        ((768, 860), (1536, 1628), false, true),
        ((768, 860), (768, 860), true, true),
        // Other bytes of one unit.
        ((0, 60), (60, 100), true, true),
        // An entry across two units, against either side of it.
        ((100, 192), (0, 40), true, true),
        ((100, 192), (190, 240), true, true),
        ((100, 192), (256, 300), false, true),
        // Across two words of them.
        ((64 * UNIT - 46, 64 * UNIT + 46), (64 * UNIT, 64 * UNIT + 8), true, true),
        // Across two pages: whoever is on the second page meets it, whoever is past its units does not.
        ((PAGE - 46, PAGE + 46), (PAGE, PAGE + 16), true, true),
        ((PAGE - 46, PAGE + 46), (PAGE + 128, PAGE + 220), false, true),
        ((PAGE - 46, PAGE + 46), (PAGE - 300, PAGE - 130), false, true),
        ((PAGE - 92, PAGE), (PAGE, PAGE + 92), false, false),
        // A long one with a small one inside.
        ((0, 3 * PAGE), (2 * PAGE + 700, 2 * PAGE + 792), true, true),
        // Where the units repeat, and a whole round.
        ((REPEATS - 46, REPEATS + 46), (0, 1), true, true),
        ((0, REPEATS), (5 * PAGE, 5 * PAGE + 1), true, true),
        ((0, 92), (2 * PAGE, 2 * PAGE + 92), false, false),
    ] {
        for (ways, waits) in [
            ([Stripes, Stripes], stripe),
            ([Units, Units], unit),
            // A turn ends between the two.
            ([Units, Both], unit),
            ([Both, Units], unit),
            ([Both, Both], stripe),
        ] {
            let before = WAITED[0].load(SeqCst);
            let went = through(ways, first, other, !waits);
            assert_eq!(went, !waits, "{ways:?} {first:x?} {other:x?}");
            assert_eq!(WAITED[0].load(SeqCst) - before, u64::from(waits), "{ways:?} {first:x?} {other:x?}");
        }
    }
    assert_eq!(taken(), 0);
    assert!(WAITED[2].load(SeqCst) > 30_000_000, "the wait's length is not told");
}

struct Random(u64);

impl Random {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most as u64) as usize
    }
}

/// Threads change title memory and announce what they changed, as a copy that reads it again. When all are done the
/// card has the newest bytes, whoever came last; no two hold the same bytes; and none waits for ever, also not for
/// ranges that run into each other from both sides of the place where stripes and units repeat.
#[test]
fn the_card_ends_with_the_newest_bytes() {
    use Keeps::*;
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    // Words of 8 bytes on both sides of 32 MiB: a page's border and that of the units. Two pages and two halves.
    const WORDS: usize = 3 << 13;
    const AT: usize = ALL * UNIT - WORDS * 4;
    // What a write holds, and whether one piece after the other.
    for ways in [
        &[(Stripes, false)][..],
        &[(Units, false)],
        &[(Units, false), (Both, false)],
        &[(Stripes, true)],
        &[(Units, true)],
        &[(Stripes, true), (Stripes, false)],
        &[(Units, true), (Both, true), (Both, false)],
    ] {
        let title: Vec<_> = (0..WORDS).map(|_| AtomicU64::new(0)).collect();
        let card: Vec<_> = (0..WORDS).map(|_| AtomicU64::new(0)).collect();
        let owners: Vec<_> = (0..WORDS).map(|_| AtomicUsize::new(0)).collect();
        std::thread::scope(|s| {
            for thread in 1..=6 {
                let (title, card, owners) = (&title, &card, &owners);
                s.spawn(move || {
                    let mut random = Random(0x9E37_79B9 * thread as u64);
                    for n in 0..5_000 {
                        // (Most of them near each other, so that they meet.)
                        let from = random.below(16) * (WORDS / 16) + random.below(200);
                        let most = if random.below(64) == 0 { WORDS } else { 24 };
                        let to = (from + 1 + random.below(most)).min(WORDS);
                        for word in &title[from..to] {
                            word.store((thread * 1_000_000 + n) as u64, SeqCst);
                        }
                        let (keeps, apart) = ways[random.below(ways.len())];
                        let mut written = from;
                        write_in(keeps, apart, 0, AT + from * 8, AT + to * 8, Event::WriteBack, |piece, dst| {
                            assert_eq!(dst as usize, piece.start);
                            let (from, to) = ((piece.start - AT) / 8, (piece.end - AT) / 8);
                            assert_eq!(std::mem::replace(&mut written, to), from);
                            assert!(owners[from..to].iter().all(|o| o.swap(thread, SeqCst) == 0), "held twice");
                            for i in from..to {
                                let newest = title[i].load(SeqCst);
                                if random.below(64) == 0 {
                                    std::thread::yield_now();
                                }
                                card[i].store(newest, SeqCst);
                            }
                            assert!(owners[from..to].iter().all(|o| o.swap(0, SeqCst) == thread), "taken away");
                        });
                        assert_eq!(written, to);
                    }
                });
            }
        });
        let old = title.iter().zip(&card).filter(|(t, c)| t.load(SeqCst) != c.load(SeqCst)).count();
        assert_eq!((old, taken()), (0, 0), "{ways:?}");
    }
}

/// From the title's announcement to the card: with the switch a record goes up while a neighbour of its page is being
/// copied, and the card has every thread's records.
#[test]
fn announcements_of_one_page_do_not_wait_for_each_other() {
    if crate::host::test_card::apart_with(&[("BUNT_FED_HEAP_BYTES", "1")]) {
        return;
    }
    const LEN: usize = 4 << 20;
    let page = |bytes: Vec<u8>| Vec::leak(bytes).as_mut_ptr().map_addr(|at| at.next_multiple_of(1 << 16)) as usize;
    let (title, card) = (page(vec![1; LEN + (1 << 16)]), page(vec![0; LEN + (1 << 16)]));
    super::super::hooked();
    let copy = std::sync::Arc::new(crate::shadow::Shadow::without_a_card(title as u64, LEN as u64));
    let mapped = super::super::Mapped::new(card as *mut u8, LEN, Box::new(|| ()));
    assert!(super::super::fill(&copy, mapped));
    const RECORD: usize = 92;
    const APART: usize = 768;
    let announce = |at: usize| super::super::written(title + at, RECORD, super::super::Event::RecordPool);
    // SAFETY (here and below): inside the two, each record written and read by one thread at a time.
    let put = |at: usize, byte: u8| unsafe { ((title + at) as *mut u8).write_bytes(byte, RECORD) };
    let has = |at: usize, len: usize| unsafe { std::slice::from_raw_parts((card + at) as *const u8, len) };
    assert_eq!(has(0, LEN), vec![1; LEN]);

    // A record across the pages' border, held as its copy is under way.
    let long = (1 << 16) - 46;
    let beside = [(1 << 16) + 128, long - 2 * APART];
    std::thread::scope(|s| {
        let (done, is_done) = channel();
        write_whole(Keeps::Units, long, long + RECORD, |_| {
            s.spawn(move || {
                for at in beside {
                    put(at, 7);
                    announce(at);
                }
                done.send(()).unwrap();
                put(long, 8);
                announce(long);
            });
            is_done.recv_timeout(Duration::from_secs(10)).expect("it waited for a record it does not touch");
            assert_eq!(beside.map(|at| has(at, RECORD)), [[7; RECORD]; 2]);
            std::thread::sleep(Duration::from_millis(20));
            assert_eq!(has(long, RECORD), [1; RECORD], "it did not wait for the record it touches");
        });
    });
    assert_eq!(has(long, RECORD), [8; RECORD]);

    const THREADS: usize = 8;
    std::thread::scope(|s| {
        for thread in 0..THREADS {
            s.spawn(move || {
                for round in 1..=20 {
                    for at in (thread * APART..LEN - RECORD).step_by(THREADS * APART) {
                        put(at, (10 * thread + round) as u8);
                        announce(at);
                    }
                }
            });
        }
    });
    for (n, at) in (0..LEN - RECORD).step_by(APART).enumerate() {
        assert_eq!(has(at, RECORD), [(10 * (n % THREADS) + 20) as u8; RECORD], "{at:#x}");
        // SAFETY: as above.
        assert_eq!(has(at, APART.min(LEN - at)), unsafe { std::slice::from_raw_parts((title + at) as *const u8, APART.min(LEN - at)) });
    }
}

/// The long write of a frame holds what it is at, not what it has yet to do or has done.
#[test]
fn a_long_write_keeps_others_off_its_piece_alone() {
    use Keeps::*;
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    const PAGE: usize = 1 << STRIPE_SHIFT;
    // From within a page to within another.
    let (a, b) = (5 * PAGE + 700, 9 * PAGE + 300);
    for (keeps, apart) in [(Stripes, true), (Units, true), (Both, true), (Stripes, false), (Units, false)] {
        let mut at = Vec::new();
        let mut others = Vec::new();
        write_in(keeps, apart, 0, a, b, Event::WriteBack, |piece, _| {
            at.push(piece.clone());
            for page in 5..=9 {
                let place = page * PAGE + 128;
                // (A stripe is held whole by who begins or ends in it.)
                let held = match keeps {
                    Units => piece.contains(&place),
                    _ => (piece.start / PAGE..=(piece.end - 1) / PAGE).contains(&page),
                };
                let (done, is_done) = channel();
                others.push(std::thread::spawn(move || {
                    write_whole(keeps, place, place + 92, |_| {});
                    let _ = done.send(());
                }));
                let time = Duration::from_millis(if held { 30 } else { 10_000 });
                assert_eq!(is_done.recv_timeout(time).is_err(), held, "{keeps:?} {apart} {piece:x?} {place:#x}");
            }
        });
        let parts = [a..6 * PAGE, 6 * PAGE..7 * PAGE, 7 * PAGE..8 * PAGE, 8 * PAGE..9 * PAGE, 9 * PAGE..b];
        assert_eq!(at, if apart { parts.to_vec() } else { vec![a..b] });
        others.into_iter().for_each(|other| other.join().unwrap());
    }
}

/// The log tells the waits that a long write is to blame for, and how long those take.
#[test]
fn waits_beside_a_long_write_are_told_as_such() {
    if crate::host::test_card::apart() {
        return;
    }
    let (began, begins) = channel();
    let mut other = None;
    write_in(Keeps::Stripes, false, 0, 0, LONG_FROM, Event::WriteBack, |_, _| {
        let began = began.clone();
        other = Some(std::thread::spawn(move || {
            began.send(()).unwrap();
            write_in(Keeps::Stripes, false, 0, 768, 860, Event::WriteBack, |_, _| {});
        }));
        begins.recv().unwrap();
        std::thread::sleep(Duration::from_millis(40));
    });
    other.unwrap().join().unwrap();
    // One of no long write's making, and one that the long write itself had to wait.
    for long in [false, true] {
        let mut waits = Waits { own: u32::from(long), ..Waits::default() };
        waits.add(Instant::now() - Duration::from_millis(200), u32::from(long));
        waits.tell(Event::WriteBack);
    }
    let told: Vec<f64> = WAITED.iter().chain(&LONGS).map(|n| n.load(SeqCst) as f64 / 1e6).collect();
    let said = crate::shortcuts::tests::said(|| line(2.0));
    assert!(said.len() == 1 && said[0].contains("per frame: 1.5, ") && said[0].contains("beside a write of 256 KiB"), "{said:?}");
    assert!(said[0].contains("Writes of that size: 0.5, 128 KiB in "), "{said:?}");
    let [_, all, longest, beside, _, _, took, slowest] = told[..] else { panic!() };
    assert!((30.0..200.0).contains(&beside) && all >= 400.0 + beside && longest >= 200.0, "{told:?}");
    assert!(took >= 40.0 && took == slowest, "{told:?}");
    assert_eq!(LONG.load(SeqCst), 0);
}

/// The log tells who waited and with what: a wait of the title's update thread, one of its render thread and two of
/// others, each with something else. And how long a small write lasts, of which one in so many is timed.
#[test]
fn who_waited_and_with_what_is_told() {
    use crate::freeze::{Role, i_am};
    if crate::host::test_card::apart() {
        return;
    }
    let wait_as = |role: Option<Role>, event: Event, ms: u64| {
        let ((began, begins), mut other) = (channel(), None);
        write_in(Keeps::Stripes, false, 0, 768, 860, Event::WriteBack, |_, _| {
            let began = began.clone();
            other = Some(std::thread::spawn(move || {
                role.map(i_am);
                began.send(()).unwrap();
                // (Another record of the same 64 KiB.)
                write_in(Keeps::Stripes, false, 0, 1536, 1628, event, |_, _| {});
            }));
            begins.recv().unwrap();
            std::thread::sleep(Duration::from_millis(ms));
        });
        other.unwrap().join().unwrap();
    };
    wait_as(Some(Role::Update), Event::Flip, 40);
    wait_as(Some(Role::Render), Event::TransientKick, 80);
    wait_as(Some(Role::Submit), Event::RecordPool, 20);
    wait_as(None, Event::RecordPool, 20);
    // Alone, and long enough that it can be told from nothing; then as many that are no small ones.
    for _ in 0..ONE_IN * 3 {
        write_in(Keeps::Stripes, false, 0, 0, SMALL, Event::WriteBack, |_, _| std::thread::sleep(Duration::from_millis(1)));
    }
    let timed = HOLDS[0].load(SeqCst);
    assert!((3..=4).contains(&timed), "{timed}");
    for _ in 0..ONE_IN {
        write_in(Keeps::Stripes, false, 0, 0, SMALL + 1, Event::WriteBack, |_, _| {});
    }
    assert_eq!(HOLDS[0].load(SeqCst), timed, "one that is no small one is timed");
    let said = crate::shortcuts::tests::said(|| line(2.0));
    let who = said.iter().find(|s| s.contains("who waited there")).expect("no line");
    // What stands behind `name`: how many a frame, and their milliseconds.
    let of = |name: &str| {
        let rest = who.split_once(name).unwrap_or_else(|| panic!("{name}: {who}")).1;
        let (n, rest) = rest.trim_start().split_once(" (").unwrap();
        (n.parse::<f64>().unwrap(), rest.split_once(" ms)").unwrap().0.parse::<f64>().unwrap())
    };
    for (name, n, ms) in [
        ("update thread", 0.5, 20.0),
        ("render thread", 0.5, 40.0),
        ("all others", 1.0, 20.0),
        ("a write-back", 0.0, 0.0),
        ("of the pool", 1.0, 20.0),
        ("pages of constants", 0.5, 40.0),
        ("the flip", 0.5, 20.0),
        ("ours", 0.0, 0.0),
    ] {
        let (waits, time) = of(name);
        assert!(waits == n && time >= ms * 0.8 && time <= ms + 200.0 * n, "{name}: {waits} {time}: {who}");
    }
    let each: f64 = who.split_once("bytes or less, ").unwrap().1.split_once(" ns").unwrap().0.parse().unwrap();
    assert!((1e6..3e8).contains(&each), "{who}");
    // All of it once.
    let said = crate::shortcuts::tests::said(|| (0..5).for_each(|_| line(2.0)));
    assert!(!said.iter().any(|s| s.contains("who waited there")), "{said:?}");
}

/// A page's start in memory for `len` bytes of `byte`.
fn memory(len: usize, byte: u8) -> usize {
    Vec::leak(vec![byte; len + (1 << 16)]).as_mut_ptr().map_addr(|at| at.next_multiple_of(1 << 16)) as usize
}

/// Memory as the card's is mapped: on Windows its writes gather beside the caches and come out in any order but for the
/// fence. (Wine has it as any other.)
fn write_combined(len: usize) -> usize {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, PAGE_WRITECOMBINE, VirtualAlloc};
    // SAFETY: new memory, kept for the run.
    let at = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE | PAGE_WRITECOMBINE) };
    assert!(!at.is_null());
    at as usize
}

/// A list that is sent after an announcement finds nothing older on the card, whoever announces the same bytes again
/// meanwhile and however long that takes. And from a flip that gives memory to the card on, until one that takes it
/// back, no byte of the title's lands there.
#[test]
fn a_list_finds_what_was_announced_beside_long_writes_and_flips() {
    let on = |n: u32| if n != 0 { "1" } else { "0" };
    let ways = (0..4).map(|n| [("BUNT_FED_HEAP_PIECES", on(n & 1)), ("BUNT_FED_HEAP_BYTES", on(n & 2))]);
    // (In the other process the first asked says no.)
    if ways.into_iter().all(|set| crate::host::test_card::apart_with(&set)) {
        return;
    }
    const LEN: usize = 4 << 20;
    const RECORD: usize = 92;
    const APART: usize = 768;
    const RECORDS: usize = (1 << 20) / APART;
    const WRITERS: usize = 4;
    const ROUNDS: u8 = 60;
    /// What the card gets for its own, from within a unit to within another.
    const GIVEN: std::ops::Range<usize> = (2 << 20) + 1000..(2 << 20) + 150_020;
    let (title, card) = (memory(LEN, 0), write_combined(LEN));
    super::super::hooked();
    let copy = std::sync::Arc::new(crate::shadow::Shadow::without_a_card(title as u64, LEN as u64));
    let mapped = super::super::Mapped::new(card as *mut u8, LEN, Box::new(|| ()));
    assert!(super::super::fill(&copy, mapped));
    let holds = |to: usize| {
        let mut holds = 0;
        direct_write(card, 0, to, Event::WriteBack, |_, _| holds += 1);
        holds
    };
    let long = if std::env::var("BUNT_FED_HEAP_PIECES").unwrap() == "1" { LEN >> STRIPE_SHIFT } else { 1 };
    assert_eq!([LONG_FROM - 1, LEN].map(holds), [1, long]);
    let announce = |at: usize, len: usize| super::super::written(title + at, len, super::super::Event::WriteBack);
    // SAFETY (here and below): inside the two. What a thread reads while another writes it is bytes, each of which
    // only grows, and is looked at as that.
    let put = |base: usize, at: usize, len: usize, byte: u8| unsafe { ((base + at) as *mut u8).write_bytes(byte, len) };
    let least = |at: usize, len: usize| (at..at + len).map(|i| unsafe { ((card + i) as *const u8).read_volatile() }).min().unwrap();
    let most = |at: usize, len: usize| (at..at + len).map(|i| unsafe { ((card + i) as *const u8).read_volatile() }).max().unwrap();
    let announced: Vec<_> = (0..RECORDS).map(|_| AtomicU64::new(0)).collect();
    let left = AtomicUsize::new(WRITERS + 1);
    /// One of those the others go on for, also where it fails.
    struct One<'a>(&'a AtomicUsize);
    impl Drop for One<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, SeqCst);
        }
    }
    std::thread::scope(|s| {
        let (announced, left) = (&announced, &left);
        for writer in 0..WRITERS {
            s.spawn(move || {
                let _one = One(left);
                for round in 1..=ROUNDS {
                    for n in (writer..RECORDS).step_by(WRITERS) {
                        put(title, n * APART, RECORD, round);
                        announce(n * APART, RECORD);
                        announced[n].store(round.into(), SeqCst);
                    }
                }
            });
        }
        // The long write over all of it, again and again.
        s.spawn(move || {
            while left.load(SeqCst) != 0 {
                announce(0, LEN);
            }
        });
        // The lists.
        for list in 0..2 {
            s.spawn(move || {
                let mut random = Random(0x9E37_79B9 + list);
                while left.load(SeqCst) != 0 {
                    let n = random.below(RECORDS);
                    let then = announced[n].load(SeqCst);
                    let found = least(n * APART, RECORD);
                    assert!(u64::from(found) >= then, "record {n}: {found} on the card, {then} was announced");
                }
            });
        }
        // The flips.
        s.spawn(move || {
            let _one = One(left);
            for round in 1..=ROUNDS {
                super::super::cards_own(&[(title + GIVEN.start, title + GIVEN.end)]);
                put(card, GIVEN.start, GIVEN.len(), 200);
                std::thread::sleep(Duration::from_millis(1));
                assert_eq!(least(GIVEN.start, GIVEN.len()), 200, "the title's bytes in the card's memory");
                super::super::cards_own(&[]);
                put(title, GIVEN.start, GIVEN.len(), round);
                announce(GIVEN.start, GIVEN.len());
                let found = (least(GIVEN.start, GIVEN.len()), most(GIVEN.start, GIVEN.len()));
                assert_eq!(found, (round, round), "what the title has back");
            }
        });
    });
    // SAFETY: nobody writes any more.
    let [title, card] = [title, card].map(|at| unsafe { std::slice::from_raw_parts(at as *const u8, LEN) });
    assert!(title == card, "the card is not as the title left its memory");
}

/// A flip that gives the card other memory waits for the writes under way, and with the switch no other does.
#[test]
fn a_flip_waits_for_writes_under_way_only_for_other_ranges() {
    let sets = ["0", "1"].map(|on| [("BUNT_FED_SAME_CARDS", on)]);
    if sets.into_iter().all(|set| crate::host::test_card::apart_with(&set)) {
        return;
    }
    let on = std::env::var("BUNT_FED_SAME_CARDS").unwrap() == "1";
    let own = || super::super::CARDS_OWN.read().clone();
    let first = [(0x3000, 0x4000), (0x1000, 0x2000)];
    super::super::cards_own(&first);
    let writes = own();
    assert_eq!(writes, [(0x1000, 0x2000), (0x3000, 0x4000)]);
    for (told, waits) in [(&first[..], !on), (&first[..1], true), (&first[..1], !on), (&[], true)] {
        let (done, is_done) = channel();
        // (The write under way.)
        let writing = super::super::CARDS_OWN.read();
        let flip = std::thread::spawn({
            let told = told.to_vec();
            move || {
                super::super::cards_own(&told);
                done.send(()).unwrap();
            }
        });
        let time = Duration::from_millis(if waits { 40 } else { 10_000 });
        assert_eq!(is_done.recv_timeout(time).is_err(), waits, "{told:x?}");
        drop(writing);
        flip.join().unwrap();
        let mut told = told.to_vec();
        told.sort_unstable();
        assert_eq!((own(), super::super::feed().cards_own.clone()), (told.clone(), told));
    }
    assert!(FLIPS[1].load(SeqCst) >= 30_000_000, "the wait is not told");
}

/// What the others wait beside the title's long write of a frame, on a card that takes `rate` bytes a microsecond.
#[test]
#[ignore = "a measurement: run in an optimized build with --ignored --nocapture"]
fn what_the_others_wait_beside_a_long_write() {
    use Keeps::*;
    const LONG_BYTES: usize = 12_042_624;
    const THREADS: usize = 3;
    println!("one write of {LONG_BYTES} bytes, {THREADS} threads with records of 92 bytes, 768 apart");
    let spin = |ns: u64| {
        let since = Instant::now();
        while (since.elapsed().as_nanos() as u64) < ns {
            std::hint::spin_loop();
        }
    };
    // The records lie where the long write's stripes and units repeat, or only its stripes.
    for (place, records) in [("its units and stripes", ALL * UNIT), ("its stripes", ALL * UNIT / 2)] {
        for rate in [12_000u64, 1_600] {
            for (keeps, apart) in [(Stripes, false), (Units, false), (Stripes, true), (Units, true)] {
                let mut best: Option<[f64; 5]> = None;
                for _ in 0..5 {
                    WAITED.iter().for_each(|n| n.store(0, SeqCst));
                    let done = AtomicUsize::new(0);
                    let (mut took, mut written) = (0.0, 0);
                    std::thread::scope(|s| {
                        let counts: Vec<_> = (0..THREADS)
                            .map(|thread| {
                                let done = &done;
                                s.spawn(move || {
                                    let mut random = Random(77 + thread as u64);
                                    let mut n = 0;
                                    while done.load(SeqCst) == 0 {
                                        let at = records + random.below((8 << 20) / 768) * 768;
                                        write_in(keeps, apart, 0, at, at + 92, Event::WriteBack, |_, _| spin(200));
                                        spin(1_000);
                                        n += 1;
                                    }
                                    n
                                })
                            })
                            .collect();
                        std::thread::sleep(Duration::from_millis(2));
                        let since = Instant::now();
                        write_in(keeps, apart, 0, 0, LONG_BYTES, Event::WriteBack, |piece, _| spin(piece.len() as u64 * 1_000 / rate));
                        took = since.elapsed().as_secs_f64() * 1e3;
                        done.store(1, SeqCst);
                        written = counts.into_iter().map(|c| c.join().unwrap()).sum::<usize>();
                    });
                    let [n, ns, longest, _] = WAITED.each_ref().map(|n| n.load(SeqCst) as f64);
                    let this = [took, n, ns / 1e6, longest / 1e6, written as f64];
                    if best.is_none_or(|b| this[2] < b[2]) {
                        best = Some(this);
                    }
                }
                let [took, n, ms, longest, written] = best.unwrap();
                println!(
                    "records where {place} repeat, {:>4.1} GB/s, {keeps:?}{}: the long one {took:.2} ms; {n} of {written} waited, {ms:.2} ms in all, \
                     the longest {longest:.3} ms",
                    rate as f64 / 1e3,
                    if apart { " by pieces" } else { ", whole" }
                );
            }
        }
    }
}
