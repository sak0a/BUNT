//! What a copy has to wait for, without a card ([`a_structure_is_copied_behind_its_build_and_named_behind_its_copy`])
//! and on one ([`rays_find_every_structure_while_others_are_copied_on_the_other_queue`]), each also with the waits
//! taken out, where it must fail.
use super::super::map_tests;
use super::*;
use crate::host::{HostList, stand_in, test_card};
use crate::queues::{COMPUTE, GRAPHICS, allocator_kind};

/// The wait the test does without: `build` or `copy` ([`Wait`]).
const WITHOUT: &str = "JAXE_TEST_WITHOUT";

/// From when on it does without.
static OUT: AtomicBool = AtomicBool::new(true);

pub(super) fn taken_out(wait: Wait) -> bool {
    static ASKED: OnceLock<Option<Wait>> = OnceLock::new();
    OUT.load(Ordering::Relaxed) && *ASKED.get_or_init(|| match std::env::var(WITHOUT).ok()?.as_str() {
        "build" => Some(Wait::Build),
        "copy" => Some(Wait::Copy),
        other => panic!("{WITHOUT}={other}"),
    }) == Some(wait)
}

/// The compacted sizes seen so far by the full ones.
static SIZES: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());

/// The compacted size `told` of a structure of `full` bytes, and before the card has written it the one that others of
/// these bytes had: without the wait for the build a copy is recorded ahead of it.
pub(super) fn size_of(full: u64, told: u64) -> u64 {
    let told = if told != 0 && full == SOFTWARE[0] {
        assert!(told <= full, "a structure's copy of {told} bytes would run over what lies behind it");
        SOFTWARE[1]
    } else {
        told
    };
    let mut sizes = SIZES.lock().unwrap();
    if told != 0 {
        sizes.insert(full, told);
    }
    if taken_out(Wait::Build) { sizes.get(&full).copied().unwrap_or(0) } else { told }
}

/// What the test `name` says with each of the waits taken out, in a process of its own. Each has to fail.
fn without_each(name: &str) -> [String; 2] {
    ["build", "copy"].map(|wait| {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--include-ignored", "--exact", name, "--nocapture"])
            .env(WITHOUT, wait)
            .output()
            .unwrap();
        let told = [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned()).concat();
        assert!(!out.status.success(), "the test passes without the wait for the {wait}, so it shows nothing:\n{told}");
        told
    })
}

/// A structure of a buffer that is no card's, on either queue, copied on either.
#[test]
fn a_structure_is_copied_behind_its_build_and_named_behind_its_copy() {
    if test_card::apart_with(&[("JAXE_CARD_TIMES", "0")]) {
        let told = without_each(std::thread::current().name().unwrap());
        assert!(told[0].contains("copied ahead of its build"), "{}", told[0]);
        assert!(told[1].contains("named ahead of its copy"), "{}", told[1]);
        return;
    }
    let host = stand_in::install();
    let slab = crate::heaps::stand_in::buffer();
    // SAFETY: a live stand-in.
    let gpu = unsafe { slab.GetGPUVirtualAddress() };
    slabs().by_id.insert(0, Slab { resource: slab, gpu, len: 1 << 20, free: Runs::new(1 << 20), used: 0 });
    let list = |queue| host.new_list_for(allocator_kind(queue)).unwrap();
    let send = |list: HostList, queue| {
        list.close();
        host.execute_late(vec![crate::list::Detached::of(list)], vec![0], queue, [0; 2]);
    };
    let land = || {
        stand_in::land();
        crate::host::test_finished(crate::host::started());
    };
    let look = |l: &HostList| {
        FRAME.store(u64::MAX, Ordering::Relaxed);
        step(l, &l.list.cast().unwrap());
    };
    let named = |name| map().as_ref().unwrap()[&name].gpu;
    let mut copies = 0;
    let mut wanted = [0u64; 5];
    for (name, [builds, copier]) in
        (1u64..).zip([[GRAPHICS, GRAPHICS], [COMPUTE, GRAPHICS], [GRAPHICS, COMPUTE], [COMPUTE, COMPUTE]])
    {
        let old = Arc::new(Lease::take(16 << 10).unwrap());
        let mut built = map_tests::structure(false, old.gpu, old.resource.clone());
        (built.size, built.lease) = (old.len, Some(old.clone()));
        put(map().get_or_insert_default(), name, built);
        let build = list(builds);
        enqueue(&build, vec![Candidate::new(name, &old, map_tests::written(4096))]);
        // Recorded, then sent, then run.
        let mut early = vec![list(copier)];
        look(&early[0]);
        send(build, builds);
        early.push(list(copier));
        look(&early[1]);
        assert_eq!(stand_in::structure_copies().len(), copies, "copied ahead of its build, {builds} to {copier}");
        land();
        let copy = list(copier);
        look(&copy);
        let made = stand_in::structure_copies().split_off(copies);
        let [(on, to, from)] = made[..] else { panic!("{made:x?}") };
        assert_eq!((on, from), (copy.list.as_raw() as usize, old.gpu));
        assert_ne!(to, old.gpu);
        copies += 1;
        let after = list(GRAPHICS);
        look(&after);
        assert_eq!(named(name), old.gpu, "named ahead of its copy, {builds} to {copier}, before it is sent");
        send(copy, copier);
        look(&after);
        assert_eq!(named(name), old.gpu, "named ahead of its copy, {builds} to {copier}, before it has run");
        land();
        look(&after);
        assert_eq!(named(name), to);
        for (n, by) in
            wanted.iter_mut().zip([1, 16 << 10, 4096, u64::from(copier == COMPUTE), u64::from(builds != copier)])
        {
            *n += by;
        }
        assert_eq!(DONE.each_ref().map(|n| n.load(Ordering::Relaxed)), wanted, "the counts in the log");
    }
}

