//! Compact immutable prebuilds in two phases. Both the build and
//! the compact copy must have executed, completed and ceased to be replayable.
//! The original remains visible until then, including to newly recorded TLASes.
//!
//! A prebuilt structure came compact out of the title's file and is built in full here, so it
//! stands at its full size for as long as it lives. A compacted one is the same structure to every
//! ray. By itself this runs on RX 6000 cards of 4 to 12 GB ([`crate::cardmem::radeon`]);
//! `JAXE_RT_COMPACT` says it for any card ([`on`]).
use super::*;
use std::collections::VecDeque;
use std::sync::Weak;
use std::time::{Duration, Instant};

const MAX_PENDING: usize = 4096;
const MAX_BATCH: u64 = 4 << 20;
const MAX_DUPLICATE: u64 = 16 << 20;
/// The least room under the layer's target that copies are made with.
const ROOM: u64 = 32 << 20;
/// With `JAXE_RT_COMPACT=1` this much under the budget is as good: a small card stays at its
/// target, which textures fill, and what stands twice is at most [`MAX_DUPLICATE`].
const ROOM_IN_BUDGET: u64 = 256 << 20;
static REPORTED: AtomicBool = AtomicBool::new(false);
/// Structures compacted, their bytes before and after, and of them those a compute queue copied
/// and those that were built on the other kind of queue.
static DONE: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// `JAXE_RT_COMPACT`: `1` compacts prebuilt structures on every card, `0` on none; unset where the
/// launcher's tuning has it. Clancy (ka1qux) has them compacted on every card but the RX 9000,
/// some 300 MB less on an RX 7800 XT: on an RX 9000 the card once stopped in these copies, made
/// while the build was still running on the other queue, and no such card has tried them since
/// they wait for it. They do here ([`step`]). LarpCity leaves them off on the RTX 50 too, for a
/// loss with an earlier form.
fn asked() -> Option<bool> {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = parse(std::env::var("JAXE_RT_COMPACT").ok().as_deref());
        if let Some(on) = asked {
            tracing::info!(on, "host ray tracing: compaction of prebuilt structures (JAXE_RT_COMPACT)");
        }
        asked
    })
}

fn parse(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// Whether prebuilt structures are compacted.
pub(super) fn on() -> bool {
    wanted(asked(), crate::host::on_wine(), crate::cardmem::radeon::tuning().compact_rt)
}

/// Never under Wine: vkd3d-proton faulted on compacted structures on an NVIDIA card (LarpCity).
fn wanted(asked: Option<bool>, wine: bool, tuned: bool) -> bool {
    !wine && asked.unwrap_or(tuned)
}

/// Whether the card has room for structures that stand twice for a while.
pub(super) fn room() -> bool {
    has_room(asked() == Some(true), crate::cardmem::room().1, crate::cardmem::room_in_budget())
}

fn has_room(asked: bool, under_target: Option<u64>, in_budget: Option<u64>) -> bool {
    under_target.is_none_or(|n| n >= ROOM) || asked && in_budget.is_some_and(|n| n >= ROOM_IN_BUDGET)
}

/// What came of it, every 10 s while there is more.
fn say() {
    static SAID: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
    let [done, before, after, on_compute, across] = DONE.each_ref().map(|n| n.load(Ordering::Relaxed));
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if done == 0 || said.is_some_and(|(at, n)| n == done || at.elapsed() < Duration::from_secs(10)) {
        return;
    }
    *said = Some((Instant::now(), done));
    drop(said);
    let (leased, held) = {
        let s = slabs();
        (s.leased, s.by_id.values().map(|b| b.len).sum::<u64>())
    };
    tracing::info!(
        structures = done,
        before_mib = before >> 20,
        after_mib = after >> 20,
        copied_on_compute = on_compute,
        built_on_the_other_queue = across,
        prebuilt_now_mib = leased >> 20,
        buffers_now_mib = held >> 20,
        "host ray tracing: prebuilt structures compacted, since the start"
    );
}

pub(super) fn prepare(j: &mut Job) {
    if eligible(j) {
        j.shrink = true;
        j.flags |= ALLOW_COMPACTION;
    }
}

fn eligible(j: &Job) -> bool {
    !j.top
        && j.count != 0
        && j.flags & (PERFORM_UPDATE | ALLOW_UPDATE | ALLOW_COMPACTION) == 0
        && j.posts.is_empty()
        && j.block.is_none()
}

/// Whether `list` is one for a compute queue: an RX 9000 was lost there in such copies (Clancy,
/// 18ac0d63).
fn on_compute(list: &ID3D12GraphicsCommandList) -> bool {
    // SAFETY: a plain query of a live list.
    unsafe { list.GetType() == D3D12_COMMAND_LIST_TYPE_COMPUTE }
}

/// What a copy has to wait for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    /// The build of what it reads, before it is recorded.
    Build,
    /// The copy itself, before anything names the place it writes.
    Copy,
}

