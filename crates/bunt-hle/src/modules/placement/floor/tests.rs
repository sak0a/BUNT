use super::super::{GetThreadPriority as title_reads, SetThreadPriority as title_sets};
use super::*;

use std::cell::Cell;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

#[test]
fn the_switch_says_when_and_is_off() {
    assert_eq!([None, Some(""), Some("0"), Some("off"), Some("-1")].map(asked), [When::Never; 5]);
    assert_eq!([Some("1"), Some(" on ")].map(asked), [When::Late; 2]);
    assert_eq!(asked(Some("always")), When::Always);
}

/// What Windows says of the calling thread.
fn real() -> i32 {
    // SAFETY: what stands for the calling thread.
    unsafe { GetThreadPriority(GetCurrentThread()) }
}

fn title_says() -> i32 {
    // SAFETY: as above.
    title_reads(unsafe { GetCurrentThread() })
}

/// A wait as the title makes it: through the function it is bound to.
fn waits(event: usize) -> u32 {
    let hook = crate::modules::waits::module().exports.into_iter().find(|e| e.name == "WaitForSingleObject");
    let Some(hook) = hook else {
        // SAFETY: the test's event.
        return unsafe { WaitForSingleObject(event as HANDLE, INFINITE) };
    };
    // SAFETY: the function of that name.
    let hook: extern "system" fn(HANDLE, u32) -> u32 = unsafe { std::mem::transmute(hook.address) };
    hook(event as HANDLE, INFINITE)
}

fn event() -> usize {
    // SAFETY: an event of the test's, which stays open.
    unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) as usize }
}

fn signal(event: usize) {
    // SAFETY: as above.
    assert_ne!(unsafe { SetEvent(event as HANDLE) }, 0);
}

/// A thread the title lowered, which does what it is given and says what it had.
fn lowered_thread(to: i32) -> (Sender<Box<dyn FnOnce() + Send>>, JoinHandle<()>) {
    let (give, given) = channel::<Box<dyn FnOnce() + Send>>();
    let thread = std::thread::spawn(move || {
        // SAFETY: what stands for the calling thread.
        assert_ne!(title_sets(unsafe { GetCurrentThread() }, to), 0);
        for work in given {
            work();
        }
    });
    (give, thread)
}

/// Runs `work` there while the calling thread waits for it. What it gave, and the priorities there
/// after the wait: Windows' and what the title is told.
fn while_waiting<R: Send + 'static>(
    there: &Sender<Box<dyn FnOnce() + Send>>,
    work: impl FnOnce() -> R + Send + 'static,
) -> (R, [i32; 2]) {
    let (say, said) = channel();
    let done = event();
    let tell = say.clone();
    there
        .send(Box::new(move || {
            tell.send(Ok(work())).ok().unwrap();
            signal(done);
        }))
        .unwrap();
    assert_eq!(waits(done), WAIT_OBJECT_0);
    there.send(Box::new(move || say.send(Err([real(), title_says()])).ok().unwrap())).unwrap();
    match (said.recv().unwrap(), said.recv().unwrap()) {
        (Ok(r), Err(after)) => (r, after),
        _ => panic!("not in order"),
    }
}

/// No test hangs, and none fails because the machine is busy.
const MUCH: Duration = Duration::from_secs(20);

/// Until it is raised: how it stands then.
fn until_raised() -> [i32; 2] {
    let begun = Instant::now();
    while real() < NORMAL && begun.elapsed() < MUCH {
        std::thread::sleep(Duration::from_millis(1));
    }
    [real(), title_says()]
}

thread_local! {
    /// How often the calling thread raised them.
    pub(super) static LATE_WAITS: Cell<u32> = const { Cell::new(0) };
}

const CHILD: &str = "BUNT_TEST_PRIO_FLOOR";

#[test]
fn lowered_threads_are_at_normal_while_the_frame_waits_late_and_only_then() {
    if let Ok(mode) = std::env::var(CHILD) {
        return in_a_process_of_its_own(&mode);
    }
    for (switch, limit) in [("0", "normal"), ("1", "normal"), ("1", "1"), ("always", "normal")] {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["lowered_threads_are_at_normal_while_the_frame_waits_late_and_only_then", "--nocapture"])
            .env(CHILD, switch)
            .env("BUNT_TITLE_PRIO_FLOOR", switch)
            .env("BUNT_TITLE_PRIO_CLAMP", limit)
            .env("BUNT_WAIT_SPIN_US", if limit == "1" { "0" } else { "50" })
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && said.contains("1 passed"), "{switch} {limit}: {said}{err}");
    }
}