/// The cells along a side of the meshes, a triangle in each.
const SIDES: [u32; 3] = [24, 40, 64];
/// The frames after which a structure goes.
const STAY: usize = 10;
/// How far apart the instances stand.
const APART: u32 = 80;
/// Frames before a wait is taken out, for the compacted sizes to be known.
const LEARN: u64 = 12;

struct Amount {
    frames: u64,
    /// Structures built in each, and rays.
    each: usize,
    rays: u32,
    software: bool,
}

/// Some 2,500 structures, and a few ms of rays a frame. `JAXE_TEST_SOFTWARE_CARD=1` for a card that is none (Mesa's on
/// the processor): fewer, and it need not run two queues at once.
fn amount() -> Amount {
    if std::env::var_os("JAXE_TEST_SOFTWARE_CARD").is_some() {
        Amount { frames: 100, each: 2, rays: 1 << 16, software: true }
    } else {
        Amount { frames: 320, each: 8, rays: 1 << 21, software: false }
    }
}

/// The bytes of a structure there, whole and compacted. Mesa 25.2 takes all that is left of the memory behind a structure
/// for its compacted size, and copies that. So each stands in memory of its own there ([`Card::own_buffers`]), which
/// vkd3d-proton gives a large buffer.
const SOFTWARE: [u64; 2] = [SLAB_OWN, SLAB_OWN - (4 << 10)];

/// A program that keeps a queue at work for some time.
const BUSY: &str = r"
cbuffer C : register(b0) { uint rounds; };
RWByteAddressBuffer outb : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint x = id.x + 1u;
    for (uint i = 0u; i < rounds; ++i) x = (x * 1664525u + 1013904223u) ^ (x >> 13);
    outb.Store(4u * id.x, x);
}
";

struct Card {
    host: &'static crate::host::Host,
    ready: Ready,
    busy: Pass,
    busy_out: ID3D12Resource,
    rounds: u32,
    rays: Pass,
    meshes: [ID3D12Resource; 3],
}

impl Card {
    fn new() -> Self {
        let host = host().expect("a D3D12 device");
        let ready = make_ready().expect("a ray tracing device of tier 1.1");
        let device = &host.device;
        let shape = |srvs, uavs| RootShape { constants: 4, srvs, uavs };
        let meshes = SIDES.map(|side| {
            let mut points = Vec::<f32>::new();
            for cell in 0..side * side {
                let (x, y) = ((cell % side) as f32, (cell / side) as f32);
                points.extend([x, y, 0., x + 0.5, y, 0., x, y + 0.5, 0.]);
            }
            let (mesh, data) =
                host.upload_buffer(crate::hostmem::Pool::RayTracing, size_of_val(&points[..]) as u64).unwrap();
            // SAFETY: a fresh upload of exactly these bytes.
            unsafe { std::ptr::copy_nonoverlapping(points.as_ptr(), data.cast(), points.len()) };
            mesh
        });
        let mut card = Self {
            host,
            busy: pass(device, "test: busy", BUSY, &shape(0, 1)).unwrap(),
            busy_out: buffer(256, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "test: busy").unwrap(),
            rounds: 1 << 12,
            rays: pass_of(device, "test: rays", include_bytes!("rays.dxil"), &shape(2, 1)).unwrap(),
            meshes,
            ready,
        };
        // Some 8 ms of it.
        while card.least(&[GRAPHICS]) < 0.006 && card.rounds < 1 << 28 {
            card.rounds *= 2;
        }
        card
    }

