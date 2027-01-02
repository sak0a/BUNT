//! The record of structures ([`MAP`]) without a card: structures in buffers whose methods are
//! never called but to count references.

use super::*;

/// Buffer `n` of a few, told apart by address.
pub(super) fn buffer(n: usize) -> ID3D12Resource {
    unsafe extern "system" fn counted(_: *mut core::ffi::c_void) -> u32 {
        1
    }
    type Table = [unsafe extern "system" fn(*mut core::ffi::c_void) -> u32; 16];
    static TABLE: Table = [counted; 16];
    struct Object(#[allow(dead_code)] *const Table);
    // SAFETY: only read, by any thread.
    unsafe impl Sync for Object {}
    static OBJECTS: [Object; 32] = [const { Object(&raw const TABLE) }; 32];
    // SAFETY: an object that lives for ever, whose table answers AddRef and Release (entries 1
    // and 2), the only calls the tests make.
    unsafe { crate::host::test_card::stand_in((&raw const OBJECTS[n]).cast_mut().cast()) }
}

/// A structure of 4096 bytes in `buffer`, a build's.
pub(super) fn structure(top: bool, gpu: u64, buffer: ID3D12Resource) -> Structure {
    Structure {
        retained: None,
        resource: buffer,
        gpu,
        size: 4096,
        lease: None,
        span: None,
        top,
        layout: BuildLayout::default(),
        holds: None,
        range: None,
        ranges: None,
        compactable: true,
        compacted: None,
        updated: None,
    }
}

/// The compacted size `size` as the card wrote it.
pub(super) fn written(size: u64) -> (Arc<PostBuild>, u32) {
    let data = Box::leak(Box::new(size));
    let post = PostBuild {
        resource: buffer(0),
        data: (&raw mut *data).cast(),
    };
    (Arc::new(post), 0)
}

/// The title lets the buffer go that its asks for compacted sizes went into, and another one
/// comes to its address: eight bytes copied out of that one are its own, not the size asked for
/// before. The list that took the size still gets it, and the buffer beside keeps its answers.
#[test]
fn a_size_ends_with_the_buffer_it_was_asked_into() {
    use crate::host::{stand_in, test_card};
    if test_card::apart_with(&[("JAXE_CARD_TIMES", "0")]) {
        return;
    }
    let host = stand_in::install();
    let memory = Box::leak(Box::new([0u64; 6]));
    let at = memory.as_ptr() as usize;
    let beside = at + 32;
    assert!(crate::regions::take(at, 32) && crate::regions::take(beside, 16));
    for (slot, size) in [(at, 1024), (at + 24, 2048), (beside, 4096)] {
        let (post, _) = written(size);
        let from = post.data as usize;
        SLOTS.lock().unwrap().insert(slot as u64, (post, from));
    }
    let mut to = [0u64; 3];
    let into: [usize; 3] = std::array::from_fn(|i| (&raw mut to[i]) as usize);
    let before = host.new_list().unwrap();
    assert!(size_copied(&before, into[0], at, 8));
    assert!(!size_copied(&before, into[0], at, 4), "no size has four bytes");

    crate::wcheap::released(at, 0);
    assert!(crate::regions::take(at, 32), "another buffer at the address");
    let after = host.new_list().unwrap();
    for slot in [at, at + 24] {
        assert!(!size_copied(&after, into[1], slot, 8), "the size of the buffer before");
    }
    assert!(size_copied(&after, into[2], beside, 8), "the buffer beside is still there");
    for list in [&before, &after] {
        list.close();
        host.execute(&[list]);
    }
    // SAFETY: the three words above, which the lists have written by now.
    let got = into.map(|at| unsafe { (at as *const u64).read_volatile() });
    assert_eq!(got, [1024, 0, 4096]);
}

/// The title has a prebuilt structure copied and takes the memory it is named by back, before the list with the copy
/// is sent. What is built next may not lie where the card still has to read. Once the list has run it may. Such a copy
/// is counted, and one whose source stays is not.
#[test]
fn the_source_of_a_copy_keeps_its_bytes_until_the_list_has_run() {
    use crate::host::{stand_in, test_card};
    const CLONE: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE.0 as u32;
    // (The list goes to the card at once, by itself.)
    let plain = ["JAXE_CARD_TIMES", "JAXE_SUBMIT_AHEAD", "JAXE_MERGE_SUBMISSIONS", "JAXE_JOIN_PARTS"];
    if test_card::apart_with(&plain.map(|name| (name, "0"))) {
        return;
    }
    let list = || crate::list::a_list_of_stand_ins_for(0);
    let first = list();
    fresh::tests::ready();
    crate::bvh::hooked_for_test();
    assert!(!shrink::on(), "with compaction on it was kept before");
    let slab = crate::heaps::stand_in::buffer();
    // SAFETY: a live stand-in.
    let gpu = unsafe { slab.GetGPUVirtualAddress() };
    slabs().by_id.insert(0, Slab { resource: slab, gpu, len: 1 << 20, free: Runs::new(1 << 20), used: 0 });
    let to = fresh::tests::block();
    // A prebuilt structure the title names `name`, and where it lies.
    let prebuilt = |name| {
        let lease = Arc::new(Lease::take(4096).unwrap());
        let gpu = lease.gpu;
        let mut built = structure(false, gpu, lease.resource.clone());
        built.lease = Some(lease);
        put(map().get_or_insert_default(), name, built);
        gpu
    };
    let run = |list| {
        crate::list::send_for_test(list);
        stand_in::land();
        crate::host::test_finished(crate::host::started());
    };
    let counted = || COPIED_PREBUILT.each_ref().map(|n| n.load(Ordering::Relaxed));
    const STAYS: u64 = 0x5000_0000;
    const GOES: u64 = 0x5001_0000;
    let [stays, goes] = [STAYS, GOES].map(prebuilt);

    copied(first as usize, to, STAYS, CLONE);
    run(first);
    assert_eq!(counted(), [1, 0]);

    let second = list();
    copied(second as usize, to, GOES, CLONE);
    let copies = stand_in::structure_copies();
    assert!(matches!(copies[..], [(_, a, b), (_, c, d)] if [a, b, c, d] == [to, stays, to, goes]), "{copies:x?}");
    end_at(GOES);
    let next = Lease::take(4096).unwrap();
    assert_ne!(next.gpu, goes, "the next structure is built over the source of a copy that has not run");
    assert_eq!(counted(), [2, 0]);
    run(second);
    assert_eq!(counted(), [2, 1]);
    assert_eq!(Lease::take(4096).unwrap().gpu, goes, "the list has run and still keeps it");
}

#[test]
fn a_structure_copied_onto_itself_is_left_alone_in_every_mode() {
    const BOTTOM: u64 = 0x1_0000;
    const TOP: u64 = 0x2_0000;
    let mut bottom = structure(false, BOTTOM, buffer(1));
    bottom.compacted = Some(written(1024));
    let built = BTreeMap::from([
        (BOTTOM, bottom),
        (TOP, structure(true, TOP, buffer(1))),
    ]);
    for at in [BOTTOM, TOP] {
        for compacts in [false, true] {
            assert_eq!(
                copy_of(Some(&built), at, at, compacts),
                CopyOf::InPlace { size: built[&at].size },
                "{at:#x} onto itself, compacting: {compacts}"
            );
        }
    }
    // To another place: a clone of the whole, or the compacted size.
    let made = |compact: Option<u64>, size| CopyOf::Made {
        compact,
        size,
        array: None,
    };
    let to = 0x3_0000;
    assert_eq!(copy_of(Some(&built), to, BOTTOM, false), made(None, 4096));
    assert_eq!(copy_of(Some(&built), to, BOTTOM, true), made(Some(1024), 1024));
    assert_eq!(copy_of(Some(&built), to, TOP, true), made(None, 4096));
    // Over one that stands.
    assert_eq!(copy_of(Some(&built), TOP, BOTTOM, false), made(None, 4096));
    // From where none stands, also onto itself: as before, there is nothing to copy.
    assert_eq!(copy_of(Some(&built), BOTTOM, to, false), CopyOf::Nothing);
    assert_eq!(copy_of(Some(&built), to, to, true), CopyOf::Nothing);
    assert_eq!(copy_of(None, TOP, TOP, false), CopyOf::Nothing);
}

/// Leases and ranges of nothing: their owners' lists do not know them, so none is ever given
/// back. Every one is kept here too, so that no two have one address.
struct Parts(Vec<Arc<Lease>>, Vec<Arc<Range>>);

impl Parts {
    fn lease(&mut self, gpu: u64, len: u64, n: usize) -> Arc<Lease> {
        let lease = Arc::new(Lease {
            slab: n as u64,
            at: 0,
            len,
            resource: buffer(n),
            gpu,
        });
        self.0.push(lease.clone());
        lease
    }

    fn range(&mut self, at: u64) -> Arc<Range> {
        let range = Arc::new(Range {
            at,
            len: 256,
            triangles: 1,
            array: false,
            submitted: None,
            span: None,
        });
        self.1.push(range.clone());
        range
    }
}

impl Drop for Parts {
    fn drop(&mut self) {
        self.0.drain(..).for_each(std::mem::forget);
        self.1.drain(..).for_each(std::mem::forget);
    }
}

/// What `live` says and holds: the entries, the leases and the ranges in order, the buffers.
type Said = (Vec<(u64, u64, u32)>, Vec<usize>, Vec<usize>, BTreeSet<usize>);

fn said(live: &Live) -> Said {
    assert_eq!(live.table.len(), live.offsets.len() * 2);
    let entries = live.table.chunks(2).zip(&live.offsets).map(|(e, &at)| (e[0], e[1], at)).collect();
    let pages = &live.holds.pages;
    let leases = pages.iter().flat_map(|p| &p.leases).map(|l| Arc::as_ptr(l) as usize).collect();
    let ranges = live.ranges.iter().flat_map(|p| p.iter()).map(|r| Arc::as_ptr(r) as usize).collect();
    let buffers = pages.iter().flat_map(|p| &p.buffers).map(|b| b.as_raw() as usize).collect();
    (entries, leases, ranges, buffers)
}

fn dice(mut seed: u64) -> impl FnMut(u64) -> u64 {
    move |n| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    }
}

