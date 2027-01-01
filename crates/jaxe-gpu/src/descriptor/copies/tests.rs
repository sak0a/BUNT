use super::*;
use crate::descriptor::{
    self as views, Heap, View, VIEWS, VIEWS_KIND, copy_simple, forget, host, test_view_heaps_in_one_place, write_record,
    write_words, writing,
};
use std::time::Duration;

/// A view of no texture: its slot is made without a device.
fn texture(n: u32) -> View {
    View::Shader(0, Some([28, 4, 0x1688, 0, n, 1, 0, 0, 0, 0]))
}

fn copy(dst: u64, src: u64) {
    copy_simple(std::ptr::null(), 1, dst, src, VIEWS_KIND);
}

fn host_of(heap: &Heap) -> &host::HostHeap {
    heap.host.get().unwrap().as_ref().unwrap()
}

/// Records of the title's own, outside of any heap.
fn own<const N: usize>(of: impl Fn(usize) -> View) -> Box<[[u64; 4]; N]> {
    let mut own = Box::new([[0u64; 4]; N]);
    for (n, at) in own.iter_mut().enumerate() {
        assert!(write_record(at.as_mut_ptr() as u64, of(n)));
    }
    own
}

fn at(own: &[[u64; 4]], n: usize) -> u64 {
    own[n].as_ptr() as u64
}

#[test]
fn a_record_is_there_when_all_of_it_is_and_its_slot_is_made_of_it() {
    if crate::host::test_card::apart() {
        return;
    }
    let heap = test_view_heaps_in_one_place(8)();
    let slot = |n| heap.handle(n).unwrap();
    let records = own::<2>(|n| texture(n as u32));
    assert_eq!(look(slot(0), at(&*records, 0)), Look::New);
    copy(slot(0), at(&*records, 0));
    assert_eq!([0, 1].map(|n| look(slot(0), at(&*records, n))), [Look::Shown, Look::New]);
    // A buffer's slot waits for a bind.
    let buffer = own::<1>(|_| View::Constant(0x12_3400_0000, 256));
    copy(slot(1), at(&*buffer, 0));
    assert_eq!(look(slot(1), at(&*buffer, 0)), Look::Left);
    // The words behind the view's name count too.
    let [_, i, generation, ..] = views::read_record::<8>(slot(0));
    let mut carried = [0u64; 4];
    write_words(carried.as_mut_ptr() as u64, i, generation, Some([0, 0, 0, 0, 1]));
    assert_eq!(look(slot(0), carried.as_ptr() as u64), Look::New);
    // A write under way, of either.
    for handle in [slot(0), at(&*records, 0)] {
        let under_way = writing(handle);
        assert_eq!(look(slot(0), at(&*records, 0)), Look::New);
        drop(under_way);
    }
    assert_eq!(look(slot(0), at(&*records, 0)), Look::Shown);
    // No record of ours, and no slot of a heap shaders see.
    assert_eq!(look(slot(2), slot(3)), Look::New);
    assert_eq!(look(at(&*records, 1), at(&*records, 1)), Look::New);
}

#[test]
fn a_view_that_has_ended_is_not_there() {
    if crate::host::test_card::apart() {
        return;
    }
    let heap = test_view_heaps_in_one_place(8)();
    let slot = heap.handle(0).unwrap();
    let resource = std::ptr::from_ref(Box::leak(Box::new(0u64))) as usize;
    let View::Shader(_, desc) = texture(1) else { unreachable!() };
    for _ in 0..3 {
        // (Its entry goes and comes again, each time a generation on.)
        let records = own::<1>(|_| View::Shader(resource, desc));
        assert!(write_record(slot, View::Shader(resource, desc)));
        let [_, i, generation] = views::read_record::<3>(slot);
        host_of(&heap).made_for_test(0, u64::from(generation) << 32 | u64::from(i), &crate::heaps::stand_in::buffer());
        assert_eq!(look(slot, at(&*records, 0)), Look::Shown);
        forget(resource);
        assert_eq!(look(slot, at(&*records, 0)), Look::New);
    }
}

