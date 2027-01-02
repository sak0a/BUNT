use super::*;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Diagnostics::Debug::{IMAGE_RUNTIME_FUNCTION_ENTRY, RtlAddFunctionTable};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_EXECUTE_READWRITE, VirtualAlloc};

fn functions(f: &[u32]) -> [u32; DEEP] {
    let mut out = [0; DEEP];
    out[..f.len()].copy_from_slice(f);
    out
}

fn wait(begin_ms: u64, ms: u64, of: &[u32]) -> Wait {
    Wait { begin: begin_ms * 1000, us: ms * 1000, from: 5, functions: functions(of), held: false }
}

/// The load is counted from the last look for a press, and ends with the loading screen.
#[test]
fn a_load_begins_with_the_press() {
    let held = Wait { held: true, ..wait(1_000, 4_000, &[PRESS, 7]) };
    let streamed = Wait { from: STREAMING[2] as u32, ..wait(7_000, 30, &[9]) };
    let all = [
        // Before the press: no load.
        wait(500, 300, &[1, ROOM]),
        held,
        wait(5_000, 1_000, &[PRESS, 7]),
        wait(6_000, 700, &[1, 2, ROOM, 7]),
        wait(6_800, 200, &[RENDER]),
        streamed,
        wait(7_100, 10, &[1, JOBS[0]]),
        wait(7_200, 20, &[1, JOBS[1]]),
        wait(7_300, 50, &[3]),
        wait(7_400, 100, &[1, 2, ROOM, 7]),
        // It goes on past the end, and the next begins after it.
        wait(9_900, 500, &[3]),
        wait(10_001, 900, &[RENDER]),
    ];
    let sums = add_up(&all, [2_000_000, 10_000_000]);
    assert_eq!((sums.press, sums.held, sums.load), (5_000_000, 4_000_000, 4_000_000));
    assert_eq!(sums.groups, [800_000, 200_000, 30_000, 30_000, 150_000]);
    assert_eq!(
        sums.most[..3],
        [
            (functions(&[1, 2, ROOM, 7]), 800_000, 2),
            (functions(&[RENDER]), 200_000, 1),
            (functions(&[3]), 150_000, 2),
        ]
    );
    // From the pause menu nobody presses behind a loading screen.
    let sums = add_up(&all[3..5], [6_000_000, 8_000_000]);
    assert_eq!((sums.press, sums.load, sums.groups[0]), (0, 2_000_000, 700_000));
    assert_eq!(add_up(&[], [0, 0]), Load::default());
}

/// Functions of a stand-in for the title, each of which calls one with what it was given, and with
/// the tables by which Windows finds their callers.
fn write_functions(base: usize, calls: &[(u32, usize)]) {
    let mut table = Vec::new();
    for &(at, to) in calls {
        let mut code = vec![0x48, 0x83, 0xEC, 0x28, 0x48, 0xB8]; // sub rsp, 28h; mov rax, to
        code.extend(to.to_le_bytes());
        code.extend([0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x28, 0xC3]); // call rax; add rsp, 28h; ret
        let end = code.len() as u32;
        code.resize(32, 0xCC);
        code.extend([1, 4, 1, 0, 4, 0x42, 0, 0]); // UNWIND_INFO: 28h bytes from offset 4
        let to = (base + at as usize) as *mut u8;
        // SAFETY: the reserved range of `super::super::tests::title`.
        unsafe {
            assert!(!VirtualAlloc(to.cast(), code.len(), MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), to, code.len());
        }
        let mut entry = IMAGE_RUNTIME_FUNCTION_ENTRY { BeginAddress: at, EndAddress: at + end, ..Default::default() };
        entry.Anonymous.UnwindInfoAddress = at + 32;
        table.push(entry);
    }
    table.sort_by_key(|e| e.BeginAddress);
    let table = table.leak();
    // SAFETY: lives as long as the program.
    assert!(unsafe { RtlAddFunctionTable(table.as_ptr(), table.len() as u32, base as u64) });
}

