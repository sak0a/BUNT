#![allow(dead_code)]
// The actual note_wait and log branch are extracted from the applied patch.
// Only the host object, unrelated rankings and logging API are substitutes.
extern crate self as tracing;
mod wait_detail;
mod wait_rank {
    pub fn note(_: &str, _: u64) {}
}

#[macro_export]
macro_rules! info {
    ($($key:ident = $value:expr,)* "pipeline wait detail") => {{
        $(
            $crate::LOG.with_borrow_mut(|log| {
                log.insert(stringify!($key), format!("{:?}", $value));
            });
        )*
    }};
}

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
thread_local! {
    static LOG: RefCell<BTreeMap<&'static str, String>> = RefCell::default();
}

#[derive(Default)]
struct Sample {
    frame: u64,
    mark: u32,
    interval: u32,
    wait: wait_detail::Report,
}

include!("writer.rs");

mod demand {
    use super::*;
    use std::sync::{OnceLock, atomic::{AtomicBool, Ordering}};
    struct Shader { stage: &'static str }
    #[derive(Default)]
    struct Pending {
        key: String,
        shaders: Vec<Shader>,
        quad: bool,
        warmed: AtomicBool,
        preload_resident: AtomicBool,
        lazy: AtomicBool,
        made: OnceLock<Option<()>>,
        wait_build: OnceLock<Box<wait_detail::Build>>,
    }
    impl Pending {
        fn computes(&self) -> bool { false }
    }
    include!("producer.rs");

    #[test]
    fn background_maker_reaches_winner_and_pending_wait_has_no_fabricated_driver_cost() {
        let start = Instant::now();
        let pending = Pending::default();
        std::thread::scope(|s| {
            s.spawn(|| {
                use wait_detail::{Capture, Phase, time};
                let capture = Capture::begin();
                time(Phase::Lookup, || ());
                time(Phase::Gate, || ());
                time(Phase::Cached, || ());
                assert!(pending.wait_build.set(Box::new(capture.finish().unwrap())).is_ok());
                pending.made.set(Some(())).unwrap();
            });
        });
        let elapsed = start.elapsed().max(Duration::from_millis(45));
        note_wait(&pending, start, elapsed, "full_wait");
        let other = Pending::default();
        note_wait(&other, start, Duration::from_millis(7), "budget_wait");
        let wait = take_longest_wait();
        Sample { wait, ..Sample::default() }.emit();
        let fields = LOG.take();
        assert_eq!(fields["path"], "\"full_wait\"");
        assert_eq!(fields["wait_us"], elapsed.as_micros().to_string());
        assert_eq!(fields["cached"], "Some(true)");
        assert_eq!(fields["fresh"], "Some(false)");
        assert_eq!(fields["observed"], "true");
        note_wait(&other, start, Duration::from_micros(8000), "budget_wait");
        Sample { wait: take_longest_wait(), ..Sample::default() }.emit();
        let fields = LOG.take();
        assert_eq!(fields["observed"], "false");
        assert_eq!(fields["result"], "\"pending\"");
        assert_eq!(fields["cached_us"], "None");
        note_wait(&other, start, Duration::from_micros(7999), "budget_wait");
        Sample { wait: take_longest_wait(), ..Sample::default() }.emit();
        assert!(LOG.take().is_empty());
    }
}

#[test]
fn concurrent_makers_keep_the_larger_wait_and_its_private_spans() {
    use wait_detail::{Capture, Peak, Phase, Report, time};
    let barrier = std::sync::Barrier::new(2);
    let peak = Peak::new();
    std::thread::scope(|s| {
        for (path, phase, duration) in [
            ("full_self", Phase::Fresh, 9000),
            ("full_wait", Phase::Cached, 17000),
        ] {
            let peak = &peak;
            let barrier = &barrier;
            s.spawn(move || {
                let capture = Capture::begin();
                time(Phase::Lookup, || ());
                barrier.wait();
                time(phase, || ());
                let mut report = Report { path, ..Report::default() };
                report.attach(capture.finish().as_ref(), Instant::now(), Duration::from_micros(duration));
                peak.note(report);
            });
        }
    });
    let best = peak.take();
    assert_eq!((best.path, best.us), ("full_wait", 17_000));
    let detail = best.detail.unwrap();
    assert!(detail.cached && !detail.fresh);
    assert_eq!(detail.cached_us, 0);
}

#[test]
fn more_than_one_pipeline_lookup_cannot_be_silently_combined() {
    use wait_detail::{Capture, Phase, Report, time};
    let capture = Capture::begin();
    for _ in 0..2 {
        time(Phase::Lookup, || ());
        time(Phase::Fresh, || ());
    }
    let mut report = Report::default();
    report.attach(capture.finish().as_ref(), Instant::now(), Duration::from_millis(10));
    assert!(report.detail.is_none());
}
