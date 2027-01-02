//! The pages of constants an enqueue makes final, on a batch and page records
//! laid out as the title's.

use super::*;
use std::cell::RefCell;

thread_local! {
    static TOLD: RefCell<Vec<(usize, usize, Event)>> = const { RefCell::new(Vec::new()) };
    /// Whether the card gets all that is told.
    static WHOLE: Cell<bool> = const { Cell::new(true) };
}

/// In place of `heapfeed::written`: what this thread told.
pub(super) fn written(address: usize, len: usize, event: Event) {
    TOLD.with_borrow_mut(|t| t.push((address, len, event)));
}

/// In place of `heapfeed::written_whole`.
pub(super) fn written_whole(address: usize, len: usize, event: Event) -> bool {
    written(address, len, event);
    WHOLE.get()
}

fn told() -> Vec<(usize, usize, Event)> {
    TOLD.take()
}

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const PAGE: usize = 4096;
const PAGES: usize = 12;

/// The title's image as far as the detours read it, and its transient pool.
struct Title {
    t: HeapEvents,
    image: usize,
    pool: usize,
    /// The page records and what a test makes, alive to the end.
    kept: RefCell<Vec<Box<[u64; 32]>>>,
}

// The marks are the process's: one pool for all tests, a page for one test.
fn title() -> Title {
    static POOL: OnceLock<(usize, usize)> = OnceLock::new();
    let hooks = jaxe_game::hooks::hooks(BUILD).expect("the build's table");
    let t = hooks.heap_events.expect("its heap events");
    let &(image, pool) = POOL.get_or_init(|| {
        let tp = &t.transient;
        let pool = Box::leak(vec![0u8; PAGE * (PAGES + 1)].into_boxed_slice()).as_ptr() as usize;
        let pool = pool.next_multiple_of(PAGE);
        let globals = Box::leak(Box::new([0u64; 8])).as_mut_ptr() as usize;
        let image = globals - tp.pool_base;
        // SAFETY: the four globals lie within the eight words.
        unsafe {
            ((image + tp.pool_base) as *mut usize).write(pool);
            ((image + tp.pool_size) as *mut u64).write((PAGE * PAGES) as u64);
            ((image + tp.page_count) as *mut u32).write(PAGES as u32);
            ((image + tp.page_size) as *mut u32).write(PAGE as u32);
        }
        (image, pool)
    });
    Title {
        t,
        image,
        pool,
        kept: RefCell::default(),
    }
}

impl Title {
    fn page(&self, n: usize) -> usize {
        self.pool + n * PAGE
    }

    /// A structure of the title's with these words, by byte offset.
    fn object(&self, words: &[(usize, usize)]) -> usize {
        let mut o = Box::new([0u64; 32]);
        for &(at, value) in words {
            o[at / 8] = value as u64;
        }
        let at = o.as_ptr() as usize;
        self.kept.borrow_mut().push(o);
        at
    }

    /// A batch of one entry: the pages taken for it, in order, and those
    /// released with it.
    fn batch(&self, taken: &[usize], freed: &[usize]) -> usize {
        let tp = &self.t.transient;
        let chain = |pages: &[usize], next_at: usize| {
            pages.iter().rev().fold(0, |next, &n| {
                self.object(&[(next_at, next), (tp.page_memory_at, self.page(n))])
            })
        };
        let entry = self.object(&[
            (tp.entry_taken_at, chain(taken, tp.page_next_taken_at)),
            (tp.entry_freed_at, chain(freed, tp.page_next_at)),
        ]);
        self.object(&[(tp.batch_entries_at, entry)])
    }

    /// A context's page state on page `n` with its cursor `at` bytes in.
    fn context(&self, n: usize, at: usize) -> usize {
        let tp = &self.t.transient;
        let record = self.object(&[(tp.page_memory_at, self.page(n))]);
        self.object(&[
            (tp.page_at, record),
            (tp.cursor_at, self.page(n) + at),
            (tp.left_at, at),
        ])
    }
}

