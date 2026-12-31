//! Writers of the mapped graphics heap beside each other.

use super::units::{ALL, UNIT, taken};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::time::Duration;

/// One of these tests at a time: they count what writers hold and how often they waited.
static ALONE: Mutex<()> = Mutex::new(());

/// Whether a write of `[a, b)` gets through while one of `first` is under way.
fn through(ways: [Keeps; 2], first: (usize, usize), (a, b): (usize, usize), awaited: bool) -> bool {
    let mut through = false;
    std::thread::scope(|s| {
        let ((began, begins), (done, is_done)) = (channel(), channel());
        write_holding(ways[0], 0, first.0, first.1, |_| {
            s.spawn(move || {
                began.send(()).unwrap();
                write_holding(ways[1], 0, a, b, |_| {});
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
    const CHILD: &str = "JAXE_TEST_WRITERS_CHILD";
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
    // Words of 8 bytes on both sides of 32 MiB: a page's border and that of the units.
    const WORDS: usize = 3 << 11;
    const AT: usize = ALL * UNIT - WORDS * 4;
    for ways in [&[Stripes][..], &[Units], &[Units, Both]] {
        let title: Vec<_> = (0..WORDS).map(|_| AtomicU64::new(0)).collect();
        let card: Vec<_> = (0..WORDS).map(|_| AtomicU64::new(0)).collect();
        let owners: Vec<_> = (0..WORDS).map(|_| AtomicUsize::new(0)).collect();
        std::thread::scope(|s| {
            for thread in 1..=6 {
                let (title, card, owners) = (&title, &card, &owners);
                s.spawn(move || {
                    let mut random = Random(0x9E37_79B9 * thread as u64);
                    for n in 0..12_000 {
                        let from = random.below(WORDS);
                        let most = if random.below(16) == 0 { WORDS } else { 24 };
                        let to = (from + 1 + random.below(most)).min(WORDS);
                        for word in &title[from..to] {
                            word.store((thread * 1_000_000 + n) as u64, SeqCst);
                        }
                        let way = ways[random.below(ways.len())];
                        write_holding(way, 0, AT + from * 8, AT + to * 8, |_| {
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
    if crate::host::test_card::apart_with(&[("JAXE_FED_HEAP_BYTES", "1")]) {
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
        direct_write(card, long, long + RECORD, |_| {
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