    fn list(&self, queue: usize) -> HostList {
        self.host.new_list_for(allocator_kind(queue)).unwrap()
    }

    /// The number of the submission.
    fn send(&self, list: HostList, queue: usize) -> u64 {
        list.close();
        self.host.execute_late(vec![crate::list::Detached::of(list)], vec![0], queue, [0; 2]);
        crate::host::started()
    }

    fn keep_busy(&self, l: &HostList) {
        self.busy.bind(l);
        l.note_gpu_work();
        // SAFETY: an open list and a buffer that lives as long as the card.
        unsafe {
            l.list.SetComputeRoot32BitConstants(0, 1, (&raw const self.rounds).cast(), 0);
            l.list.SetComputeRootUnorderedAccessView(1, self.busy_out.GetGPUVirtualAddress());
            l.list.Dispatch(1, 1, 1);
        }
    }

    /// Seconds until all of `queues` have been busy at once.
    fn timed(&self, queues: &[usize]) -> f64 {
        self.host.execute(&[]);
        let since = Instant::now();
        for &queue in queues {
            let l = self.list(queue);
            self.keep_busy(&l);
            self.send(l, queue);
        }
        self.host.execute(&[]);
        since.elapsed().as_secs_f64()
    }

    /// The least of a few.
    fn least(&self, queues: &[usize]) -> f64 {
        (0..4).map(|_| self.timed(queues)).fold(f64::MAX, f64::min)
    }

    fn wait(&self, number: u64) {
        let until = Instant::now() + Duration::from_secs(20);
        while crate::host::finished() < number {
            // SAFETY: a plain query.
            unsafe { self.host.device.GetDeviceRemovedReason() }.expect("the device is removed");
            assert!(Instant::now() < until, "the card does not come back");
            std::thread::sleep(Duration::from_micros(50));
        }
    }

