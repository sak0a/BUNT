//! The limits for loading, for a pause and for the background, with the title's own calls for a
//! frame: it asks for the origin event with no time to wait and begins at once, and waits for the
//! flip before each present.
use super::*;
use crate::host::test_card::apart_with;

const NAMES: [&str; 4] = [
    "JAXE_FRAME_RATE",
    "JAXE_PAUSE_FPS",
    "JAXE_LOADING_FPS",
    "JAXE_BACKGROUND_FPS",
];

fn named(set: [&str; 4]) -> [(&str, &str); 4] {
    std::array::from_fn(|n| (NAMES[n], set[n]))
}

/// The limits of this process: as they were given, and as the title asks for its frames.
fn limits() -> [String; 4] {
    set_interval(std::ptr::null(), std::ptr::null(), 16_667, 1, 0);
    // (What has the focus is asked again only after a quarter of a second. Here nothing of ours.)
    focused();
    std::thread::sleep(Duration::from_millis(260));
    NAMES.map(|name| std::env::var(name).unwrap())
}

/// A frame of the title's, without what it draws.
fn frame() {
    let mut token = 0;
    wait(
        std::ptr::null(),
        ORIGIN,
        0,
        std::ptr::null(),
        TOKEN_ON_TIMEOUT,
        &mut token,
    );
    assert!(token != 0, "begun");
    assert_eq!(
        wait(
            std::ptr::null(),
            FLIP,
            1000,
            std::ptr::null(),
            0,
            std::ptr::null_mut()
        ),
        S_OK
    );
}

/// Milliseconds from one of 12 frames to the next.
fn each(mut frame: impl FnMut()) -> u64 {
    frame();
    let began = Instant::now();
    (0..11).for_each(|_| frame());
    began.elapsed().as_millis() as u64 / 11
}

/// The outcome of the first of four goes that is as it should be, or of the last. On a PC that is
/// busy with something else a thread can wait for its turn longer than for its frame.
fn undisturbed<T>(mut go: impl FnMut() -> T, good: impl Fn(&T) -> bool) -> T {
    for _ in 0..3 {
        let outcome = go();
        if good(&outcome) {
            return outcome;
        }
    }
    go()
}

/// Each limit takes hold in its phase and in no other, the stricter one where two do, and none
/// makes frames that the player's own limit holds any longer.
#[test]
fn each_limit_holds_the_titles_frames_in_its_phase() {
    // In play, in a pause, loading.
    const CASES: [([&str; 4], [u64; 3]); 7] = [
        (["0", "60", "60", "0"], [0, 17, 17]),
        (["0", "30", "60", "0"], [0, 33, 17]),
        (["0", "60", "30", "0"], [0, 17, 33]),
        (["0", "0", "0", "15"], [67, 67, 67]),
        (["0", "30", "60", "15"], [67, 67, 67]),
        (["60", "60", "60", "0"], [17, 17, 17]),
        (["0", "0", "0", "0"], [0, 0, 0]),
    ];
    if CASES.map(|(set, _)| apart_with(&named(set))) == [true; CASES.len()] {
        return;
    }
    let set = limits();
    let expected = CASES.iter().find(|c| c.0 == set).unwrap().1;
    // Before the loading screen asks which pictures are due, none of them is held, behind another window neither.
    set_phase(false, true);
    assert_eq!(phase_limit(), None, "{set:?}");
    loading_pictures_ask();
    for (phase, expected) in expected.into_iter().enumerate() {
        set_phase(phase == 1, phase == 2);
        // (The first one can find a turn of the clock that has passed.)
        let about = expected.saturating_sub(expected / 10 + 1)..=expected + 9;
        let each = undisturbed(|| each(frame), |each| about.contains(each));
        assert!(about.contains(&each), "{set:?} in phase {phase}: {each} ms");
    }
}

