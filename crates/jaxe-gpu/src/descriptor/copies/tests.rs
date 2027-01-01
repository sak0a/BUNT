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
    assert!(of.us() > 1.0 && of.us() < 100_000.0, "{} us", of.us());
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
