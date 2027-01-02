use super::*;

/// The rows that `.agents/tests/test_turns.py` reads as the engine's: one plan, two seconds of a drive.
const ROWS: &str = include_str!("rows.csv");

#[test]
fn turns_need_a_known_feature_and_frames_to_count() {
    let plan = Plan::parse(" Barriers ", 7).unwrap();
    assert_eq!(
        (plan.feature, plan.frames, plan.guard, plan.seed),
        (Feature::Barriers, 32, 8, 7)
    );
    let plan = Plan::parse("same, 24,8 ,99", 7).unwrap();
    assert_eq!(
        (plan.feature, plan.frames, plan.guard, plan.seed),
        (Feature::Same, 24, 8, 99)
    );
    for refused in [
        "",
        "heaps",
        "BUNT_RT_WHOLE",
        "barriers,0",
        "barriers,48,48",
        "barriers,48,41",
        "barriers,48,3",
        "barriers,3601",
        "barriers,-5",
        "barriers,x",
        "barriers,48,12,x",
        "barriers,48,12,1,1",
        "barriers,4294967295,4294967295",
        "barriers,",
        "barriers,wc",
    ] {
        assert_eq!(Plan::parse(refused, 7), None, "{refused:?}");
    }
    for (i, e) in FEATURES.iter().enumerate() {
        assert_eq!(e.feature as usize, i + 1, "{}", e.name);
        assert_eq!(Plan::parse(e.name, 1).unwrap().feature, e.feature);
    }
}

/// Every block is A B B A or B A A B, both come, and no state has more frames than the other.
#[test]
fn blocks_are_balanced_and_drawn_by_lot() {
    let mut offsets = std::collections::BTreeSet::new();
    for seed in 0..200 {
        let plan = Plan::new(Feature::Same, 12, 4, seed);
        assert!((1..=48).contains(&plan.offset));
        offsets.insert(plan.offset);
        assert_eq!(plan.place(u64::from(plan.offset) - 1), None);
        let mut turned = 0;
        for block in 0..64u64 {
            let of = |n| plan.place(u64::from(plan.offset) + block * 48 + n).unwrap();
            let order: Vec<bool> = (0..4).map(|i| of(i * 12).on).collect();
            assert!(
                order == [false, true, true, false] || order == [true, false, false, true],
                "{order:?}"
            );
            turned += usize::from(order[0]);
            for n in 0..48 {
                let turn = block * 4 + n / 12;
                assert_eq!(
                    of(n),
                    Place {
                        turn,
                        on: order[(n / 12) as usize],
                        guard: n % 12 < 4
                    }
                );
            }
        }
        assert!(
            (16..=48).contains(&turned),
            "{turned} of 64 blocks begin with B, seed {seed}"
        );
    }
    assert!(
        offsets.len() > 40,
        "the first turn begins anywhere in the drive: {offsets:?}"
    );
    // The same seed gives the same turns.
    assert_eq!(Plan::new(Feature::Wc, 48, 12, 5), Plan::new(Feature::Wc, 48, 12, 5));
}

/// What the script reads. (Written anew with `BUNT_WRITE_TURN_ROWS=1`.)
#[test]
fn rows_are_as_the_script_knows_them() {
    let plan = Plan::parse("barriers,12,4,1", 0).unwrap();
    let mut run = Run {
        frame: 0,
        drawn: 1000,
        noted: Vec::new(),
    };
    let mut drawn = 1000;
    let mut text = format!("unix_ms,present_us{COLUMNS}\n");
    for (second, frames) in [60u64, 70].into_iter().enumerate() {
        let mut state = 0;
        for n in 0..frames {
            drawn += 4000 + n;
            // The choice is read in all frames but some, and makes a difference while it is on.
            let on = plan.place(run.frame).is_some_and(|p| p.on);
            state = run.next(&plan, [n % 9 != 0, on && n % 3 == 0], drawn);
        }
        let next = plan.place(run.frame).unwrap();
        assert_eq!(state, (Feature::Barriers as u32) << 1 | u32::from(next.on));
        let times = vec!["16000"; frames as usize].join(" ");
        text += &format!("{},{times}{}\n", 1000 * (second + 1), run.row(&plan, frames as usize));
    }
    if std::env::var_os("BUNT_WRITE_TURN_ROWS").is_some() {
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/turns/rows.csv"), &text).unwrap();
        return;
    }
    assert_eq!(text, ROWS.replace("\r\n", "\n"));
    // A row that lost a frame says so.
    run.next(&plan, [false; 2], drawn);
    assert!(run.row(&plan, 2).ends_with(",?,?"));
    assert!(run.noted.is_empty());
}