/// A loading picture that is held would hold the loading. So the limit for loading waits for the
/// loading screen to ask which ones are due, and those are not held, whatever limits the frames.
#[test]
fn a_loading_picture_is_left_out_and_none_is_held() {
    const CASES: [([&str; 4], u64); 6] = [
        (["0", "60", "60", "0"], 17),
        (["60", "60", "60", "0"], 17),
        (["0", "0", "0", "0"], 17),
        (["0", "60", "30", "0"], 33),
        (["30", "60", "60", "0"], 33),
        (["0", "60", "60", "15"], 67),
    ];
    if CASES.map(|(set, _)| apart_with(&named(set))) == [true; CASES.len()] {
        return;
    }
    let set = limits();
    let gap = CASES.iter().find(|c| c.0 == set).unwrap().1;
    set_phase(false, true);
    if set == ["0", "60", "30", "0"] {
        let each = undisturbed(|| each(frame), |&each| each < 10);
        assert!(each < 10, "nobody asks which pictures are due: {each} ms");
    }
    loading_pictures_ask();
    // From picture to picture, and how long the middle one is held.
    let go = || {
        // A frame that begins just behind a turn of the clock that is taken waits for the next.
        // What is counted from its beginning waits as long again each time.
        frame();
        frame();
        std::thread::sleep(Duration::from_millis(3));
        frame();
        let mut shown = None;
        let mut held = Vec::new();
        let each = each(|| {
            while !picture_due(&mut shown) {
                std::thread::sleep(Duration::from_micros(400));
            }
            let at = Instant::now();
            frame();
            held.push(at.elapsed().as_millis());
        });
        held.sort_unstable();
        (each, held[held.len() / 2])
    };
    let good = |&(each, held): &(u64, u128)| held < 4 && (gap - 1..=gap + 9).contains(&each);
    let (each, held) = undisturbed(go, good);
    assert!(held < 4, "{set:?}: {held} ms held");
    assert!(
        good(&(each, held)),
        "{set:?}: {each} ms from picture to picture"
    );
}

/// The time of 300 loading ticks, the threads standing in for the title's: one posts a tick and
/// looks each millisecond for the answer, one answers and begins the pictures, one runs those and
/// waits for their frames. By the title's own limiter, as if its pictures were held, and by
/// [`picture_due`]. `-- --ignored --nocapture ticks_beside_held_pictures`
#[test]
#[ignore = "measures"]
fn ticks_beside_held_pictures() {
    use std::sync::atomic::Ordering::{Acquire, Release};
    use std::sync::mpsc::channel;
    const OURS: &str = "JAXE_TEST_TICKS_OURS";
    const TICKS: u64 = 300;
    if std::env::var_os(OURS).is_none() {
        for set in [
            ["0", "0", "0", "0"],
            ["0", "0", "60", "0"],
            ["0", "0", "30", "0"],
            ["0", "0", "60", "15"],
            ["60", "0", "60", "0"],
        ] {
            for ours in ["0", "1", "0", "1"] {
                let out = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "--ignored",
                        "--nocapture",
                        std::thread::current().name().unwrap(),
                    ])
                    .envs(named(set))
                    .env(OURS, ours)
                    .output()
                    .unwrap();
                let told = String::from_utf8_lossy(&out.stdout);
                println!(
                    "{}",
                    told.lines().find(|l| l.contains("a tick")).unwrap_or(&told)
                );
            }
        }
        return;
    }
    let ours = std::env::var(OURS).unwrap() == "1";
    let set = limits();
    set_phase(false, true);
    loading_pictures_ask();
    let [posted, answered, pictures] = [const { AtomicU64::new(0) }; 3];
    // The title's limiter: as long as a frame of the player's limit, or a millisecond without one.
    let rate: u64 = set[0].parse().unwrap();
    let its_gap = Duration::from_micros(1_000_000u64.checked_div(rate).unwrap_or(1000));
    let took = std::thread::scope(|scope| {
        let (begin, begins) = channel::<()>();
        let (present, presents) = channel::<()>();
        scope.spawn(move || {
            for () in begins {
                frame();
                let _ = present.send(());
            }
        });
        scope.spawn({
            let (posted, answered, pictures) = (&posted, &answered, &pictures);
            move || {
                let mut shown: Option<Instant> = None;
                while answered.load(Acquire) < TICKS {
                    if posted.load(Acquire) != answered.load(Acquire) {
                        answered.fetch_add(1, Release);
                    }
                    let due = if ours {
                        let due = picture_due(&mut shown);
                        if !due {
                            std::thread::sleep(Duration::from_micros(400));
                        }
                        due
                    } else {
                        let now = Instant::now();
                        let left = shown.map_or(Duration::ZERO, |at| {
                            (at + its_gap).saturating_duration_since(now)
                        });
                        if left > Duration::from_millis(2) {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        if left.is_zero() {
                            shown = Some(now);
                        }
                        left.is_zero()
                    };
                    if due {
                        // Its drawing, and then until the picture before it is presented.
                        std::thread::sleep(Duration::from_millis(1));
                        begin.send(()).unwrap();
                        if pictures.fetch_add(1, Release) > 0 {
                            presents.recv().unwrap();
                        }
                    }
                }
            }
        });
        let began = Instant::now();
        for n in 1..=TICKS {
            posted.store(n, Release);
            while answered.load(Acquire) < n {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        began.elapsed()
    });
    println!(
        "{NAMES:?} = {set:?}, {}: {:.2} ms a tick, {:.1} pictures a second",
        if ours { "ours" } else { "the title's limiter" },
        took.as_secs_f64() * 1000.0 / TICKS as f64,
        pictures.load(Acquire) as f64 / took.as_secs_f64()
    );
}