/// The whole way, in a process of its own: the title's main thread waits in its functions, through
/// what the title is bound to, and the log says for what once the loading screen is gone.
#[test]
fn the_log_says_what_the_main_thread_waited_for() {
    const HERE: &str = "modules::waits::loading::mains::tests::the_log_says_what_the_main_thread_waited_for";
    const CHILD: &str = "JAXE_TEST_LOAD_MAIN";
    if std::env::var_os(CHILD).is_none() {
        let run = |asked: &str| {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--nocapture", HERE])
                .envs([(CHILD, asked), ("JAXE_LOAD_WAITS", asked), ("JAXE_LOG", "info"), ("NO_COLOR", "1")])
                .env_remove("JAXE_LOAD_TICKS")
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"), "{log}");
            log
        };
        let off = run("0");
        assert!(off.contains("loading screen: gone") && !off.contains("JAXE_LOAD_WAITS"), "{off}");
        let log = run("1");
        let lines: Vec<_> = log.lines().collect();
        let told = |what: &str| {
            let found: Vec<_> = (0..lines.len()).filter(|&i| lines[i].contains(what)).collect();
            assert_eq!(found.len(), 1, "{what}: {log}");
            found[0]
        };
        let at = told("main thread waited for (JAXE_LOAD_WAITS)");
        let value_at = |at: usize, name: &str| -> u64 {
            let (_, rest) = lines[at].split_once(&format!(" {name}=")).unwrap_or_else(|| panic!("{name}: {log}"));
            rest.split(' ').next().unwrap().parse().unwrap()
        };
        let value = |name: &str| value_at(at, name);
        // (Each wait is at least as long as it says. How much longer is up to how busy the PC is.)
        assert!(value("press_ms") >= 99 && value("input_held_ms") == 0, "{log}");
        assert!(value("pipelines_ms") >= 79, "{log}");
        assert!(value("render_ms") >= 29, "{log}");
        assert!(value("jobs_ms") == 0 && value("streaming_ms") == 0, "{log}");
        let all: u64 = ["pipelines_ms", "render_ms", "other_ms", "ran_ms"].map(value).iter().sum();
        assert!(all.abs_diff(value("load_ms")) <= 4, "{log}");
        // By the functions, and nothing of the other thread's second.
        let longest = told("its longest waits from the press on");
        let most: Vec<_> = lines[longest + 1..].iter().take_while(|l| l.starts_with("  ")).collect();
        let of = |name: &str| most.iter().filter(|l| l.ends_with(name)).count();
        assert_eq!(of(&format!(" in 2: {ROOM:#x} < 0x812620")), 1, "{log}");
        assert_eq!(of(&format!(" in 1: {RENDER:#x}")), 1, "{log}");
        assert!(most.iter().all(|l| !l.contains("0x700000")), "{log}");
        let at = told("the title built its render phases");
        let value = |name: &str| value_at(at, name);
        assert!(value("ms") >= 99 && value("ms") >= value("waited_for_room_ms"), "{log}");
        assert!(value("waited_for_room_ms") >= 79 && value("after_ms") < value("ms"), "{log}");
        assert_eq!(value("created"), 0, "{log}");
        return;
    }
    jaxe_core::logging::init();
    let asked = std::env::var(CHILD).unwrap() == "1";
    let module = crate::modules::waits::module();
    let bound = |name: &str| module.exports.iter().find(|e| e.name == name).map(|e| e.address as usize);
    assert_eq!(bound("WaitForSingleObject").is_some(), asked, "else the title has Windows' own");
    let object = bound("WaitForSingleObject")
        .unwrap_or(windows_sys::Win32::System::Threading::WaitForSingleObject as *const () as usize);
    let sleep = bound("Sleep").unwrap();
    let base = super::super::tests::title();
    crate::runtime::set_main_image(base);
    crate::runtime::set_image_size(base, super::super::ASKS + 0x2000);
    const LOOP: u32 = 0x81_2620;
    const OTHER: u32 = 0x70_0000;
    let calls = [
        (PRESS, sleep),
        (ROOM, object),
        (LOOP, base + ROOM as usize),
        (RENDER, sleep),
        (OTHER, sleep),
    ];
    write_functions(base, &calls);
    // SAFETY: the stand-in, which nothing runs yet.
    unsafe { super::super::install(super::super::KNOWN_BLAKE3, base) };
    let call = move |at: u32, a: usize, b: u32| {
        // SAFETY: a function of the stand-in's, which hands on what it is given.
        unsafe { std::mem::transmute::<usize, extern "system" fn(usize, u32) -> u32>(base + at as usize)(a, b) }
    };
    use std::sync::atomic::AtomicU32;
    static DONE: AtomicU32 = AtomicU32::new(0);
    let drawn = std::thread::spawn(move || {
        while DONE.load(Relaxed) < 2 {
            super::super::tests::asks(base);
        }
    });
    let other = std::thread::spawn(move || {
        call(OTHER, 1_000, 0);
        DONE.fetch_add(1, Relaxed);
    });
    let main = std::thread::Builder::new()
        .name("title-main".into())
        .spawn(move || {
            // SAFETY: an event of our own that nobody sets.
            let event = unsafe {
                windows_sys::Win32::System::Threading::CreateEventW(std::ptr::null(), 0, 0, std::ptr::null())
            } as usize;
            call(LOOP, event, 50);
            for _ in 0..3 {
                call(PRESS, 33, 0);
            }
            let built = building_phases(|| {
                std::thread::sleep(Duration::from_millis(20));
                [(); 2].map(|()| call(LOOP, event, 40))
            });
            assert_eq!(built, [windows_sys::Win32::Foundation::WAIT_TIMEOUT; 2]);
            // (One that only asks is no wait.)
            call(LOOP, event, 0);
            call(RENDER, 30, 0);
            DONE.fetch_add(1, Relaxed);
        })
        .unwrap();
    for thread in [main, other, drawn] {
        thread.join().unwrap();
    }
    let until = Instant::now() + Duration::from_secs(20);
    while super::super::stands() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!super::super::stands());
}