/// A compute context filled page 0, went on to page 1, which was released
/// with the batch, and keeps page 2. A constants block bound from page 0
/// still holds it, so it is on no freed chain. The batch's lists read all
/// three.
#[test]
fn a_compute_batch_makes_every_page_its_lists_read_final() {
    let title = title();
    let batch = title.batch(&[0, 1, 2], &[1]);
    let read = |told: &[(usize, usize, Event)]| {
        [0, 1, 2].map(|n| {
            told.iter()
                .any(|&(at, len, _)| at == title.page(n) && len == PAGE)
        })
    };
    // SAFETY: a batch as the title lays it out, alive here.
    unsafe { compute_batch(&title.t, title.image, batch, false) };
    assert_eq!(read(&told()), [false, true, false], "JAXE_COMPUTE_PAGES=0");
    // SAFETY: as above.
    unsafe { compute_batch(&title.t, title.image, batch, true) };
    let told = told();
    assert_eq!(read(&told), [true; 3]);
    assert_eq!(told.len(), 3, "each once: {told:?}");
    // The released one as before; one released is not told as retired too.
    assert!(told.contains(&(title.page(1), PAGE, Event::TransientRelease)));
    // Nothing taken, nothing told.
    let batch = title.batch(&[], &[]);
    // SAFETY: as above.
    unsafe { compute_batch(&title.t, title.image, batch, true) };
    assert!(self::told().is_empty());
}

/// Through the detours themselves, as the title calls them.
#[test]
fn a_page_left_since_the_last_async_kick_goes_up_with_the_next() {
    extern "system" fn nothing(_: usize, _: usize, _: usize) -> u64 {
        7
    }
    let title = title();
    heapfeed::hooked();
    let _ = TABLE.set((title.t, title.image));
    for row in [KICK_ASYNC, ENQUEUE_BATCH] {
        ORIGINALS[row].store(nothing as *const () as usize, Ordering::Release);
    }
    let tp = &title.t.transient;
    // Kicked with the cursor 1,024 bytes into page 4: the bytes above are final.
    let context = title.context(4, 1024);
    assert_eq!(kicking_async(context, 0, 0), 7);
    assert_eq!(
        told(),
        [(title.page(4) + 1024, PAGE - 1024, Event::TransientKick)]
    );
    // It writes on below, goes to page 5 and is kicked again. Page 4 was
    // taken in the batch before, so this one names it nowhere.
    let next = title.context(5, 2048);
    for at in [tp.page_at, tp.cursor_at, tp.left_at] {
        // SAFETY: the two page states made above.
        unsafe { ((context + at) as *mut u64).write(load(next + at)) };
    }
    assert_eq!(kicking_async(context, 0, 0), 7);
    let (kicked, left) = ((title.page(5) + 2048, PAGE - 2048), (title.page(4), 1024));
    assert_eq!(
        told(),
        [
            (kicked.0, kicked.1, Event::TransientKick),
            (left.0, left.1, Event::TransientRetired)
        ]
    );
    // Once is enough, and a page released meanwhile is not told.
    assert_eq!(kicking_async(context, 0, 0), 7);
    assert!(told().iter().all(|t| t.2 != Event::TransientRetired));
    let batch = title.batch(&[5], &[5]);
    assert_eq!(enqueueing_batch(0, batch, 0), 7);
    assert_eq!(told(), [(title.page(5), 2048, Event::TransientRelease)]);
    let next = title.context(6, 512);
    for at in [tp.page_at, tp.cursor_at, tp.left_at] {
        // SAFETY: as above.
        unsafe { ((context + at) as *mut u64).write(load(next + at)) };
    }
    assert_eq!(kicking_async(context, 0, 0), 7);
    assert!(told().iter().all(|t| t.2 != Event::TransientRetired));
}

