//! What rays find at a top level before the title's first build of it.
//!
//! The title's lists are recorded side by side: one that traces a top level may
//! be recorded before the one that builds it, though the title submits the
//! build first. On the console the dispatch reads the address when it runs, and
//! by then the build has run. A top level is built in place at the address its
//! view names ([`super::placed`]), so the same holds here once the dispatch is
//! given that address ([`super::structure`]).
//!
//! That leaves the address the card reaches before any build. D3D12 may only
//! trace a structure there, and tracing what is none may lose the card. The title
//! asks for each of its top levels as a block of its own ([`super::block`]), so
//! an empty top level of ours is built at the start of every block, once, ahead
//! of the lists of the first submission after the block is made
//! (`Host::submit`), on the graphics queue, which the compute queue's lists go
//! behind from then on. The title has the address only once [`super::block`]
//! returns: each list that builds or traces there is submitted then or later. So
//! the empty one never lies over a build of the title's.
//!
//! It stands until the first build there is recorded ([`super::Structures`]
//! keeps the names). From then on the record says what the address holds, and a
//! top level whose record has ended (a build refused, its memory given back) is
//! never traced through its address: its bottom levels may be gone.
//!
//! A Radeon keeps the older way, which leaves such a dispatch out, unless it is
//! asked for this one ([`on_for`]). Radeons were lost at a valid empty top level:
//! after a cold driver cache the title's builds come seconds late, and
//! 3592426e3e9142d8 (Primary_GatherVBuffer_WithFar) never ended on ours (vodka-rdna
//! lost 11 starts of 11 and none of 3 without these dispatches, LarpCity leaves
//! that program out, Bedrock tells of it too). Where the build is late the rays
//! find an empty one here as well. Our replacement of that program is newer and
//! reads a hit only after a hit, but nobody has shown that it ends.
//!
//! (After Bedrock 420813b, `rt/fresh.rs`, GPL-3.0-or-later.)

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::host::HostList;
use crate::sparse::{Span, Sparse};

/// Whether a dispatch recorded before the first build of the top level it traces gets the address
/// that build will have. Off, it gets our empty one, or is left out on a Radeon, as before.
/// `JAXE_RT_BUILD_ORDER` says 1 or 0, and with neither it is on for every card but a Radeon.
/// `JAXE_DROP_UNBUILT_RT=1` leaves the dispatch out on every card, as ever
/// ([`super::drop_unbuilt`]).
fn on_for(amd: bool, order: Option<&str>, drop: Option<&str>) -> bool {
    let on = match order.map(str::trim) {
        Some("0" | "off" | "false") => false,
        Some("1" | "on" | "true") => true,
        _ => !amd,
    };
    on && !super::drop_unbuilt_for(false, drop)
}

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let set = ["JAXE_RT_BUILD_ORDER", "JAXE_DROP_UNBUILT_RT"].map(|name| std::env::var(name).ok());
        let amd = jaxe_shader::emit::host_is_amd_vendor();
        let on = on_for(amd, set[0].as_deref(), set[1].as_deref());
        tracing::info!(on, "rays that are recorded ahead of the first build they trace wait for it on the card (JAXE_RT_BUILD_ORDER)");
        on
    })
}

/// The empty top level at the start of a block. The block, the heap slots that show its address
/// and the lists that were given it before a build was known hold it: its bytes stay mapped, and
/// its address no other buffer's, for as long as rays may be sent there.
pub(crate) struct Fresh {
    pub(super) resource: ID3D12Resource,
    at: u64,
    /// The memory of its bytes, in a reserved block.
    pub(super) span: Option<Arc<Span>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Fresh {}
// SAFETY: as above.
unsafe impl Sync for Fresh {}

impl Fresh {
    /// `list` keeps it until it is reset.
    pub(super) fn keep(self: &Arc<Self>, list: &HostList) {
        if list.first(Arc::as_ptr(self) as usize) {
            list.hold(Box::new(self.clone()));
        }
    }
}

/// What the builds of some top levels need, by the levels' names: of those a list was given the
/// address of before a first build was recorded, for as long as such a list may still be
/// submitted. A list keeps what it traces, but these lists cannot know it when they are recorded.
pub(super) struct Awaited<T>(Mutex<BTreeMap<u64, (usize, Option<T>)>>);

/// One such list's claim.
pub(super) struct Claim<T: 'static> {
    all: &'static Awaited<T>,
    name: u64,
}

