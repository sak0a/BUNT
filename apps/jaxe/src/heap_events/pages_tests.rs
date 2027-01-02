//! The pages of constants an enqueue makes final, on a batch and page records
//! laid out as the title's.

use super::*;
use std::cell::RefCell;

thread_local! {
    static TOLD: RefCell<Vec<(usize, usize, Event)>> = const { RefCell::new(Vec::new()) };
}

/// In place of `heapfeed::written`: what this thread told.
pub(super) fn written(address: usize, len: usize, event: Event) {
    TOLD.with_borrow_mut(|t| t.push((address, len, event)));
}

thread_local! {
    /// What was kept for the flip, and looked at there: the heap, where, and how many bytes.
    static KEPT: RefCell<Vec<(&'static str, usize, usize, usize)>> = const { RefCell::new(Vec::new()) };
}

/// In place of `heapfeed::written_by_job`.
pub(super) fn written_by_job(heap: usize, address: usize, len: usize) {
    KEPT.with_borrow_mut(|k| k.push(("job", heap, address, len)));
    written(address, len, Event::WriteBack);
}

/// In place of `heapfeed::filled_in_since`.
pub(super) fn filled_in_since(heap: usize, address: usize, end: usize) {
    KEPT.with_borrow_mut(|k| k.push(("flip", heap, address, end - address)));
}

fn told() -> Vec<(usize, usize, Event)> {
    TOLD.take()
}

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const PAGE: usize = 4096;
const PAGES: usize = 8;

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
        // From the pool's globals up to the last of the frame heaps'.
        let words = (t.frame_heaps.gpupool_size + 8 - tp.pool_base).div_ceil(8);
        let globals = Box::leak(vec![0u64; words].into_boxed_slice()).as_mut_ptr() as usize;
        let image = globals - tp.pool_base;
        // SAFETY: the four globals lie within these words.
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

/// The title's globals of its frame heaps, a job's write-back of one and the flip: what the job told is
/// kept for the flip, and looked at there up to the job's mark. (The heaps' marks are the process's, and no
/// other test uses them.)
#[test]
fn the_flip_looks_again_at_what_the_job_told_of_each_frame_heap() {
    let title = title();
    let (f, image) = (&title.t.frame_heaps, title.image);
    let first = title.t.transient.pool_base;
    assert!([f.base, f.state, f.buffers, f.sizes, f.counts].iter().all(|&at| at > first && at < f.gpupool_size));
    let heaps = Box::leak(vec![0u8; 3 * 0x4000].into_boxed_slice()).as_ptr() as usize;
    let base = |i: usize| heaps + i * 0x4000;
    // Each heap's base and cursors: from the bottom up so far, and from the top down.
    let set = |i: usize, bottom: u32| {
        let heap = f.written_back[i];
        // SAFETY: globals of the test's own image, as `title` made it.
        unsafe {
            ((image + f.base + 8 * heap) as *mut usize).write(base(i));
            ((image + f.state + 8 * heap) as *mut u64).write(0x3f00 << 32 | u64::from(bottom));
        }
    };
    // SAFETY: as above, for both.
    let (job, flip) = (
        |address, len, late| unsafe { job_writes(&title.t, image, address, len, late) },
        |late| unsafe { flip_ranges(&title.t, image, late) },
    );
    for late in [true, false] {
        set(0, 0x900);
        set(1, 0x700);
        set(2, 0);
        job(base(0), 0x800, late);
        job(base(1), 0x700, late);
        job(base(2), 0, late);
        // Another range of the title's, which is no heap's.
        job(base(0) + 0x3000, 0x40, late);
        let back = |at, len| (at, len, Event::WriteBack);
        assert_eq!(told(), [back(base(0), 0x800), back(base(1), 0x700), back(base(0) + 0x3000, 0x40)]);
        flip(late);
        assert_eq!(told(), [(base(0) + 0x800, 0x100, Event::Flip)], "what was handed out since, as before");
        let kept = KEPT.take();
        if late {
            let jobs = [("job", 0, base(0), 0x800), ("job", 1, base(1), 0x700)];
            let flips = [("flip", 0, base(0), 0x800), ("flip", 1, base(1), 0x700)];
            assert_eq!(kept, [jobs, flips].concat());
        } else {
            assert!(kept.is_empty(), "JAXE_FLIP_WHOLE=0");
        }
        // No job ran: the flip tells all of it, and there is nothing to look at again.
        flip(late);
        let all = [(base(0), 0x900, Event::Flip), (base(1), 0x700, Event::Flip)];
        assert_eq!((told(), KEPT.take()), (all.to_vec(), vec![]));
    }
}