    /// Slabs of one structure each, in buffers of their own, a few ahead of what is asked for.
    fn own_buffers(&self) {
        let free = slabs().by_id.values().filter(|slab| slab.used == 0).count();
        for _ in free..16 {
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            // SAFETY: plain creation of a buffer, described as [`buffer`]'s are.
            let (resource, gpu) = unsafe {
                let desc = self.busy_out.GetDesc();
                let desc = D3D12_RESOURCE_DESC { Width: SOFTWARE[0], ..desc };
                let state = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
                let mut made: Option<ID3D12Resource> = None;
                self.host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made).unwrap();
                let made = made.unwrap();
                let gpu = made.GetGPUVirtualAddress();
                (made, gpu)
            };
            let mut s = slabs();
            let id = s.next;
            s.next += 1;
            s.by_id.insert(id, Slab { resource, gpu, len: SOFTWARE[0], free: Runs::new(SOFTWARE[0]), used: 0 });
        }
    }

    /// A prebuilt structure as the title's file brings one, `height` baked into it.
    fn structure(&self, name: u64, height: f32, side: usize) -> Job {
        let mut j = static_job();
        j.dest = name;
        // SAFETY: triangles are the one geometry of the job.
        let t = unsafe { &mut j.geometries[0].Anonymous.Triangles };
        t.VertexCount = SIDES[side] * SIDES[side] * 3;
        t.VertexFormat = DXGI_FORMAT_R32G32B32_FLOAT;
        // SAFETY: a live buffer.
        t.VertexBuffer.StartAddress = unsafe { self.meshes[side].GetGPUVirtualAddress() };
        t.VertexBuffer.StrideInBytes = 12;
        let at = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., height].map(f32::to_bits);
        j.transforms.push((0, 0, at));
        prepare(&mut j);
        assert!(j.shrink);
        size_job(&self.ready, &mut j);
        if amount().software {
            assert!(j.info.ResultDataMaxSizeInBytes < SOFTWARE[1]);
            j.info.ResultDataMaxSizeInBytes = SOFTWARE[0];
        }
        j
    }

    /// Memory for a top level of `most` instances.
    fn top(&self, most: usize) -> ID3D12Resource {
        let mut j = static_job();
        (j.top, j.count, j.flags) = (true, most as u32, 4);
        j.geometries.clear();
        size_job(&self.ready, &mut j);
        buffer(j.info.ResultDataMaxSizeInBytes, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE, "test TLAS").unwrap()
    }

    /// Builds the top level of the structures `scene` at `top` on `rays` and aims `count` rays at them. What they found is
    /// in the buffer ([`told`]) once the list has run.
    fn trace(&self, rays: &HostList, top: &ID3D12Resource, scene: &[u64], seed: u32, count: u32) -> ID3D12Resource {
        let pool = crate::hostmem::Pool::RayTracing;
        let instances: Vec<[u32; 16]> = (0..)
            .zip(scene)
            .map(|(i, &n)| {
                let mut words = [0u32; 16];
                let place = [1., 0., 0., (i * APART) as f32, 0., 1., 0., 0., 0., 0., 1., 0.];
                words[..12].copy_from_slice(&place.map(f32::to_bits));
                words[12] = 0xFF << 24 | i;
                words[13] = 1 << 24;
                (words[14], words[15]) = (name(n) as u32, (name(n) >> 32) as u32);
                words
            })
            .collect();
        let expected: Vec<[u32; 2]> =
            scene.iter().map(|&n| [height(n).to_bits(), SIDES[(n / 3 % 3) as usize]]).collect();
        let (bytes, other) = (size_of_val(&instances[..]), size_of_val(&expected[..]));
        let (input, data) = self.host.upload_buffer(pool, (bytes + other + 64) as u64).unwrap();
        // SAFETY: a fresh upload of these bytes.
        let at = unsafe {
            std::ptr::copy_nonoverlapping(instances.as_ptr().cast::<u8>(), data, bytes);
            std::ptr::copy_nonoverlapping(expected.as_ptr().cast::<u8>(), data.add(bytes), other);
            std::ptr::write_bytes(data.add(bytes + other), 0, 64);
            input.GetGPUVirtualAddress()
        };
        // SAFETY: a live buffer.
        let dest = unsafe { top.GetGPUVirtualAddress() };
        let mut j = static_job();
        (j.dest, j.top, j.count, j.flags) = (dest, true, scene.len() as u32, 4);
        j.geometries.clear();
        (j.instances, j.listed, j.block) = (Some((at, (at & 15) as u32)), data as u64, Some(top.clone()));
        size_job(&self.ready, &mut j);
        record_jobs(&self.ready, rays, vec![j], false);
        let out = buffer(64, D3D12_RESOURCE_STATE_COPY_DEST, "test: rays").unwrap();
        let back = self.host.read_back_buffer(pool, 64).unwrap();
        self.rays.bind(rays);
        let constants = [scene.len() as u32, seed, APART, 0];
        // SAFETY: an open list; what it names is kept by it below.
        unsafe {
            let l = &rays.list;
            l.CopyBufferRegion(&out, 0, &input, (bytes + other) as u64, 64);
            l.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
            l.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            l.SetComputeRootShaderResourceView(1, dest);
            l.SetComputeRootShaderResourceView(2, at + bytes as u64);
            l.SetComputeRootUnorderedAccessView(3, out.GetGPUVirtualAddress());
            l.Dispatch(count / 64, 1, 1);
            l.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            l.CopyBufferRegion(&back, 0, &out, 0, 64);
        }
        for r in [&input, &out, &back] {
            rays.keep(r);
        }
        back
    }
}

/// What [`Card::trace`]'s rays found, once its list has run: how many there were, how many hit nothing, how many were
/// wrong, and the first of those.
fn told(back: &ID3D12Resource) -> [u32; 16] {
    let mut at = std::ptr::null_mut();
    // SAFETY: a mapping of its 64 bytes, which the card does not write any more.
    unsafe {
        back.Map(0, None, Some(&mut at)).unwrap();
        let told = *at.cast::<[u32; 16]>();
        back.Unmap(0, None);
        told
    }
}

/// Where a structure stands in the title's memory, by number.
fn name(n: u64) -> u64 {
    (1 << 40) + n * (64 << 10)
}

