use super::*;
use crate::recording::{Frames, phase, run, spin};
use std::sync::atomic::{AtomicBool, AtomicI32};

#[test]
fn a_place_is_stamped_when_something_comes_there_and_goes_ahead_with_it() {
    for write in [5, 0, 1, 126] {
        let stamps = Stamps::new();
        let at = |i: usize| stamps.at[(write + i) % RING].load(Ordering::Relaxed);
        // The first is known alone: what was there before it came at some time.
        stamps.upto(write, 7);
        assert_eq!((at(0), at(RING - 1)), (7, 0));
        stamps.upto((write + 1) % RING, 8);
        // Two came since anyone looked, and none.
        stamps.upto((write + 3) % RING, 9);
        stamps.upto((write + 3) % RING, 10);
        assert_eq!([0, 1, 2, 3, 4].map(at), [7, 8, 9, 9, 0]);
        // The third behind goes ahead of the two before it.
        stamps.upto((write + 4) % RING, 11);
        stamps.moved((write + 1) % RING, 2);
        assert_eq!([0, 1, 2, 3, 4].map(at), [7, 8, 11, 9, 9]);
        stamps.moved(write, 0);
        assert_eq!(at(1), 8);
    }
}

/// The title's queue in a stand-in image: its words, its functions and the calls it makes at their places.
struct Title {
    base: usize,
    q: PhaseQueue,
}

static HELD: AtomicBool = AtomicBool::new(false);
/// Two threads' starts, and the end of each job.
static EVENTS: [AtomicBool; 2 + 6] = [const { AtomicBool::new(false) }; 2 + 6];
/// What phase 78 waits for: below 0 when it is there.
static THERE: AtomicI32 = AtomicI32::new(0);
/// Of this frame: the jobs taken and over, and whether all of the first batch is queued.
static TOOK: [AtomicBool; 6] = [const { AtomicBool::new(false) }; 6];
static OVER: [AtomicBool; 6] = [const { AtomicBool::new(false) }; 6];
static QUEUED: AtomicBool = AtomicBool::new(false);
/// Threads that took their null.
static LEFT: AtomicU32 = AtomicU32::new(0);

fn until(what: impl Fn() -> bool) {
    while !what() {
        std::thread::yield_now();
    }
}

extern "system" fn lock(ring: usize) -> usize {
    assert_eq!(ring, 7);
    until(|| !HELD.swap(true, Ordering::Acquire));
    1
}

extern "system" fn set_event(event: usize) -> usize {
    EVENTS[event].store(true, Ordering::Release);
    1
}

extern "system" fn wait(event: usize) -> usize {
    until(|| EVENTS[event].swap(false, Ordering::Acquire));
    0
}

/// A phase as the title writes it, and what it does here: how long it takes, and from when on. (A busy processor
/// brings the other thread late, and that must change nothing here.)
#[repr(C)]
struct Phase([usize; 4], u64, From);

/// A job as the title writes it.
#[repr(C)]
struct Task {
    phase: *const Phase,
    rest: [usize; 4],
    pages: AtomicU32,
    number: u32,
}

/// The pages left for all in the stand-in image, and who sees the fewest of this frame: the render thread or one that
/// comes for a job.
static PAGES: AtomicUsize = AtomicUsize::new(0);
static RENDER_SEES: AtomicBool = AtomicBool::new(false);

fn title_pages_left() -> usize {
    bunt_game::hooks::hooks(bunt_game::KNOWN_BUILDS[0].blake3).unwrap().render_phases.unwrap().queue.unwrap().pages_left
}

fn pages_left() -> &'static AtomicU32 {
    // SAFETY: a word of the image, for as long as the test runs.
    unsafe { AtomicU32::from_ptr(PAGES.load(Ordering::Acquire) as *mut u32) }
}

#[derive(PartialEq)]
enum From {
    Now,
    /// All is queued, and 78 taken before. Its end lets 78 go on.
    Queued,
    /// The other thread has taken its null.
    Left,
}

/// Where the image has what belongs to contexts, and two threads' contexts of 16 bytes: a number and a place.
const CONTEXTS: usize = 0x2_0000;
const SEATS: [(usize, u8, u32); 3] = [(0x100, 0, 1), (0x110, 5, 6), (0x120, 1, 2)];