impl<T: Clone> Awaited<T> {
    pub(super) const fn new() -> Self {
        Awaited(Mutex::new(BTreeMap::new()))
    }

    fn all(&self) -> MutexGuard<'_, BTreeMap<u64, (usize, Option<T>)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A list is recorded that will trace the top level `name`.
    pub(super) fn claim(&'static self, name: u64) -> Claim<T> {
        self.all().entry(name).or_insert((0, None)).0 += 1;
        Claim { all: self, name }
    }

    /// Whether such a list waits for `name`: its builds are to be told of ([`Self::submitted`]).
    pub(super) fn awaits(&self, name: u64) -> bool {
        self.all().contains_key(&name)
    }

    /// The list that builds `name` is submitted, `needs` is what the build needs. The one of
    /// before is replaced: what is submitted from here on runs behind this build.
    pub(super) fn submitted(&self, name: u64, needs: &T) {
        let old = self.all().get_mut(&name).and_then(|(_, now)| now.replace(needs.clone()));
        drop(old);
    }
}

impl<T: Clone> Claim<T> {
    /// What the newest build submitted so far needs, `None` where none was.
    pub(super) fn now(&self) -> Option<T> {
        self.all.all().get(&self.name).and_then(|(_, now)| now.clone())
    }
}

impl<T> Drop for Claim<T> {
    fn drop(&mut self) {
        let mut all = self.all.0.lock().unwrap_or_else(|e| e.into_inner());
        let last = all.get_mut(&self.name).is_some_and(|(lists, _)| {
            *lists -= 1;
            *lists == 0
        });
        let old = last.then(|| all.remove(&self.name));
        // (what it held goes without the lock)
        drop(all);
        drop(old);
    }
}

/// Those to be built ahead of the next submission's lists.
struct Queue<T> {
    any: AtomicBool,
    waiting: Mutex<Vec<T>>,
}

impl<T> Queue<T> {
    const fn new() -> Self {
        Queue { any: AtomicBool::new(false), waiting: Mutex::new(Vec::new()) }
    }

    fn waiting(&self) -> MutexGuard<'_, Vec<T>> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn put(&self, one: T) {
        let mut waiting = self.waiting();
        waiting.push(one);
        self.any.store(true, Ordering::Release);
    }

    /// Each is taken once. No lock where there is none, as at nearly every submission.
    fn take(&self) -> Vec<T> {
        if !self.any.load(Ordering::Acquire) {
            return Vec::new();
        }
        let mut waiting = self.waiting();
        self.any.store(false, Ordering::Relaxed);
        std::mem::take(&mut *waiting)
    }
}

static QUEUE: Queue<Arc<Fresh>> = Queue::new();

/// The empty top level, of `len` bytes, of a block just made (`resource`, `width` bytes at `at`),
/// before the title is told the address. `None` where the block is too small for one or has no
/// memory now: rays sent there before a build is recorded are given what they were given before.
pub(super) fn begin(
    len: u64,
    resource: &ID3D12Resource,
    sparse: Option<&Arc<Sparse>>,
    at: u64,
    width: u64,
) -> Option<Arc<Fresh>> {
    if !on() || len == 0 || width < len {
        return None;
    }
    let span = match sparse {
        Some(sparse) => Some(Arc::new(sparse.span(0, len)?)),
        None => None,
    };
    let fresh = Arc::new(Fresh { resource: resource.clone(), at, span });
    QUEUE.put(fresh.clone());
    Some(fresh)
}

/// Those that go ahead of the submission being prepared. To be taken before the memory of its
/// lists is mapped (`crate::sparse::send`): theirs is mapped with it, or was before.
pub(crate) fn take() -> Vec<Arc<Fresh>> {
    QUEUE.take()
}

/// What an empty top level is built from.
pub(super) fn inputs() -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        ..Default::default()
    }
}

