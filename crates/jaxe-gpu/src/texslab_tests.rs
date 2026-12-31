//! The heaps of texture objects on a card that is not there: a heap is the
//! names of the textures whose texels its 64 KiB pieces hold.

use super::*;
use std::cell::{Cell, RefCell};

const BOTH: On = On {
    small: true,
    ready: true,
};
const SMALL_MOST: u64 = PIECE * MOST as u64;

/// A stand-in heap: what each piece of it holds (0: zeros), and whether it is
/// still there.
#[derive(Clone)]
struct Memory(Arc<Inside>);
struct Inside {
    texels: Mutex<Vec<u64>>,
    there: Arc<AtomicU64>,
}
impl Drop for Inside {
    fn drop(&mut self) {
        self.there.fetch_sub(1, Relaxed);
    }
}

struct Stand {
    stock: &'static Stock<Memory>,
    /// The largest heap there is room for; none: not even for those there are.
    room: Cell<Option<u64>>,
    refuse: Cell<bool>,
    /// The bytes of each heap asked for.
    asked: RefCell<Vec<u64>>,
    there: Arc<AtomicU64>,
    /// The time given to [`Stock::tend`]: well past what the run itself takes.
    now: Cell<u64>,
}

impl Stand {
    fn new() -> Self {
        Self {
            stock: Box::leak(Box::new(Stock::new())),
            room: Cell::new(Some(WHOLE)),
            refuse: Cell::new(false),
            asked: RefCell::default(),
            there: Arc::default(),
            now: Cell::new(1 << 40),
        }
    }

    /// The thread's turn, `later` ms after the last.
    fn tend(&self, on: On, play: bool, later: u64) -> bool {
        self.now.set(self.now.get() + later);
        self.stock.tend(on, play, self.now.get(), self)
    }

    fn unlocked(&self) {
        let free = "the host is called with a lock held that a texture waits for";
        assert!(self.stock.slabs.try_lock().is_ok(), "{free}");
        assert!(self.stock.standing.try_lock().is_ok(), "{free}");
        assert!(self.stock.gone.try_lock().is_ok(), "{free}");
    }

    fn wants(&self, on: On, play: bool) -> bool {
        self.stock.wants(on, play, self.now.get())
    }

    fn heaps(&self) -> usize {
        lock(&self.stock.slabs).0.len()
    }
}

impl Card<Memory> for Stand {
    fn room(&self, bytes: u64) -> bool {
        self.unlocked();
        self.room.get().is_some_and(|most| bytes <= most)
    }

    fn heap(&self, bytes: u64) -> Option<Memory> {
        self.unlocked();
        self.asked.borrow_mut().push(bytes);
        (!self.refuse.get()).then(|| {
            self.there.fetch_add(1, Relaxed);
            Memory(Arc::new(Inside {
                texels: Mutex::new(vec![0; (bytes / PIECE) as usize]),
                there: self.there.clone(),
            }))
        })
    }
}

/// A texture placed: what it reads and writes is what its place holds.
struct Texture {
    held: Held<Memory>,
    pieces: usize,
}

impl Texture {
    fn new(held: Held<Memory>, bytes: u64) -> Self {
        Self {
            held,
            pieces: bytes.div_ceil(PIECE) as usize,
        }
    }

    fn texels(&self) -> Vec<u64> {
        let (heap, at) = self.held.place();
        assert!(at.is_multiple_of(PIECE));
        let at = (at / PIECE) as usize;
        lock(&heap.0.texels)[at..at + self.pieces].to_vec()
    }

    fn write(&self, name: u64, pieces: usize) {
        let (heap, at) = self.held.place();
        let at = (at / PIECE) as usize;
        lock(&heap.0.texels)[at..at + pieces].fill(name);
    }
}

/// Numbers that look like chance and are the same in every run.
struct Chance(u64);
impl Chance {
    fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % most
    }
}