fn in_a_process_of_its_own(mode: &str) {
    let (low, first) = lowered_thread(-1);
    let (lower, second) = lowered_thread(-2);
    // Of a thread that the frame does not go through nobody asks how long it waits.
    let slow = || {
        std::thread::sleep(Duration::from_millis(40));
        [real(), title_says()]
    };
    let usual = if mode == "always" { [0, -1] } else { [-1, -1] };
    // Level with the title's job workers, wherever those are.
    let high = if std::env::var("BUNT_TITLE_PRIO_CLAMP").as_deref() == Ok("1") { 1 } else { 0 };
    assert_eq!(while_waiting(&low, slow), (usual, usual));
    bunt_gpu::freeze::i_am(bunt_gpu::freeze::Role::Render);
    // In time. (On a busy machine one wait or another is late all the same.)
    let in_time = (0..500).find_map(|_| {
        let begun = Instant::now();
        let had = while_waiting(&low, || [real(), title_says()]);
        (begun.elapsed() < Duration::from_micros(LEAST_US.into()) * 3 / 4).then_some(had)
    });
    assert_eq!(in_time, Some((usual, usual)));
    if mode != "1" {
        assert_eq!(while_waiting(&low, slow), (usual, usual));
        // (Under Wine a thread that ends as the process does can crash it.)
        drop((low, lower));
        first.join().and(second.join()).unwrap();
        return;
    }
    // Late: it gets its processor, is told what the title asked, and goes back.
    assert_eq!(while_waiting(&low, until_raised), ([high, -1], [-1, -1]));
    // So does one that is not the one waited for: that one may wait for it, and here it does. (The wait would end
    // as soon as the first is raised, before the other has looked.)
    let (say, said) = channel();
    let other = move || say.send(until_raised()).unwrap();
    lower.send(Box::new(other)).unwrap();
    let both = move || (until_raised(), said.recv_timeout(MUCH).unwrap());
    assert_eq!(while_waiting(&low, both), (([high, -1], [high, -2]), [-1, -1]));
    assert_eq!(while_waiting(&lower, || ()).1, [-2, -2]);
    // The one that waits stands above them until they are down, or it would stand behind them at the end.
    // SAFETY: a plain query.
    let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let of_me = move || {
        // SAFETY: a handle opened and closed here, of a thread that lives.
        unsafe {
            let thread = OpenThread(THREAD_QUERY_INFORMATION, 0, me);
            let at = GetThreadPriority(thread);
            CloseHandle(thread);
            at
        }
    };
    assert_eq!(of_me(), 0);
    let while_late = move || (until_raised()[0], of_me());
    assert_eq!(while_waiting(&low, while_late), ((high, high + 1), [-1, -1]));
    assert_eq!(of_me(), 0);
    // And where it is above them already it stays. (As a title without a limit has its render thread.)
    // SAFETY: what stands for the calling thread.
    assert_ne!(unsafe { SetThreadPriority(GetCurrentThread(), 2) }, 0);
    assert_eq!((while_waiting(&low, while_late).0, of_me()), ((high, 2), 2));
    // SAFETY: as above.
    assert_ne!(unsafe { SetThreadPriority(GetCurrentThread(), 0) }, 0);
    // What the title asks for meanwhile holds behind the wait, and one it gives its place back
    // stays there.
    let asks = |priority: i32| {
        move || {
            until_raised();
            // SAFETY: what stands for the calling thread.
            title_sets(unsafe { GetCurrentThread() }, priority);
            [real(), title_says()]
        }
    };
    assert_eq!(while_waiting(&low, asks(-2)), ([high, -2], [-2, -2]));
    assert_eq!(while_waiting(&low, asks(0)), ([0, 0], [0, 0]));
    assert_eq!(while_waiting(&low, slow).1, [0, 0]);
    // One that ended is forgotten.
    assert_eq!(lowered().threads.len(), 1);
    drop(lower);
    second.join().unwrap();
    let begun = Instant::now();
    while !lowered().threads.is_empty() && begun.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(5));
        drop(Raised::new());
    }
    assert!(lowered().threads.is_empty() && lowered().late == 0);
    drop(low);
    first.join().unwrap();
}

/// An object that the thread always waits for so long is no sign of a late frame.
#[test]
fn a_wait_is_late_by_what_is_usual_for_its_object() {
    const KEY: usize = 0x7f4;
    // The object is there once it was waited for so long in all, however late the thread runs again.
    let takes = |took: u32| {
        let (mut asked, mut left) = (Vec::new(), took);
        let result = wait(KEY, INFINITE, |ms| {
            asked.push(ms);
            let now = left.min(ms);
            std::thread::sleep(Duration::from_millis(now.into()));
            left -= now;
            if left != 0 { WAIT_TIMEOUT } else { WAIT_OBJECT_0 }
        });
        assert_eq!(result, WAIT_OBJECT_0);
        asked
    };
    assert_eq!(takes(12), [4, 0, INFINITE]);
    for _ in 0..60 {
        takes(12);
    }
    let once = takes(12);
    // (At least that. A busy machine makes it longer.)
    assert!(once.len() == 1 && once[0] >= 17, "{once:?}");
    assert_eq!(takes(400).len(), 3, "and that is late for it too");
    // A time the title gave is kept, in one wait or in two.
    for (ms, parts) in [(3, vec![3]), (4, vec![4]), (10, vec![4, 0, 6])] {
        let mut asked = Vec::new();
        let result = wait(KEY + 4, ms, |ms| {
            asked.push(ms);
            WAIT_TIMEOUT
        });
        assert_eq!((result, asked), (WAIT_TIMEOUT, parts));
    }
}

/// The thread that waits can be late itself. What is there by then is no reason to raise anybody.
#[test]
fn nobody_is_raised_for_what_is_there_once_the_thread_runs_again() {
    let late = |ms: u32, there_at: usize| {
        let mut asked = Vec::new();
        let before = LATE_WAITS.get();
        let result = wait(0x9f4 + 4 * there_at, ms, |ms| {
            asked.push((ms, LATE_WAITS.get() - before));
            if asked.len() > there_at { WAIT_OBJECT_0 } else { WAIT_TIMEOUT }
        });
        (result, asked)
    };
    assert_eq!(late(INFINITE, 0), (WAIT_OBJECT_0, vec![(4, 0)]));
    assert_eq!(late(INFINITE, 1), (WAIT_OBJECT_0, vec![(4, 0), (0, 0)]));
    // Control: what is not.
    assert_eq!(late(INFINITE, 2), (WAIT_OBJECT_0, vec![(4, 0), (0, 0), (INFINITE, 1)]));
    assert_eq!(late(30, 9), (WAIT_TIMEOUT, vec![(4, 0), (0, 0), (26, 1)]));
}