fn height(n: u64) -> f32 {
    (n % 8192) as f32 * 0.5
}

/// What one list of rays found.
struct Found {
    number: u64,
    back: ID3D12Resource,
    frame: u64,
}

/// Structures are built on both queues in turn, as the title brings its prebuilt ones, and copied on both while rays
/// run against those that stand. Every ray must find the triangle it is aimed at, in the structure it is aimed at.
///
/// In each frame the lists are recorded in the order build, copy, rays and sent in the other: rays, copy, build. So
/// what does not wait goes wrong every time, and a queue kept busy ahead of every other copy makes sure on a card with
/// two.
///
/// On a PC with no game open, as one line:
/// `cargo test --locked --release -p jaxe-gpu --lib -- --ignored --exact --nocapture
/// rt::shrink::order_tests::rays_find_every_structure_while_others_are_copied_on_the_other_queue`
#[test]
#[ignore = "isolated D3D12 ray tracing device"]
fn rays_find_every_structure_while_others_are_copied_on_the_other_queue() {
    let Amount { frames: last, each, rays: count, software } = amount();
    let card = Card::new();
    let host = card.host;
    let device = || {
        // SAFETY: a plain query.
        unsafe { host.device.GetDeviceRemovedReason() }.expect("the device is removed")
    };
    let [one, both] = [&[GRAPHICS][..], &[GRAPHICS, COMPUTE]].map(|queues| card.least(queues));
    let beside = both < 1.5 * one;
    println!(
        "{}: one queue at work {:.1} ms, both at once {:.1} ms, so they {} side by side",
        host.adapter_name(),
        one * 1e3,
        both * 1e3,
        if beside { "run" } else { "do NOT run" }
    );
    // A top level for each list of rays still to run.
    let tops: Vec<_> = (0..8).map(|_| card.top((STAY + 2) * each)).collect();
    let look = |l: &HostList| {
        FRAME.store(u64::MAX, Ordering::Relaxed);
        step(l, &l.list.cast().unwrap());
        // (not again as the top level is recorded)
        FRAME.store(crate::frame::current(), Ordering::Relaxed);
    };
    // Structures by number, with the submission of their build; the newest last.
    let mut standing: VecDeque<(u64, u64)> = VecDeque::new();
    let mut found: VecDeque<Found> = VecDeque::new();
    let mut frames: VecDeque<u64> = VecDeque::new();
    let (mut next, mut total) = (0u64, [0u64; 3]);
    let mut check = |f: Found| {
        let told = told(&f.back);
        for (n, by) in total.iter_mut().zip(told) {
            *n += u64::from(by);
        }
        assert_eq!(
            told[2],
            0,
            "frame {}: {} of {} rays wrong, {} of them hit nothing; the first was aimed at instance {} triangle {} and \
             found {} {} at {} for {}; structures compacted so far {:?}",
            f.frame, told[2], told[0], told[1], told[3], told[4], told[5] as i32, told[6] as i32,
            f32::from_bits(told[7]), f32::from_bits(told[8]), DONE.each_ref().map(|n| n.load(Ordering::Relaxed))
        );
    };
    OUT.store(false, Ordering::Relaxed);
    for frame in 0..last {
        OUT.store(frame >= LEARN, Ordering::Relaxed);
        let builder = if frame / 2 % 2 == 0 { COMPUTE } else { GRAPHICS };
        let copier = if frame % 8 == 7 { GRAPHICS } else { COMPUTE };
        if software {
            card.own_buffers();
        }
        let builds = card.list(builder);
        let jobs = (next..next + each as u64)
            .map(|n| card.structure(name(n), height(n), (n / 3 % 3) as usize))
            .collect();
        record_jobs(&card.ready, &builds, jobs, true);
        let copies = card.list(copier);
        if frame % 2 == 0 {
            card.keep_busy(&copies);
        }
        look(&copies);

        let rays = card.list(GRAPHICS);
        look(&rays);
        let finished = crate::host::finished();
        let scene: Vec<u64> = standing.iter().filter(|s| s.1 <= finished).map(|s| s.0).collect();
        let traced = !scene.is_empty();
        if traced {
            let top = &tops[frame as usize % tops.len()];
            let back = card.trace(&rays, top, &scene, frame as u32 * count, count);
            found.push_back(Found { number: 0, back, frame });
        }
        // The other order.
        let number = card.send(rays, GRAPHICS);
        if traced {
            found.back_mut().unwrap().number = number;
        }
        card.send(copies, copier);
        let number = card.send(builds, builder);
        standing.extend((next..next + each as u64).map(|n| (n, number)));
        next += each as u64;
        while standing.len() > STAY * each {
            let (n, _) = standing.pop_front().unwrap();
            gone(map().as_mut().unwrap(), name(n));
        }
        frames.push_back(number);
        if frames.len() > 2 {
            card.wait(frames.pop_front().unwrap());
        }
        while found.front().is_some_and(|f| f.number <= crate::host::finished()) {
            check(found.pop_front().unwrap());
        }
    }
    host.execute(&[]);
    found.into_iter().for_each(check);
    device();
    let [done, before, after, on_compute, across] = DONE.each_ref().map(|n| n.load(Ordering::Relaxed));
    println!(
        "{} rays, {} wrong; {next} structures built, {done} compacted, {} -> {} MiB, {on_compute} copied on a compute queue, \
         {across} built on the other one",
        total[0], total[2], before >> 20, after >> 20
    );
    assert!(done > next / 2 && on_compute > done / 2 && across > done / 8, "too few were copied to say anything");
    assert!(beside || software, "one queue at a time: this shows the order, no more");
}

