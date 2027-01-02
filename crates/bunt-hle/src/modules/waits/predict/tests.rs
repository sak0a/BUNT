use super::super::{WaitForSingleObject as title_waits, WaitForSingleObjectEx as title_waits_ex};
use super::*;

use windows_sys::Win32::Foundation::{ERROR_INVALID_HANDLE, HANDLE, WAIT_FAILED, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};

const SPIN: u32 = 50;
const LONG: Waited = Waited { result: 0, slept: true, us: 400 };
const FOUND_AT_20: Waited = Waited { result: 0, slept: false, us: 20 };

/// Runs the named test again in a process of its own with these. Whether this is the one outside.
fn apart(name: &str, set: &[(&str, &str)]) -> bool {
    if std::env::var_os("BUNT_TEST_WAIT_PREDICT").is_some() {
        return false;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([name, "--nocapture"])
        .env("BUNT_TEST_WAIT_PREDICT", "1")
        .envs(set.iter().copied())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
    true
}

/// How long a wait for `object` is let look that comes to `waited`.
fn looks(object: usize, waited: Waited) -> u32 {
    let mut look = 0;
    let result = wait(object, SPIN, |us| {
        look = us;
        waited
    });
    assert_eq!(result, waited.result);
    look
}

fn mine() -> [u32; 5] {
    std::array::from_fn(|n| MINE.with(|m| m[n].get()))
}

#[test]
fn the_switch_says_what_and_is_off() {
    assert_eq!([None, Some(""), Some("0"), Some("on"), Some("counts")].map(asked), [Asked::Nothing; 5]);
    assert_eq!([Some("count"), Some(" 1 ")].map(asked), [Asked::Counted, Asked::Habit]);
    // Nothing is asked in this process, and nothing is to shorten in any.
    assert!(!on(SPIN) && !on(0));
}

#[test]
fn a_thread_whose_waits_are_long_looks_for_less_and_looks_anew_at_times() {
    if apart("a_thread_whose_waits_are_long_looks_for_less_and_looks_anew_at_times", &[("BUNT_WAIT_PREDICT", "1")]) {
        return;
    }
    assert!(on(SPIN) && !on(SHORT_US) && !on(0));
    let of = |object, n: usize| (0..n).map(|_| looks(object, LONG)).collect::<Vec<_>>();
    assert_eq!(of(0x40, 3), [SPIN; 3]);
    assert_eq!(of(0x40, 7), [SHORT_US; 7]);
    assert_eq!(of(0x40, 1), [SPIN]);
    assert_eq!(of(0x40, 7), [SHORT_US; 7]);
    assert_eq!(of(0x40, 1), [SPIN]);
    // What ends it: one found, one that was short all the same, one that failed, one somebody left behind.
    let ends = [
        FOUND_AT_20,
        Waited { us: 2 * SPIN - 1, ..LONG },
        Waited { result: WAIT_FAILED, slept: true, us: 0 },
        Waited { result: 0x80, slept: true, us: 400 },
    ];
    for end in ends {
        assert_eq!(looks(0x40, end), SHORT_US);
        assert_eq!(of(0x40, 3), [SPIN; 3]);
    }
    // And no others: another object in the same place, and another thread, begin with nothing.
    assert_eq!(looks(0x40 + 4 * SLOTS, LONG), SPIN);
    assert_eq!(of(0x40, 3), [SPIN; 3]);
    assert_eq!(looks(0x44, LONG), SPIN);
    std::thread::spawn(|| assert_eq!(looks(0x40, LONG), SPIN)).join().unwrap();
    assert_eq!(looks(0x40, LONG), SHORT_US);
}

#[test]
fn counting_lets_all_look_as_before_and_tells_what_the_habit_would_do() {
    if apart("counting_lets_all_look_as_before_and_tells_what_the_habit_would_do", &[("BUNT_WAIT_PREDICT", "count")]) {
        return;
    }
    for _ in 0..10 {
        assert_eq!(looks(0x40, LONG), SPIN);
    }
    // Seven of the ten would have looked for 3 us.
    assert_eq!(mine(), [10, 0, 7, 0, 7 * 47]);
    // The full look finds one, which the habit does not ask to be short; then three long ones, and one that it
    // would have missed, for it came after 20 us. One that is there at once it finds as well.
    assert_eq!(looks(0x40, FOUND_AT_20), SPIN);
    assert_eq!(mine(), [11, 1, 7, 0, 7 * 47]);
    for end in [FOUND_AT_20, Waited { us: 2, ..FOUND_AT_20 }] {
        for _ in 0..3 {
            looks(0x40, LONG);
        }
        assert_eq!(looks(0x40, end), SPIN);
    }
    assert_eq!(mine(), [19, 3, 9, 1, 7 * 47]);
    // Told together, with those of the frame's threads apart.
    bunt_gpu::freeze::i_am(bunt_gpu::freeze::Role::Update);
    for _ in 19..TOGETHER {
        looks(0x80, FOUND_AT_20);
    }
    assert_eq!(mine(), [0; 5]);
    let all = ALL.each_ref().map(|of| of.each_ref().map(|n| n.load(Relaxed)));
    assert_eq!(all, [[64, 48, 9, 1, 7 * 47], [0; 5]]);
}

#[test]
fn the_line_tells_a_frame_of_each_kind_of_thread() {
    let counts = [[40, 10, 20, 1, 940], [1200, 1000, 100, 5, 4700]];
    assert_eq!(
        line(Asked::Counted, &counts, 10),
        "waits without an end, a frame (only counted): update and render thread 4.0, found while looking 1.0, short \
         looks by habit 2.0, of those too short 0.10, looking saved 0.094 ms; all others 120.0, found while looking \
         100.0, short looks by habit 10.0, of those too short 0.50, looking saved 0.470 ms (BUNT_WAIT_PREDICT)"
    );
    assert!(line(Asked::Habit, &counts, 0).contains("a frame (looks shortened): update and render thread 40.0"));
}

/// Real events through the title's own functions: each is taken once, by whoever waits, and what is no wait without
/// an end is none of ours.
#[test]
fn the_title_gets_windows_own_answer_to_every_wait() {
    let set = [("BUNT_WAIT_PREDICT", "1"), ("BUNT_WAIT_SPIN_US", "50")];
    if apart("the_title_gets_windows_own_answer_to_every_wait", &set) {
        return;
    }
    // SAFETY: two events of the test's, which stay open.
    let [go, done] = [0; 2].map(|_| unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) } as usize);
    // SAFETY: as above.
    let signal = |event: usize| assert_ne!(unsafe { SetEvent(event as HANDLE) }, 0);
    let other = std::thread::spawn(move || {
        for _ in 0..40 {
            assert_eq!(title_waits_ex(go as HANDLE, INFINITE, 0), 0);
            std::thread::sleep(Duration::from_millis(3));
            signal(done);
        }
    });
    for _ in 0..40 {
        signal(go);
        assert_eq!(title_waits(done as HANDLE, INFINITE), 0);
        // (Taken: it is not there a second time.)
        assert_eq!(title_waits(done as HANDLE, 0), WAIT_TIMEOUT);
    }
    other.join().unwrap();
    // 40 waits, most of them long. (On a busy machine one or another comes too late to wait.)
    let [waits, _, short, _, _] = mine();
    assert!(waits == 40 && short > 0, "{short} short looks in {waits} waits");
    // With an end or with calls in between: as ever, and not counted.
    for (ms, alertable) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
        assert_eq!(title_waits_ex(done as HANDLE, ms, alertable), WAIT_TIMEOUT);
    }
    signal(done);
    assert_eq!(title_waits_ex(done as HANDLE, INFINITE, 1), 0);
    assert_eq!(mine()[WAITS], 40);
    // One that fails says why.
    // SAFETY: the thread's own last error.
    unsafe { SetLastError(0) };
    assert_eq!(title_waits(0x7FF0_1230 as HANDLE, INFINITE), WAIT_FAILED);
    // SAFETY: as above.
    assert_eq!(unsafe { GetLastError() }, ERROR_INVALID_HANDLE);
    assert_eq!(mine()[WAITS], 41);
}