/// The table made again by pages is the one made from every structure, in what it says and in
/// what it holds, whatever was built, copied, compacted, moved and released before.
#[test]
fn the_table_by_pages_is_the_whole_table() {
    for (seed, places) in [(3, 24u64), (0x9E37_79B9, 400), (77, 3_000)] {
        let mut below = dice(seed);
        let mut parts = Parts(Vec::new(), Vec::new());
        let mut map = Some(Structures::default());
        let mut kept = KeptLive::NONE;
        let mut before: Option<Arc<Live>> = None;
        let (mut shared, mut moved, mut same) = (0, 0, 0);
        for step in 0..3_000u64 {
            for _ in 0..below(6) {
                // Blocks and streamed memory far apart, and the first and last names of a page.
                let name = |k: u64| match k % 4 {
                    0 => 0x10_0000_0000 + k * 0x1_0100,
                    1 => 0x7f00_0000_0000 + k * 0x3f_ff00,
                    2 => ((k + 1) << LIVE_PAGE_SHIFT) - 256 * (k / 4 % 2),
                    _ => 0x400 * k,
                };
                let at = name(below(places));
                let m = map.as_mut().unwrap();
                match below(12) {
                    // A build or a rehydrate, now and then of a top level.
                    0..=4 => {
                        let n = below(20) as usize;
                        let mut s = structure(below(8) == 0, at, buffer(n));
                        if below(2) == 0 {
                            let lease = parts.lease(0x9000_0000 + step * 0x1000 + below(16), 4096, n);
                            s.gpu = lease.gpu;
                            s.lease = Some(lease);
                        }
                        if below(5) != 0 {
                            s.range = Some(parts.range(below(1 << 30)));
                        }
                        put(m, at, s);
                    }
                    // A copy of one, whole or compacted, over whatever stands there.
                    5..=6 => {
                        let from = name(below(places));
                        if let Some((top, range)) = m.get(&from).map(|s| (s.top, s.range.clone())) {
                            let mut s = structure(top, at, buffer(below(20) as usize));
                            s.range = range;
                            s.size = 256 << below(5);
                            put(m, at, s);
                        }
                    }
                    // Built again in its place: the instance pass reads the same, the range of
                    // the slab is another.
                    7 => {
                        if let Some(old) = m.get(&at).filter(|s| s.lease.is_some()) {
                            let mut s = structure(old.top, old.gpu, old.resource.clone());
                            s.range = old.range.clone();
                            s.lease = Some(parts.lease(old.gpu, 4096, 0));
                            put(m, at, s);
                            same += 1;
                        }
                    }
                    // Compacted by the layer: another place under the same name.
                    8 => {
                        if let Some(source) = m.get(&at).and_then(|s| s.lease.as_ref()).map(Arc::downgrade) {
                            let n = below(20) as usize;
                            let to = parts.lease(0xA000_0000 + step * 0x1000 + below(16), 1024, n);
                            moved += u32::from(shrink::compact_for_test(m, at, source, to));
                        }
                    }
                    // One ends, or all in a run of memory.
                    9..=10 => drop(gone(m, at)),
                    _ => {
                        let names: Vec<u64> = m.range(at..at + 0x80_0000).map(|(&a, _)| a).collect();
                        names.into_iter().for_each(|a| drop(gone(m, a)));
                    }
                }
            }
            // (`JAXE_TURNS=live-pages`, as `crate::turns` runs this test: read by pages and whole in turn.)
            crate::turns::frame();
            // Not every change is followed by a top level's build.
            if below(3) == 0 {
                continue;
            }
            let paged = live_of(&mut kept, &mut map, true);
            // (The pages noted stay noted: the other table takes them when a count calls for one.)
            let noted = map.as_ref().unwrap().changed.clone();
            let whole = live_of(&mut KeptLive::NONE, &mut map, false);
            map.as_mut().unwrap().changed = noted;
            let (by_pages, all) = (said(&paged), said(&whole));
            assert_eq!(by_pages.0, all.0, "what the pass reads, step {step}");
            let again = before.as_ref().is_none_or(|b| !Arc::ptr_eq(b, &paged));
            if again {
                assert_eq!(by_pages, all, "what a top level holds, step {step}");
                let kept: BTreeSet<usize> = before
                    .iter()
                    .flat_map(|b| b.holds.pages.iter())
                    .map(|p| Arc::as_ptr(p) as usize)
                    .collect();
                shared += paged.holds.pages.iter().filter(|p| kept.contains(&(Arc::as_ptr(p) as usize))).count();
            }
            before = Some(paged);
        }
        assert!(shared > 1_000 && moved > 20 && same > 20, "{shared} pages kept, {moved} moved, {same} the same");
    }
}

