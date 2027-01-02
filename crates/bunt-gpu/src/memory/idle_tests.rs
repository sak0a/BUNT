//! A copy nothing named for a while, named again by a later dispatch of a list that has looked over the copies already:
//! what the list does for it, and what bytes its copy has when the list goes to the card.
use windows::Win32::System::Memory::{
    MEM_COMMIT, MEM_FREE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualAlloc, VirtualQuery,
};

use super::*;
use crate::host::{stand_in, test_card};
use crate::queues::GRAPHICS;

const LEN: usize = 0x1_0000;

/// Memory for the title. The directory knows 40 bits of an address, the test's one the first 32 GiB. Naming a page asks
/// for the 4 MiB behind it as well, where nothing may be.
fn title_memory() -> *mut u8 {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x5_0000_0000);
    for _ in 0..256 {
        let at = NEXT.fetch_add(4 * CELL as usize, std::sync::atomic::Ordering::Relaxed) as *mut u8;
        let mut there = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: a question, then new memory, let go with the test's process.
        unsafe {
            VirtualQuery(Some(at.cast()), &mut there, size_of_val(&there));
            if there.State == MEM_FREE
                && there.RegionSize >= 2 * CELL as usize
                && VirtualAlloc(Some(at.cast()), LEN, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).cast() == at
            {
                return at;
            }
        }
    }
    panic!("no room for the title's memory");
}

/// Memory of the title's, and a copy of it.
struct Block {
    title: *mut u8,
    copy: *mut u8,
    shadow: Arc<Shadow>,
}

impl Block {
    fn new() -> Self {
        let title = title_memory();
        let copy = Box::leak(vec![0u8; LEN].into_boxed_slice()).as_mut_ptr();
        Self { title, copy, shadow: Arc::new(Shadow::of_memory(copy, title as u64, LEN as u64)) }
    }

    fn write(&self, value: u8) {
        // SAFETY: the block's memory.
        unsafe { self.title.write_bytes(value, LEN) };
    }

    fn copied(&self) -> u8 {
        // SAFETY: the copy's memory.
        unsafe { *self.copy.add(LEN / 2) }
    }
}

/// The table with `blocks` numbered, none named for longer than makes a copy idle.
fn numbered_long_ago(blocks: &[&Block], heap: &HostHeap) {
    let pages = 0x8_0000;
    let words = |n: usize| Box::leak(vec![0u32; n].into_boxed_slice()).as_mut_ptr();
    let mut m = Memory {
        directory: (crate::heaps::stand_in::buffer(), words(2 * pages), 0),
        copy_numbers: vec![0; pages],
        faults: (crate::heaps::stand_in::buffer(), words(MEMORY_FAULTS as usize), 0),
        copies: Vec::new(),
        by_shadow: HashMap::new(),
        free: Vec::new(),
        handed: 0,
        woken: 0,
        heaps: HashMap::new(),
        frame: u64::MAX,
        now: crate::frame::current(),
        refused: Default::default(),
    };
    for (n, block) in blocks.iter().enumerate() {
        m.copies.push(None);
        m.adopt(n, block.shadow.clone(), None);
    }
    let shown = m.copies.iter().flatten().map(|c| c.id).collect();
    let run = HeapRun { heap: std::ptr::from_ref(heap), base: 1, shown, handed: m.handed };
    m.heaps.insert(std::ptr::from_ref(heap) as usize, run);
    *memory() = Some(m);
    crate::frame::pass_for_test(IDLE_FRAMES);
}

fn dispatch(list: &HostList, heap: &HostHeap, names: &Block, writes: bool) {
    assert!(ready(list, heap, &[names.title as u64], &[], writes, "0123abcd").is_some());
}

/// How often `list` brings `block` up to date and declares it written.
fn asks(list: &HostList, block: &Block) -> [usize; 2] {
    list.steps_on(&block.shadow)
}

/// Whether the list's first dispatch can store and whether its second can. Then the refreshes and the declared writes
/// of the copy that only the second names: as they have to be, and as they were.
const CASES: [(bool, bool, [usize; 2], [usize; 2]); 4] = [
    (false, false, [1, 0], [0, 0]),
    (false, true, [1, 1], [0, 1]),
    (true, true, [1, 1], [0, 0]),
    (true, false, [1, 0], [0, 0]),
];