/// A graphics context filled page 8 and went on to page 9, which it keeps at
/// its kick. A block of constants still holds page 8, so it goes up with the
/// kick and is released with a later batch.
#[test]
fn a_page_that_went_up_while_it_was_held_goes_up_once_if_asked() {
    let title = title();
    let (old, now) = (title.page(8), title.page(9));
    let kept = |kept: usize| Held { kept, left: None };
    let retired = (old, PAGE, Event::TransientRetired);
    let released = (old, PAGE, Event::TransientRelease);
    let enqueue = |taken: &[usize], freed: &[usize], held: Held, once: bool| {
        // SAFETY: a batch as the title lays it out, alive here.
        unsafe { enqueue_pages(&title.t, title.image, title.batch(taken, freed), held, once) };
        told()
    };
    assert_eq!(enqueue(&[8, 9], &[], kept(now), false), [retired]);
    assert_eq!(
        enqueue(&[], &[8], kept(now), false),
        [released],
        "as before"
    );

    assert_eq!(enqueue(&[8, 9], &[], kept(now), true), [retired]);
    assert!(
        enqueue(&[], &[8], kept(now), true).is_empty(),
        "it is there"
    );
    // The page's next life owes nothing to this one.
    assert_eq!(enqueue(&[8], &[8], kept(now), true), [released]);
    assert_eq!(enqueue(&[8, 9], &[], kept(now), true), [retired]);
    // Nor after a batch that is thrown away, through the detour itself.
    extern "system" fn nothing(_: usize, _: usize) -> u64 {
        7
    }
    heapfeed::hooked();
    let _ = TABLE.set((title.t, title.image));
    ORIGINALS[DISCARD_BATCH].store(nothing as *const () as usize, Ordering::Release);
    assert_eq!(discarding(0, title.batch(&[], &[8])), 7);
    assert!(told().is_empty());
    assert_eq!(enqueue(&[8], &[8], kept(now), true), [released]);

    // Not where the page may be the one its context goes on writing, nor
    // where the card did not get all of it.
    assert_eq!(enqueue(&[8], &[], kept(0), true), [retired]);
    assert_eq!(enqueue(&[], &[8], kept(now), true), [released]);
    WHOLE.set(false);
    assert_eq!(enqueue(&[8, 9], &[], kept(now), true), [retired]);
    WHOLE.set(true);
    assert_eq!(enqueue(&[], &[8], kept(now), true), [released]);

    // A page told down to its cursor at a kick, then left: its release tells
    // the rest, whatever was told of it in between.
    let mark = MARKS
        .pool(&title.t, title.image)
        .and_then(|p| p.mark(old))
        .unwrap();
    mark.store(old + 1024, Ordering::Release);
    assert_eq!(enqueue(&[8, 9], &[], kept(now), true), [retired]);
    assert_eq!(
        enqueue(&[], &[8], kept(now), true),
        [(old, 1024, Event::TransientRelease)]
    );
}