/// Whether what `fence` stands for is over ([`Fence::ready`]). The tests take one of the waits
/// out to see that they would notice (`order_tests`).
fn over(wait: Wait, fence: &Fence, finished: u64) -> Option<bool> {
    #[cfg(test)]
    if order_tests::taken_out(wait) {
        return Some(true);
    }
    let _ = wait;
    fence.ready(finished)
}

pub(super) struct Candidate {
    name: u64,
    source: Weak<Lease>,
    slot: (Arc<PostBuild>, u32),
}

impl Candidate {
    pub(super) fn new(name: u64, source: &Arc<Lease>, slot: (Arc<PostBuild>, u32)) -> Self {
        Self {
            name,
            source: Arc::downgrade(source),
            slot,
        }
    }
}

#[derive(Clone)]
struct Fence {
    last: Arc<AtomicU64>,
    recording: Weak<()>,
}

impl Fence {
    fn new(l: &HostList) -> Self {
        let alive = Arc::new(());
        let recording = Arc::downgrade(&alive);
        let last = Arc::new(AtomicU64::new(0));
        let stamp = last.clone();
        l.defer_host(move || {
            let _keep = &alive;
            stamp.fetch_max(crate::host::started(), Ordering::Release);
        });
        Self { last, recording }
    }

    // None means pending. Some(false) is a discarded list.
    fn ready(&self, finished: u64) -> Option<bool> {
        if self.recording.upgrade().is_some() {
            return None;
        }
        let n = self.last.load(Ordering::Acquire);
        (n <= finished).then_some(n != 0)
    }
}

struct Pending {
    name: u64,
    source: Weak<Lease>,
    target: Arc<Lease>,
    bytes: u64,
    fence: Fence,
    /// A compute queue copies it, and the other kind of queue built it.
    queues: [bool; 2],
}

/// The builds to look at, each with what it waits for and whether a compute queue runs it.
static BUILDS: Mutex<VecDeque<(Fence, bool, Candidate)>> = Mutex::new(VecDeque::new());
static COPIES: Mutex<Vec<Pending>> = Mutex::new(Vec::new());
static FRAME: AtomicU64 = AtomicU64::new(u64::MAX);

pub(super) fn enqueue(l: &HostList, candidates: Vec<Candidate>) {
    let (fence, compute) = (Fence::new(l), on_compute(&l.list));
    let mut q = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    let room = MAX_PENDING.saturating_sub(q.len());
    q.extend(
        candidates
            .into_iter()
            .take(room)
            .map(|c| (fence.clone(), compute, c)),
    );
}

fn matches_source<T>(current: Option<&Arc<T>>, expected: &Weak<T>) -> bool {
    current.is_some_and(|s| std::ptr::eq(Arc::as_ptr(s), expected.as_ptr()))
}

/// Gives the structure its compacted place in `m`: the bytes saved, `None` where it is another by now.
fn published(m: &mut Structures, p: &Pending) -> Option<u64> {
    let mut saved = 0;
    // Existing top levels keep their leases. Only subsequent instance
    // tables resolve the new address. The position range is unchanged.
    m.change(p.name, |s| {
        if !matches_source(s.lease.as_ref(), &p.source) || s.top || s.size <= p.bytes {
            return false;
        }
        saved = s.size - p.bytes;
        s.size = p.bytes;
        s.gpu = p.target.gpu;
        s.resource = p.target.resource.clone();
        s.lease = Some(p.target.clone());
        true
    })
    .then_some(saved)
}

/// What [`step`] does with a compaction the card has run, in `m`.
#[cfg(test)]
pub(super) fn compact_for_test(m: &mut Structures, name: u64, source: Weak<Lease>, target: Arc<Lease>) -> bool {
    let bytes = target.len;
    let fence = Fence {
        recording: Weak::new(),
        last: Arc::new(AtomicU64::new(1)),
    };
    published(m, &Pending { name, source, target, bytes, fence, queues: [false; 2] }).is_some()
}

fn publish(p: &Pending) {
    let mut table = map();
    let Some(saved) = table.as_mut().and_then(|m| published(m, p)) else {
        return;
    };
    drop(table);
    let [on_compute, across] = p.queues.map(u64::from);
    for (n, by) in DONE.iter().zip([1, p.bytes + saved, p.bytes, on_compute, across]) {
        n.fetch_add(by, Ordering::Relaxed);
    }
    if !REPORTED.swap(true, Ordering::Relaxed) {
        tracing::info!(
            saved,
            "host ray tracing: first compact prebuilt structure published (bytes reduced)"
        );
    }
}

