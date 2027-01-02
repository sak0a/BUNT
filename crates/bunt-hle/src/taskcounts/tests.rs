use super::*;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_READONLY, PAGE_READWRITE, VirtualAlloc, VirtualProtect,
};

const TASKS: usize = ROW * 8;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn fill(&mut self, bytes: &mut [u8]) {
        bytes.fill_with(|| self.next() as u8);
    }
    /// Rows for `tasks` tasks, `waiting` of them set in each.
    fn rows(&mut self, tasks: usize, waiting: usize) -> Vec<u8> {
        let mut rows = vec![0; tasks * ROW];
        for row in rows.chunks_mut(ROW) {
            for _ in 0..waiting {
                let task = self.next() as usize % TASKS;
                row[task / 8] |= 1 << (task % 8);
            }
        }
        rows
    }
    /// A graph with these rows. All else in it is chance, the row of who waits at all too.
    fn graph(&mut self, rows: &[u8]) -> Box<Graph> {
        let mut graph = Box::new(Graph([0; GRAPH]));
        self.fill(&mut graph.0);
        graph.0[WAITING..].copy_from_slice(&(rows.as_ptr() as usize).to_le_bytes());
        graph
    }
}

/// The same by counting: each task's number for itself.
fn by_numbers(graph: &Graph, rows: &[u8], task: usize, start: bool) -> Box<Graph> {
    let mut out = Box::new(Graph(graph.0));
    let row = &rows[task * ROW..][..ROW];
    for other in 0..TASKS {
        let (at, bit) = (other / 8, other % 8);
        let old = (0..BITS).fold(0u8, |n, b| n | (graph.0[TABLE + b * ROW + at] >> bit & 1) << b);
        let one = row[at] >> bit & 1;
        let new = if start { old.wrapping_add(one) } else { old.wrapping_sub(one) } & 0x7F;
        let mut put = |row: usize, on: bool| {
            let byte = &mut out.0[TABLE + row * ROW + at];
            *byte = *byte & !(1 << bit) | u8::from(on) << bit;
        };
        (0..BITS).for_each(|b| put(b, new >> b & 1 != 0));
        put(BITS, new != 0);
    }
    out
}

#[test]
fn every_step_leaves_the_bytes_that_counting_gives() {
    let mut random = Random(0x5EED);
    for waiting in [0, 1, 2, 5, 40, 900, 9000] {
        let rows = random.rows(6, waiting);
        let mut graph = random.graph(&rows);
        for n in 0..40 {
            let (task, start) = (random.next() as usize % 6, random.next() & 1 != 0);
            let right = by_numbers(&graph, &rows, task, start);
            let mut whole = Box::new(Graph(graph.0));
            // SAFETY: all of it is ours, and the suite's processors have AVX2.
            unsafe {
                let (ours, whole) = (graph.0.as_mut_ptr(), whole.0.as_mut_ptr());
                if start {
                    step::<true, false>(ours, task as u32);
                    step::<true, true>(whole, task as u32);
                } else {
                    step::<false, false>(ours, task as u32);
                    step::<false, true>(whole, task as u32);
                }
            }
            assert!(graph.0 == right.0, "step {n}, task {task}, {waiting} wait, start {start}");
            assert!(whole.0 == right.0, "the same with all of it written");
        }
    }
    // Numbers that are small, as the title's are: the high bits stay as they are, and nought goes to the last.
    let rows = vec![0xFF; ROW];
    let mut graph = Box::new(Graph([0; GRAPH]));
    graph.0[WAITING..].copy_from_slice(&(rows.as_ptr() as usize).to_le_bytes());
    for n in 0..20 {
        let right = by_numbers(&graph, &rows, 0, n < 18);
        // SAFETY: as above.
        unsafe { if n < 18 { step::<true, false>(graph.0.as_mut_ptr(), 0) } else { step::<false, false>(graph.0.as_mut_ptr(), 0) } };
        assert!(graph.0 == right.0, "step {n}");
    }
}