/// Four kicks of a graphics context and two enqueues of a compute one, through
/// the detours: what goes up and in which order. With the switch the release
/// of page 8 is missing, which went up whole at the kick before, and nothing
/// else is.
#[test]
fn the_kicks_tell_what_they_did_but_for_a_page_told_before_if_asked() {
    const CHILD: &str = "JAXE_TEST_PAGES_ONCE_CHILD";
    const SWITCH: &str = "JAXE_PAGES_ONCE";
    if std::env::var_os(CHILD).is_none() {
        // The switch is the process's.
        for switch in [None, Some(""), Some("0"), Some("1")] {
            let name = "the_kicks_tell_what_they_did_but_for_a_page_told_before_if_asked";
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &format!("heap_events::pages_tests::{name}")])
                .env_remove(SWITCH)
                .envs(switch.map(|value| (SWITCH, value)))
                .env(CHILD, "1")
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && out.contains("1 passed"),
                "{switch:?}: {out}"
            );
        }
        return;
    }
    /// The batch the title's kick enqueues.
    static BATCH: AtomicUsize = AtomicUsize::new(0);
    extern "system" fn kick(_: usize, _: usize, _: usize) -> u64 {
        enqueueing_lists(BATCH.load(Ordering::Relaxed), 0, 0)
    }
    extern "system" fn nothing(_: usize, _: usize, _: usize) -> u64 {
        7
    }
    let title = title();
    heapfeed::hooked();
    let _ = TABLE.set((title.t, title.image));
    ORIGINALS[KICK].store(kick as *const () as usize, Ordering::Release);
    for row in [ENQUEUE_LISTS, ENQUEUE_BATCH] {
        ORIGINALS[row].store(nothing as *const () as usize, Ordering::Release);
    }
    let tp = &title.t.transient;
    let context = title.context(9, 1024);
    let kicked = |page: usize, cursor: usize, taken: &[usize], freed: &[usize]| {
        let now = title.context(page, cursor);
        for at in [tp.page_at, tp.cursor_at, tp.left_at] {
            // SAFETY: two page states made here.
            unsafe { ((context + at) as *mut u64).write(load(now + at)) };
        }
        BATCH.store(title.batch(taken, freed), Ordering::Relaxed);
        assert_eq!(kicking(context, 0, 0), 7);
        told()
    };
    use Event::{TransientKick as Kick, TransientRelease as Release, TransientRetired as Retired};
    let once = std::env::var(SWITCH).as_deref() == Ok("1");
    let p = |n: usize| title.page(n);

    // It filled page 8, which a block still holds, and keeps page 9.
    assert_eq!(
        kicked(9, 1024, &[8, 9], &[]),
        [(p(9) + 1024, PAGE - 1024, Kick), (p(8), PAGE, Retired)]
    );
    // Page 8 is released.
    let second = kicked(9, 512, &[], &[8]);
    if once {
        assert_eq!(second, [(p(9) + 512, 512, Kick)]);
    } else {
        assert_eq!(second, [(p(9) + 512, 512, Kick), (p(8), PAGE, Release)]);
    }
    // It writes on in page 9 and leaves it for page 10; page 9 is released.
    assert_eq!(
        kicked(10, 2048, &[10], &[]),
        [(p(10) + 2048, PAGE - 2048, Kick), (p(9), 512, Retired)]
    );
    assert_eq!(kicked(10, 2048, &[], &[9]), [(p(9), 512, Release)]);
    // A compute context's pages go up at both enqueues either way: it may
    // write on in one of them.
    assert_eq!(enqueueing_batch(0, title.batch(&[5, 6], &[]), 0), 7);
    assert_eq!(told(), [(p(5), PAGE, Retired), (p(6), PAGE, Retired)]);
    assert_eq!(enqueueing_batch(0, title.batch(&[], &[5, 6]), 0), 7);
    assert_eq!(told(), [(p(5), PAGE, Release), (p(6), PAGE, Release)]);
}