#[test]
fn copies_and_the_waits_for_their_locks_are_counted_where_they_are() {
    if crate::host::test_card::apart() {
        return;
    }
    let heap = test_view_heaps_in_one_place(8)();
    let host = host_of(&heap);
    let slot = |n| heap.handle(n).unwrap();
    let records = own::<2>(|n| texture(n as u32));
    copy(slot(0), at(&*records, 0));
    assert_eq!(so_far(), Copies::default(), "nobody asked");
    count();
    let before = so_far();
    let frames = |one: &dyn Fn()| {
        for _ in 0..1600 {
            one();
            crate::frame::pass_for_test(1);
        }
    };
    frames(&|| copy(slot(0), at(&*records, 0)));
    let of = so_far() - before;
    assert!((1500..=1700).contains(&of.calls()) && of.there() == [100.0, 0.0], "{of:?}");
    assert!((90..=110).contains(&of.0[TIMED]) && (90..=110).contains(&of.0[LOOKED]), "{of:?}");
    assert!(of.us() > 1.0 && of.us() < 100_000.0 && of.short() == 0.0, "{} us", of.us());
    assert!(all().calls() <= of.calls() && all().calls() + TELLS * EACH > of.calls(), "told now and then");
    // Many at once are not among them.
    frames(&|| copy_simple(std::ptr::null(), 2, slot(1), at(&*records, 0), VIEWS_KIND));
    assert_eq!(so_far() - before, of);

    // Another thread holds a lock while this one asks for it.
    let meets = |held: &(dyn Fn(&dyn Fn()) + Sync), ask: &dyn Fn()| {
        let before = so_far();
        let gate = std::sync::Barrier::new(2);
        std::thread::scope(|s| {
            s.spawn(|| {
                held(&|| {
                    gate.wait();
                    std::thread::sleep(Duration::from_millis(20));
                })
            });
            gate.wait();
            ask();
        });
        let of = so_far() - before;
        [Lock::Slots, Lock::Views].map(|l| [Who::Copies, Who::Draws, Who::Others].map(|w| of.waited(l, w)))
    };
    let one = |at: [[(u64, f64); 3]; 2], lock: usize, who: usize| {
        for (l, w) in (0..2).flat_map(|l| (0..3).map(move |w| (l, w))) {
            let (n, us) = at[l][w];
            if (l, w) == (lock, who) {
                assert!(n == 1 && us > 5_000.0 && us < 5_000_000.0, "{at:?}");
            } else {
                assert_eq!((n, us), (0, 0.0), "{at:?}");
            }
        }
    };
    let slots = |wait: &dyn Fn()| host.while_making(wait);
    let table = |wait: &dyn Fn()| {
        let _held = VIEWS.lock().unwrap();
        wait();
    };
    one(meets(&slots, &|| copy(slot(0), at(&*records, 1))), 0, 0);
    assert!(write_record(slot(0), texture(0)));
    one(meets(&slots, &|| _ = host.mirror(0, slot(0), true)), 0, 1);
    one(meets(&slots, &|| host.apart(|| ())), 0, 2);
    one(meets(&table, &|| copy(slot(0), at(&*records, 0))), 1, 0);
    one(meets(&table, &|| _ = views::view(slot(0))), 1, 2);
    let (n, _) = all().waited(Lock::Slots, Who::Draws);
    assert_eq!(n, 1, "the waits of all threads are there at once");
}

/// What a slot is left as: its record, the key it was made of, with the lock and without, and whether it is held.
fn state(heap: &Heap) -> ([u32; 8], u64, u64, bool) {
    let (host, slot) = (host_of(heap), heap.handle(0).unwrap());
    (views::read_record::<8>(slot), host.shown_for_test(0).0, host.made_of(0).unwrap(), crate::texevents::holds(slot))
}

/// The title's copy as it is made with the lock.
fn long(dst: u64, src: u64) {
    views::copy_slots(1, dst, src, VIEWS_KIND, host::By::Copied);
}

