use super::super::stand_in::*;
use super::super::*;
use super::*;
use crate::hostmem::Pool::RayTracing;
use std::sync::mpsc::channel;
use std::time::Duration;
use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY};

const KIND: Kind = Kind::Card;
/// One fills a heap.
const CHUNK: u64 = 8 << 20;
const PLAIN: i32 = D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS.0;
const BARE: i32 = PLAIN | D3D12_HEAP_FLAG_CREATE_NOT_RESIDENT.0;

/// The calling test in a process of its own, with the switch on. True in the one that waited.
fn switched_on() -> bool {
    crate::host::test_card::apart_with(&[("JAXE_HEAPS_APART", "1")])
}

/// The flags of the heaps asked for since the last call, and how many had their memory asked for apart.
fn asked() -> (Vec<i32>, usize) {
    let flags = std::mem::take(&mut *ASKED.lock().unwrap());
    (flags.into_iter().map(|(flags, _)| flags).collect(), PAGED.swap(0, Relaxed))
}

fn calls() -> (usize, usize) {
    (MADE.load(Relaxed), GONE.load(Relaxed))
}

/// Of [`All`]: those whose memory was asked for apart.
const APART: usize = 5;

fn soon(what: &str, is: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !is() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn chunk(bench: &Bench) -> Tiles {
    let tiles = tiles(&bench.device, KIND, RayTracing, CHUNK).expect("a piece of a heap");
    assert!(has_memory(tiles.heap()), "a piece of a heap that has no memory yet");
    tiles
}

#[test]
fn nobody_has_a_heap_before_its_memory_and_nobody_waits_for_another_s() {
    if switched_on() {
        return;
    }
    // As with a card of 16 GB: a wait that would tell its memory management takes an event, which the fence refuses.
    crate::cardmem::auto::init(16 << 30, true);
    let bench = Bench::new();
    bench.paging();
    let heaps = || pools()[KIND as usize].heaps.iter().flatten().count();
    let (come, wait) = channel::<()>();
    memory_comes_after(move || drop(wait.recv()));
    let bench = &bench;
    // (A failure lets go of `come` too, and the memory comes.)
    std::thread::scope(move |s| {
        let late = s.spawn(move || chunk(bench));
        soon("the heap was made with its memory, all in the one call", || PAGED.load(Relaxed) == 1);
        assert_eq!((calls(), heaps()), ((1, 0), 0), "a heap without memory is in the pool");
        // Meanwhile a second taker has his own, by a fence of its own.
        let second = chunk(bench);
        assert_eq!((calls(), heaps()), ((2, 0), 1));
        std::thread::sleep(Duration::from_millis(20));
        assert!(!late.is_finished(), "a heap was given out before its memory");
        come.send(()).unwrap();
        let first = late.join().unwrap();
        assert_ne!(first.heap().as_raw(), second.heap().as_raw());
        assert_eq!(asked(), (vec![BARE; 2], 2));
    });
    // One made ahead by a thread of its own is made so too, and the two fences serve again.
    let fences = || signals().iter().map(|(f, last)| (f.as_raw() as usize, *last)).collect::<Vec<_>>();
    let before = fences();
    assert_eq!(before.len(), 2);
    let empties = pools()[KIND as usize].empties();
    ahead::fill(&bench.device, KIND, 1 + empties, &mut crate::oom::Pause::new(), |_| true);
    assert_eq!(asked(), (vec![BARE], 1));
    let after = fences();
    assert_eq!((after.len(), after[1]), (2, (before[1].0, before[1].1 + 1)));
    bench.no_heaps();
}

/// The control: as before in each call, whatever the device could do.
#[test]
fn without_the_switch_a_heap_is_made_in_one_call() {
    if crate::host::test_card::apart() {
        return;
    }
    let bench = Bench::new();
    bench.paging();
    drop(chunk(&bench));
    ahead::fill(&bench.device, KIND, 2, &mut crate::oom::Pause::new(), |_| true);
    assert_eq!(asked(), (vec![PLAIN; 2], 0));
    let all = ALL.get();
    // (With the one [`Bench::new`] makes.)
    assert_eq!((all[0], all[APART], all[REFUSED]), (3, 0, 0), "{all:?}");
    bench.no_heaps();
}

/// The heap without its memory goes before the same is asked for again, so a card with room for one is asked for one.
#[test]
fn a_heap_whose_memory_is_refused_is_made_at_once_and_none_is_asked_for_apart_for_a_while() {
    if switched_on() {
        return;
    }
    let bench = Bench::new();
    bench.paging();
    for (code, asked_again) in [(E_OUTOFMEMORY, true), (E_NOTIMPL, false)] {
        *pause() = crate::oom::Pause::new();
        let (made, gone) = calls();
        next_memory(move || code);
        bench.driver(|| {});
        let first = chunk(&bench);
        assert_eq!(calls(), (made + 2, gone + 1), "{code:?}");
        assert_eq!(asked(), (vec![BARE, PLAIN], 1), "{code:?}");
        // The next ones are not asked for twice each.
        let second = chunk(&bench);
        assert_eq!(asked(), (vec![PLAIN], 0), "{code:?}");
        std::thread::sleep(Duration::from_millis(600));
        let third = chunk(&bench);
        let after = if asked_again { (vec![BARE], 1) } else { (vec![PLAIN], 0) };
        assert_eq!(asked(), after, "{code:?}");
        drop((first, second, third));
        bench.no_heaps();
    }
    assert_eq!(ALL.get()[REFUSED], 2);
}

/// The memory refused both ways: the taker hears it and his pool pauses, as before.
#[test]
fn a_heap_refused_both_ways_is_refused() {
    if switched_on() {
        return;
    }
    let bench = Bench::new();
    bench.paging();
    let taken = || tiles(&bench.device, KIND, RayTracing, CHUNK);
    next_memory(|| {
        next(|| E_OUTOFMEMORY);
        E_OUTOFMEMORY
    });
    assert!(taken().is_none());
    assert_eq!((asked(), calls()), ((vec![BARE, PLAIN], 1), (1, 1)));
    assert!(taken().is_none() && taken().is_none(), "the pool did not pause");
    assert_eq!(asked(), (vec![], 0));
    pools()[KIND as usize].refused.made();

    // Refused already without its memory: that is the answer, not asked again with it.
    *pause() = crate::oom::Pause::new();
    next(|| E_OUTOFMEMORY);
    assert!(taken().is_none());
    assert_eq!(asked(), (vec![BARE], 0));
    pools()[KIND as usize].refused.made();
    drop(chunk(&bench));
    assert_eq!(asked(), (vec![BARE], 1));
    bench.no_heaps();
}

#[test]
fn a_system_that_cannot_makes_a_heap_as_before() {
    if switched_on() {
        return;
    }
    // Not the interface.
    let bench = Bench::new();
    drop(chunk(&bench));
    assert_eq!(asked(), (vec![PLAIN], 0));
    bench.no_heaps();
    // Not the flag, and of the shared heap's two neither.
    bench.paging();
    next(|| E_INVALIDARG);
    drop(chunk(&bench));
    assert_eq!(asked(), (vec![BARE, PLAIN], 0));
    let not_zeroed = D3D12_HEAP_FLAG_CREATE_NOT_ZEROED.0;
    next(|| {
        next(|| E_INVALIDARG);
        E_INVALIDARG
    });
    drop(create(&bench.device, Kind::Shared, SHARED_HEAP).unwrap());
    assert_eq!(asked(), (vec![BARE | not_zeroed, PLAIN | not_zeroed, BARE], 1));
    bench.no_heaps();
}

/// A device that is lost sets every fence to the end: the wait for memory that never comes ends too.
#[test]
fn a_lost_device_ends_the_wait() {
    if switched_on() {
        return;
    }
    let bench = Bench::new();
    bench.paging();
    memory_comes_after(|| std::thread::sleep(Duration::from_secs(3600)));
    std::thread::scope(|s| {
        let waits = s.spawn(|| make(&bench.device, &plain_desc(), &KIND).is_ok());
        soon("nothing asked for", || PAGED.load(Relaxed) == 1);
        std::thread::sleep(Duration::from_millis(20));
        assert!(!waits.is_finished());
        lose_device();
        assert!(waits.join().unwrap());
    });
}

fn plain_desc() -> D3D12_HEAP_DESC {
    D3D12_HEAP_DESC {
        SizeInBytes: CHUNK,
        Properties: D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        },
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
        ..Default::default()
    }
}