/// `len` bytes of memory of their own, which are never given back.
fn pages(len: usize, protect: u32) -> usize {
    // SAFETY: new memory.
    let at = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT, protect) } as usize;
    assert_ne!(at, 0);
    at
}

/// (A write into the closed page ends the process, and the test with it.)
#[test]
fn what_no_task_waits_in_is_read_and_not_written() {
    let mut random = Random(7);
    let rows = random.rows(1, 0);
    let graph = random.graph(&rows);
    // SAFETY: as above.
    let right = by_numbers(&graph, &rows, 0, true);
    let at = pages(0x3000, PAGE_READWRITE);
    let mut before = 0;
    // SAFETY: memory of ours. First in the open page, where the eighth row is put right.
    unsafe {
        (at as *mut u8).copy_from_nonoverlapping(graph.0.as_ptr(), GRAPH);
        step::<true, false>(at as *mut u8, 0);
        assert_ne!(VirtualProtect(at as _, 0x3000, PAGE_READONLY, &mut before), 0);
        step::<true, false>(at as *mut u8, 0);
        step::<false, false>(at as *mut u8, 0);
        assert!(std::slice::from_raw_parts(at as *const u8, GRAPH) == right.0);
    }
}

/// Goes to `at` as the title's function gets there, its stack at 16 bytes: the graph in `rcx`, the task in `eax`. What
/// stands there ends with a return. The registers the loop leaves alone, after.
unsafe fn enter(at: usize, graph: *mut u8, task: u32) -> [usize; 5] {
    let (mut rax, mut rcx) = (task as usize, graph as usize);
    let (mut rdx, mut r8, mut r9) = (0x1111_usize, 0x2222_usize, 0x3333_usize);
    // SAFETY: by contract. (What the code keeps above its stack pointer has room.)
    unsafe {
        std::arch::asm!(
            "sub rsp, 0x408",
            "call {at}",
            "add rsp, 0x408",
            at = in(reg) at,
            inout("rax") rax, inout("rcx") rcx, inout("rdx") rdx, inout("r8") r8, inout("r9") r9,
            clobber_abi("win64"),
        );
    }
    [rax, rcx, rdx, r8, r9]
}

static ASKED: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

/// In the step's place: what it is given, and its stack. (It leaves other values in all it may change.)
#[unsafe(naked)]
unsafe extern "win64" fn watcher(_: *mut u8, _: u32) {
    std::arch::naked_asm!(
        "lea rax, [rip + {asked}]",
        "mov [rax], rcx",
        "mov [rax + 8], rdx",
        "mov [rax + 16], rsp",
        "xor ecx, ecx", "xor edx, edx", "xor r8d, r8d", "xor r9d, r9d",
        "ret",
        asked = sym ASKED,
    )
}

#[test]
fn the_loop_s_place_hands_over_the_task_and_keeps_the_registers() {
    let page = pages(0x1000, PAGE_EXECUTE_READWRITE);
    let code = in_place_of_the_loop(watcher as *const () as usize);
    assert!(code.len() < STARTS.1);
    // SAFETY: memory of ours: the piece, and a return where the loop ends. Between them are traps.
    unsafe {
        std::slice::from_raw_parts_mut(page as *mut u8, 0x1000).fill(0xCC);
        (page as *mut u8).copy_from_nonoverlapping(code.as_ptr(), code.len());
        ((page + STARTS.1) as *mut u8).write(0xC3);
        assert_eq!(enter(page, 0x7654_3210 as *mut u8, 0x8765), [0x8765, 0x7654_3210, 0x1111, 0x2222, 0x3333]);
    }
    let asked = ASKED.each_ref().map(|n| n.load(Relaxed));
    assert_eq!(asked[..2], [0x7654_3210, 0x8765]);
    assert_eq!(asked[2] % 16, 8, "the stack a function expects as it is called");
}

