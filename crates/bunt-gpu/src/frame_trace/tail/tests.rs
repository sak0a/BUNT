use super::super::{Mode, Trace, Window};
use super::*;
use std::time::Duration;

#[test]
fn a_number_asks_for_frames_from_there_on_and_the_other_words_mean_what_they_did() {
    assert!(Mode::of(None) == Mode::Auto && Mode::of(Some("auto")) == Mode::Auto);
    assert!(Mode::of(Some("1")) == Mode::All && Mode::of(Some("on")) == Mode::All);
    for (word, us) in [("10", 10_000), (" 22 ", 22_000), ("99", 99_000)] {
        assert!(Mode::of(Some(word)) == Mode::From(us), "{word}");
    }
    for off in ["0", "off", "", "2", "9", "100", "22.5", "-22", "x"] {
        assert!(Mode::of(Some(off)) == Mode::Off, "{off}");
    }
}

#[test]
fn what_a_frame_had_is_told_apart_from_the_frames_before() {
    let at = |at_us, ticks, clock, cycles| Counts { at_us, ticks, clock, cycles, ..Counts::default() };
    let before = Counts {
        submissions: [100, 97],
        counted: [5; WHATS],
        ..at(1_000_000, 4_000_000, Some([10; 8]), [Some((7, 1_000)), Some((8, 50)), Some((9, 50)), None, None])
    };
    // 25 ms later, at 4 ticks a microsecond.
    let after = Counts {
        submissions: [160, 158],
        counted: std::array::from_fn(|i| 5 + i as u64),
        ..at(1_025_000, 4_100_000, Some([10, 20, 30, 40, 50, 60, 70, 80]), [Some((7, 61_000)), Some((8, 50)), Some((10, 90)), Some((11, 90)), None])
    };
    let tail = after.since(&before);
    assert_eq!(tail.clock, Some([0, 10, 20, 30, 40, 50, 60, 70]));
    assert_eq!((tail.submissions, tail.counted[3]), ([60, 61], 3));
    // The first worked 15 of the 25 ms. The third and fourth are other threads than before.
    assert_eq!(tail.threads, [Some(15_000), Some(0), None, None, None]);
    // Without the clock at either end there is no time of the card's.
    let blind = Counts { clock: None, ..after };
    assert_eq!((blind.since(&before).clock, after.since(&blind).clock), (None, None));
}

#[test]
fn the_bytes_of_a_level_are_its_rows_in_upload_memory() {
    use windows::Win32::Graphics::Direct3D12::D3D12_SUBRESOURCE_FOOTPRINT as Footprint;
    use windows::Win32::Graphics::Dxgi::Common as dxgi;
    let of = |format, height, depth, pitch| {
        level_bytes(&Footprint { Format: format, Width: 0, Height: height, Depth: depth, RowPitch: pitch })
    };
    assert_eq!(of(dxgi::DXGI_FORMAT_BC7_UNORM_SRGB, 1024, 1, 4096), 1 << 20);
    assert_eq!(of(dxgi::DXGI_FORMAT_BC1_UNORM, 2, 1, 256), 256);
    assert_eq!(of(dxgi::DXGI_FORMAT_R8G8B8A8_UNORM, 16, 3, 256), 16 * 3 * 256);
}

/// Every long frame has those beside it, also right after another one, and usual frames are
/// written by nobody else.
#[test]
fn each_long_frame_is_written_with_those_beside_it() {
    let written = |severe_us| {
        let mut window = Window { severe_us, ..Window::new(0) };
        let mut frames = Vec::new();
        for frame in 1..=60 {
            let interval = if [20, 26, 50].contains(&frame) { 26_000 } else { 14_000 };
            let sample = super::super::Sample { frame, interval, ..Default::default() };
            window.record(sample, |row| frames.push(row.frame));
        }
        frames
    };
    assert_eq!(written(22_000), (12..=29).chain(42..=53).collect::<Vec<_>>());
    assert_eq!(written(super::super::SEVERE_US), [0; 0]);
}