#[test]
fn a_copy_that_was_idle_at_the_lists_first_look_is_brought_up_to_date() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    named_by_the_second_dispatch(true);
}

/// The switch back, whose losses are counted: in the second form the list declares nothing, so what it lacks cannot be
/// told from its steps.
#[test]
fn copies_named_late_are_counted_where_they_are_left_as_they_were() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0"), ("BUNT_MEMORY_NAMED_LATE", "0")]) {
        return;
    }
    named_by_the_second_dispatch(false);
}

fn named_by_the_second_dispatch(mended: bool) {
    let host = stand_in::install();
    let mut wrong = Vec::new();
    for (n, (first, second, right, before)) in CASES.into_iter().enumerate() {
        let expected = if mended { right } else { before };
        let bytes = if mended { 7 } else { 0 };
        let counted = late_so_far();
        let (a, b) = (Block::new(), Block::new());
        let heap: &'static HostHeap = Box::leak(Box::new(HostHeap::stand_in(4)));
        numbered_long_ago(&[&a, &b], heap);
        let list = host.new_list().unwrap();
        dispatch(&list, heap, &a, first);
        assert_eq!(asks(&list, &a), [1, usize::from(first)], "the copy the first dispatch names");
        assert_eq!(asks(&list, &b), [0, 0], "nothing has named it for {IDLE_FRAMES} frames");
        dispatch(&list, heap, &b, second);
        let done = asks(&list, &b);
        list.close();
        // The title's last bytes are there before it submits the list.
        a.write(6);
        b.write(7);
        host.execute_late(vec![crate::list::Detached::of(list)], vec![0], GRAPHICS, [0; 2]);
        assert_eq!(a.copied(), 6);
        let counts: Vec<u64> = late_so_far().iter().zip(counted).map(|(now, then)| now - then).collect();
        // A write that the first look at stores declares was never passed over.
        assert_eq!(counts, [1, LEN as u64, u64::from(first && second)], "case {n}");
        if (done, b.copied()) != (expected, bytes) {
            wrong.push(format!(
                "first stores {first}, second stores {second}: refreshes and writes {done:?}, expected {expected:?}; \
                 its copy has {}, expected {bytes}",
                b.copied()
            ));
        }
        stand_in::land();
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Control: a list that names it in its first dispatch, or the list after, has always had it.
#[test]
fn a_copy_named_by_the_first_dispatch_is_brought_up_to_date_once() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    let host = stand_in::install();
    let (a, b) = (Block::new(), Block::new());
    let heap: &'static HostHeap = Box::leak(Box::new(HostHeap::stand_in(4)));
    numbered_long_ago(&[&a, &b], heap);
    let list = host.new_list().unwrap();
    for writes in [false, true, true, false] {
        dispatch(&list, heap, &b, writes);
    }
    assert_eq!(asks(&list, &b), [1, 1]);
    assert_eq!(asks(&list, &a), [0, 0], "nothing named it");
    // Another list, on another thread, names the other while this one is open: its shaders reach it too.
    let other = host.new_list().unwrap();
    dispatch(&other, heap, &a, false);
    dispatch(&list, heap, &b, false);
    assert_eq!((asks(&list, &a), asks(&list, &b)), ([1, 0], [1, 1]));
    let next = host.new_list().unwrap();
    dispatch(&next, heap, &a, true);
    assert_eq!((asks(&next, &a), asks(&next, &b)), ([1, 1], [1, 1]));
}

/// What the submissions since the last call had: dispatches behind a copy and bytes, with no store ahead, with one in the
/// list, with one in an earlier list. None has the copy in an earlier list ([`behind_lists`]).
fn behind() -> [[u64; 2]; 3] {
    let [no_store, in_list, earlier, list_before] = behind_lists();
    assert_eq!(list_before, [0; 2]);
    [no_store, in_list, earlier]
}

fn behind_lists() -> [[u64; 2]; 4] {
    BEHIND.each_ref().map(|k| k.each_ref().map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed)))
}

fn by_buffers(list: &HostList, to: *mut u8, from: *const u8, len: usize) {
    list.defer_copy(to, from, len, crate::host::StepFrom::CopyRegion);
}
fn by_addresses(list: &HostList, to: *mut u8, from: *const u8, len: usize) {
    let [to, from] = [to as usize, from as usize];
    // SAFETY: blocks of the tests', which live for ever.
    list.defer_title_copy(to, len, move || unsafe { std::ptr::copy(from as *const u8, to as *mut u8, len) });
}