/// An image with room for the two places. The function for an end is the title's first two instructions, and then one
/// that says `2` where the table changed; the loop is traps, with a return at its end.
fn image() -> usize {
    let size = STARTS.0 + 0x3000;
    // SAFETY: new memory, of which the two pages in question are there.
    unsafe {
        let base = VirtualAlloc(std::ptr::null(), size, MEM_RESERVE, PAGE_READWRITE) as usize;
        assert_ne!(base, 0);
        let from = ENDS.0 & !0xFFF;
        assert!(!VirtualAlloc((base + from) as _, 0x3000, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
        std::slice::from_raw_parts_mut((base + from) as *mut u8, 0x3000).fill(0xCC);
        let mut ends = ENDS_ENTRY.to_vec();
        ends.extend([0xC6, 0x81, 0x50, 0x18, 0, 0, 2, 0xC3]);
        ((base + ENDS.0) as *mut u8).copy_from_nonoverlapping(ends.as_ptr(), ends.len());
        ((base + STARTS.0 + STARTS.1) as *mut u8).write(0xC3);
        base
    }
}

fn code_at(base: usize, code: &Code) -> Vec<u8> {
    // SAFETY: inside the image above.
    unsafe { std::slice::from_raw_parts((base + code.0) as *const u8, code.1) }.to_vec()
}

fn ends(base: usize) -> Ended {
    // SAFETY: the function in the image above, or the title's.
    unsafe { std::mem::transmute::<usize, Ended>(base + ENDS.0) }
}

/// [`ORIGINAL`] and [`STEPS`] are one for all.
static ONE: Mutex<()> = Mutex::new(());

#[test]
fn both_steps_are_ours_once_placed() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (base, mut random) = (image(), Random(3));
    let rows = random.rows(4, 9);
    let mut graph = random.graph(&rows);
    let at = graph.0.as_mut_ptr();
    // SAFETY: an image of ours with the code these places are for.
    unsafe {
        // Control: as it was.
        ends(base)(at, 1);
        assert_eq!(graph.0[CHANGED], 2);
        place_checked(Asked::Changes, base).unwrap();
        for task in 0..4 {
            let mut right = by_numbers(&graph, &rows, task, true);
            enter(base + STARTS.0, at, task as u32);
            assert!(graph.0 == right.0, "task {task} starts");
            right = by_numbers(&graph, &rows, task, false);
            ends(base)(at, task as i16);
            right.0[CHANGED] = 1;
            assert!(graph.0 == right.0, "task {task} ends");
        }
    }
}

#[test]
fn counting_leaves_the_title_s_step_and_sees_other_bytes() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    STEPS.line(1, 1.0);
    let (base, mut random) = (image(), Random(4));
    let rows = random.rows(1, 1);
    let mut graph = random.graph(&rows);
    let (at, before) = (graph.0.as_mut_ptr(), code_at(base, &STARTS));
    // SAFETY: as above.
    unsafe {
        place_checked(Asked::Counted, base).unwrap();
        for _ in 0..=BESIDE {
            ends(base)(at, 0);
        }
    }
    // (This image's step leaves the table alone, where ours counts.)
    assert_eq!(graph.0[CHANGED], 2);
    assert!(code_at(base, &STARTS) == before, "the loop stays");
    let n = [&STEPS.steps, &STEPS.named, &STEPS.moved, &STEPS.beside, &STEPS.other].map(|n| n.load(Relaxed));
    assert_eq!(n, [BESIDE + 1, BESIDE + 1, 1, 2, 2]);
    assert!(STEPS.ticks.load(Relaxed) > 0);
}

#[test]
fn another_build_or_other_code_is_left_alone() {
    let base = image();
    let before = [code_at(base, &ENDS), code_at(base, &STARTS)];
    for (hash, size, why) in [
        ("0", STARTS.0 + 0x3000, "another build"),
        (RETAIL_BUILD, STARTS.0 + 0x3000, "0x4e53ad0"),
        (RETAIL_BUILD, ENDS.0 + 8, "0x4e53ad0"),
    ] {
        for asked in [Asked::Counted, Asked::Changes] {
            // SAFETY: an image of ours.
            let error = unsafe { place(asked, hash, base, size) }.unwrap_err();
            assert!(error.contains(why), "{error}");
        }
    }
    assert!([code_at(base, &ENDS), code_at(base, &STARTS)] == before);
}