/// At each step of a short copy another thread does something to the slot. What is left is what one of the two
/// orders leaves, the copy first or the other.
#[test]
fn what_others_do_within_a_short_copy_comes_before_it_or_after_it() {
    if crate::host::test_card::apart() {
        return;
    }
    let heaps = test_view_heaps_in_one_place(1);
    let records = own::<3>(|n| texture(n as u32));
    let [s, x, y] = [0, 1, 2].map(|n| at(&*records, n));
    type Do = Box<dyn Fn(&Heap)>;
    let does = |f: fn(&host::HostHeap, u64, [u64; 3])| -> Do {
        Box::new(move |heap| f(host_of(heap), heap.handle(0).unwrap(), [s, x, y]))
    };
    // (An event writes a record and leaves the slot to the drain.)
    fn event(slot: u64, record: u64) {
        let _writing = writing(slot);
        // SAFETY: a slot and a record of the test's.
        unsafe { std::ptr::copy(record as *const [u64; 4], slot as *mut [u64; 4], 1) };
    }
    fn null(host: &host::HostHeap) {
        host.null_for_test(0);
    }
    let begins: [(&str, Do); 5] = [
        ("shown", does(|_, slot, [s, ..]| long(slot, s))),
        ("another's", does(|_, slot, [_, x, _]| long(slot, x))),
        ("another's record and not made", does(|_, slot, [s, x, _]| (long(slot, s), event(slot, x)).1)),
        ("written back and not made", does(|_, slot, [s, x, _]| (long(slot, x), event(slot, s)).1)),
        ("null", does(|host, slot, [s, ..]| (long(slot, s), null(host)).1)),
    ];
    let others: [(&str, Do); 9] = [
        ("nothing", does(|_, _, _| ())),
        ("another record", does(|_, slot, [_, x, _]| long(slot, x))),
        ("another and back", does(|_, slot, [s, x, _]| (long(slot, x), long(slot, s)).1)),
        ("two others", does(|_, slot, [_, x, y]| (long(slot, x), long(slot, y)).1)),
        ("an event's record", does(|_, slot, [_, x, _]| event(slot, x))),
        ("another, and an event writes back", does(|_, slot, [s, x, _]| (long(slot, x), event(slot, s)).1)),
        (
            "made, and an event writes back",
            does(|host, slot, [s, ..]| (host.mirror_by(0, slot, host::By::Drain), event(slot, s)).1),
        ),
        ("null", does(|host, _, _| null(host))),
        ("null and made again", does(|host, slot, _| (null(host), host.mirror_by(0, slot, host::By::Drain)).0)),
    ];
    let short = Cell::new(0);
    for (begin, first) in &begins {
        for (other, then) in &others {
            let left = |what: &dyn Fn(&Heap)| {
                let heap = heaps();
                first(&heap);
                what(&heap);
                state(&heap)
            };
            let slot = |heap: &Heap| heap.handle(0).unwrap();
            let orders = [
                left(&|h| (then(h), long(slot(h), s)).1),
                left(&|h| (long(slot(h), s), then(h)).1),
            ];
            for step in 0..5 {
                let met = Cell::new(false);
                let now = left(&|h| {
                    let nothing = nothing_while(slot(h), s, &|n| {
                        if n == step {
                            met.set(true);
                            then(h);
                        }
                    });
                    short.set(short.get() + u32::from(nothing));
                    if !nothing {
                        long(slot(h), s);
                    }
                    if !met.get() {
                        then(h);
                    }
                });
                assert!(orders.contains(&now), "{begin}, {other} ahead of step {step}: {now:?} and not one of {orders:?}");
            }
        }
    }
    assert!(short.get() > 15, "the short form was taken {} times", short.get());
}

/// A view ends at each step of a copy of its record. The slot goes on showing it only if the copy came first.
#[test]
fn a_view_that_ends_within_a_short_copy_is_no_longer_shown_by_a_later_one() {
    if crate::host::test_card::apart() {
        return;
    }
    let heaps = test_view_heaps_in_one_place(1);
    let View::Shader(_, desc) = texture(1) else { unreachable!() };
    for step in 0..6 {
        let heap = heaps();
        let slot = heap.handle(0).unwrap();
        let resource = std::ptr::from_ref(Box::leak(Box::new(0u64))) as usize;
        let records = own::<1>(|_| View::Shader(resource, desc));
        assert!(write_record(slot, View::Shader(resource, desc)));
        let [_, i, generation] = views::read_record::<3>(slot);
        let key = u64::from(generation) << 32 | u64::from(i);
        host_of(&heap).made_for_test(0, key, &crate::heaps::stand_in::buffer());
        let nothing = nothing_while(slot, at(&*records, 0), &|n| {
            if n == step {
                forget(resource);
            }
        });
        // (Once its generation is asked the copy is first.)
        assert_eq!(nothing, step > 2, "{step}");
        if step > 4 {
            forget(resource);
        }
        TURNED.store(true, Relaxed);
        copy(slot, at(&*records, 0));
        assert_eq!(host_of(&heap).shown_for_test(0), (0, None), "{step}: the slot shows what has gone");
    }
}