/// Builds each of `fresh` on `list`, an open list of the layer's that holds nothing else.
pub(crate) fn record(list: &ID3D12GraphicsCommandList, fresh: &[Arc<Fresh>]) -> windows::core::Result<()> {
    let Some(ready) = super::made() else { return Ok(()) };
    let list = list.cast::<ID3D12GraphicsCommandList4>()?;
    let wait = [super::uav_barrier()];
    // SAFETY: an open list. The blocks and the scratch live until it has run; nothing else is in
    // the blocks yet, and each build waits for the one before it, whose scratch it takes.
    unsafe {
        list.ResourceBarrier(&wait);
        for one in fresh {
            list.BuildRaytracingAccelerationStructure(
                &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: one.at,
                    Inputs: inputs(),
                    SourceAccelerationStructureData: 0,
                    ScratchAccelerationStructureData: ready.empty_scratch.GetGPUVirtualAddress(),
                },
                None,
            );
            list.ResourceBarrier(&wait);
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{Block, Copies, Holds, Pass, Pool, READY, Ready, Remake, Shown, blocks, gone, heap_slots, map};
    use super::super::{array_in, map_tests, put, ranges, show, structure, tell_awaiting, top_asks};
    use super::{Awaited, Queue, begin, on_for};
    use crate::host::{stand_in, test_card};
    use crate::queues::{COMPUTE, GRAPHICS};
    use crate::shortcuts::{Cut, counted};
    use std::sync::Arc;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::core::Interface;

    #[test]
    fn the_order_of_the_card_decides_on_a_radeon_only_when_asked() {
        for amd in [false, true] {
            for unsaid in [None, Some(""), Some("auto")] {
                assert_eq!(on_for(amd, unsaid, None), !amd);
                assert_eq!(on_for(amd, unsaid, Some("0")), !amd);
            }
            for on in ["1", " on ", "true"] {
                assert!(on_for(amd, Some(on), None));
                assert!(!on_for(amd, Some(on), Some("1")));
            }
            for off in ["0", " off ", "false"] {
                assert!(!on_for(amd, Some(off), None));
            }
        }
    }

    /// The title's block of 4096 bytes, and its address.
    pub(in crate::rt) fn block() -> u64 {
        let resource = crate::heaps::stand_in::buffer();
        // SAFETY: a live stand-in.
        let at = unsafe { resource.GetGPUVirtualAddress() };
        let fresh = begin(256, &resource, None, at, 4096);
        blocks().by_gpu.insert(at, Block { resource, sparse: None, len: 4096, width: 4096, arena: false, fresh });
        at
    }

    /// The host side of rays, of stand-ins, with room for eight instances in a block.
    pub(in crate::rt) fn ready() {
        fn any<T: Interface>() -> T {
            // SAFETY: asked for nothing but its holders here.
            unsafe { test_card::stand_in(crate::heaps::stand_in::buffer().into_raw()) }
        }
        fn pass() -> Pass {
            Pass { root: any(), pso: any() }
        }
        let buffer = crate::heaps::stand_in::buffer;
        *ranges() = Some(Pool::new(1 << 20, None));
        top_asks().insert(1024, 8);
        let ready = Ready {
            device: any(),
            decode: pass(),
            positions: pass(),
            empty: buffer(),
            empty_len: 256,
            empty_scratch: buffer(),
            counts: buffer(),
            counts_data: 0,
            copies: Copies { _pool: buffer(), gpu: 0x1000_0000, triangles: pass(), copy: pass(), instances: pass() },
        };
        assert!(READY.set(Some(ready)).is_ok());
    }

    const GATHER: &str = "3592426e3e9142d8";

    fn cuts() -> [u64; 4] {
        [Cut::RaysUnbuilt, Cut::RaysEmpty, Cut::RaysAhead, Cut::RaysFirst].map(counted)
    }

    /// Where it is on, on a Radeon that is asked for it too: the dispatch is recorded with the address the title's
    /// build will write, with the instance array that build writes.
    #[test]
    fn rays_recorded_before_the_first_build_get_the_address_it_is_built_at() {
        if test_card::apart_with(&[("JAXE_CARD_TIMES", "0"), ("JAXE_RT_BUILD_ORDER", "1")]) {
            return;
        }
        jaxe_shader::emit::set_host_amd(true);
        let host = stand_in::install();
        ready();
        let (at, other) = (block(), block());
        let list = host.new_list().unwrap();
        let (gpu, array) = structure(&list, Some(at), GATHER, 0).expect("the dispatch is left out");
        assert_eq!((gpu, cuts()), (at, [0, 0, 1, 0]));
        let mut built = map_tests::structure(true, at, map_tests::buffer(1));
        built.range = array_in(at, 32, || 4096);
        let place = 0x1000_0000 + built.range.as_ref().unwrap().at;
        assert_eq!(array, place, "the build writes its instances elsewhere");
        put(map().get_or_insert_default(), at, built);
        assert_eq!(structure(&list, Some(at), GATHER, 0), Some((at, place)));
        // Its record ended, as where a build is refused: what stands at the address may name what is gone.
        gone(map().as_mut().unwrap(), at);
        assert_eq!(structure(&list, Some(at), GATHER, 0), None);
        assert_eq!(cuts(), [1, 0, 1, 0]);
        // A view that names nothing, and one that names an address in no block.
        let empty = structure(&list, None, GATHER, 0).unwrap().0;
        assert!(empty != at && empty != other);
        assert_eq!(structure(&list, Some(at - 0x1000_0000), GATHER, 0).unwrap().0, empty);
        assert_eq!(cuts(), [1, 1, 1, 0]);
        // As the list is submitted there is no build at the other one.
        assert_eq!(structure(&list, Some(other), GATHER, 0).unwrap().0, other);
        list.close();
        host.execute(&[&list]);
        assert_eq!(cuts(), [1, 1, 2, 2]);
    }

    /// A program may take its structure from a slot of the view heap: the slot shows the address from the start, and
    /// keeps what the first build holds once that has run.
    #[test]
    fn a_slot_shows_the_address_of_a_top_level_before_its_first_build() {
        if test_card::apart_with(&[("JAXE_CARD_TIMES", "0")]) {
            return;
        }
        stand_in::install();
        ready();
        let at = block();
        let slot = |ptr| D3D12_CPU_DESCRIPTOR_HANDLE { ptr };
        assert!(show(7, at, slot(0x70)).is_some());
        // Control: one of an address in no block shows our empty one.
        assert!(show(8, at - 0x1000_0000, slot(0x80)).is_some());
        let views = stand_in::structure_views();
        let [(0x70, shown), (0x80, empty)] = views[..] else { panic!("{views:x?}") };
        assert!(shown == at && empty != at);
        let holds = std::sync::Arc::new(Holds { pages: Vec::new() });
        let shown = Shown { resource: map_tests::buffer(1), gpu: at, span: None, holds: Some(holds) };
        drop(Remake { ticket: None, dest: at, shown: Some(shown) });
        let slots = heap_slots();
        let keeps = |handle| slots.as_ref().unwrap().by_handle[&handle].1.as_ref().unwrap().holds.is_some();
        assert!(keeps(7) && !keeps(8), "a slot does not keep what the build it shows holds");
        assert_eq!(stand_in::structure_views().len(), 2, "the slot is written again for nothing");
    }

    /// The submission of the build decides, not its recording: whether such rays find one, and which one's parts are
    /// kept for them where the title has recorded the next one by then.
    #[test]
    fn a_build_is_there_for_such_rays_from_its_submission_on() {
        if test_card::apart_with(&[("JAXE_CARD_TIMES", "0")]) {
            return;
        }
        let host = stand_in::install();
        ready();
        let at = block();
        let traces = || {
            let list = host.new_list().unwrap();
            assert_eq!(structure(&list, Some(at), GATHER, 0).unwrap().0, at);
            list
        };
        let lists = [traces(), traces()];
        let holds = [(); 2].map(|()| Arc::new(Holds { pages: Vec::new() }));
        let builds = holds.each_ref().map(|holds| {
            let list = host.new_list().unwrap();
            put(map().get_or_insert_default(), at, map_tests::structure(true, at, map_tests::buffer(1)));
            tell_awaiting(&list, at, || (map_tests::buffer(1), None, Some(holds.clone()), None, None));
            list
        });
        let submit = |list: &crate::host::HostList| {
            list.close();
            host.execute(&[list]);
        };
        submit(&lists[0]);
        assert_eq!(cuts(), [0, 0, 2, 1], "a build recorded and not submitted is not there");
        submit(&builds[0]);
        // What is kept for a submission is let go of once that is over, by a thread of the layer's. So the list looks
        // itself, behind the step that keeps it: what it sees then is what the card has while it runs the list.
        let kept = holds.each_ref().map(Arc::downgrade);
        let kept = move || kept.each_ref().map(std::sync::Weak::strong_count);
        let before = kept();
        static SEEN: std::sync::Mutex<Vec<[usize; 2]>> = std::sync::Mutex::new(Vec::new());
        let look = kept.clone();
        lists[1].defer_host(move || SEEN.lock().unwrap().push(look()));
        submit(&lists[1]);
        assert_eq!(cuts(), [0, 0, 2, 1]);
        let seen = std::mem::take(&mut *SEEN.lock().unwrap());
        assert_eq!(seen, [[before[0] + 1, before[1]]], "what the card traces is not what is kept");
        crate::host::wait_for_memory(std::time::Duration::from_secs(60));
        assert_eq!(kept(), before, "it is kept for longer than the submission");
        // Control: a list recorded behind the first build looks at the record, and claims nothing.
        assert_eq!(structure(&host.new_list().unwrap(), Some(at), GATHER, 0).unwrap().0, at);
        assert_eq!(cuts(), [0, 0, 2, 1]);
    }

    #[test]
    fn what_a_build_needs_is_held_only_while_a_list_waits_for_it() {
        static AWAITED: Awaited<Arc<()>> = Awaited::new();
        let needs = Arc::new(());
        AWAITED.submitted(1, &needs);
        assert!(!AWAITED.awaits(1) && Arc::strong_count(&needs) == 1);
        let claims = [AWAITED.claim(1), AWAITED.claim(1), AWAITED.claim(2)];
        AWAITED.submitted(1, &needs);
        let [a, b, c] = claims;
        assert!(a.now().is_some() && b.now().is_some() && c.now().is_none());
        drop(a);
        assert!(AWAITED.awaits(1) && b.now().is_some());
        drop(b);
        assert!(!AWAITED.awaits(1) && AWAITED.awaits(2));
        assert_eq!(Arc::strong_count(&needs), 1);
    }

    /// The default there.
    #[test]
    fn a_radeon_leaves_such_a_dispatch_out() {
        if test_card::apart_with(&[("JAXE_CARD_TIMES", "0")]) {
            return;
        }
        jaxe_shader::emit::set_host_amd(true);
        let host = stand_in::install();
        ready();
        let at = block();
        let list = host.new_list().unwrap();
        assert_eq!((structure(&list, Some(at), GATHER, 0), cuts()), (None, [1, 0, 0, 0]));
        assert!(super::take().is_empty());
    }

    /// The empty one is built on the graphics queue ahead of the first submission after the block is made, whichever
    /// queue that goes to, and once.
    #[test]
    fn a_block_begins_with_an_empty_top_level_ahead_of_the_next_submission() {
        if test_card::apart_with(&[("JAXE_CARD_TIMES", "0")]) {
            return;
        }
        let host = stand_in::install();
        ready();
        for queue in [GRAPHICS, COMPUTE] {
            let (made, calls) = (stand_in::builds().len(), stand_in::calls(GRAPHICS).len());
            let (a, b) = (block(), block());
            let submit = || {
                let list = host.new_list_for(crate::queues::allocator_kind(queue)).unwrap();
                list.close();
                let name = list.list.as_raw() as usize;
                host.execute_late(vec![crate::list::Detached::of(list)], vec![0], queue, [0; 2]);
                name
            };
            let title = submit();
            let built = stand_in::builds().split_off(made);
            let [(list, first, 0), (same, second, 0)] = built[..] else { panic!("{built:x?}") };
            assert_eq!((list, first, second), (same, a, b));
            let sent: Vec<usize> = stand_in::calls(GRAPHICS).split_off(calls).into_iter().flat_map(|c| c.1).collect();
            assert_eq!(sent.first(), Some(&list), "ahead of the title's");
            assert_eq!(sent.contains(&title), queue == GRAPHICS);
            submit();
            assert_eq!(stand_in::builds().len(), made + 2, "built again");
        }
    }

    #[test]
    fn each_is_taken_once_and_by_the_first_submission_after_it() {
        let queue = Queue::new();
        assert!(queue.take().is_empty());
        queue.put(1);
        queue.put(2);
        assert_eq!(queue.take(), [1, 2]);
        assert!(queue.take().is_empty());
        queue.put(3);
        assert_eq!(queue.take(), [3]);
    }

    /// The title learns the address after the empty one is in the queue: the submission of a list
    /// recorded with it finds it there, whichever threads made, recorded and submitted.
    #[test]
    fn a_list_that_names_the_address_never_goes_ahead_of_it() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static QUEUE: Queue<u64> = Queue::new();
        const BLOCKS: u64 = 20_000;
        // The newest address the title was told; what the submissions have built so far.
        let told = AtomicU64::new(0);
        let mut built = 0;
        std::thread::scope(|threads| {
            threads.spawn(|| {
                for at in 1..=BLOCKS {
                    QUEUE.put(at);
                    told.store(at, Ordering::Release);
                }
            });
            while built < BLOCKS {
                let traced = told.load(Ordering::Acquire);
                for at in QUEUE.take() {
                    assert_eq!(at, built + 1, "each once, in the order they were made");
                    built = at;
                }
                assert!(built >= traced, "a dispatch reaches {traced} with only {built} there");
            }
        });
    }
}