/// If one of the two cannot be placed, the log says that the title's run: then none is.
#[test]
fn a_step_that_cannot_be_placed_takes_the_other_back() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let base = image();
    // SAFETY: the image above: another instruction than the function begins with.
    unsafe { ((base + ENDS.0) as *mut u8).write(0x90) };
    let before = [code_at(base, &ENDS), code_at(base, &STARTS)];
    for asked in [Asked::Changes, Asked::Counted] {
        // SAFETY: as above.
        let error = unsafe { place_checked(asked, base) }.unwrap_err();
        assert!(error.starts_with("the step at an end: ") && !error.contains("stays"), "{error}");
        assert!([code_at(base, &ENDS), code_at(base, &STARTS)] == before);
    }
}

#[test]
fn nothing_is_placed_unless_asked() {
    for none in [None, Some(""), Some("0"), Some("yes"), Some("counted")] {
        assert_eq!(asked(none), Asked::Nothing, "{none:?}");
    }
    assert_eq!(asked(Some(" 1 ")), Asked::Changes);
    assert_eq!(asked(Some("count")), Asked::Counted);
}

#[test]
fn the_line_tells_a_frame_s_share() {
    let of = |n| AtomicU64::new(n);
    let steps = Steps { steps: of(4000), ticks: of(3_200_000), named: of(6000), moved: of(3000), beside: of(16), other: of(0) };
    assert_eq!(
        steps.line(2, 2e9),
        "2000 a frame, 0.800 ms a frame in the game's own step, 400 ns each (as many start, at much the same cost); \
         1.5 of 17 blocks of the table are for a task; 75 % come from another thread than the one before; ours gave \
         other bytes 0 of 16 times"
    );
    assert!(steps.line(0, 2e9).starts_with("0 a frame, 0.000 ms"));
}

/// Both steps beside the title's own, from the player's copy. No code of it is here.
#[test]
#[ignore = "requires BUNT_GAME_DIR with the supported title"]
fn the_title_s_own_steps_give_the_same_bytes() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let game = std::path::PathBuf::from(std::env::var_os("BUNT_GAME_DIR").unwrap()).join("game_scarlett_master.exe");
    let prepared = bunt_loader::prepare(&std::fs::read(game).unwrap()).unwrap();
    let dir = std::env::temp_dir().join(format!("bunt-task-counts-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let image = bunt_loader::load(&prepared, &dir).unwrap();
    let (hash, base, size) = (prepared.original_hash.to_hex(), image.base(), image.info().size_of_image as usize);
    // (The loop goes on into its function: for the test it returns.)
    let end = base + STARTS.0 + STARTS.1;
    // SAFETY: an image nobody runs, whose two places `place` checks below.
    let byte = [unsafe { *(end as *const u8) }];
    let run = |placed: bool| {
        let mut random = Random(11);
        for waiting in [0, 1, 3, 30, 3000] {
            let rows = random.rows(6, waiting);
            let mut theirs = random.graph(&rows);
            for _ in 0..200 {
                let task = random.next() as usize % 6;
                for start in [true, false] {
                    let mut right = by_numbers(&theirs, &rows, task, start);
                    // SAFETY: the title's code, or ours in its place, on a graph of ours.
                    unsafe {
                        if start {
                            enter(base + STARTS.0, theirs.0.as_mut_ptr(), task as u32);
                        } else {
                            ends(base)(theirs.0.as_mut_ptr(), task as i16);
                            right.0[CHANGED] = 1;
                        }
                    }
                    assert!(theirs.0 == right.0, "placed {placed}, task {task}, {waiting} wait, start {start}");
                }
            }
        }
    };
    // SAFETY: as above.
    unsafe { bunt_loader::patch(end, &byte, &[0xC3]) }.unwrap();
    run(false);
    // SAFETY: as above.
    unsafe { place(Asked::Changes, &hash, base, size) }.unwrap();
    run(true);
    // SAFETY: nothing of it is used after this.
    unsafe { image.unload() };
    std::fs::remove_file(dir.join(prepared.file_name())).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
