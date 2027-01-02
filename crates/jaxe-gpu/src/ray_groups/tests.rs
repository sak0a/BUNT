use super::*;

const PROGRAM: &str = "002f8eb4802deb36";
const NOT_KNOWN: &str = "a5dcdb5ab74beaeb";

fn bytes(title: u64, len: u64) -> Bytes {
    Bytes { title, gpu: title + (1 << 40), len, own: true }
}

/// What the views of the passes show: the tables of both sets, for 361 programs and 16,385 places.
fn shown((table, place): At) -> Option<Bytes> {
    let at = |n: u64, len| Some(bytes(0x1000_0000 * n, len));
    match (table, place) {
        (1, 4) => at(1, 32 * 361),
        (1, 7) => at(2, 4 * 16_385),
        (1, 8) => at(3, 2 * 16_385 * 361 + 2),
        (1, 6) => at(4, 32 * 361),
        (1, 5) => at(5, 4 * 16_385),
        (1, 3) => at(6, 2 * 16_385 * 361 + 2),
        _ => None,
    }
}
const NUMBERS_OF_TWO: [u32; 4] = [361, 32, 1, 16_385];
const LAUNCHES: [u64; 2] = [0x1000_0000, 0x4000_0000];

/// The reflections' sorter: its views are the starts of the sets and counts of its own.
fn sorted((table, place): At) -> Option<Bytes> {
    match (table, place) {
        (1, 2) => shown((1, 7)),
        (1, 6) => Some(bytes(0x7000_0000, 4 * 16_385)),
        (1, 0) => shown((1, 5)),
        (1, 4) => Some(bytes(0x8000_0000, 4 * 16_385)),
        _ => None,
    }
}

fn a_frame(list: &mut OnList) {
    list.follow(OFFSETS, |_| Some(NUMBERS_OF_TWO), shown);
    list.follow("f41afb810c1e29c6", |_| None, sorted);
}

#[test]
fn nothing_is_asked_unless_the_switch_says_so() {
    for (value, mode) in [
        (None, Mode::Off),
        (Some(""), Mode::Off),
        (Some("0"), Mode::Off),
        (Some("2"), Mode::Off),
        (Some(" count "), Mode::Count),
        (Some("1"), Mode::Cut),
    ] {
        assert_eq!(mode_of(value), mode, "{value:?}");
    }
    assert!(!on(), "off in a run that does not ask");
}

#[test]
fn the_lists_are_in_order_and_the_programs_numbers_in_range() {
    assert!(SORTERS.windows(2).all(|w| w[0].0 < w[1].0));
    assert!(known::KNOWN.windows(2).all(|w| w[0] < w[1]));
    assert!(known::may_be_cut(0x002f_8eb4_802d_eb36) && !known::may_be_cut(0xa5dc_db5a_b74b_eaeb));
    let mut kinds: Vec<_> = SORTERS.iter().flat_map(|s| s.1).map(|s| s.kind).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, [0, 1, 2, 3, 4, 5]);
}