/// 60,000 textures of 1 to 16 pieces come and go. Each keeps its own texels
/// for as long as it lives, and one that may be read before it is written
/// starts as zeros; the others say so where they may not.
#[test]
fn textures_keep_their_texels_and_start_as_what_was_asked_for() {
    let card = Stand::new();
    let mut chance = Chance(0x9E37_79B9_7F4A_7C15);
    let mut alive: Vec<(u64, usize, Texture)> = Vec::new();
    let (mut placed, mut on_used, mut on_zeros) = (0u64, 0u64, 0u64);
    for name in 1..=60_000u64 {
        if alive.len() > 200 || !alive.is_empty() && chance.below(2) == 0 {
            let i = chance.below(alive.len() as u64) as usize;
            let (name, written, t) = alive.swap_remove(i);
            let texels = t.texels();
            assert!(
                texels[..written].iter().all(|&n| n == name),
                "{name} shares its place: {texels:?}"
            );
        }
        let bytes = (1 + chance.below(SMALL_MOST)).min(SMALL_MOST);
        let holds = if chance.below(4) == 0 {
            Holds::Zeros
        } else {
            Holds::Anything
        };
        if let Some(held) = card.stock.take(bytes, holds, BOTH, false) {
            let used = held.used();
            let t = Texture::new(held, bytes);
            let old = t.texels();
            placed += 1;
            on_used += u64::from(used);
            if holds == Holds::Zeros {
                on_zeros += 1;
                assert!(!used);
            }
            if !used {
                assert!(old.iter().all(|&n| n == 0), "{name} starts as {old:?}");
            }
            // One made on zeros may be written in part only.
            let written = if used {
                t.pieces
            } else {
                chance.below(t.pieces as u64 + 1) as usize
            };
            t.write(name, written);
            alive.push((name, written, t));
        }
        if card.wants(BOTH, false) {
            card.tend(BOTH, false, GRACE);
        }
    }
    // The heaps are there for nearly all, and used pieces for most.
    assert!(placed > 55_000, "{placed} placed");
    assert!(on_used > 30_000, "{on_used} on used pieces");
    assert!(on_zeros > 5_000, "{on_zeros} on zeros");
}

#[test]
fn a_piece_goes_to_the_next_texture_only_once_it_is_given_back() {
    let slabs = Slabs(vec![Slab::new(0), Slab::new(1)]);
    let mut taken: Vec<_> = (0..128)
        .map(|_| slabs.take(1, Holds::Anything).expect("a piece"))
        .collect();
    let place = |l: &Lease<i32>| (l.slab.heap, l.piece);
    let places: std::collections::BTreeSet<_> = taken.iter().map(place).collect();
    assert_eq!(places.len(), 128, "no piece twice");
    assert!(slabs.take(1, Holds::Anything).is_none());
    let back = taken.swap_remove(70);
    let at = place(&back);
    drop(back);
    assert!(slabs.take(1, Holds::Zeros).is_none(), "no zeros there");
    let again = slabs
        .take(1, Holds::Anything)
        .expect("the piece given back");
    assert_eq!((place(&again), again.used), (at, true));
    assert!(slabs.take(1, Holds::Anything).is_none());
}

#[test]
fn a_texture_of_several_pieces_takes_them_in_a_row() {
    assert_eq!(run(u64::MAX, MOST), Some(0));
    assert_eq!(run(0b1011_0110, 2), Some(1));
    assert_eq!(run(0b1011_0110, 3), None);
    assert_eq!(run(1 << 63, 1), Some(63));
    assert_eq!(run(1 << 63, 2), None);
    assert_eq!(run(0, 1), None);
    assert_eq!(runs(u64::MAX), 4);
    assert_eq!(runs(!1), 3);
    assert_eq!(runs(0xFFFF << 5), 1);

    let slabs = Slabs(vec![Slab::new(0)]);
    let take = |count| slabs.take(count, Holds::Zeros).expect("room");
    let (one, two) = (take(1), take(2));
    assert_eq!((one.piece, two.piece), (0, 1));
    drop(one);
    // The hole is used: it goes to the next that may start as anything.
    assert_eq!(take(1).piece, 3);
    assert_eq!(slabs.take(1, Holds::Anything).expect("the hole").piece, 0);
}