/// What the allocator of the streamed textures calls (`d3d12ma/D3D12MemAlloc.cpp`): one holder, the caller.
#[test]
fn the_texture_heaps_are_made_so_too_and_belong_to_the_allocator() {
    if switched_on() {
        return;
    }
    let bench = Bench::new();
    bench.paging();
    let ask = || {
        let mut heap = std::ptr::null_mut();
        // SAFETY: a live device, a description and room for a heap.
        let code = unsafe { crate::texheap::jaxe_make_heap(bench.device.as_raw(), &plain_desc(), &mut heap) };
        (code, heap)
    };
    let (code, heap) = ask();
    assert!(code.is_ok());
    // SAFETY: the call's reference is ours.
    let heap = unsafe { ID3D12Heap::from_raw(heap) };
    assert!(has_memory(&heap));
    assert_eq!(asked(), (vec![BARE], 1));
    soon("somebody else holds it", || heap_holders(&heap) == 1);
    drop(heap);
    assert_eq!(calls(), (1, 1));
    next(|| E_OUTOFMEMORY);
    assert_eq!(ask(), (E_OUTOFMEMORY, std::ptr::null_mut()));
}

#[test]
fn heaps_are_counted_by_their_length_and_by_what_the_card_did() {
    let took = |us, apart, flying, landed| Took { us, apart, flying, landed };
    let all = All([const { AtomicU64::new(0) }; 10]);
    for one in [
        took(100, false, 2, 0),
        took(16_000, false, 2, 0),
        // The card had work and none of it ended; some of it; it had none.
        took(16_001, false, 2, 0),
        took(30_000, false, 2, 1),
        took(126_000, false, 0, 0),
        took(40_000, true, 3, 0),
        took(20_000, true, 3, 3),
        took(200, true, 1, 0),
    ] {
        all.add(&one);
    }
    let us = 100 + 16_000 + 16_001 + 30_000 + 126_000 + 40_000 + 20_000 + 200;
    assert_eq!(all.get(), [8, us, 126_000, 5, 2, 3, 40_000, 2, 1, 0]);
}

#[test]
fn it_is_off_unless_asked_for() {
    for off in [None, Some(""), Some("0"), Some("off"), Some("2")] {
        assert!(!parse(off), "{off:?}");
    }
    for on in ["1", "on", " TRUE ", "yes"] {
        assert!(parse(Some(on)), "{on}");
    }
}

/// A heap in every second, and then none.
#[test]
fn heaps_are_said_every_five_seconds_and_only_where_one_was_made() {
    if crate::host::test_card::apart() {
        return;
    }
    let said = crate::shortcuts::tests::said(|| {
        for second in 0..21 {
            if second < 10 {
                ALL.0[0].fetch_add(1, Relaxed);
            }
            line();
        }
    });
    let made: Vec<_> = said.iter().map(|s| s.split(' ').find(|f| f.starts_with("made=")).unwrap()).collect();
    assert_eq!(made, ["made=1", "made=6", "made=10"], "{said:?}");
}