fn useful(full: u64, compact: u64, room: u64) -> bool {
    full <= MAX_BATCH && compact > 0 && compact <= room && full.saturating_sub(compact) >= 4096
}

pub(super) fn step(l: &HostList, cmd: &ID3D12GraphicsCommandList4) {
    let frame = crate::frame::current();
    if FRAME.load(Ordering::Relaxed) == frame || FRAME.swap(frame, Ordering::Relaxed) == frame {
        return;
    }
    let finished = crate::host::finished();
    let mut copies = COPIES.lock().unwrap_or_else(|e| e.into_inner());
    copies.retain(|p| match over(Wait::Copy, &p.fence, finished) {
        None => true,
        Some(ran) => {
            if ran {
                publish(p);
            }
            false
        }
    });
    let pending: u64 = copies.iter().map(|p| p.target.len).sum();
    let mut room = MAX_BATCH.min(MAX_DUPLICATE.saturating_sub(pending));
    say();
    if !self::room() {
        // Release private readback references and allow in-place rebuilds.
        // Submitted lists independently hold their own post-build buffers.
        BUILDS.lock().unwrap_or_else(|e| e.into_inner()).clear();
        return;
    }
    if room < 4096 {
        return;
    }
    let mut work = Vec::new();
    {
        let mut builds = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..builds.len().min(96) {
            let Some((fence, compute, c)) = builds.pop_front() else {
                break;
            };
            match over(Wait::Build, &fence, finished) {
                None => builds.push_back((fence, compute, c)),
                Some(true) => work.push((compute, c)),
                Some(false) => {}
            }
            if work.len() == 24 {
                break;
            }
        }
    }
    let mut fence = None;
    let compute = !work.is_empty() && on_compute(cmd);
    for (built_on_compute, c) in work {
        let Some(old) = c.source.upgrade() else {
            continue;
        };
        let bytes = Structure::qword(&c.slot);
        #[cfg(test)]
        let bytes = order_tests::size_of(old.len, bytes);
        if !useful(old.len, bytes, room) {
            continue;
        }
        let current = map();
        let lease = current
            .as_ref()
            .and_then(|m| m.get(&c.name))
            .and_then(|s| s.lease.as_ref());
        if !matches_source(lease, &c.source) {
            continue;
        }
        drop(current);
        let Some(new) = Lease::take(bytes).map(Arc::new) else {
            break;
        };
        let stamp = fence.get_or_insert_with(|| {
            l.note_gpu_work();
            // SAFETY: the command list is recording and supports ray tracing.
            unsafe { cmd.ResourceBarrier(&[uav_barrier()]) };
            Fence::new(l)
        });
        room -= new.len;
        l.hold(Box::new(old.clone()));
        l.hold(Box::new(new.clone()));
        // SAFETY: the completed immutable build supplied this size. The
        // list retains both non-overlapping ranges throughout every replay.
        unsafe {
            crate::cardmarks::pass(l, "layer: RT structure made compact");
            cmd.CopyRaytracingAccelerationStructure(
                new.gpu,
                old.gpu,
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT,
            );
        }
        copies.push(Pending {
            name: c.name,
            source: c.source,
            target: new,
            bytes,
            fence: stamp.clone(),
            queues: [compute, compute != built_on_compute],
        });
    }
    if fence.is_some() {
        // SAFETY: the compact writes above precede all later readers.
        unsafe { cmd.ResourceBarrier(&[uav_barrier()]) };
    }
}

#[cfg(test)]
mod order_tests;

#[test]
fn the_switch_says_it_for_any_card_and_the_tuning_where_it_is_unset() {
    let on = |value, tuned| wanted(parse(value), false, tuned);
    for tuned in [false, true] {
        assert!(on(Some(" 1 "), tuned) && !on(Some("off"), tuned));
        for unset in [None, Some(""), Some("2")] {
            assert_eq!(on(unset, tuned), tuned);
        }
        assert!(!wanted(Some(true), true, tuned), "never under Wine");
    }
}

/// Textures fill a card of 8 GB up to its target and no further: that is where the structures'
/// memory is wanted most, and where without the switch none is compacted.
#[test]
fn a_small_card_at_its_target_has_room_where_it_was_asked_for() {
    const MIB: u64 = 1 << 20;
    let (budget, target) = (7168 * MIB, 6300 * MIB);
    let at = |asked, used: u64| has_room(asked, Some(target.saturating_sub(used)), Some(budget.saturating_sub(used)));
    assert!(at(true, target) && !at(false, target));
    // With room under the target both do, close to the budget neither.
    for asked in [false, true] {
        assert!(at(asked, target - 32 * MIB) && !at(asked, budget - 255 * MIB));
        assert!(has_room(asked, None, None), "no figures: nothing is bounded");
    }
    const { assert!(ROOM_IN_BUDGET >= MAX_DUPLICATE + (64 << 20)) };
}

