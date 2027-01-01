use super::*;
use std::process::Command;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
};

/// How long the stand-in's limiter takes to say that the next picture is due.
const ITS_WAIT: Duration = Duration::from_millis(20);
static ITS_CALLS: AtomicU64 = AtomicU64::new(0);

extern "system" fn its_limiter() -> u8 {
    ITS_CALLS.fetch_add(1, Relaxed);
    std::thread::sleep(ITS_WAIT);
    0
}

/// Address space laid out as the title's image, with the loading screen's question to the limiter
/// and a limiter of the test's.
fn title() -> usize {
    const PAGE: usize = 0x1000;
    // SAFETY: fresh memory of the test's own, never freed.
    let base = unsafe {
        let base = VirtualAlloc(
            std::ptr::null(),
            ASKS + 2 * PAGE,
            MEM_RESERVE,
            PAGE_EXECUTE_READWRITE,
        ) as usize;
        assert_ne!(base, 0);
        for at in [ASKS, LIMITER] {
            let page = (base + at - 16) / PAGE * PAGE;
            assert!(
                !VirtualAlloc(page as _, 2 * PAGE, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null()
            );
        }
        base
    };
    let write = |at: usize, bytes: &[u8]| {
        // SAFETY: committed above.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), (base + at) as *mut u8, bytes.len())
        };
    };
    write(ASKS - 4, &[0x48, 0x83, 0xEC, 0x28]); // sub rsp, 0x28
    write(ASKS, &[0xE8]);
    write(ASKS + 1, &(LIMITER as i32 - ASKS as i32 - 5).to_le_bytes());
    write(ASKS + 5, &[0x48, 0x83, 0xC4, 0x28, 0xC3]); // add rsp, 0x28; ret
    write(LIMITER, &[0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    write(
        LIMITER + 6,
        &(its_limiter as *const () as usize).to_le_bytes(),
    );
    base
}

fn code(base: usize) -> [u8; 5] {
    // SAFETY: committed by `title`.
    unsafe { ((base + ASKS) as *const [u8; 5]).read() }
}

/// The loading screen's question, as the title asks it.
fn asks(base: usize) -> u8 {
    // SAFETY: the stand-in's function of this signature.
    unsafe { std::mem::transmute::<usize, extern "system" fn() -> u8>(base + ASKS - 4)() }
}

/// Runs the test `name` again in a process of its own for each value of the switch.
fn apart(name: &str, values: &[&str]) -> Option<String> {
    const CHILD: &str = "JAXE_TEST_LOAD_WAITS";
    if let Ok(value) = std::env::var(CHILD) {
        return Some(value);
    }
    for value in values {
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "--nocapture",
                &format!("modules::waits::loading::tests::{name}"),
            ])
            .env(CHILD, value)
            .env("JAXE_LOG", "info")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && said.contains("1 passed"),
            "{value}: {said}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    None
}

#[test]
fn the_switch_is_read_as_it_says() {
    for (asked, mode) in [
        (None, ON),
        (Some("0"), OFF),
        (Some(" "), ON),
        (Some("report"), REPORT),
        (Some(" 1 "), ON),
    ] {
        assert_eq!(mode_of(asked), Ok(mode), "{asked:?}");
    }
    assert!(mode_of(Some("2")).is_err());
}

/// Between two pictures the thread of the loading screen gets its answer at once. Left to the
/// title, or only counted, it stands in the title's limiter.
#[test]
fn the_loading_screen_gets_its_answer_between_pictures_at_once() {
    let Some(value) = apart(
        "the_loading_screen_gets_its_answer_between_pictures_at_once",
        &["0", "report", "1"],
    ) else {
        return;
    };
    let base = title();
    // SAFETY: the stand-in, which nothing runs yet.
    unsafe { install_as(Some(&value), false, KNOWN_BLAKE3, base) };
    let began = Instant::now();
    let mut pictures = 0;
    let mut longest = Duration::ZERO;
    let mut asked = 0;
    while began.elapsed() < Duration::from_millis(600) {
        let at = Instant::now();
        pictures += u64::from(asks(base) == 0);
        longest = longest.max(at.elapsed());
        asked += 1;
    }
    if value == "1" {
        assert_eq!(ITS_CALLS.load(Relaxed), 0);
        // 60 a second at most, and as good as that.
        assert!((18..=37).contains(&pictures), "{pictures} pictures");
        assert!(asked > 4 * pictures, "{asked} answers");
    } else {
        assert_eq!(ITS_CALLS.load(Relaxed), asked);
        assert_eq!(pictures, asked);
        assert!(longest >= ITS_WAIT);
    }
    assert_eq!(PICTURES.load(Relaxed) > 0, value != "0", "counted");
}

#[test]
fn another_build_or_other_code_is_left_alone() {
    if apart("another_build_or_other_code_is_left_alone", &["1"]).is_none() {
        return;
    }
    let base = title();
    let call = code(base);
    let untouched = |base: usize, hash: &str, asked: Option<&str>| {
        // SAFETY: the stand-in, which nothing runs yet.
        unsafe { install_as(asked, false, hash, base) };
        assert_eq!(MODE.load(Relaxed), OFF);
        code(base)
    };
    assert_eq!(untouched(base, &"0".repeat(64), Some("1")), call);
    assert_eq!(untouched(base, KNOWN_BLAKE3, Some("yes?")), call);
    assert_eq!(untouched(base, KNOWN_BLAKE3, Some("0")), call);
    for at in 0..5 {
        let other = (base + ASKS + at) as *mut u8;
        // SAFETY: as above.
        unsafe { other.write(call[at] ^ 0x40) };
        let changed = code(base);
        assert_eq!(untouched(base, KNOWN_BLAKE3, Some("1")), changed);
        // SAFETY: as above.
        unsafe { other.write(call[at]) };
    }
    // And the code itself is taken.
    // SAFETY: as above.
    unsafe { install_as(None, false, KNOWN_BLAKE3, base) };
    assert_ne!(code(base), call);
}

/// The title's `Sleep(1)` at the places of a load, by the real way in, is counted, and shorter with
/// the switch. Every other one is as it was. None changes the thread's last error.
#[test]
fn only_the_sleeps_of_a_load_are_shorter_and_only_if_asked() {
    let name = "only_the_sleeps_of_a_load_are_shorter_and_only_if_asked";
    let Some(value) = apart(name, &["0", "report", "1", "0 polls", "1 polls"]) else {
        return;
    };
    let (asked, polls) = value
        .split_once(' ')
        .map_or((value.as_str(), false), |v| (v.0, true));
    let base = title();
    // SAFETY: the stand-in, which nothing runs yet.
    unsafe { install_as(Some(asked), polls, KNOWN_BLAKE3, base) };
    crate::runtime::set_main_image(base);
    let counted = || (ANSWERS[0].load(Relaxed), STREAMED[0].load(Relaxed));
    thread_local!(static LEFT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    // What one call adds to the counts, and the quickest of some.
    let call = |place: usize, ms: u32| {
        let before = counted();
        let calls = 12;
        let quickest = (0..calls)
            .map(|_| {
                // SAFETY: this thread's own value.
                unsafe { SetLastError(1234) };
                let at = Instant::now();
                super::super::sleep_from(ms, base + place);
                // SAFETY: as above.
                LEFT.set(unsafe { GetLastError() });
                at.elapsed()
            })
            .min()
            .unwrap();
        let after = counted();
        (
            (after.0 - before.0) / calls,
            (after.1 - before.1) / calls,
            quickest,
        )
    };
    // What is left in the last error by another place's sleep is Windows' own.
    call(0x1000, 1);
    let left = LEFT.get();
    let one = u64::from(polls || asked != "0");
    let its_time = Duration::from_micros(950);
    let as_it_should = |took: Duration| {
        if polls {
            took >= REST && took < its_time
        } else {
            took >= its_time
        }
    };
    let (answers, streamed, took) = call(ANSWER, 1);
    assert!(
        (answers, streamed) == (one, 0) && as_it_should(took),
        "{value}: {took:?}"
    );
    for place in STREAMING {
        let (answers, streamed, took) = call(place, 1);
        assert!(
            (answers, streamed) == (0, one) && as_it_should(took),
            "{value}: {place:#x} {took:?}"
        );
        assert!(
            polls && LEFT.get() == 1234 || !polls && LEFT.get() == left,
            "{}",
            LEFT.get()
        );
    }
    for (place, ms) in [
        (ANSWER, 2),
        (ANSWER + 1, 1),
        (STREAMING[0] - 1, 1),
        (STREAMING[0], 3),
        (0x12_073e, 2),
    ] {
        let (answers, streamed, took) = call(place, ms);
        assert!(
            (answers, streamed) == (0, 0) && took >= its_time * ms,
            "{value}: {place:#x} {ms} {took:?}"
        );
    }
    assert_eq!(call(ANSWER, 0).0, 0);
}

/// The line once the loading screen is gone, and another for the next.
#[test]
fn a_loading_screen_that_is_gone_is_said_once() {
    let name = "a_loading_screen_that_is_gone_is_said_once";
    if let Some(value) = apart(name, &["report", "1"]) {
        jaxe_core::logging::init();
        let base = title();
        // SAFETY: the stand-in, which nothing runs yet.
        unsafe { install_as(Some(&value), false, KNOWN_BLAKE3, base) };
        for _ in 0..2 {
            let began = Instant::now();
            while began.elapsed() < Duration::from_millis(300) {
                asks(base);
            }
            assert!(stands());
            sleeps(ANSWER, 1, || ());
            let until = Instant::now() + 5 * GONE;
            while WATCHED.load(Acquire) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(!stands());
            assert_eq!(
                (PICTURES.load(Relaxed), ANSWERS[0].load(Relaxed)),
                (0, 0),
                "taken into the line"
            );
        }
    }
}
