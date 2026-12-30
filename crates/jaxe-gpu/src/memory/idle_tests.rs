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
    assert!(ready(list, heap, &[names.title as u64], &[], writes).is_some());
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
    if test_card::apart_with(&[("JAXE_CARD_TIMES", "0")]) {
        return;
    }
    named_by_the_second_dispatch(true);
}

/// The switch back, whose losses are counted: in the second form the list declares nothing, so what it lacks cannot be
/// told from its steps.
#[test]
fn copies_named_late_are_counted_where_they_are_left_as_they_were() {
    if test_card::apart_with(&[("JAXE_CARD_TIMES", "0"), ("JAXE_MEMORY_NAMED_LATE", "0")]) {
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
    if test_card::apart_with(&[("JAXE_CARD_TIMES", "0")]) {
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