extern "system" fn exec(task: usize, draws: usize, second: usize) -> u64 {
    // SAFETY: a job of the test's, whose phase is one too.
    let (phase_of, pages) = unsafe { (&*(*(task as *const Task)).phase, &(*(task as *const Task)).pages) };
    if phase_of.2 == From::Queued {
        // Its lists are the last of both its contexts, the second of which only one thread has.
        for context in [draws, second].into_iter().filter(|&c| c != 0) {
            // SAFETY: a context of the test's, and the entry of its number in the image.
            unsafe {
                let number = usize::from((context as *const u8).read());
                let entry =
                    (PAGES.load(Ordering::Acquire) - title_pages_left() + CONTEXTS + 8 + number * 8) as *mut u64;
                entry.write(entry.read() + 1);
            }
        }
        // It takes 30 pages, ten of them of those left for all, behind the look of whoever took 78.
        until(|| TOOK[1].load(Ordering::Acquire));
        pages.store(40 | 30 << 8 | 10 << 16, Ordering::Relaxed);
        if RENDER_SEES.load(Ordering::Acquire) {
            pages_left().store(34, Ordering::Release);
        }
    }
    // SAFETY: no record.
    let at = unsafe { phase((phase_of.0[3] >> 32) as u32, 0) };
    until(|| match phase_of.2 {
        From::Now => true,
        From::Queued => QUEUED.load(Ordering::Acquire),
        From::Left => LEFT.load(Ordering::Acquire) == 1,
    });
    // (As where a recording thread hands lists on itself: that is not the render thread's time.)
    hands_on(|| spin(phase_of.1));
    drop(at);
    if phase_of.2 == From::Queued {
        pages_left().store(44, Ordering::Release);
        THERE.store(-1, Ordering::Release);
    }
    if phase_of.0[3] >> 32 == 4 && !RENDER_SEES.load(Ordering::Acquire) {
        // Until its thread has come for the next.
        pages_left().store(30, Ordering::Release);
    }
    0
}

impl Title {
    fn new(q: PhaseQueue) -> Self {
        use windows_sys::Win32::System::Memory as m;
        // SAFETY: address space of the test's own, with the title's calls, each in a function of its own, and its
        // functions, which go on in ours.
        unsafe {
            let base =
                m::VirtualAlloc(std::ptr::null(), q.pages_left + 0x1000, m::MEM_RESERVE, m::PAGE_NOACCESS) as usize;
            assert_ne!(base, 0);
            let put = |rva: usize, code: &[u8]| {
                let at = base + rva;
                assert!(
                    !m::VirtualAlloc(at as *const _, code.len(), m::MEM_COMMIT, m::PAGE_EXECUTE_READWRITE).is_null()
                );
                std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
            };
            for (rva, function) in [
                (q.lock, lock as *const () as usize),
                (q.set_event, set_event as *const () as usize),
                (q.exec, exec as *const () as usize),
                (q.wait, wait as *const () as usize),
            ] {
                // mov rax, function; jmp rax
                put(rva, &[&[0x48, 0xB8][..], &function.to_le_bytes(), &[0xFF, 0xE0]].concat());
            }
            for site in [q.pop_lock, q.exec_call, q.push_lock, q.end_lock, q.wake, q.done_wait] {
                // sub rsp, 28h; call; add rsp, 28h; ret
                put(
                    site.rva - 4,
                    &[&[0x48, 0x83, 0xEC, 0x28][..], &site.bytes, &[0x48, 0x83, 0xC4, 0x28, 0xC3]].concat(),
                );
            }
            put(q.ring, &[0; 0x400 + 0x24]);
            // Numbers 2 to 4 and 6 to 10 are free, and the places 3 to 5 and 7 to 11.
            put(CONTEXTS, &[0x1C, 0x3E, 0xB8, 0x0F]);
            put(CONTEXTS + 0x80, &[46u32, 38, 32, 28, 24, 999].map(u32::to_le_bytes).concat());
            for (at, number, place) in SEATS {
                put(CONTEXTS + at, &[[number, 0, 0, 0], place.to_le_bytes()].concat());
            }
            put(q.pages_left, &44u32.to_le_bytes());
            PAGES.store(base + q.pages_left, Ordering::Release);
            Self { base, q }
        }
    }

    fn call(&self, site: bunt_game::hooks::CallSite, a: usize) {
        self.call_with(site, [a, 0, 0]);
    }

    fn call_with(&self, site: bunt_game::hooks::CallSite, [a, b, c]: [usize; 3]) {
        // SAFETY: the function around that call, made in `new`.
        let call: extern "system" fn(usize, usize, usize) -> u64 =
            unsafe { std::mem::transmute(self.base + site.rva - 4) };
        call(a, b, c);
    }

    fn word(&self, rva: usize) -> &AtomicU32 {
        // SAFETY: a word of the image, for as long as the test runs.
        unsafe { AtomicU32::from_ptr((self.base + rva) as *mut u32) }
    }