/// A texture the title placed, shown in the slot, and the record of another whose copy has not run.
fn placed(heap: &Heap, n: u64, sent: bool) -> (View, std::sync::Arc<crate::texevents::Hosted>) {
    use crate::texevents::{self, BC7_HANDLE_KEY};
    let at = 0x12_3400_0000 + (n << 28);
    let shape = std::sync::Arc::new(texevents::bc7_handle_shape(0, 0));
    let texture = crate::heaps::stand_in::buffer();
    let hosted = texevents::test_loaded(&shape, Some(texture.clone()));
    if sent {
        hosted.set_sent(1);
    }
    texevents::handle_shows(at, BC7_HANDLE_KEY, 0, shape, hosted.clone());
    let mut desc = [0; 16];
    (desc[0], desc[1], desc[5]) = (98, 4, 12);
    (desc[10], desc[11]) = (at as u32, (at >> 32) as u32);
    let view = View::Placed(false, BC7_HANDLE_KEY, desc);
    if sent {
        // (Without a device the slot is noted as made by hand.)
        let slot = heap.handle(0).unwrap();
        assert!(write_record(slot, view.clone()));
        let [_, i, generation] = views::read_record::<3>(slot);
        let key = u64::from(generation) << 32 | u64::from(i);
        assert!(matches!(texevents::hold(slot, key, &view, false), texevents::Hold::Make(..)));
        host_of(heap).made_for_test(0, key, &texture);
    }
    (view, hosted)
}

#[test]
fn a_hold_for_another_record_ends_when_the_title_writes_the_old_one_back() {
    if crate::host::test_card::apart() {
        return;
    }
    let heap = test_view_heaps_in_one_place(1)();
    let (host, slot) = (host_of(&heap), heap.handle(0).unwrap());
    let (shown, _) = placed(&heap, 0, true);
    let key = host.shown_for_test(0).0;
    let (next, _waits) = placed(&heap, 1, false);
    let records = own::<1>(|_| shown.clone());
    TURNED.store(true, Relaxed);
    assert!(changes_nothing(slot, at(&*records, 0)));
    for writes_back in [false, true] {
        // The texture moves. Its copy to the new place has not run, so the slot goes on showing it at the old one.
        views::event_record(slot, next.clone());
        host.mirror(0, slot, false);
        assert!(crate::texevents::holds(slot) && host.shown_for_test(0).0 == key);
        if writes_back {
            // (As an event does: the next drain would see to the slot.)
            assert!(write_record(slot, shown.clone()));
        }
        copy(slot, at(&*records, 0));
        assert!(!crate::texevents::holds(slot), "held for a record the title has taken back");
        assert!(changes_nothing(slot, at(&*records, 0)));
    }
}

/// The slot is null since the end of a linger, its record the one the title copies again.
#[test]
fn a_copy_into_a_slot_left_null_makes_it() {
    use crate::texevents;
    if crate::host::test_card::apart() {
        return;
    }
    let heap = test_view_heaps_in_one_place(1)();
    let (host, slot) = (host_of(&heap), heap.handle(0).unwrap());
    let (shown, _) = placed(&heap, 0, true);
    let records = own::<1>(|_| shown.clone());
    TURNED.store(true, Relaxed);
    texevents::released(0x12_3400_0000, 1 << 16);
    texevents::linger_batch(texevents::take().expect("the slot").unbind, 0);
    crate::frame::pass_for_test(3);
    for (handle, hosted) in texevents::lingered(0) {
        assert!(views::unmake_shown(handle, hosted.made().unwrap()));
    }
    assert_eq!(host.shown_for_test(0), (0, None));
    let (again, _) = placed(&heap, 0, false);
    assert!(write_record(slot, again));
    copy(slot, at(&*records, 0));
    // (Held until the texture's copy has run.)
    assert!(texevents::holds(slot), "the copy took the null slot for one that shows its record");
}