/// Runs `test` in a process of its own: `BUNT_TURNS` and the choices are read once in one.
fn alone(test: &str, turns: &str, more: &[(&str, &str)]) {
    let name = [test, turns].join("-").replace([',', ':'], "-");
    let dir = std::env::temp_dir().join(format!("bunt-turns-{}-{name}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", test, "--nocapture"])
        .current_dir(&dir)
        .env_remove("BUNT_ROTATE")
        .env("BUNT_TEST_TURNS_CHILD", "1")
        .env("BUNT_PERF_LOG", "1")
        .env("BUNT_TURNS", turns)
        .envs(more.iter().copied());
    let result = child.output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
        "{turns}: {}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

fn child() -> bool {
    std::env::var_os("BUNT_TEST_TURNS_CHILD").is_some()
}

/// What the engine asks at each choice, by feature.
fn choices() -> Vec<(Feature, bool)> {
    use crate::frame_lab::policy;
    vec![
        (Feature::Overlay, policy("overlay", crate::stream_work::overlay())),
        (Feature::Present, crate::stream_work::split_present()),
        (Feature::Wc, policy("wc", true)),
        (Feature::Empty, crate::gpu_cost::empty()),
        (Feature::Barriers, crate::gpu_cost::barriers()),
        (Feature::NarrowSync, crate::perf_flags::barrier_narrow_sync()),
        (Feature::CrossDedup, crate::perf_flags::barrier_cross_dedup()),
        (Feature::RefreshPages, crate::perf_flags::refresh_pages()),
        (Feature::UploadAhead, crate::perf_flags::upload_ahead()),
        (Feature::PersistentTables, crate::perf_flags::persistent_tables()),
        (Feature::PlacedRows, crate::mips::served_now()),
        (Feature::SkipClwb, skip_clwb(false)),
        (Feature::TaskCounts, task_counts(false)),
        (Feature::WaitPredict, wait_predict(false)),
        (Feature::FeedChanged, crate::heapfeed::changed_only()),
        (Feature::UploadUsed, crate::shadow::close_ways()[0]),
        (Feature::UploadRanges, crate::shadow::close_ways()[1]),
        (Feature::TableChanged, table_changed(false)),
        (Feature::SlotSpread, crate::slotfree::spread()),
        (Feature::HeapsApart, crate::heaps::apart::on()),
        (Feature::KeptAnswers, crate::shadow::steady::on()),
        (Feature::FedHeapBytes, crate::heapfeed::by_bytes()),
        (Feature::FedHeapPieces, crate::heapfeed::by_pieces()),
        (Feature::JoinParts, crate::queue::join::on()),
        (Feature::BatchSignals, crate::host::batched_now()),
        (Feature::UsedCuts, crate::queue::cuts::on()),
        (Feature::AsyncPasses, async_passes(false)),
    ]
}

/// The engine's own choices follow the turns, those of the feature named and no others, and the CSV says so frame by
/// frame. In a build without `bench` nothing moves and nothing is written.
#[test]
fn only_the_named_choice_follows_its_turns_and_the_log_has_each_frame() {
    if !child() {
        for e in &FEATURES {
            alone(
                "turns::tests::only_the_named_choice_follows_its_turns_and_the_log_has_each_frame",
                &format!("{},12,4,3", e.name),
                &[],
            );
        }
        return;
    }
    let text = std::env::var("BUNT_TURNS").unwrap();
    let plan = Plan::parse(&text, 0).unwrap();
    let usual = choices();
    let count = 60 * 4;
    let mut intervals = Vec::new();
    for n in 0..count {
        let place = plan.place(n).filter(|_| cfg!(feature = "bench"));
        for ((feature, now), (_, usual)) in choices().into_iter().zip(&usual) {
            let expected = place.filter(|_| feature == plan.feature).map_or(*usual, |p| p.on);
            assert_eq!(now, expected, "{feature:?} in frame {n}, {place:?}");
        }
        // A buffer made in any state keeps what the compare needs.
        let kept = cfg!(feature = "bench") && plan.feature == Feature::UploadRanges;
        assert_eq!(crate::shadow::image_kept(), kept, "frame {n}, {place:?}");
        // And a write into the graphics heap holds its bytes, or one of the next turn would miss it.
        let held = cfg!(feature = "bench") && plan.feature == Feature::FedHeapBytes;
        assert_eq!(crate::heapfeed::holds_bytes(), held, "frame {n}, {place:?}");
        if place.is_some_and(|p| p.on) {
            FEATURES
                .iter()
                .filter(|e| e.tells == Tells::Acted)
                .for_each(|e| crate::frame_lab::activated(e.name));
        }
        intervals.push(16_000);
        crate::frame_lab::frame(16_000);
        if intervals.len() == 60 {
            crate::perflog::second(&crate::perflog::Second {
                intervals: &intervals,
                fps: 60.,
                ms: 16.,
                preparing: 0.,
                gpu_wait: 0.,
                copy_ms: 0.,
                copy_mb: 0.,
                back_ms: 0.,
                back_mb: 0.,
                draws: 0.,
                dropped: 0.,
                indirect: 0.,
            });
            intervals.clear();
        }
    }
    let written = std::fs::read_dir(".")
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "csv"));
    if !cfg!(feature = "bench") {
        assert!(written.is_none() && !asked() && !named(plan.feature));
        assert_eq!((columns(), row(60).as_str(), NOW.0.load(Relaxed)), ("", "", 0));
        return;
    }
    let csv = std::fs::read_to_string(written.unwrap()).unwrap();
    let mut lines = csv.lines().map(|l| l.split(',').collect::<Vec<_>>());
    let header = lines.next().unwrap();
    assert_eq!(
        header[header.len() - 4..],
        ["window_foreground", "turn_plan", "turn", "turn_draws"]
    );
    let mut n = 0;
    for row in lines {
        assert_eq!((row.len(), row[row.len() - 3]), (header.len(), plan.text().as_str()));
        let (turns, draws): (Vec<_>, Vec<_>) = (
            row[row.len() - 2].split(' ').collect(),
            row[row.len() - 1].split(' ').collect(),
        );
        assert_eq!((turns.len(), draws.len()), (60, 60));
        for text in turns {
            let mut expected = String::new();
            let place = plan.place(n);
            Noted {
                place,
                asked: choices().iter().any(|(feature, _)| *feature == plan.feature),
                acted: FEATURES[plan.feature as usize - 1].tells == Tells::Acted && place.is_some_and(|p| p.on),
                draws: 0,
            }
            .push(&mut expected);
            assert_eq!(text, expected, "frame {n}");
            n += 1;
        }
    }
    assert_eq!(n, count);
}