/// The asking thread never has a heap made: without one its texture is the
/// caller's to commit, and the heap is made at the thread's turn.
#[test]
fn a_texture_that_finds_no_room_is_told_so_at_once() {
    let card = Stand::new();
    let take = || card.stock.take(PIECE, Holds::Anything, BOTH, false);
    assert!(take().is_none());
    assert!(card.asked.borrow().is_empty() && card.wants(BOTH, false));
    card.tend(BOTH, false, 0);
    assert_eq!(*card.asked.borrow(), [HEAP]);
    assert!(take().is_some() && !card.wants(BOTH, false));
    let counts =
        [Count::Small, Count::SmallMissed].map(|c| card.stock.counts[c as usize].load(Relaxed));
    assert_eq!(counts, [1, 1]);
}

#[test]
fn the_next_heap_is_made_before_the_last_is_full() {
    let card = Stand::new();
    card.tend(BOTH, false, 0);
    let mut held = Vec::new();
    for _ in 0..40 {
        // One of the largest always finds room.
        held.push(
            card.stock
                .take(SMALL_MOST, Holds::Zeros, BOTH, false)
                .expect("room ahead"),
        );
        if card.wants(BOTH, false) {
            card.tend(BOTH, false, 1);
        }
    }
    assert!(card.heaps() <= 12, "{} heaps for 40 MiB", card.heaps());
}

#[test]
fn no_heap_is_made_past_the_budget_nor_asked_for_all_the_time() {
    let card = Stand::new();
    card.room.set(None);
    card.tend(BOTH, true, 0);
    assert!(card.asked.borrow().is_empty(), "the budget says no");
    assert!(!card.wants(BOTH, true), "not again at once");
    card.room.set(Some(WHOLE));
    card.refuse.set(true);
    card.tend(BOTH, true, PAUSE);
    assert_eq!(*card.asked.borrow(), [HEAP, WHOLE], "one refusal each");
    card.tend(BOTH, true, PAUSE - 1);
    assert_eq!(card.asked.borrow().len(), 2);
    card.refuse.set(false);
    assert!(!card.wants(BOTH, true));
    card.tend(BOTH, true, 1);
    assert_eq!(card.asked.borrow()[2..], [HEAP, WHOLE, WHOLE]);
    assert!(!card.wants(BOTH, true));
}

/// A card with a small budget is refused the larger heaps every time: the
/// small ones are made all the same, as soon as they are due.
#[test]
fn no_room_for_the_larger_heaps_holds_up_none_of_the_small() {
    let card = Stand::new();
    card.room.set(Some(HEAP));
    card.tend(BOTH, true, 0);
    let held: Vec<_> = (0..3)
        .map(|_| {
            card.stock
                .take(SMALL_MOST, Holds::Zeros, BOTH, true)
                .expect("room")
        })
        .collect();
    assert!(card.wants(BOTH, true), "the next is due");
    card.tend(BOTH, true, 1);
    assert_eq!(*card.asked.borrow(), [HEAP, HEAP]);
    drop(held);
}

/// One texture of each 4 MiB outlives its neighbours: the heaps they pin stay
/// within the bound, and textures are committed instead past it.
#[test]
fn textures_that_stay_do_not_pin_heap_after_heap() {
    let card = Stand::new();
    let mut forever = Vec::new();
    let (mut most, mut missed) = (0, 0);
    for round in 0..200 {
        let mut short_lived = Vec::new();
        for n in 0..16 {
            let bytes = if n == 0 { PIECE } else { 4 * PIECE };
            match card.stock.take(bytes, Holds::Zeros, BOTH, false) {
                Some(held) if n == 0 => forever.push(held),
                Some(held) => short_lived.push(held),
                None => missed += 1,
            }
            let live = lock(&card.stock.slabs).live();
            most = most.max(live);
            if card.wants(BOTH, false) {
                card.tend(BOTH, false, GRACE);
            }
            let kept = card.heaps() as u64 * HEAP;
            assert!(
                kept <= 2 * most + SLACK,
                "round {round}: {kept} kept for {most}"
            );
        }
    }
    assert!(
        missed > 0 && forever.len() > 8,
        "{missed} {}",
        forever.len()
    );
}