/// Submits `lists` as one, which is looked at.
fn run(host: &crate::host::Host, lists: Vec<HostList>) {
    crate::host::title_copies::EVERY.store(true, std::sync::atomic::Ordering::Relaxed);
    lists.iter().for_each(HostList::close);
    let order = (0..lists.len()).collect();
    host.execute_late(lists.into_iter().map(crate::list::Detached::of).collect(), order, GRAPHICS, [0; 2]);
    stand_in::land();
}

/// `a` holds 3 and shaders reach it by address, `from` holds 9.
fn copied_blocks() -> (Block, Block, &'static HostHeap) {
    let (a, from) = (Block::new(), Block::new());
    let heap: &'static HostHeap = Box::leak(Box::new(HostHeap::stand_in(4)));
    numbered_long_ago(&[&a], heap);
    a.write(3);
    from.write(9);
    (a, from, heap)
}

fn named_by(list: &HostList, heap: &HostHeap, names: &Block, writes: bool, shader: &str) {
    assert!(ready(list, heap, &[names.title as u64], &[], writes, shader).is_some());
}

/// A dispatch, a copy of half of what it reached, three dispatches. They find what they always found.
#[test]
fn dispatches_behind_a_copy_are_counted_by_what_is_declared_ahead() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    let host = stand_in::install();
    let half = LEN / 2;
    for copy in [by_buffers, by_addresses] {
        for (stores, view, expected) in [
            (false, false, [[3, half as u64], [0; 2], [0; 2]]),
            (true, false, [[0; 2], [3, half as u64], [0; 2]]),
            (false, true, [[0; 2], [3, half as u64], [0; 2]]),
        ] {
            let (a, from, heap) = copied_blocks();
            let list = host.new_list().unwrap();
            named_by(&list, heap, &a, stores, "first");
            if view {
                a.shadow.gpu_writes(&list, a.title as u64 + 64, 64);
            }
            copy(&list, a.title, from.title, half);
            // One that can store behind the copy changes nothing: it is not ahead of it.
            for (n, stores) in [false, true, false].into_iter().enumerate() {
                named_by(&list, heap, &a, stores, ["second", "third", "fourth"][n]);
            }
            assert_eq!(asks(&list, &a)[0], 1, "refreshed once, as ever");
            run(host, vec![list]);
            // SAFETY: inside the copy.
            assert_eq!(unsafe { [*a.copy, *a.copy.add(half)] }, [3, 3], "left as it is");
            assert_eq!(behind(), expected, "stores {stores}, through a view {view}");
        }
    }
    let first = FIRST.lock().unwrap().clone();
    assert_eq!(first.each_ref().map(|s| s.as_deref()), [Some("second"), Some("second"), None, None]);
}

/// The first list of the submission stores, the second copies: behind its own first dispatch or ahead of it.
#[test]
fn a_store_in_an_earlier_list_is_counted_as_such() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    let host = stand_in::install();
    for (reads_ahead, stores_ahead, expected) in [
        (false, false, [[0; 2], [0; 2], [1, LEN as u64]]),
        (true, false, [[0; 2], [0; 2], [1, LEN as u64]]),
        // One of its own as well.
        (true, true, [[0; 2], [1, LEN as u64], [0; 2]]),
    ] {
        let (a, from, heap) = copied_blocks();
        let lists = [(); 2].map(|()| host.new_list().unwrap());
        named_by(&lists[0], heap, &a, true, "stores");
        if reads_ahead {
            named_by(&lists[1], heap, &a, stores_ahead, "ahead");
        }
        by_buffers(&lists[1], a.title, from.title, LEN);
        named_by(&lists[1], heap, &a, false, "behind");
        run(host, lists.into());
        assert_eq!((a.copied(), behind()), (3, expected), "reads ahead {reads_ahead}, stores {stores_ahead}");
    }
    assert_eq!(FIRST.lock().unwrap()[2].as_deref(), Some("behind"));
}