/// The engine's counts of what a feature did look at its state too. That is no asking: a lap in which the engine never
/// came to the choice has to say so.
#[test]
fn counting_by_state_is_not_taken_for_asking() {
    if !child() {
        alone("turns::tests::counting_by_state_is_not_taken_for_asking", "join-parts,12,4,3", &[]);
        return;
    }
    if !cfg!(feature = "bench") {
        return;
    }
    // (Ahead of the first turn there is no state to ask for.)
    while NOW.0.load(Relaxed) == 0 {
        crate::frame_lab::frame(16_000);
    }
    RUN.lock().unwrap().noted.clear();
    for asks in [false, true] {
        if asks {
            crate::queue::join::on();
        }
        crate::frame_lab::frame(16_000);
        crate::frame_lab::frame(16_000);
        let noted = std::mem::take(&mut RUN.lock().unwrap().noted);
        assert_eq!(noted.iter().map(|n| n.asked).collect::<Vec<_>>(), [asks, false]);
    }
}

/// The lists each queue gets are counted for the title's own passes and for those asked for, whatever becomes of parts.
#[test]
fn the_queues_lists_are_counted_apart_for_the_async_passes() {
    if !child() {
        let joined = &[("BUNT_JOIN_PARTS", "1")][..];
        for (turns, more) in [("async-passes,12,4,3", &[][..]), ("async-passes,12,4,3", joined), ("same,12,4,3", joined)] {
            alone(
                "turns::tests::the_queues_lists_are_counted_apart_for_the_async_passes",
                turns,
                more,
            );
        }
        return;
    }
    let by_turns = named(Feature::AsyncPasses);
    let joined = std::env::var_os("BUNT_JOIN_PARTS").is_some();
    let mut expected = [0; 2];
    for n in 0..100 {
        let on = if by_turns { async_passes(false) } else { joined };
        crate::host::tally::execute(crate::queues::COMPUTE, n, crate::host::tally::Call::Whole);
        expected[usize::from(on)] += n as u64;
        assert_eq!(crate::host::tally::compute_lists_told(), expected, "frame {n}");
        crate::frame_lab::frame(16_000);
    }
    assert_eq!(by_turns, expected[0] != 0 && expected[1] != 0);
}