#[test]
fn empty_heaps_go_back_but_for_one_with_the_most_zeros() {
    let card = Stand::new();
    let mut held = Vec::new();
    while card.heaps() < 4 {
        held.extend(card.stock.take(SMALL_MOST, Holds::Zeros, BOTH, false));
        card.tend(BOTH, false, 1);
    }
    let zeros = |i: usize| lock(&card.stock.slabs).0[i].zeros().count_ones();
    assert_eq!((zeros(0), zeros(3)), (0, 64));
    let last = held.pop().expect("one in the third");
    // (Read ahead of the clean-up, which can take longer than the grace on a busy PC.)
    let now = crate::host::now_ms();
    drop(held);
    assert_eq!(card.there.load(Relaxed), 4);
    // Not at once: the host may still be in the destruction of a texture there. (The fourth had
    // none yet, so nothing makes it wait: it is the one that is kept.)
    assert!(lock(&card.stock.slabs).spare(1, now + GRACE / 2).is_empty());
    card.tend(BOTH, false, GRACE);
    assert_eq!(card.heaps(), 2, "the one in use and the one of zeros");
    assert_eq!(card.there.load(Relaxed), 2);
    assert_eq!(zeros(1), 64);
    drop(last);
    card.tend(BOTH, false, GRACE);
    assert_eq!((card.heaps(), zeros(0)), (1, 64));
}

#[test]
fn a_larger_texture_takes_a_heap_that_stands_ready_or_none() {
    let card = Stand::new();
    let picture = 5_592_064;
    let take = |play| card.stock.take(picture, Holds::Zeros, BOTH, play);
    let missed = || card.stock.counts[Count::LargerMissed as usize].load(Relaxed);
    card.tend(BOTH, false, 0);
    assert_eq!(
        *card.asked.borrow(),
        [HEAP],
        "none before the world is drawn"
    );
    assert!(take(false).is_none() && missed() == 0);
    assert!(take(true).is_none() && missed() == 1);
    assert!(card.wants(BOTH, true));
    card.tend(BOTH, true, 0);
    assert_eq!(*card.asked.borrow(), [HEAP, WHOLE, WHOLE]);
    let first = Texture::new(take(true).expect("one stands ready"), picture);
    first.write(1, first.pieces);
    let second = Texture::new(take(true).expect("and another"), picture);
    assert!(second.texels().iter().all(|&n| n == 0));
    assert!(take(true).is_none() && missed() == 2);
    // The heap goes back with its texture and is never another's.
    drop(first);
    assert_eq!(card.there.load(Relaxed), 3);
    // Not at once: the host may still be in the texture's destruction.
    let now = crate::host::now_ms();
    assert!(card.stock.tend(BOTH, true, now, &card), "it waits");
    assert_eq!(card.there.load(Relaxed), 5);
    assert!(!card.tend(BOTH, true, GRACE));
    let third = Texture::new(take(true).expect("a new one"), picture);
    assert!(third.texels().iter().all(|&n| n == 0));
    // Those standing and in use, and the heap of the small ones.
    assert_eq!(
        card.there.load(Relaxed),
        1 + card.stock.wholes.load(Relaxed)
    );
}