/// Those that find the title's bytes, and copies no shader reaches by address.
#[test]
fn dispatches_that_find_the_copied_bytes_are_not_counted() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    let host = stand_in::install();
    let before = BY_ADDRESS.load(std::sync::atomic::Ordering::Relaxed);

    // Ahead of the first dispatch.
    let (a, from, heap) = copied_blocks();
    let list = host.new_list().unwrap();
    by_buffers(&list, a.title, from.title, LEN);
    named_by(&list, heap, &a, true, "a");
    run(host, vec![list]);
    assert_eq!((a.copied(), behind()), (9, [[0; 2]; 3]));

    // Asked for again by a view of the same bytes, of some of them alone, and behind a store that shuts it out.
    for (from_, to, stores, expected) in [(0, LEN, false, 0), (0, LEN / 4, false, 1), (0, LEN, true, 1)] {
        let (a, from, heap) = copied_blocks();
        let list = host.new_list().unwrap();
        named_by(&list, heap, &a, false, "b");
        by_buffers(&list, a.title, from.title, LEN);
        named_by(&list, heap, &a, stores, "b");
        a.shadow.refresh(&list, a.title as u64 + from_ as u64, to as u64, Ask::sized(Who::RootUav, to as u64));
        run(host, vec![list]);
        assert_eq!((a.copied(), behind()[0][0]), (if expected == 0 { 9 } else { 3 }, expected), "{to:#x} {stores}");
    }

    // Into a block no shader reaches, and by a list without such a dispatch.
    let (a, from, heap) = copied_blocks();
    let other = Block::new();
    let lists = [(); 2].map(|()| host.new_list().unwrap());
    named_by(&lists[0], heap, &a, false, "c");
    by_buffers(&lists[0], other.title, from.title, LEN);
    named_by(&lists[0], heap, &a, false, "c");
    by_buffers(&lists[1], a.title, from.title, LEN);
    run(host, lists.into());
    assert_eq!(behind(), [[0; 2]; 3]);
    assert_eq!(BY_ADDRESS.load(std::sync::atomic::Ordering::Relaxed) - before, 9);
}

/// What was submitted since the last call with a copy and a dispatch, of it looked at, and too long for that.
fn submissions() -> [u64; 3] {
    SUBMISSIONS.each_ref().map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed))
}

/// Many small copies are few stretches, and their own bytes are counted.
#[test]
fn small_copies_side_by_side_are_one_stretch() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    let host = stand_in::install();
    let (a, from, heap) = copied_blocks();
    let list = host.new_list().unwrap();
    named_by(&list, heap, &a, false, "d");
    // SAFETY: inside the blocks.
    let at = |block: &Block, offset: usize| unsafe { block.title.add(offset) };
    for n in 0..100 {
        by_buffers(&list, at(&a, 0x80 * n), at(&from, 0x80 * n), 0x40);
    }
    by_buffers(&list, at(&a, 0x20), from.title, 0x40);
    named_by(&list, heap, &a, false, "d");
    for _ in 0..300 {
        by_buffers(&list, a.title, from.title, 0x40);
        named_by(&list, heap, &a, false, "d");
    }
    run(host, vec![list]);
    let bytes = 100 * 0x40 + 0x20 + 300 * 0x40;
    assert_eq!((behind(), submissions()), ([[301, bytes], [0; 2], [0; 2]], [1, 1, 0]));
}