/// A list built from a table is built anew behind a fill, also where the fill brought the same views.
#[test]
fn a_table_filled_with_what_it_has_is_told_all_the_same() {
    use crate::tablefill;
    if crate::host::test_card::apart() {
        return;
    }
    let heap = test_view_heaps_in_one_place(8)();
    let slot = |n| heap.handle(n).unwrap();
    // The title's layout of four slots, its object with layout and table, and the array of its objects.
    let layout: &[u64; 4] = Box::leak(Box::new([0, 4, 0, 0]));
    let object: &[u64; 2] = Box::leak(Box::new([layout.as_ptr() as u64, slot(2)]));
    let array: &[usize; 1] = Box::leak(Box::new([object.as_ptr() as usize]));
    let made: &u8 = Box::leak(Box::new(1));
    tablefill::persistent_tables(array.as_ptr() as usize, 1, std::ptr::from_ref(made) as usize, 0, 8);
    assert_eq!(tablefill::unfilled(slot(2)), tablefill::Described::Persistent(0));
    let records = own::<1>(|_| texture(0));
    TURNED.store(true, Relaxed);
    let mut before = tablefill::writes(0);
    for n in [2, 2, 5, 5, 2] {
        let nothing = views::copy_view(slot(n), at(&*records, 0));
        let writes = tablefill::writes(0);
        assert_eq!(writes, before + 1, "slot {n}, the short way: {nothing}");
        before = writes;
    }
    assert!(views::copy_view(slot(5), at(&*records, 0)));
    before += 1;
    // Beside the table.
    for n in [1, 1, 6, 6] {
        views::copy_view(slot(n), at(&*records, 0));
        assert_eq!(tablefill::writes(0), before, "slot {n}");
    }
}

/// Threads of the title's, each with slots of its own, a drain that makes slots null and makes them again, and a
/// thread whose views end and come again.
#[test]
fn short_copies_leave_every_slot_as_its_record_says() {
    if crate::host::test_card::apart() {
        return;
    }
    const EACH_HAS: u32 = 24;
    const THREADS: u32 = 3;
    let heap = test_view_heaps_in_one_place(EACH_HAS * THREADS)();
    let (start, host) = (heap.handle(0).unwrap(), host_of(&heap));
    let handle = |n: u32| start + u64::from(n) * 32;
    let handle = &handle;
    let records = own::<4>(|n| texture(n as u32));
    let records = &*records;
    let key_of = |handle: u64| {
        let [_, i, generation] = views::read_record::<3>(handle);
        u64::from(generation) << 32 | u64::from(i)
    };
    TURNED.store(true, Relaxed);
    count();
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        let title: Vec<_> = (0..THREADS)
            .map(|t| {
                s.spawn(move || {
                    let mut lot = 0x9E37_79B9u32.wrapping_mul(t + 1);
                    for _ in 0..60_000 {
                        lot = lot.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        let slot = handle(t * EACH_HAS + (lot >> 8) % EACH_HAS);
                        // (Three in four of the record that is there as a rule.)
                        let record = if lot >> 30 == 0 { (lot >> 20) as usize % 4 } else { 0 };
                        copy(slot, at(records, record));
                        crate::frame::pass_for_test(1);
                        let there = views::read_record::<8>(slot);
                        assert_eq!(there, views::read_record::<8>(at(records, record)));
                    }
                })
            })
            .collect();
        let drain = s.spawn(|| {
            let mut n = 0u32;
            while !stop.load(Relaxed) {
                n = n.wrapping_mul(5).wrapping_add(7);
                let index = (n >> 4) % (EACH_HAS * THREADS);
                host.null_for_test(index);
                host.mirror_by(index, handle(index), host::By::Drain);
            }
        });
        title.into_iter().for_each(|t| t.join().unwrap());
        stop.store(true, Relaxed);
        drain.join().unwrap();
    });
    for n in 0..EACH_HAS * THREADS {
        let handle = handle(n);
        let (made, _) = host.shown_for_test(n);
        assert_eq!((made, host.made_of(n).unwrap()), (key_of(handle), key_of(handle)), "slot {n}");
    }
    let of = all();
    assert!(of.short() > 20.0 && of.short() < 95.0, "{:.0} % of {} went the short way", of.short(), of.calls());
}

/// The title's frames are alike: tables of some sizes, one behind the other or far apart.
#[test]
fn every_slot_of_a_frame_is_timed_and_looked_at_in_its_turn() {
    const FRAMES: u64 = 400;
    for (tables, size, apart) in [(62, 73, 73), (62, 73, 1024), (9, 500, 4096), (300, 15, 16), (1, 16, 16)] {
        let slots: Vec<u64> =
            (0..tables).flat_map(|t| (0..size).map(move |n| 0x8_1234_0000 + (t * apart + n) * 32)).collect();
        for what in [0, 8] {
            let mut of = vec![0; slots.len()];
            for frame in 1000..1000 + FRAMES {
                let before: i32 = of.iter().sum();
                for (of, slot) in of.iter_mut().zip(&slots) {
                    *of += i32::from(part(*slot, frame) == what);
                }
                let share = f64::from(of.iter().sum::<i32>() - before) / slots.len() as f64;
                // (A sixteenth, in any one frame of some thousand calls to a third of it.)
                assert!(size == 16 || (0.042..0.084).contains(&share), "{tables} of {size}: {share} of frame {frame}");
            }
            let share = f64::from(of.iter().sum::<i32>()) / (FRAMES as usize * slots.len()) as f64;
            assert!((share - 1.0 / EACH as f64).abs() < 0.001, "{tables} of {size}: {share}");
            assert!(of.iter().all(|n| (20..=30).contains(n)), "{:?} times", (of.iter().min(), of.iter().max()));
        }
    }
}