#[test]
fn heaps_that_stand_ready_are_few_and_go_first_when_memory_is_short() {
    let card = Stand::new();
    let mut held = Vec::new();
    for _ in 0..WHOLES + 8 {
        card.tend(BOTH, true, 1);
        assert!(lock(&card.stock.standing).len() <= READY);
        held.extend(card.stock.take(WHOLE, Holds::Zeros, BOTH, true));
    }
    assert_eq!(held.len() as u64, WHOLES);
    assert!(!card.wants(BOTH, true));
    held.truncate(1);
    card.tend(BOTH, true, 2 * GRACE);
    assert_eq!(lock(&card.stock.standing).len(), READY);
    card.room.set(None);
    card.tend(BOTH, true, PAUSE);
    assert_eq!(lock(&card.stock.standing).len(), 0);
    assert_eq!(card.stock.wholes.load(Relaxed), 1);
    assert_eq!(
        card.there.load(Relaxed),
        2,
        "one in use, and that of the small ones"
    );
}

#[test]
fn a_refusal_elsewhere_gets_every_heap_no_texture_is_in() {
    let card = Stand::new();
    card.tend(BOTH, true, 0);
    let held = card.stock.take(PIECE, Holds::Zeros, BOTH, true);
    let now = card.now.get();
    assert_eq!(card.stock.give_back(now), READY as u64 * WHOLE);
    assert_eq!(card.there.load(Relaxed), 1);
    drop(held);
    assert_eq!(card.stock.give_back(now), HEAP);
    assert_eq!(card.stock.give_back(now), 0);
    assert_eq!((card.there.load(Relaxed), card.heaps()), (0, 0));
}

#[test]
fn each_part_is_asked_for_by_name_and_neither_by_default() {
    let of = |v| {
        let on = On::parse(v);
        (on.small, on.ready)
    };
    for off in [None, Some(""), Some("0"), Some("off"), Some("2"), Some("x")] {
        assert_eq!(of(off), (false, false), "{off:?}");
    }
    for on in ["1", " ON ", "true", "yes"] {
        assert_eq!(of(Some(on)), (true, true), "{on}");
    }
    assert_eq!(of(Some("small")), (true, false));
    assert_eq!(of(Some("Ready ")), (false, true));

    let card = Stand::new();
    let small = On::parse(Some("small"));
    card.tend(small, true, 0);
    assert_eq!(*card.asked.borrow(), [HEAP]);
    assert!(card.stock.take(WHOLE, Holds::Zeros, small, true).is_none());
    let card = Stand::new();
    let ready = On::parse(Some("ready"));
    card.tend(ready, true, 0);
    assert_eq!(*card.asked.borrow(), [WHOLE, WHOLE]);
    assert!(card.stock.take(PIECE, Holds::Zeros, ready, true).is_none());
    assert!(!card.wants(ready, true));
}

#[test]
fn a_texture_gets_a_heap_of_its_own_only_if_it_fills_more_than_half() {
    assert!(!takes_whole(SMALL_MOST + PIECE) && !takes_whole(WHOLE / 2));
    assert!(takes_whole(WHOLE / 2 + PIECE) && takes_whole(WHOLE));
    assert!(!takes_whole(WHOLE + PIECE));
    let card = Stand::new();
    card.tend(BOTH, true, 0);
    for bytes in [0, SMALL_MOST + 1, WHOLE / 2, WHOLE + 1] {
        assert!(card.stock.take(bytes, Holds::Zeros, BOTH, true).is_none());
    }
}

fn table() -> D3D12_RESOURCE_DESC {
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 256,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT(2),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    }
}

/// What the card writes needs a clear, a discard or a whole copy at a new
/// place before its first use, which nothing here gives it.
#[test]
fn only_textures_nothing_on_the_card_writes_are_placed() {
    let table = table();
    assert!(may_place(&table));
    for flags in [
        D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL | D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE,
        D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
        // The host's tight alignment, asked for by a flag.
        D3D12_RESOURCE_FLAGS(0x400),
    ] {
        assert!(!may_place(&D3D12_RESOURCE_DESC {
            Flags: flags,
            ..table
        }));
    }
    let picture = |edge: u32, format| D3D12_RESOURCE_DESC {
        Width: edge.into(),
        Height: edge,
        MipLevels: edge.ilog2() as u16 + 1,
        Format: DXGI_FORMAT(format),
        ..table
    };
    assert!(may_place(&picture(256, 98)) && may_place(&picture(2048, 98)));
    assert!(!may_place(&picture(8192, 71)));
    assert!(!may_place(&D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        ..table
    }));
    assert!(!may_place(&D3D12_RESOURCE_DESC {
        Alignment: 4 << 20,
        ..table
    }));
    let mut samples = table;
    samples.SampleDesc.Count = 4;
    assert!(!may_place(&samples));
}