/// A list of the submission stores and the title copies over it there or in the next one. The list that reads by address
/// behind them looks over the copies for the first time, and finds the old bytes all the same.
#[test]
fn a_copy_in_an_earlier_list_behind_a_store_is_counted_where_a_later_one_reads() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    let host = stand_in::install();
    let half = LEN / 2;
    let d = |dispatches: u64, bytes: usize| [[0; 2], [0; 2], [0; 2], [dispatches, bytes as u64]];
    let nothing = [[0; 2]; 4];
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Do {
        Store,
        StoreByView,
        Copy,
        CopyElsewhere,
        Read,
        ReadByView,
    }
    use Do::*;
    for copy in [by_buffers, by_addresses] {
        for (lists, finds, expected) in [
            (&[&[Store, Copy] as &[Do], &[Read]] as &[&[Do]], 3, d(1, half)),
            (&[&[Store], &[Copy], &[Read, Read]], 3, d(2, half)),
            (&[&[StoreByView, Copy], &[Read], &[Read]], 3, d(2, half)),
            // Told apart from the read in the copy's own list.
            (&[&[Store, Copy, Read], &[Read]], 3, [[0; 2], [1, half as u64], [0; 2], [1, half as u64]]),
            // A view of the whole copy came first, and the look asks for nothing more.
            (&[&[Store, Copy], &[ReadByView, Read]], 3, d(1, half)),
            // Those that find what is right: no store, one behind the copy, a copy behind the read or somewhere else.
            (&[&[Copy], &[Read]], 9, nothing),
            (&[&[Copy, Store], &[Read]], 9, nothing),
            (&[&[Store], &[Read], &[Copy]], 3, nothing),
            (&[&[Store], &[Read], &[Copy], &[Read]], 3, d(1, half)),
            (&[&[Store, CopyElsewhere], &[Read]], 3, nothing),
            // And no dispatch by address.
            (&[&[StoreByView, Copy], &[ReadByView]], 3, nothing),
        ] {
            let (a, from, heap) = copied_blocks();
            let other = Block::new();
            let start = a.title as u64;
            let made = lists.iter().map(|all| {
                let list = host.new_list().unwrap();
                for &one in *all {
                    match one {
                        Store => named_by(&list, heap, &a, true, "stores"),
                        StoreByView => {
                            a.shadow.refresh(&list, start, 64, Ask::sized(Who::RootUav, 64));
                            a.shadow.gpu_writes(&list, start, 64);
                        }
                        Copy => copy(&list, a.title, from.title, half),
                        CopyElsewhere => copy(&list, other.title, from.title, half),
                        Read => named_by(&list, heap, &a, false, "reads"),
                        ReadByView => a.shadow.refresh(&list, start, LEN as u64, Ask::sized(Who::RootSrv, LEN as u64)),
                    }
                }
                list
            });
            let made: Vec<_> = made.collect();
            let steps = made.iter().map(|list| asks(list, &a)[0]).collect::<Vec<_>>();
            let once = lists.iter().map(|all| usize::from(!matches!(all, [Copy])));
            assert_eq!(steps, once.collect::<Vec<_>>(), "a refresh for each list with a shader, as ever: {lists:?}");
            run(host, made);
            // SAFETY: the copy's memory.
            assert_eq!((unsafe { *a.copy }, behind_lists()), (finds, expected), "{lists:?}");
        }
    }
    assert_eq!(FIRST.lock().unwrap()[3].as_deref(), Some("reads"));
}

/// A list stores and copies, a later one reads: `each` copies into each of 40 blocks, and `stores` through views.
fn stores_copies_reads(blocks: &[Block; 40], heap: &HostHeap, from: &Block, [each, stores]: [usize; 2]) -> Vec<HostList> {
    let host = crate::host::host().unwrap();
    let [first, second] = [(); 2].map(|()| host.new_list().unwrap());
    for block in blocks {
        named_by(&first, heap, block, true, "stores");
        (0..stores).for_each(|n| block.shadow.gpu_writes(&first, block.title as u64, 16 + n as u64));
    }
    for block in blocks {
        for n in 0..each {
            // SAFETY: inside the block.
            by_buffers(&first, unsafe { block.title.add(n * 0x2000 % LEN + n / 8 * 0x40) }, from.title, 0x40);
        }
        named_by(&second, heap, block, false, "reads");
    }
    vec![first, second]
}

/// Keep the submission in the sampling totals even if the first
/// dispatch behind any copy arrives only after the copy limit.
#[test]
fn a_dispatch_after_too_many_copies_still_counts_as_too_long() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    let host = stand_in::install();
    for after in [false, true] {
        let (a, from, heap) = copied_blocks();
        let list = host.new_list().unwrap();
        named_by(&list, heap, &a, false, "before");
        for _ in 0..=crate::host::title_copies::COPIES {
            by_buffers(&list, a.title, from.title, 1);
        }
        if after {
            named_by(&list, heap, &a, false, "after");
        }
        run(host, vec![list]);
        assert_eq!(submissions(), if after { [1, 0, 1] } else { [0; 3] });
        assert_eq!(behind_lists(), [[0; 2]; 4]);
    }
}