/// In a process of its own: what is learnt is the whole program's.
fn apart(name: &str) -> bool {
    if std::env::var_os("JAXE_TEST_RAY_GROUPS").is_some() {
        return false;
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([&format!("ray_groups::tests::{name}"), "--exact", "--test-threads=1"])
        .env("JAXE_TEST_RAY_GROUPS", "1")
        .env("JAXE_RAY_GROUPS", "1")
        .status()
        .unwrap();
    assert!(status.success());
    true
}

/// Both sets sorted and launched in so many frames from `from` on, each with PROGRAM as its first two and NOT_KNOWN as its
/// third.
fn frames(list: &mut OnList, from: u64, n: u64) {
    for frame in from..from + n {
        a_frame(list);
        for launches in LAUNCHES {
            for (at, program) in [PROGRAM, PROGRAM, NOT_KNOWN].into_iter().enumerate() {
                list.launched(launches + 32 * at as u64, program, frame, true);
            }
        }
    }
}

#[test]
fn a_set_is_taken_once_at_its_first_launch_behind_its_sorter() {
    if apart("a_set_is_taken_once_at_its_first_launch_behind_its_sorter") {
        return;
    }
    let mut list = OnList::default();
    a_frame(&mut list);
    assert!(list.launched(LAUNCHES[0] + 16, PROGRAM, 0, true).is_none(), "no launch of a program");
    assert_eq!(list.said, None);
    let first = list.launched(LAUNCHES[0] + 32, PROGRAM, 0, true).expect("the first launch");
    assert_eq!(list.said, Some(SAID[1]));
    let gpu = |n: u64| 0x1000_0000 * n + (1 << 40);
    assert_eq!(first.tables, [gpu(1), gpu(7), gpu(2), gpu(3)]);
    assert_eq!((first.places, first.programs, first.row), (16_385, 361, TIMES as u32));
    assert!(!first.cuts && first.may == [0; 16], "nothing is known yet of what it would save, nor of its programs");
    assert!(list.launched(LAUNCHES[0] + 64, NOT_KNOWN, 0, true).is_none(), "once for a set");
    assert_eq!(list.said, Some(SAID[1]));
    // The second set of the same pass, and the same kind again in the frame.
    let second = list.launched(LAUNCHES[1], PROGRAM, 0, true).expect("the second set");
    assert_eq!((second.tables[0], second.tables[1], second.row), (gpu(4), gpu(8), 2 * TIMES as u32));
    a_frame(&mut list);
    let again = list.launched(LAUNCHES[0], PROGRAM, 0, true).expect("sorted anew");
    assert_eq!(again.row, TIMES as u32 + 1);
    // What it saves is known now, and who is at its places: this set is cut, for its first two programs alone.
    state().saves[TIMES] = LEAST;
    frames(&mut list, 1, 9);
    a_frame(&mut list);
    let cut = list.launched(LAUNCHES[0], PROGRAM, 10, true).expect("another frame");
    assert!(cut.cuts && cut.row == TIMES as u32);
    assert_eq!(cut.may[0], 0b11, "numbers 0 and 1 may be cut, 2 may not");
    // One frame in sixteen is looked at where nothing is to be cut.
    state().saves[TIMES] = LEAST - 1;
    a_frame(&mut list);
    assert!(list.launched(LAUNCHES[0], PROGRAM, 11, true).is_none());
    a_frame(&mut list);
    assert!(list.launched(LAUNCHES[0], PROGRAM, 32, true).is_some_and(|w| !w.cuts));
}

#[test]
fn a_set_stays_as_it_is_where_one_thing_about_it_is_not_known() {
    if apart("a_set_stays_as_it_is_where_one_thing_about_it_is_not_known") {
        return;
    }
    state().saves = [LEAST; KINDS * TIMES];
    let left = |why: Left| std::mem::take(&mut state().left)[why as usize];
    let mut list = OnList::default();
    // Sorted in another list.
    list.follow(OFFSETS, |_| Some(NUMBERS_OF_TWO), shown);
    assert!(list.launched(LAUNCHES[0], PROGRAM, 0, true).is_none() && list.said.is_none());
    assert!(list.launched(LAUNCHES[0] + 32, PROGRAM, 0, true).is_none());
    assert_eq!(left(Left::NotSorted), 1);
    // Launched in another list: the sums of the card's time know it all the same.
    a_frame(&mut list);
    let mut other = OnList::default();
    assert!(other.launched(LAUNCHES[0], PROGRAM, 0, true).is_none());
    assert_eq!((other.said, state().elsewhere), (Some(SAID[1]), 1));
    assert!(other.launched(0x9000_0000, PROGRAM, 0, true).is_none() && other.said.is_none());
    // Other numbers than the tables are for, and groups of another size.
    for numbers in [[362, 32, 1, 16_385], [361, 64, 1, 16_385], [361, 32, 1, 16_386], [513, 32, 1, 16_385]] {
        let mut list = OnList::default();
        list.follow(OFFSETS, |_| Some(numbers), shown);
        assert!(list.sets.is_empty(), "{numbers:?}");
        assert_eq!(left(Left::NotKnown), 2);
    }
    // Memory the title has as well.
    let mut list = OnList::default();
    list.follow(OFFSETS, |_| Some(NUMBERS_OF_TWO), |at| shown(at).map(|b| Bytes { own: at != (1, 8), ..b }));
    list.follow("f41afb810c1e29c6", |_| None, sorted);
    assert!(list.launched(LAUNCHES[0], PROGRAM, 0, true).is_none());
    assert_eq!(left(Left::NotItsOwn), 1);
}

#[test]
fn a_program_is_cut_only_while_it_keeps_its_place_and_a_wrong_one_ends_it() {
    if apart("a_program_is_cut_only_while_it_keeps_its_place_and_a_wrong_one_ends_it") {
        return;
    }
    state().saves = [LEAST; KINDS * TIMES];
    let mut list = OnList::default();
    let first = |list: &mut OnList, program, frame| {
        a_frame(list);
        list.launched(LAUNCHES[0], program, frame, true).unwrap()
    };
    frames(&mut list, 0, u64::from(SURE) - 1);
    assert_eq!(first(&mut list, PROGRAM, 7).may[0], 0, "not seen often enough");
    assert_eq!(first(&mut list, PROGRAM, 8).may[0], 1);
    // Another one that may be cut takes the place: not wrong, but it has to stay for a while again.
    assert_eq!(first(&mut list, "008f3e09ac72b1e0", 9).may[0], 1);
    assert_eq!(first(&mut list, PROGRAM, 10).may[0], 0);
    // One in a list of its own, at the second place of this frame: the first is not touched by it.
    frames(&mut list, 11, 8);
    let may = first(&mut list, PROGRAM, 19).may[0];
    assert_eq!(may, 0b11);
    a_frame(&mut list);
    assert!(list.launched(LAUNCHES[0], NOT_KNOWN, 19, true).unwrap().may == [0; 16]);
    assert!(first(&mut list, PROGRAM, 20).cuts && state().astray == 0);
    // One that may not be cut was, as it took the place of one that may: the last cut of the run.
    assert!(list.launched(LAUNCHES[0] + 32, NOT_KNOWN, 20, true).is_none());
    assert_eq!(state().astray, 1);
    assert!(!first(&mut list, PROGRAM, 32).cuts);
    // So are rays that come behind the first launch.
    state().astray = 0;
    assert!(first(&mut list, PROGRAM, 33).cuts);
    list.follow("f41afb810c1e29c6", |_| None, sorted);
    assert!(!first(&mut list, PROGRAM, 48).cuts);
}

#[test]
fn the_line_has_what_a_set_was_sent_and_sets_what_the_next_ones_are_cut_by() {
    let mut state = State::new();
    let mut told = [[0; SUMS]; KINDS * TIMES];
    assert_eq!(state.line(told, 60.0), None);
    // (Over the end of a sum, too.)
    state.told[TIMES] = [u32::MAX, 0, u32::MAX - 999_999, 0, 0, 0, 0, 0];
    told[TIMES] = [9, 400, 0, 50_000, 100_000, 3_000, 0, 1];
    state.launches[1] = 7_220;
    let line = state.line(told, 10.0).unwrap();
    let start = "ray hits: reflections 1: 10 sets counted, each 40 launches with groups, 300 rows, 100000 groups, 5000 with \
                 rays, 10000 once cut (0 not as known, 1 without room); ray hits: reflections: 722 launches a frame; in all \
                 1000000 groups counted, 50000 with rays, 100000 once cut; left alone: 0 sets";
    assert!(line.starts_with(start), "{line}");
    assert_eq!(state.saves[TIMES], 90_000);
    assert_eq!(state.line(told, 10.0), None, "nothing new");
}

#[test]
fn the_waits_around_ours_are_ones_d3d12_takes() {
    for global in [BEFORE, BETWEEN, BEHIND] {
        let broken = crate::barriers::broken(&[global], &[]);
        assert!(broken.is_empty(), "{broken:?}");
    }
}

mod card {
    //! What our programs do with made-up tables, on whatever device there is, and what an empty group costs on it.
    use super::*;

    struct Gpu {
        device: ID3D12Device,
        queue: ID3D12CommandQueue,
    }

    impl Gpu {
        fn new() -> Self {
            let mut device: Option<ID3D12Device> = None;
            // SAFETY: plain creations.
            unsafe {
                D3D12CreateDevice(None, windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
                let device = device.unwrap();
                let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
                Self { device, queue }
            }
        }

        fn buffer(&self, kind: D3D12_HEAP_TYPE, bytes: u64) -> ID3D12Resource {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: bytes,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: if kind == D3D12_HEAP_TYPE_DEFAULT { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS } else { D3D12_RESOURCE_FLAG_NONE },
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
            let state = match kind {
                D3D12_HEAP_TYPE_UPLOAD => D3D12_RESOURCE_STATE_GENERIC_READ,
                D3D12_HEAP_TYPE_READBACK => D3D12_RESOURCE_STATE_COPY_DEST,
                _ => D3D12_RESOURCE_STATE_COMMON,
            };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: a plain creation.
            unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made).unwrap() };
            made.unwrap()
        }

        fn run(&self, record: impl FnOnce(&ID3D12GraphicsCommandList)) {
            // SAFETY: objects that live until the fence is reached; an event of its own.
            unsafe {
                let of = D3D12_COMMAND_LIST_TYPE_DIRECT;
                let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(of).unwrap();
                let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(0, of, &allocator, None).unwrap();
                record(&list);
                list.Close().unwrap();
                self.queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                let fence: ID3D12Fence = self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                self.queue.Signal(&fence, 1).unwrap();
                while fence.GetCompletedValue() < 1 {
                    std::thread::sleep(std::time::Duration::from_micros(200));
                }
                self.device.GetDeviceRemovedReason().unwrap();
            }
        }

        fn with(&self, words: &[u32]) -> ID3D12Resource {
            let bytes = 4 * words.len() as u64;
            let (from, to) = (self.buffer(D3D12_HEAP_TYPE_UPLOAD, bytes), self.buffer(D3D12_HEAP_TYPE_DEFAULT, bytes));
            // SAFETY: a mapping of that many bytes, and live buffers.
            unsafe {
                let mut at = std::ptr::null_mut();
                from.Map(0, None, Some(&mut at)).unwrap();
                at.cast::<u32>().copy_from_nonoverlapping(words.as_ptr(), words.len());
                from.Unmap(0, None);
                self.run(|list| list.CopyBufferRegion(&to, 0, &from, 0, bytes));
            }
            to
        }

        fn read(&self, from: &ID3D12Resource, words: usize) -> Vec<u32> {
            let bytes = 4 * words as u64;
            let to = self.buffer(D3D12_HEAP_TYPE_READBACK, bytes);
            // SAFETY: as in `with`.
            unsafe {
                self.run(|list| list.CopyBufferRegion(&to, 0, from, 0, bytes));
                let mut at = std::ptr::null_mut();
                to.Map(0, None, Some(&mut at)).unwrap();
                std::slice::from_raw_parts(at.cast::<u32>(), words).to_vec()
            }
        }
    }

    use windows::core::Interface;

    /// Any write is done and seen by what follows: the tests' device need not have the newer barriers.
    fn all(list: &ID3D12GraphicsCommandList) {
        let wait = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
        // SAFETY: an open list; no resource: all of them.
        unsafe { list.ResourceBarrier(&[wait]) };
    }

    /// Tables as the title leaves them: for each place how many rays and where they begin, and each program's rows.
    #[derive(Clone, PartialEq, Debug)]
    struct Made {
        counts: Vec<u32>,
        starts: Vec<u32>,
        groups: Vec<u32>,
        rows: Vec<u32>,
        programs: usize,
    }

    impl Made {
        /// `counts` by place; the sorter may have found fewer rays than were counted before it, by `lost`.
        fn new(counts: &[u32], programs: usize, lost: impl Fn(usize) -> u32) -> Self {
            let places = counts.len();
            // The last two places stand for the last two programs, the others are spread over the rest.
            let program = |place: usize| if place + 2 >= places { programs + place - places } else { place * 7 % (programs - 2) };
            let (mut groups, mut rows) = (vec![0; 8 * programs], vec![0xeeee_eeee; (places * programs).div_ceil(2) + 1]);
            let (mut starts, mut next) = (Vec::new(), 0);
            for (place, &n) in counts.iter().enumerate() {
                starts.push(next);
                next += n;
                if n != 0 {
                    let of = program(place);
                    Self::set(&mut rows, of * places + groups[8 * of + 1] as usize, place as u32);
                    groups[8 * of] = n.div_ceil(32).max(groups[8 * of]);
                    groups[8 * of + 1] += 1;
                    groups[8 * of + 2] = 1;
                }
            }
            let counts = counts.iter().enumerate().map(|(place, n)| n.saturating_sub(lost(place))).collect();
            Self { counts, starts, groups, rows, programs }
        }

        fn set(rows: &mut [u32], at: usize, place: u32) {
            let shift = 16 * (at % 2);
            rows[at / 2] = rows[at / 2] & !(0xffff << shift) | place << shift;
        }

        /// For each program the groups of rays it shades, each by its first ray and their number; and the groups sent.
        fn shades(&self) -> (Vec<Vec<(u32, u32)>>, u32) {
            let places = self.counts.len();
            let mut sent = 0;
            let all = (0..self.programs).map(|program| {
                let [across, down] = [0, 1].map(|n| self.groups[8 * program + n]);
                sent += across * down;
                let mut groups = Vec::new();
                for row in 0..down as usize {
                    let at = program * places + row;
                    let place = (self.rows[at / 2] >> (16 * (at % 2)) & 0xffff) as usize;
                    // (A row for no place at all: nothing the title has.)
                    let (rays, first) = self.counts.get(place).map_or((1, u32::MAX), |n| (*n, self.starts[place]));
                    groups.extend((0..across).map(|x| 32 * x).filter(|x| *x < rays).map(|x| (first + x, (rays - x).min(32))));
                }
                groups.sort_unstable();
                groups
            });
            (all.collect(), sent)
        }
    }

    impl Made {
        /// The pieces that the rows of the programs in `may` need beside the first ones.
        fn pieces(&self, may: [u32; PROGRAMS / 32]) -> u32 {
            let places = self.counts.len();
            let cut = |p: &usize| may[p / 32] >> (p % 32) & 1 != 0 && self.groups[8 * p] > 8 && self.groups[8 * p + 1] > 1;
            let of_program = |p: usize| (0..self.groups[8 * p + 1] as usize).map(move |row| p * places + row);
            let rays = |at: usize| self.counts[(self.rows[at / 2] >> (16 * (at % 2)) & 0xffff) as usize];
            (0..self.programs).filter(cut).flat_map(of_program).map(|at| rays(at).div_ceil(32).saturating_sub(1) / 8).sum()
        }
    }

    /// `made` behind our programs, as `source` has them, and the sums they told.
    fn through(gpu: &Gpu, source: &str, made: &Made, cuts: bool, may: [u32; PROGRAMS / 32]) -> (Made, [u32; SUMS]) {
        let programs = Programs::make(&gpu.device, source).unwrap();
        let of = [&made.groups, &made.counts, &made.starts, &made.rows].map(|words| gpu.with(words));
        let (ours, told) = (gpu.with(&vec![0; OURS as usize / 4]), gpu.with(&[0; 3 * SUMS]));
        // SAFETY: live buffers.
        let at = |b: &ID3D12Resource| unsafe { b.GetGPUVirtualAddress() };
        let work = Work {
            tables: std::array::from_fn(|n| at(&of[n])),
            places: made.counts.len() as u32,
            programs: made.programs as u32,
            row: 2,
            cuts,
            may,
        };
        // SAFETY: an open list and live buffers; ours is empty.
        gpu.run(|list| unsafe { programs.record(list, &work, [at(&ours), at(&told)], |_| all(list)) });
        let [groups, counts, starts, rows] =
            [(0, &made.groups), (1, &made.counts), (2, &made.starts), (3, &made.rows)].map(|(n, w)| gpu.read(&of[n], w.len()));
        assert!(gpu.read(&ours, EMPTIED as usize).iter().all(|w| *w == 0), "left behind for the next set");
        let told = gpu.read(&told, 3 * SUMS);
        assert!(told[..2 * SUMS].iter().all(|w| *w == 0));
        let after = Made { counts, starts, groups, rows, programs: made.programs };
        (after, std::array::from_fn(|n| told[2 * SUMS + n]))
    }

    fn numbers(seed: u32) -> impl FnMut(u32) -> u32 {
        let mut state = seed | 1;
        move |below| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state % below
        }
    }

    /// Places, programs; of the places one in `hit` has rays, and of those one in `many` a great many.
    const SETS: [(usize, usize, u32, u32); 7] = [
        (16_385, 361, 12, 40),
        (16_386, 363, 60, 6),
        (16_385, 512, 500, 2),
        (300, 9, 3, 4),
        (4_099, 5, 40, 10),
        (33, 4, 4, 2),
        (5, 3, 1, 1),
    ];

    fn a_set(n: usize) -> Made {
        let (places, programs, hit, many) = SETS[n];
        let mut next = numbers(0x9e37_79b9 ^ n as u32 * 77);
        let counts: Vec<u32> = (0..places)
            .map(|_| match (next(hit), next(many)) {
                (0, 0) => 1 + next(40_000),
                (0, _) => 1 + next(200),
                _ => 0,
            })
            .collect();
        let lost: Vec<u32> = (0..places).map(|_| if next(5) == 0 { next(300) } else { 0 }).collect();
        Made::new(&counts, programs, |place| lost[place])
    }

    /// Whether the cut of every set leaves each ray in its group and with its program, and what it told is so.
    fn holds(gpu: &Gpu, source: &str) -> Result<(), String> {
        for n in 0..SETS.len() {
            let before = a_set(n);
            let (places, programs) = (before.counts.len(), before.programs as u32);
            let may: [u32; PROGRAMS / 32] = std::array::from_fn(|word| if word % 3 == 1 { 0xffff_0f0f } else { u32::MAX });
            let (was, sent) = before.shades();
            let with: usize = was.iter().map(Vec::len).sum();
            let (counted, sums) = through(gpu, source, &before, false, may);
            if counted != before {
                return Err(format!("set {n}: counting changed it"));
            }
            let (after, told) = through(gpu, source, &before, true, may);
            let (is, sends) = after.shades();
            if is != was {
                return Err(format!("set {n}: other groups of rays"));
            }
            let launches = before.groups.chunks(8).filter(|g| g[0] * g[1] != 0).count() as u32;
            let rows = before.groups.chunks(8).map(|g| g[1]).sum::<u32>();
            // (Few places, and many rays: there is no room for the pieces, and nothing is touched.)
            let pieces = before.pieces(may);
            let no_room = u32::from(pieces > 16_384 || pieces + rows + 2 > places as u32);
            if no_room != 0 && after != before {
                return Err(format!("set {n}: cut without room"));
            }
            if told != [1, launches, sent, with as u32, sends, rows, 0, no_room] {
                return Err(format!("set {n}: told {told:?}, is {launches} {sent} {with} {sends} {rows}"));
            }
            if sums != told {
                return Err(format!("set {n}: counted {sums:?}, cut {told:?}"));
            }
            let (as_is, _) = through(gpu, source, &before, true, [0; PROGRAMS / 32]);
            if as_is != before {
                return Err(format!("set {n}: cut a program that may not be"));
            }
            println!("{places} places, {programs} programs: {sent} groups sent, {with} with rays, {sends} once cut");
            if sends > sent + 7 * rows || matches!(n, 0 | 1 | 4) && sends * 4 > sent * 3 {
                return Err(format!("set {n}: nothing gained"));
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn every_ray_stays_in_its_group_and_with_its_program() {
        holds(&Gpu::new(), SOURCE).unwrap();
    }

    /// The check sees each of these.
    #[test]
    #[ignore = "requires a D3D12 device"]
    fn a_fault_in_the_cut_does_not_pass() {
        let gpu = Gpu::new();
        for (is, fault) in [
            ("first + skip", "first + skip + RAYS"),
            ("min(rays - skip, PIECE * RAYS)", "PIECE * RAYS"),
            ("down + behind + k", "down + k"),
            ("used = ours[USED + id.x]", "used = 0"),
            ("InterlockedAnd(rows[n >> 1], ~(0xffffu << shift), was);", "rows[n >> 1] = 0;"),
            ("((may[program >> 7][(program >> 5) & 3] >> (program & 31)) & 1) != 0", "true"),
            ("add(SENT, across * down)", "add(SENT, across)"),
        ] {
            assert_eq!(SOURCE.matches(is).count(), 1, "{is}");
            let why = holds(&gpu, &SOURCE.replace(is, fault)).expect_err(fault);
            println!("{fault}: {why}");
        }
    }

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn a_set_that_is_not_as_known_or_has_no_room_is_left_whole() {
        let gpu = Gpu::new();
        let may = [u32::MAX; PROGRAMS / 32];
        let good = a_set(0);
        let of = (0..good.programs).find(|p| good.groups[8 * p + 1] > 2).unwrap();
        let places = good.counts.len();
        let row = of * places;
        let first = (good.rows[row / 2] >> (16 * (row % 2)) & 0xffff) as usize;
        let change = |change: &dyn Fn(&mut Made)| {
            let mut made = good.clone();
            change(&mut made);
            made
        };
        let wrong = [
            ("a place in two rows", change(&|m| Made::set(&mut m.rows, row + 1, first as u32))),
            ("a place beyond the tables", change(&|m| Made::set(&mut m.rows, row + 1, places as u32))),
            ("more rays than the row is long", change(&|m| m.counts[first] = 32 * m.groups[8 * of] + 1)),
        ];
        for (what, made) in wrong {
            let (after, told) = through(&gpu, SOURCE, &made, true, may);
            assert!(after == made, "{what}: changed");
            assert_eq!((told[6], told[7], told[2]), (1, 0, told[4]), "{what}");
        }
        // Every place has rays, and two long rows need more.
        let full = Made::new(&[3_000, 2_900, 1, 1, 1, 1, 1, 1, 3_000, 40, 1, 1], 4, |_| 0);
        let (after, told) = through(&gpu, SOURCE, &full, true, may);
        assert!(after == full && told[7] == 1 && told[2] == told[4], "{told:?}");
        // None has any.
        let none = Made::new(&[0; 200], 6, |_| 0);
        let (after, told) = through(&gpu, SOURCE, &none, true, may);
        assert!(after == none);
        assert_eq!(told, [1, 0, 0, 0, 0, 0, 0, 0]);
    }

    /// Milliseconds of the card for launches of 361 programs' rectangles, `across` by `down` groups each, of which
    /// `with` rays of each row find work. A program as the title's: two reads, then out; else much to keep.
    fn launched(gpu: &Gpu, across: u32, down: u32, rays: u32) -> f64 {
        const SHADES: &str = r#"
RWStructuredBuffer<uint> rows : register(u0);
RWStructuredBuffer<uint> counts : register(u1);
RWStructuredBuffer<uint> starts : register(u2);
RWStructuredBuffer<uint> to : register(u3);
[numthreads(32, 1, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint n = group.y, place = (rows[n >> 1] >> (16 * (n & 1))) & 0xffff;
    uint ray = 32 * group.x + lane;
    if (ray >= counts[place])
        return;
    ray += starts[place];
    // (Some 130 numbers a lane at once.)
    float4 kept[32];
    for (uint i = 0; i < 32; i++)
        for (uint c = 0; c < 4; c++)
            kept[i][c] = asfloat(to[4 * ((ray * 31 + i) & 1023) + c]);
    float4 sum = 0;
    for (uint k = 0; k < 32; k++)
        sum += kept[(k * 7 + ray) & 31] * kept[k];
    to[ray & 4095] = asuint(sum.x + sum.y * sum.z - sum.w);
}
"#;
        const PROGRAMS: u32 = 361;
        let uav = |register| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, register);
        let root = crate::host::root_signature_from_params(&gpu.device, &[uav(0), uav(1), uav(2), uav(3)]).unwrap();
        let code = crate::host::compile(SHADES, s!("main"), s!("cs_5_1")).unwrap();
        let rows: Vec<u32> = (0..down.div_ceil(2)).map(|n| 2 * n | (2 * n + 1) << 16).collect();
        let of = [gpu.with(&rows), gpu.with(&vec![rays; down as usize + 1]), gpu.with(&vec![0; down as usize + 1]), gpu.with(&[0; 4096])];
        let back = gpu.buffer(D3D12_HEAP_TYPE_READBACK, 16);
        // SAFETY: an open list and live objects.
        unsafe {
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let program: ID3D12PipelineState = gpu.device.CreateComputePipelineState(&desc).unwrap();
            let mut heap: Option<ID3D12QueryHeap> = None;
            let stamps = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 };
            gpu.device.CreateQueryHeap(&stamps, &mut heap).unwrap();
            let heap = heap.unwrap();
            let mut best = f64::MAX;
            for _ in 0..12 {
                gpu.run(|list| {
                    list.SetComputeRootSignature(&root);
                    list.SetPipelineState(&program);
                    for (n, buffer) in of.iter().enumerate() {
                        list.SetComputeRootUnorderedAccessView(n as u32, buffer.GetGPUVirtualAddress());
                    }
                    list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    for _ in 0..PROGRAMS {
                        list.Dispatch(across, down, 1);
                    }
                    all(list);
                    list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, 0);
                });
                let mut at = std::ptr::null_mut();
                back.Map(0, None, Some(&mut at)).unwrap();
                let [from, to] = at.cast::<[u64; 2]>().read();
                back.Unmap(0, None);
                let ms = (to - from) as f64 * 1e3 / gpu.queue.GetTimestampFrequency().unwrap() as f64;
                best = best.min(ms);
            }
            best
        }
    }

    /// What groups without a ray cost. Run alone, in a release build:
    /// `cargo test -p jaxe-gpu --lib --release time_groups_without_a_ray -- --ignored --nocapture`
    #[test]
    #[ignore = "measures the card of a D3D12 device"]
    fn time_groups_without_a_ray() {
        let gpu = Gpu::new();
        println!("361 launches of one group each: {:.3} ms", launched(&gpu, 1, 1, 0));
        for (across, down) in [(8, 16), (80, 16), (400, 4), (16, 100)] {
            let groups = f64::from(361 * across * down);
            let (none, all) = (launched(&gpu, across, down, 0), launched(&gpu, across, down, 32 * across));
            println!(
                "361 launches of {across} x {down}, {groups} groups: {none:.3} ms with no ray, {:.2} ns a group; {all:.3} ms \
                 with all",
                none * 1e6 / groups
            );
        }
    }
}