    fn place(&self, i: u32) -> &AtomicUsize {
        // SAFETY: as above.
        unsafe { AtomicUsize::from_ptr((self.base + self.q.ring + i as usize * 8) as *mut usize) }
    }

    fn put(&self, site: bunt_game::hooks::CallSite, task: usize) {
        self.call(site, 7);
        let write = (self.word(self.q.write_at).load(Ordering::Relaxed) + 1) % RING as u32;
        self.word(self.q.write_at).store(write, Ordering::Relaxed);
        self.place(write).store(task, Ordering::Relaxed);
        self.word(self.q.count_at).fetch_add(1, Ordering::Relaxed);
        HELD.store(false, Ordering::Release);
    }

    /// The title's recording thread, until its first null.
    fn records(&self, contexts: [usize; 2], took: impl Fn(usize), done: impl Fn(usize)) {
        loop {
            self.call(self.q.pop_lock, 7);
            let count = self.word(self.q.count_at);
            if count.load(Ordering::Relaxed) == 0 {
                HELD.store(false, Ordering::Release);
                std::thread::yield_now();
                continue;
            }
            count.fetch_sub(1, Ordering::Relaxed);
            let read = (self.word(self.q.read_at).load(Ordering::Relaxed) + 1) % RING as u32;
            self.word(self.q.read_at).store(read, Ordering::Relaxed);
            let task = self.place(read).load(Ordering::Relaxed);
            HELD.store(false, Ordering::Release);
            if task == 0 {
                return;
            }
            took(task);
            // SAFETY: a job of the test's, whose phase is one too.
            let waits = unsafe { (*(*(task as *const Task)).phase).0[0] };
            until(|| waits == 0 || THERE.load(Ordering::Acquire) < 0);
            self.call_with(self.q.exec_call, [task, contexts[0], contexts[1]]);
            done(task);
        }
    }
}