/// The whole way, in a process of its own: what was sent and what a thread worked in a long frame
/// stands in its second line, and only where it is asked for.
#[test]
fn a_long_frame_has_a_line_of_what_was_sent_and_worked_in_it() {
    const HERE: &str = "frame_trace::tail::tests::a_long_frame_has_a_line_of_what_was_sent_and_worked_in_it";
    if std::env::var_os("BUNT_TEST_TAIL").is_none() {
        let run = |trace: Option<&str>| {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "--nocapture", HERE])
                .envs([("BUNT_TEST_TAIL", "1"), ("BUNT_LOG", "info"), ("NO_COLOR", "1")]);
            match trace {
                Some(value) => child.env("BUNT_FRAME_TRACE", value),
                None => child.env_remove("BUNT_FRAME_TRACE"),
            };
            let out = child.output().unwrap();
            let log = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{log}");
            log
        };
        let log = run(Some("22"));
        let of = |what: &str| -> Vec<&str> { log.lines().filter(|l| l.contains(what)).collect() };
        // Eight before it and three after.
        assert_eq!((of("frame trace frame=").len(), of("frame tail frame=").len()), (12, 12), "{log}");
        let long: Vec<_> = of("frame tail").into_iter().filter(|l| l.contains("textures=1 ")).collect();
        assert_eq!(long.len(), 1, "{log}");
        for part in [
            " graphics_calls=1 graphics_lists=3 graphics_waits=1 compute_calls=1 compute_lists=2 compute_waits=0 ",
            " texture_bytes=4096 mip_copies=0 buffer_bytes=512 ",
            " work_ms=\"file ",
        ] {
            assert!(long[0].contains(part), "{part}: {}", long[0]);
        }
        let meter = long[0].split(" meter_us=").nth(1).unwrap().split(' ').next().unwrap();
        assert!(meter.parse::<u64>().unwrap() >= 5_000, "{}", long[0]);
        let begin: Vec<_> = of("frame begin frame=").into_iter().filter(|l| l.contains(" empty=2 ")).collect();
        assert_eq!((of("frame begin frame=").len(), begin.len()), (12, 1), "{log}");
        assert!(begin[0].contains(" sweep_views_us=700 sweep_rest_us=0 "), "{}", begin[0]);
        // The title's texture jobs, which this thread ran as the one that updates. The rows beside it have none.
        let jobs = of("frame jobs frame=");
        let with: Vec<_> = jobs.iter().filter(|l| !l.contains(" tex_jobs=0 tex_update_us=0 tex_render_us=0 tex_other_us=0 ")).collect();
        assert_eq!((jobs.len(), with.len()), (12, 1), "{log}");
        assert!(with[0].contains(" tex_jobs=3 ") && with[0].contains(" tex_render_us=0 tex_other_us=0 "), "{}", with[0]);
        assert!(with[0].contains(" tex_line=5"), "{}", with[0]);
        let took = with[0].split(" tex_update_us=").nth(1).unwrap().split(' ').next().unwrap();
        assert!(took.parse::<u64>().unwrap() >= 6_000, "{}", with[0]);
        let drive = of("the title's texture jobs in ");
        assert!(drive.len() == 1 && drive[0].contains(" frames of the game: 3 in 1 of them, "), "{log}");
        // The clock did not run: no time of the card's, and no zero for it.
        assert!(!long[0].contains("card_idle_us"), "{}", long[0]);
        for (trace, rows) in [(None, 0), (Some("0"), 0), (Some("1"), 19)] {
            let log = run(trace);
            assert_eq!((log.matches("frame trace frame=").count(), log.matches("frame tail").count()), (rows, 0));
            assert_eq!((log.matches("frame jobs").count(), log.matches("texture jobs").count()), (0, 0));
        }
        return;
    }
    bunt_core::logging::init();
    crate::freeze::i_am(crate::freeze::Role::Update);
    let mut trace = Trace::open();
    let Some(trace_now) = trace.as_mut() else { return };
    trace_now.baseline(0);
    let asked = std::cell::Cell::new(0);
    for frame in 0..20 {
        if frame == 12 {
            crate::freeze::i_am(crate::freeze::Role::Update);
            for _ in 0..3 {
                let _job = crate::frame_trace::jobs::begins(|| {
                    asked.set(asked.get() + 1);
                    5
                });
                std::thread::sleep(Duration::from_millis(2));
            }
            let _at = crate::freeze::work(crate::freeze::Work::File, 0);
            let _meter = timed(What::Meter);
            add(What::Empty, 2);
            add(What::SweepViews, 700);
            sent(crate::queues::GRAPHICS, 3);
            sent(crate::queues::COMPUTE, 2);
            waits(crate::queues::GRAPHICS);
            textures(&[], [4096].into_iter());
            add(What::BufferBytes, 512);
            std::thread::sleep(Duration::from_millis(6));
        }
        if frame == 0 {
            continue;
        }
        let interval = if frame == 12 { 25_000 } else { 14_000 };
        trace_now.record(interval, Instant::now(), 0, 0, 0, false);
    }
    // Nobody walks the title's list for a trace that does not tell it.
    assert_eq!(asked.get(), if on() { 3 } else { 0 });
    crate::frame_trace::jobs::finish();
    trace.unwrap().drain();
    bunt_core::logging::flush();
}

/// With the panel open and no `BUNT_CARD_CLOCK=1` nobody notes when a queue stands at the other's
/// work: those times are left out, and are not a measured zero.
#[test]
fn times_that_nobody_measures_are_left_out() {
    if let Some(log) = crate::host::test_card::apart_log(&[("BUNT_LOG", "info"), ("NO_COLOR", "1")]) {
        let rows: Vec<_> = log.lines().filter(|l| l.contains("frame tail frame=")).collect();
        assert_eq!(rows.len(), 2, "{log}");
        assert!(rows[0].contains("card_idle_us=10 behind_us=20 stood_us=30 graphics_idle_us=70 "), "{log}");
        assert!(rows[1].contains(" both_us=40 graphics_held_us=0 compute_held_us=60 graphics_idle_us=70 "), "{log}");
        return;
    }
    bunt_core::logging::init();
    for held in [false, true] {
        let clock = Some([10, 20, 30, 40, 0, 60, 70, 80]);
        Tail { clock, held, ..Tail::default() }.log(1);
    }
    bunt_core::logging::flush();
}

/// The cycles of a thread that works are most of the time it had, and none of one that waits.
/// (Wine does not count them. There a frame has no time of its threads.)
#[test]
fn a_thread_that_works_is_told_by_its_cycles() {
    let mut reader = Reader::default();
    assert!(reader.frame(14_000, false).is_none(), "the first has none before it");
    assert!(reader.frame(14_000, true).is_some());
    // SAFETY: a plain query.
    let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let kept = Kept::open(me).expect("our own thread");
    if kept.cycles().is_none() {
        assert!(crate::host::on_wine());
        return;
    }
    let cycles = || kept.cycles().expect("a thread's cycles");
    let (from, then) = (ticks(), cycles());
    let until = Instant::now() + Duration::from_millis(200);
    while Instant::now() < until {
        std::hint::spin_loop();
    }
    let (ran, all) = (cycles() - then, ticks() - from);
    println!("worked {ran} of {all} ticks");
    let slept = cycles();
    std::thread::sleep(Duration::from_millis(100));
    assert!(cycles() - slept < all / 4, "a sleep is no work");
    assert!(ran > all / 2, "{ran} of {all}");
}