/// Eight threads take and give back while the heaps are made and let go: no
/// place is two textures', and nothing is lost at the end.
#[test]
fn places_stay_apart_with_many_threads_at_them() {
    let stock: &'static Stock<Memory> = Box::leak(Box::new(Stock::new()));
    let there: Arc<AtomicU64> = Arc::default();
    struct Ready(Arc<AtomicU64>);
    impl Card<Memory> for Ready {
        fn room(&self, _: u64) -> bool {
            true
        }
        fn heap(&self, bytes: u64) -> Option<Memory> {
            self.0.fetch_add(1, Relaxed);
            Some(Memory(Arc::new(Inside {
                texels: Mutex::new(vec![0; (bytes / PIECE) as usize]),
                there: self.0.clone(),
            })))
        }
    }
    let done = AtomicBool::new(false);
    std::thread::scope(|threads| {
        let workers: Vec<_> = (1..=8u64)
            .map(|worker| {
                threads.spawn(move || {
                    let mut chance = Chance(worker << 32 | 0x5DEE_CE66);
                    let mut placed = 0;
                    for n in 0..4_000 {
                        let name = worker << 32 | n;
                        let bytes = 1 + chance.below(SMALL_MOST);
                        let Some(held) = stock.take(bytes, Holds::Anything, BOTH, true) else {
                            std::thread::yield_now();
                            continue;
                        };
                        let t = Texture::new(held, bytes);
                        t.write(name, t.pieces);
                        std::thread::yield_now();
                        assert!(t.texels().iter().all(|&n| n == name));
                        placed += 1;
                    }
                    placed
                })
            })
            .collect();
        threads.spawn(|| {
            let mut now = 1 << 40;
            while !done.load(Relaxed) {
                now += GRACE;
                stock.tend(BOTH, true, now, &Ready(there.clone()));
                std::thread::yield_now();
            }
        });
        let placed: Vec<_> = workers.into_iter().map(|w| w.join()).collect();
        done.store(true, Relaxed);
        let placed: u32 = placed.into_iter().map(|n| n.unwrap()).sum();
        assert!(placed > 1_000, "{placed} placed");
    });
    stock.give_back(1 << 41);
    assert_eq!(there.load(Relaxed), 0, "every heap went back");
}

/// Run alone: it moves the process's count of submissions.
#[test]
#[ignore = "run alone, advances the process submission counters"]
fn a_place_comes_back_only_after_the_submissions_running_as_its_texture_went() {
    let slab = Slab::new(());
    let slabs = Slabs(vec![slab.clone()]);
    let lease = slabs.take(MOST, Holds::Zeros).expect("room");
    let (unknown, _) = Tracker::of(lease);
    crate::host::with_a_submission_running(|finish| {
        // The host's own reference and ours: the last one counts.
        let hosts = unknown.clone();
        drop(unknown);
        assert_eq!(runs(slab.free.load(Relaxed)), 3);
        drop(hosts);
        assert_eq!(
            runs(slab.free.load(Relaxed)),
            3,
            "the card may still read the texture"
        );
        finish();
        let since = Instant::now();
        while slab.free.load(Ordering::Acquire) != u64::MAX {
            assert!(since.elapsed() < Duration::from_secs(5), "never given back");
            std::thread::yield_now();
        }
    });
}

#[path = "texslab_device_tests.rs"]
mod device;