/// What is looked at of a submission has an end, and one that has more is counted as such.
#[test]
fn a_submission_with_too_much_to_look_at_is_told_and_left() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    let host = stand_in::install();
    let blocks: [Block; 40] = std::array::from_fn(|_| Block::new());
    let heap: &'static HostHeap = Box::leak(Box::new(HostHeap::stand_in(4)));
    numbered_long_ago(&blocks.each_ref(), heap);
    let from = Block::new();
    let nothing = [[0; 2]; 4];
    let d = |bytes| [[0; 2], [0; 2], [0; 2], [40, bytes]];
    // 480 copies are looked at, 520 are not. Nor are more than 5,000 steps, or more than 1,000 stores over the copies.
    for (each, stores, expected, looked) in [
        (8, 0, d(40 * 8 * 0x40), [1, 1, 0]),
        (12, 0, d(40 * 12 * 0x40), [1, 1, 0]),
        (13, 0, nothing, [1, 0, 1]),
        (1, 125, nothing, [1, 0, 1]),
        (1, 25, nothing, [1, 0, 1]),
    ] {
        run(host, stores_copies_reads(&blocks, heap, &from, [each, stores]));
        assert_eq!((behind_lists(), submissions()), (expected, looked), "{each} copies, {stores} stores");
    }
    // Between them, what is found up to the end of the compares counts.
    run(host, stores_copies_reads(&blocks, heap, &from, [8, 20]));
    let [.., [dispatches, bytes]] = behind_lists();
    assert!(dispatches == 40 && bytes > 0 && bytes < 40 * 8 * 0x40, "{bytes}");
    assert_eq!(submissions(), [1, 0, 1]);
}

/// Of the submissions that come one in 16 is looked at. All are counted.
#[test]
fn submissions_that_are_not_looked_at_are_counted() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    let host = stand_in::install();
    let (a, from, heap) = copied_blocks();
    for _ in 0..64 {
        let lists = [(); 2].map(|()| host.new_list().unwrap());
        named_by(&lists[0], heap, &a, true, "stores");
        by_buffers(&lists[0], a.title, from.title, LEN);
        named_by(&lists[1], heap, &a, false, "reads");
        lists.iter().for_each(HostList::close);
        host.execute_late(lists.map(crate::list::Detached::of).into(), vec![0, 1], GRAPHICS, [0; 2]);
        stand_in::land();
    }
    assert_eq!((submissions(), behind_lists()[3]), ([64, 4, 0], [4, 4 * LEN as u64]));
    // Nor is one counted that has nothing to look at.
    let list = host.new_list().unwrap();
    by_buffers(&list, from.title, a.title, LEN);
    run(host, vec![list]);
    assert_eq!(submissions(), [0; 3]);
}

/// Submissions by lot: wherever the last dispatch by address finds other bytes than the title had put there by then, one
/// is counted.
#[test]
fn whatever_finds_the_wrong_bytes_is_counted() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    let host = stand_in::install();
    let mut lot = 7u64;
    let mut draw = |of: u64| {
        lot = lot.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        (lot >> 33) % of
    };
    let sources: [Block; 12] = std::array::from_fn(|_| Block::new());
    sources.iter().zip(20..).for_each(|(block, value)| block.write(value));
    let mut seen = [[0; 2]; 2];
    for _ in 0..300 {
        let (a, _, heap) = copied_blocks();
        let mut title = 3;
        let mut copies = sources.iter().zip(20..);
        let lists: Vec<HostList> = (0..1 + draw(3)).map(|_| host.new_list().unwrap()).collect();
        let mut done = Vec::new();
        for (n, list) in lists.iter().enumerate() {
            let last = n + 1 == lists.len();
            for step in 0..1 + draw(4) {
                // (The last list ends with a dispatch, or a copy behind it would be found.)
                let what = draw(5);
                done.push((n, step, what));
                match what {
                    0 => named_by(list, heap, &a, true, "s"),
                    1 => named_by(list, heap, &a, false, "r"),
                    2 => {
                        a.shadow.refresh(list, a.title as u64, LEN as u64, Ask::sized(Who::RootUav, LEN as u64));
                        a.shadow.gpu_writes(list, a.title as u64, LEN as u64);
                    }
                    _ => {
                        let (from, value) = copies.next().unwrap();
                        by_buffers(list, a.title, from.title, LEN);
                        title = value;
                    }
                }
            }
            if last {
                named_by(list, heap, &a, false, "r");
            }
        }
        run(host, lists);
        let wrong = a.copied() != title;
        let counted = behind_lists().iter().any(|k| k[0] != 0);
        assert!(!wrong || counted, "{done:?}: finds {}, not {title}", a.copied());
        seen[usize::from(wrong)][usize::from(counted)] += 1;
    }
    // Both come up often. (One is counted too where a later list brings the bytes after all.)
    assert!(seen[0][0] > 50 && seen[1][1] > 50 && seen[0][1] < 50, "{seen:?}");
}