/// Only what is named in a page that changed is read again.
#[test]
fn a_page_with_no_change_is_not_read_again() {
    let name = |page: u64| (page << LIVE_PAGE_SHIFT) + 256;
    let mut map = Some(Structures::default());
    let mut kept = KeptLive::NONE;
    for page in [1, 2, 9] {
        put(map.as_mut().unwrap(), name(page), structure(false, name(page), buffer(1)));
    }
    let first = live_of(&mut kept, &mut map, true);
    put(map.as_mut().unwrap(), name(2), structure(false, 0x9900, buffer(2)));
    let second = live_of(&mut kept, &mut map, true);
    let same: Vec<bool> = first
        .holds
        .pages
        .iter()
        .zip(&second.holds.pages)
        .map(|(a, b)| Arc::ptr_eq(a, b))
        .collect();
    assert_eq!(same, [true, false, true]);
    assert_eq!(second.table, [name(1), name(1), name(2), 0x9900, name(9), name(9)]);
    // A top level changes nothing; the last one of a page takes it along.
    put(map.as_mut().unwrap(), name(5), structure(true, name(5), buffer(1)));
    assert!(map.as_ref().unwrap().changed.is_empty());
    gone(map.as_mut().unwrap(), name(1));
    gone(map.as_mut().unwrap(), name(5));
    let third = live_of(&mut kept, &mut map, true);
    assert_eq!((third.holds.pages.len(), third.offsets.len()), (2, 2));
    assert!(Arc::ptr_eq(&third.holds.pages[1], &second.holds.pages[2]));
}