/// What a copy costs that changes nothing, as most of the title's do. To be run alone, in an optimized build.
#[test]
#[ignore = "a measurement, not a test"]
fn what_a_copy_costs() {
    crate::host::test_card::none();
    const SLOTS: u32 = 900;
    // (Short, so that some of many are not interrupted by whatever else runs.)
    const ROUNDS: u32 = 4;
    const TRIES: u32 = 400;
    let records = own::<900>(|n| texture(n as u32));
    let records = &*records;
    let heaps: Vec<_> = (0..4).map(|_| test_view_heaps_in_one_place(4 * SLOTS)()).collect();
    let first: Vec<u64> = heaps.iter().map(|h| h.handle(0).unwrap()).collect();
    for n in 0..4 * SLOTS {
        first.iter().for_each(|f| copy(f + u64::from(n) * 32, at(records, (n % SLOTS) as usize)));
    }
    // Nanoseconds a copy, the least of all tries: `threads` at once, each at 900 slots of its own, in one heap or in
    // one each. `other`: of another record each time.
    let run = |threads: u32, apart: bool, other: bool| {
        let gate = std::sync::Barrier::new(threads as usize);
        let most = Mutex::new(vec![0f64; TRIES as usize]);
        std::thread::scope(|s| {
            for t in 0..threads {
                let (gate, most) = (&gate, &most);
                let first = first[if apart { t as usize } else { 0 }] + u64::from(t * SLOTS) * 32;
                s.spawn(move || {
                    for attempt in 0..TRIES {
                        gate.wait();
                        let began = Instant::now();
                        for round in 0..ROUNDS {
                            for n in 0..SLOTS {
                                let record = if other { (n + attempt * ROUNDS + round + 1) % SLOTS } else { n };
                                copy(first + u64::from(n) * 32, at(records, record as usize));
                            }
                            crate::frame::pass_for_test(1);
                        }
                        let took = began.elapsed().as_nanos() as f64 / f64::from(ROUNDS * SLOTS);
                        let mut most = most.lock().unwrap();
                        most[attempt as usize] = most[attempt as usize].max(took);
                    }
                });
            }
        });
        // (Of the slowest thread of each try.)
        let most = most.into_inner().unwrap();
        most.into_iter().fold(f64::MAX, f64::min)
    };
    let table = |what: &str| {
        let one = run(1, false, false);
        let together = [run(2, false, false), run(2, true, false), run(3, false, false), run(3, true, false)];
        let other = run(1, false, true);
        run(4, false, false);
        println!(
            "{what}: {one:.0} ns a copy by one thread; by two {:.0} in one heap and {:.0} in one each; by three {:.0} and {:.0}. \
             {other:.0} where the record is another",
            together[0], together[1], together[2], together[3],
        );
    };
    let says = |before: Copies| {
        let of = all() - before;
        let (waits, us) = of.waited(Lock::Slots, Who::Copies);
        let (more, more_us) = of.waited(Lock::Views, Who::Copies);
        println!(
            "  the count says {:.0} ns a copy, {:.1} % short, {waits} waits for the slots ({us:.0} us), {more} for the views ({more_us:.0} us)",
            of.us() * 1e3 / of.calls() as f64, of.short(),
        );
    };
    for turn in 0..2 {
        TURNED.store(turn == 1, Relaxed);
        table(["as it is", "the short form"][turn]);
    }
    count();
    for turn in 0..2 {
        TURNED.store(turn == 1, Relaxed);
        let before = all();
        table(["as it is, counted", "the short form, counted"][turn]);
        says(before);
    }
    println!("the clock's own {} ticks of {:.0} a microsecond", clock().own, per_us());
}