/// Phase 78 stands until 3 is over, 1.5 ms after it was taken. 6 is queued behind 4 and long. The render thread
/// records 62 itself, and 1 comes 1 ms after 5 is over in the batch behind it.
#[test]
fn the_title_s_threads_are_seen_from_the_queue_to_the_job() {
    const CHILD: &str = "BUNT_TEST_RECORDING_QUEUE_CHILD";
    let Ok(child) = std::env::var(CHILD) else {
        for (order, times) in [("0", "1"), ("longest", "1"), ("longest", "0"), ("other code", "1")] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "recording::queue::tests::the_title_s_threads_are_seen_from_the_queue_to_the_job"])
                .envs([(CHILD, order), ("BUNT_SUBRENDER_ORDER", order), ("BUNT_RECORD_TIMES", times)])
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && out.contains("1 passed"),
                "{order} {times}: {out}{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return;
    };
    let hash = bunt_game::KNOWN_BUILDS[0].blake3;
    let title = Title::new(bunt_game::hooks::hooks(hash).and_then(|h| h.render_phases).and_then(|p| p.queue).unwrap());
    let q = title.q;
    let sites = [q.push_lock, q.end_lock, q.wake, q.done_wait];
    // SAFETY: places of the test's own image.
    let place = |site: bunt_game::hooks::CallSite| unsafe { &mut *((title.base + site.rva) as *mut [u8; 5]) };
    if child == "other code" {
        place(q.wake)[2] ^= 1;
        let before = sites.map(|site| *place(site));
        crate::phase_order::install(hash, title.base);
        assert_eq!(sites.map(|site| *place(site)), before, "none of the four without all of them");
        assert_ne!(*place(q.pop_lock), q.pop_lock.bytes);
        return;
    }
    crate::phase_order::install(hash, title.base);
    let contexts = bunt_game::hooks::Contexts {
        number_at: 0,
        place_at: 4,
        drawing_free: CONTEXTS,
        second_free: CONTEXTS + 1,
        second_from: 5,
        places_free: CONTEXTS + 2,
        last_lists: CONTEXTS + 8,
        numbers: 11,
        pages_kept: CONTEXTS + 0x80,
    };
    super::super::contexts::install(contexts, title.base);
    assert!(sites.iter().all(|&site| (*place(site) != site.bytes) == wanted()));
    let one = |id: usize, us, waits: bool, from| {
        let there = if waits { &THERE as *const _ as usize } else { 0 };
        Phase([there, title.base + id, 0, id << 32], us, from)
    };
    let phases = [
        one(3, 1_500, false, From::Queued),
        one(78, 500, true, From::Now),
        one(4, 500, false, From::Now),
        one(6, 5_000, false, From::Left),
        one(5, 300, false, From::Now),
        one(1, 1_000, false, From::Now),
    ];
    let jobs: [Task; 6] =
        std::array::from_fn(|i| Task { phase: &phases[i], rest: [0; 4], pages: AtomicU32::new(0), number: i as u32 });
    assert_eq!((std::mem::offset_of!(Task, pages), jobs[5].number), (q.task_pages, 5));
    let task = |i: usize| &jobs[i] as *const _ as usize;
    let start = jobs.as_ptr() as usize;
    let number = |task: usize| (task - start) / size_of::<Task>();
    const FRAMES: usize = 24;
    let order = std::sync::Mutex::new(Vec::new());
    let batch = |jobs: std::ops::Range<usize>, between: &dyn Fn(usize)| {
        for (n, i) in jobs.clone().enumerate() {
            title.put(q.push_lock, task(i));
            if n < 2 {
                title.call(q.wake, n);
            }
            between(i);
        }
        for _ in 0..2 {
            title.put(q.end_lock, 0);
        }
        QUEUED.store(true, Ordering::Release);
        for i in jobs {
            title.call(q.done_wait, 2 + i);
            // (Handing its lists on, and our part of that.)
            spin(20);
            hands_on(|| spin(30));
        }
        // (The title does not wait for this. A thread that is late here would take its null in the next batch.)
        until(|| LEFT.compare_exchange(2, 0, Ordering::AcqRel, Ordering::Relaxed).is_ok());
    };
    let over = AtomicBool::new(false);
    std::thread::scope(|threads| {
        for event in 0..2 {
            let (title, order, number, over) = (&title, &order, &number, &over);
            threads.spawn(move || {
                loop {
                    wait(event);
                    if over.load(Ordering::Acquire) {
                        return;
                    }
                    let took = |task| {
                        order.lock().unwrap().push(number(task));
                        TOOK[number(task)].store(true, Ordering::Release);
                    };
                    let done = |task| {
                        OVER[number(task)].store(true, Ordering::Release);
                        set_event(2 + number(task));
                    };
                    let of = |seat: usize| title.base + CONTEXTS + SEATS[seat].0;
                    title.records(if event == 0 { [of(0), of(1)] } else { [of(2), 0] }, took, done);
                    LEFT.fetch_add(1, Ordering::AcqRel);
                }
            });
        }
        for n in 0..FRAMES {
            RENDER_SEES.store(n % 2 == 0, Ordering::Release);
            TOOK.iter().chain(&OVER).for_each(|flag| flag.store(false, Ordering::Release));
            THERE.store(0, Ordering::Release);
            QUEUED.store(false, Ordering::Release);
            run(|| {
                batch(0..4, &|i| {
                    // (6 may go ahead of 4, not of 78.)
                    until(|| {
                        i != 1
                            || TOOK[1].load(Ordering::Acquire)
                                && (!RENDER_SEES.load(Ordering::Acquire) || pages_left().load(Ordering::Acquire) == 34)
                    });
                    spin(200);
                });
                pages_left().store(44, Ordering::Release);
                // SAFETY: no record.
                let own = unsafe { phase(62, 0) };
                spin(1_000);
                drop(own);
                batch(4..6, &|_| {
                    until(|| OVER[4].load(Ordering::Acquire));
                    if !TOOK[5].load(Ordering::Acquire) {
                        spin(1_000);
                    }
                });
                0
            });
        }
        over.store(true, Ordering::Release);
        (0..2).for_each(|event| _ = set_event(event));
    });
    // With the longest first 6 goes ahead of 4 once its time is known. Without, and with the times alone, never.
    let order = order.into_inner().unwrap();
    assert_eq!(order.len(), FRAMES * 6);
    let ahead =
        order.chunks(6).filter(|frame| frame.iter().position(|&n| n == 3) < frame.iter().position(|&n| n == 2)).count();
    if child == "longest" {
        assert!(ahead > 0)
    } else {
        assert_eq!(ahead, 0)
    };
    let contexts = super::super::contexts::says();
    if !wanted() {
        assert_eq!(contexts, None);
        frames(|f: &mut Frames| assert_eq!((f.number, f.batches.len(), f.left.len()), (0, 0, 0)));
        return;
    }
    // Phase 3 is one job of several, and whichever thread has it changes its own entries.
    let contexts = contexts.expect("the threads' contexts were seen");
    assert!(contexts.starts_with(
        "contexts by number: those that draw 0 in place 1, 1 in place 2; those for compute queues 5 in place 6. "
    ));
    assert!(contexts.contains(" numbers 2 3 4 and 6 7 8 9 10, places 3 4 5 7 8 9 10 11. "), "{contexts}");
    assert!(contexts.ends_with("Pages kept for the oldest jobs: 46 38 32 28 24"), "{contexts}");
    // (Who takes it is not said, but that both contexts of the first thread are seen in the same jobs is.)
    let of = |what: &str| {
        contexts.split_once(what).unwrap_or_else(|| panic!("{contexts}")).1.split_once(" %").unwrap().0.to_owned()
    };
    assert_eq!(of("drawing 0: "), of("for compute queues 5: "));
    assert!(of("drawing 0: ") != "0" || of(", 1: ") != "0", "{contexts}");
    // Each thread came once for each wake.
    frames(|f| {
        let came = f.jobs.iter().filter_map(|j| j.from?.came).chain(f.left.iter().filter_map(|l| l.came)).count();
        assert_eq!((came, f.wakes.len(), f.left.len()), (4, 4, 4));
    });
    // (Closes the last one.)
    run(|| 0);
    frames(|f| {
        assert_eq!((f.sums.len(), f.late), (FRAMES, 0));
        let came = |id: u32| {
            let c = &f.phases.iter().find(|p| p.phase == Some(id)).unwrap().came;
            assert_eq!(c.jobs, FRAMES as u64, "{id}");
            [c.batch, c.queued, c.had, c.begun, c.stood_us].map(|sum| sum / c.jobs)
        };
        let [three, late, four, six, one] = [3, 78, 4, 6, 1].map(came);
        assert_eq!([three, late, six, one].map(|c| c[0]), [1, 1, 1, 2]);
        // 78 was there and taken long before 3 was over, and stood for the rest of it.
        assert!(late[2] + 1_400 <= late[3] && late[4] >= 1_400 && three[4] == 0, "{three:?} {late:?}");
        // Each keeps the moment it was queued, whoever goes ahead.
        assert!(four[1] + 150 <= six[1] && six[1] <= six[2], "{four:?} {six:?}");
        // The lighting came late: behind 6, 62, 5 and 1 ms of the render thread's.
        assert!(one[1] >= 5_000 + 1_000 + 300 + 1_000 && one[2] >= one[1], "{one:?}");
        let median =
            |of: &dyn Fn(&super::super::Threads) -> u64| super::super::median(f.sums.iter().map(|s| of(&s.threads)));
        assert_eq!([median(&|t| t.threads), median(&|t| t.batches)], [2, 2]);
        let [recorded, stood, empty, _, _, tail, none] = std::array::from_fn(|i| median(&|t| t.does[i]));
        assert!(
            recorded >= 1_500 + 500 + 500 + 5_000 + 300 + 1_000 && stood >= 1_400 && empty >= 900,
            "{recorded} {stood} {empty}"
        );
        assert!(tail >= 4_900 && none >= 2_000, "{tail} {none}");
        // The render thread queued for 4 times 0.2 ms and once until 5 was over and 1 ms on, waited for the first batch
        // meanwhile and then for 6, and handed 6 jobs' lists on.
        let spent = |of: fn(&Spent) -> u64| median(&|t| of(&t.spent));
        let (queueing, waited, handed) = (median(&|t| t.queueing), spent(|s| s.waited), spent(|s| s.handed));
        assert!(
            queueing >= 2_000 && waited >= 1_300 + 5_000 && (180..5_000).contains(&handed),
            "{queueing} {waited} {handed}"
        );
        assert!(median(&|t| t.rest) >= handed + 100, "{:?}", f.sums[0].threads);
        // In every other frame the render thread saw the fewest as it queued 4 and 6, else who came behind 4.
        for (n, sum) in f.sums.iter().enumerate() {
            let fewest = if n % 2 == 0 { 34 } else { 30 };
            assert_eq!(sum.threads.pages, Pages { fewest, most: 44, had: 30, shared: 10 }, "{n}");
        }
        // What stands there waits, and so says the first line.
        assert!(super::super::median(f.sums.iter().map(|s| s.waited)) >= 1_400);
    });
}

#[test]
fn the_calls_name_the_functions_they_stand_in_for() {
    let q = bunt_game::hooks::hooks(bunt_game::KNOWN_BUILDS[0].blake3).unwrap().render_phases.unwrap().queue.unwrap();
    for (site, target) in [(q.push_lock, q.lock), (q.end_lock, q.lock), (q.wake, q.set_event), (q.done_wait, q.wait)] {
        let [call, to @ ..] = site.bytes;
        assert_eq!((call, (site.rva + 5).wrapping_add_signed(i32::from_le_bytes(to) as isize)), (0xE8, target));
    }
}