#[test]
#[ignore = "a measurement: run in an optimized build with --ignored --nocapture"]
fn cost_of_the_table_by_pages_and_whole() {
    for count in [2_000u64, 12_000] {
        for changes in [4u64, 32, 200] {
            let mut below = dice(5);
            let mut parts = Parts(Vec::new(), Vec::new());
            let mut spent = [Vec::new(), Vec::new()];
            for (k, by_pages) in [false, true, true, false].into_iter().enumerate() {
                let mut map = Some(Structures::default());
                let mut kept = KeptLive::NONE;
                let mut build = |map: &mut Option<Structures>, k: u64| {
                    let at = 0x7f00_0000_0000 + k * 0x2_0000;
                    let mut s = structure(false, at, buffer((k % 20) as usize));
                    s.lease = Some(parts.lease(at, 4096, 1));
                    s.range = Some(parts.range(k));
                    put(map.as_mut().unwrap(), at, s);
                };
                (0..count).for_each(|k| build(&mut map, k));
                live_of(&mut kept, &mut map, by_pages);
                // (what the top levels of the last frames hold)
                let mut held = std::collections::VecDeque::new();
                for _ in 0..200 {
                    // Streamed in runs, as a world passes by.
                    let from = below(count);
                    (0..changes).for_each(|k| build(&mut map, (from + k) % count));
                    let start = std::time::Instant::now();
                    held.push_back(live_of(&mut kept, &mut map, by_pages));
                    if held.len() > 3 {
                        drop(held.pop_front());
                    }
                    spent[usize::from(by_pages)].push(start.elapsed().as_nanos() as u64);
                }
                let _ = k;
            }
            let [whole, pages] = spent.map(|mut ns| {
                ns.sort_unstable();
                [ns[ns.len() / 2], ns[ns.len() * 99 / 100]].map(|n| n as f64 / 1000.0)
            });
            println!(
                "{count} bottom levels, {changes} changed: whole {:.1} us (99th {:.1}), by pages {:.1} us (99th {:.1})",
                whole[0], whole[1], pages[0], pages[1]
            );
        }
    }
}