/// Asked only to count: every page goes up as before, and the log's numbers say which went up
/// twice, how much that was, and that one of them was written in between.
#[test]
fn a_page_sent_twice_is_counted_and_whether_it_was_written_in_between() {
    const CHILD: &str = "JAXE_TEST_PAGES_ONCE_CHILD";
    let counted = || [PAGES_TWICE, BYTES_TWICE, WRITTEN_BETWEEN].map(|i| SEEN[i].load(Ordering::Relaxed));
    let Ok(case) = std::env::var(CHILD) else {
        for case in ["count", "0"] {
            let name = "a_page_sent_twice_is_counted_and_whether_it_was_written_in_between";
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &format!("heap_events::pages_tests::{name}")])
                .env("JAXE_PAGES_ONCE", case)
                .env(CHILD, case)
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && out.contains("1 passed"), "{case}: {out}");
        }
        return;
    };
    assert!(!pages_once());
    let title = title();
    let held = |kept: usize| Held { kept: title.page(kept), left: None };
    let enqueue = |taken: &[usize], freed: &[usize], held: Held| {
        // SAFETY: a batch as the title lays it out, alive here.
        unsafe { enqueue_pages(&title.t, title.image, title.batch(taken, freed), held, pages_once()) };
        told().len()
    };
    // Pages 8 and 10 go up while they are held; of a batch whose own page is not known none counts.
    assert_eq!(enqueue(&[8, 10, 9], &[], held(9)), 2);
    assert_eq!(enqueue(&[11], &[], Held::default()), 1);
    assert_eq!(counted(), [0; 3]);
    // SAFETY: the last word of page 10, this test's own memory.
    unsafe { ((title.page(10) + PAGE - 8) as *mut u64).write_volatile(1) };
    assert_eq!(enqueue(&[], &[8, 10, 11], held(9)), 3);
    let twice = [2, 2 * PAGE as u64, 1];
    assert_eq!(counted(), if case == "count" { twice } else { [0; 3] });
    // Thrown away, a page owes its next life nothing.
    extern "system" fn nothing(_: usize, _: usize) -> u64 {
        7
    }
    heapfeed::hooked();
    let _ = TABLE.set((title.t, title.image));
    ORIGINALS[DISCARD_BATCH].store(nothing as *const () as usize, Ordering::Release);
    assert_eq!(enqueue(&[8, 9], &[], held(9)), 1);
    assert_eq!(discarding(0, title.batch(&[], &[8])), 7);
    // The pages' next life begins anew.
    assert_eq!(enqueue(&[], &[8, 10], held(9)), 2);
    assert_eq!(counted(), if case == "count" { twice } else { [0; 3] });
}

/// A frame heap of 64 KiB over the title's memory and its copy on the card, as the announcements make it:
/// the job sends up to the bottom cursor, a record below it is filled in late, and the flip comes.
#[test]
fn what_is_filled_in_below_the_job_s_mark_goes_up_with_the_whole_heap_alone() {
    const SIZE: usize = 0x1_0000;
    let run = |late: bool, whole: bool| {
        // What lay there a few frames ago, and what the title makes of it.
        let (mut heap, mut card) = (vec![0xbfu8; SIZE], vec![0xbfu8; SIZE]);
        let base = heap.as_ptr() as usize;
        let marks = Marks { heaps: Mutex::new([(0, 0); 3]), pool: OnceLock::new() };
        let record = [30u8, 0, 0, 0, 0, 0, 0, 0];
        if !late {
            heap[0x100..0x108].copy_from_slice(&record);
        }
        written(base, 0x800, Event::WriteBack);
        marks.job_wrote(0, base, base + 0x800);
        if late {
            heap[0x100..0x108].copy_from_slice(&record);
        }
        // Above the mark, and from the top down.
        heap[0x900..0x908].copy_from_slice(&record);
        heap[0xff00..0xff08].copy_from_slice(&record);
        for (from, to) in at_flip(base, 0xff00 << 32 | 0xa00, SIZE as u32, marks.job_end(0, base), whole) {
            written(from, to - from, Event::Flip);
        }
        // (The first range was told with the bytes of its time.)
        let told = told();
        let early = if late { 0xbf } else { 30 };
        for &(from, len, event) in &told {
            let at = from - base;
            card[at..at + len].copy_from_slice(&heap[at..at + len]);
            if event == Event::WriteBack && late {
                card[0x100..0x108].fill(early);
            }
        }
        [0x100, 0x900, 0xff00].map(|at| card[at..at + 8] == record)
    };
    assert_eq!(run(false, false), [true, true, false], "play: what lies at the top has its own word");
    assert_eq!(run(true, false), [false, true, false], "filled in late: the card keeps the old bytes");
    assert_eq!(run(true, true), [true; 3]);
    assert_eq!(at_flip(0, 7, 9, None, true), [(0, 0); 2], "no heap");
}