#[test]
fn abandoned_replayed_and_replaced_structures_are_never_published_early() {
    let owner = Arc::new(());
    let f = Fence {
        recording: Arc::downgrade(&owner),
        last: Arc::new(AtomicU64::new(0)),
    };
    assert_eq!(f.ready(10), None);
    drop(owner);
    assert_eq!(f.ready(10), Some(false));
    f.last.store(12, Ordering::Release);
    assert_eq!(f.ready(11), None);
    assert_eq!(f.ready(12), Some(true));
    let old = Arc::new(1);
    let id = Arc::downgrade(&old);
    assert!(matches_source(Some(&old), &id));
    assert!(!matches_source(Some(&Arc::new(1)), &id));
    assert!(!matches_source(None, &id));
    assert!(useful(16384, 8192, 8192));
    for size in [0, 8193, u64::MAX] {
        assert!(!useful(16384, size, 8192));
    }
    let mut job = static_job();
    assert!(eligible(&job));
    let mut same = static_job();
    prepare(&mut same);
    prepare(&mut job);
    assert!(duplicate_static(&job, &same));
    job = static_job();
    for flag in [ALLOW_UPDATE, PERFORM_UPDATE, ALLOW_COMPACTION] {
        job.flags = flag;
        assert!(!eligible(&job));
    }
    job.flags = 0;
    job.top = true;
    assert!(!eligible(&job));
}

#[test]
#[ignore = "isolated D3D12 ray tracing adapter"]
fn immutable_build_moves_after_both_lists_retire_and_old_table_keeps_original() {
    let host = host().unwrap();
    let ready = make_ready().unwrap();
    let mut job = static_job();
    let dest = job.dest;
    let mut points = Vec::<f32>::new();
    for i in 0..4096 {
        let x = (i % 64) as f32;
        let y = (i / 64) as f32;
        points.extend([x, y, 0., x + 0.5, y, 0., x, y + 0.5, 0.]);
    }
    let (vertices, data) = host
        .upload_buffer(crate::hostmem::Pool::RayTracing, (points.len() * 4) as u64)
        .unwrap();
    // SAFETY: fresh upload of exactly the input length, held until execute returns.
    unsafe {
        std::ptr::copy_nonoverlapping(points.as_ptr(), data.cast(), points.len());
        let t = &mut job.geometries[0].Anonymous.Triangles;
        t.VertexCount = (points.len() / 3) as u32;
        t.VertexFormat = DXGI_FORMAT_R32G32B32_FLOAT;
        t.VertexBuffer.StartAddress = vertices.GetGPUVirtualAddress();
        t.VertexBuffer.StrideInBytes = 12;
    }
    assert!(eligible(&job));
    prepare(&mut job);
    assert!(job.shrink && job.flags & ALLOW_COMPACTION != 0);
    size_job(&ready, &mut job);
    let list = host.new_list().unwrap();
    record_jobs(&ready, &list, vec![job], true);
    list.close();
    host.execute(&[&list]);
    let old = map().as_ref().unwrap()[&dest].lease.clone().unwrap();
    let old_table = live();
    let run = || {
        FRAME.store(u64::MAX, Ordering::Relaxed);
        let copy = host.new_list().unwrap();
        step(&copy, &copy.list.cast().unwrap());
        copy.close();
        host.execute(&[&copy]);
        copy
    };
    drop(run());
    assert!(COPIES.lock().unwrap().is_empty());
    drop(list);
    let copy = run();
    assert_eq!(COPIES.lock().unwrap().len(), 1);
    assert_eq!(map().as_ref().unwrap()[&dest].gpu, old.gpu);
    drop(copy);
    drop(run());
    let new = map().as_ref().unwrap()[&dest].lease.clone().unwrap();
    eprintln!("BLAS {} -> {} bytes", old.len, new.len);
    assert_ne!(old.gpu, new.gpu);
    assert!(new.len < old.len);
    assert!(!Arc::ptr_eq(&old_table, &live()));
    assert!(Arc::strong_count(&old) >= 2);
    // SAFETY: device health query after the synchronous submissions.
    unsafe { ready.device.GetDeviceRemovedReason() }.unwrap();
    gone(map().as_mut().unwrap(), dest);
}