/// Nothing goes by turns, and the log keeps its columns, without a log, beside `BUNT_ROTATE`, for a name that is none,
/// and with `BUNT_TURNS` unset or empty.
#[test]
fn turns_stay_off_unless_they_can_be_written_down_and_named() {
    if !child() {
        for (turns, more) in [
            ("same", &[("BUNT_PERF_LOG", "0")][..]),
            ("barriers", &[("BUNT_ROTATE", "10,wc")]),
            ("heaps", &[]),
            ("", &[]),
        ] {
            alone(
                "turns::tests::turns_stay_off_unless_they_can_be_written_down_and_named",
                turns,
                more,
            );
        }
        return;
    }
    let before = crate::gpu_cost::barriers();
    for _ in 0..400 {
        frame();
        assert_eq!(crate::gpu_cost::barriers(), before);
    }
    assert!(!asked() && NOW.0.load(Relaxed) == 0 && RUN.lock().unwrap().noted.is_empty());
    assert_eq!((columns(), row(1).as_str()), ("", ""));
}

/// Without a frame limit of the layer's own: it would even the two states out.
#[test]
fn turns_ask_for_no_pacing_as_the_rotation_does() {
    if !child() {
        alone(
            "turns::tests::turns_ask_for_no_pacing_as_the_rotation_does",
            "same",
            &[],
        );
        return;
    }
    assert_eq!(crate::frame_lab::rotating(), cfg!(feature = "bench"));
}

/// The table of bottom levels is the whole one in both states and across each change, whatever came and went.
#[test]
fn the_table_of_bottom_levels_is_the_same_by_turns() {
    alone(
        "rt::map_tests::the_table_by_pages_is_the_whole_table",
        "live-pages,12,4,3",
        &[],
    );
}

/// Every feature but the empty one is asked for by the engine: one that nothing asks would be measured as no gain.
#[test]
fn every_feature_is_asked_for_in_the_engine() {
    fn sources(folder: &std::path::Path, into: &mut String) {
        for e in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
            if e.is_dir() {
                sources(&e, into);
            } else if e.extension().is_some_and(|x| x == "rs") {
                into.push_str(&std::fs::read_to_string(e).unwrap());
            }
        }
    }
    let mut all = String::new();
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for e in std::fs::read_dir(&src).unwrap().map(|e| e.unwrap().path()) {
        match e.file_name().and_then(|n| n.to_str()) {
            Some("turns" | "turns.rs" | "frame_lab.rs") => {}
            _ if e.is_dir() => sources(&e, &mut all),
            _ => all.push_str(&std::fs::read_to_string(&e).unwrap()),
        }
    }
    // Those that live in the app ask through a function of their own.
    sources(&src.join("../../../apps/bunt-engine/src"), &mut all);
    sources(&src.join("../../bunt-hle/src"), &mut all);
    let in_the_app = [
        (Feature::SkipClwb, "bunt_gpu::skip_clwb("),
        (Feature::TableChanged, "bunt_gpu::table_changed("),
        (Feature::AsyncPasses, "bunt_gpu::async_passes("),
        (Feature::TaskCounts, "bunt_gpu::task_counts("),
        (Feature::WaitPredict, "bunt_gpu::wait_predict("),
    ];
    for e in &FEATURES[1..] {
        let by_app = in_the_app
            .iter()
            .any(|(feature, call)| *feature == e.feature && all.contains(call));
        let by_name = all.contains(&format!("frame_lab::policy(\"{}\"", e.name));
        assert!(
            by_name
                || by_app
                || all.contains(&format!("on(Feature::{:?},", e.feature))
                || all.contains(&format!("on(crate::turns::Feature::{:?},", e.feature)),
            "{}",
            e.name
        );
        assert_eq!(
            all.contains(&format!("::activated(\"{}\")", e.name))
                || all.contains(&format!("turns::acted(\"{}\")", e.name)),
            e.tells == Tells::Acted,
            "{}",
            e.name
        );
    }
}