/// The same with each of the waits taken out, where rays must go wrong. **It can reset the display driver:** rays and copies then run over memory
/// that holds no structure yet. Close other programs first.
#[test]
#[ignore = "isolated D3D12 ray tracing device, and can reset the display driver"]
fn rays_go_wrong_without_either_wait() {
    let other = "rays_find_every_structure_while_others_are_copied_on_the_other_queue";
    let name = std::thread::current().name().unwrap().replace("rays_go_wrong_without_either_wait", other);
    for (wait, told) in ["build", "copy"].into_iter().zip(without_each(&name)) {
        // (not for a reason of its own, as where there is no such card)
        let why = ["rays wrong", "device is removed", "device removed", "does not come back"];
        let line = told.lines().find(|l| why.iter().any(|w| l.contains(w)));
        println!("without the wait for the {wait}: {}", line.unwrap_or_else(|| panic!("{told}")));
    }
}

/// The title records the list of a top level beside the one that unpacks a structure it names, and sends that one first:
/// the instance is there for the rays of that very frame. With `JAXE_RT_LATE_BOTTOMS=0` it is not, as it was.
#[test]
#[ignore = "isolated D3D12 ray tracing device"]
fn rays_find_a_structure_whose_list_was_recorded_behind_their_top_level() {
    const OFF: &str = "JAXE_RT_LATE_BOTTOMS";
    let off = std::env::var(OFF).is_ok_and(|v| v == "0");
    let Amount { rays: count, software, .. } = amount();
    let card = Card::new();
    let tops = [card.top(8), card.top(8)];
    for frame in 0..6u64 {
        if software {
            card.own_buffers();
        }
        // One that stood before, and the new one.
        let scene: Vec<u64> = (frame.saturating_sub(1)..=frame).collect();
        let (rays, builds) = (card.list(GRAPHICS), card.list(GRAPHICS));
        let back = card.trace(&rays, &tops[frame as usize % 2], &scene, frame as u32 * count, count);
        record_jobs(&card.ready, &builds, vec![card.structure(name(frame), height(frame), (frame / 3 % 3) as usize)], true);
        card.send(builds, GRAPHICS);
        card.wait(card.send(rays, GRAPHICS));
        let [all, nothing, wrong, ..] = told(&back);
        let share = f64::from(wrong) / f64::from(all);
        println!("frame {frame}: {all} rays, {wrong} wrong, {nothing} of them hit nothing");
        if off {
            // The one that stood before is found, the new one is not.
            assert!(if frame == 0 { share == 1.0 } else { (0.4..0.6).contains(&share) }, "{share}");
            assert_eq!(nothing, wrong);
        } else {
            assert_eq!(wrong, 0);
        }
        assert_eq!(super::late::counts()[..2], [frame + 1, frame + 1]);
    }
    // SAFETY: a plain query.
    unsafe { card.host.device.GetDeviceRemovedReason() }.expect("the device is removed");
    if !off {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--include-ignored", "--exact", std::thread::current().name().unwrap(), "--nocapture"])
            .env(OFF, "0")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned()).concat());
    }
}
