//! Diagnostics for the standalone precompile command. The game has no
//! worker records. Never wait for the pipeline queue to explain a timeout.
use super::estimate::{Batch, Phase};
use std::fmt::Write;
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

static WORKERS: OnceLock<Vec<Mutex<Worker>>> = OnceLock::new();

pub(super) fn pool(count: usize) -> &'static [Mutex<Worker>] {
    WORKERS.get_or_init(|| (0..count).map(|_| Mutex::default()).collect())
}

#[derive(Default)]
pub(super) struct Worker {
    pub handle: Option<JoinHandle<()>>,
    active: String,
    last: String,
    completed: Option<Instant>,
}

impl Worker {
    pub fn start(&mut self, key: &str) {
        key.clone_into(&mut self.active);
    }

    pub fn finish(&mut self) {
        std::mem::swap(&mut self.active, &mut self.last);
        self.active.clear();
        self.completed = Some(Instant::now());
    }
}

fn describe(workers: &[Mutex<Worker>]) -> String {
    let mut text = String::new();
    let mut last = None;
    for (id, worker) in workers.iter().enumerate() {
        let Ok(worker) = worker.try_lock() else {
            let _ = write!(text, " worker[{id}]=unavailable");
            continue;
        };
        let status = match &worker.handle {
            None => "not started",
            Some(handle) if handle.is_finished() => "exited",
            Some(_) if worker.active.is_empty() => "idle",
            Some(_) => "running",
        };
        let _ = write!(text, " worker[{id}]={status}");
        if !worker.active.is_empty() {
            let _ = write!(text, "({})", worker.active);
        }
        if let Some(at) = worker.completed
            && last.as_ref().is_none_or(|(time, _)| at > *time)
        {
            last = Some((at, worker.last.clone()));
        }
    }
    let key = last.as_ref().map_or("none", |(_, key)| key.as_str());
    format!("last completed={key}{text}")
}

/// No shader and no pipeline was finished for this long.
const QUIET: Duration = Duration::from_secs(60);
/// A driver call that has not come back by then does not count any more. The longest
/// one seen took 68 s (RX 9070 XT).
const HANGS: Duration = Duration::from_secs(600);

/// Whether nothing more is to be expected after `quiet` without progress. `call`:
/// how long the driver has had the creation that began last. While that one runs
/// something can still be finished: the pass waits for it, up to [`HANGS`], and so
/// a call that never comes back ends the pass too.
pub(super) fn gives_up(quiet: Duration, call: Option<Duration>) -> bool {
    quiet > QUIET && call.is_none_or(|runs| runs > HANGS)
}

/// Behind the progress line, once the count stands still. `call`: how long the driver
/// has had the oldest creation that runs. A large one can take it over a minute.
pub(super) fn held_up(quiet: Duration, call: Option<Duration>) -> String {
    match call {
        Some(runs) if quiet >= Duration::from_secs(10) => {
            let seconds = runs.as_secs();
            format!(", the driver is still at one pipeline, {seconds} s so far")
        }
        _ => String::new(),
    }
}

pub(super) fn stalled(batch: Batch) -> String {
    let p = batch.active;
    let mut error = format!(
        "precompile stalled during {} ({}) after 60s without progress",
        p.title(),
        p.count()
    );
    for row in batch.rows() {
        let kind = match row.phase {
            Phase::Listing => continue,
            Phase::Shaders => "shaders",
            Phase::Pipelines => "pipelines",
        };
        let _ = write!(
            error,
            ", {kind} outstanding={}",
            row.total.saturating_sub(row.done)
        );
    }
    let workers = WORKERS.get().map_or(&[][..], Vec::as_slice);
    format!(
        "{error}, {}, {}, {}",
        super::compile::driver_activity(),
        describe(workers),
        super::blobs::removal_note()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On an RX 9070 XT one pipeline took the driver 68 s. As the last one of a pass
    /// it was the only thing going on for longer than the limit.
    #[test]
    fn a_driver_call_that_still_runs_is_no_stall() {
        let s = Duration::from_secs;
        assert!(!gives_up(s(68), Some(s(68))));
        assert!(
            !gives_up(s(300), Some(s(5))),
            "another one has only just begun"
        );
        // The controls: nothing runs, or it runs for ever.
        assert!(!gives_up(s(59), None));
        assert!(gives_up(s(61), None));
        assert!(!gives_up(s(599), Some(s(599))));
        assert!(gives_up(s(601), Some(s(601))));
    }

    /// The count can stand still for minutes, and the line says why.
    #[test]
    fn the_progress_line_says_that_the_driver_is_at_one_pipeline() {
        let s = Duration::from_secs;
        let line = held_up(s(45), Some(s(68)));
        assert!(
            line.contains("one pipeline") && line.contains("68 s"),
            "{line:?}"
        );
        // The launchers read the count from the line, so there is no second one.
        assert!(!line.contains('/') && !line.contains('|') && !line.contains('%'));
        // Not while others are finished, nor with nothing at the driver.
        assert_eq!(held_up(s(2), Some(s(68))), "");
        assert_eq!(held_up(s(45), None), "");
    }

    /// The process ends right behind the pass, and took its last lines along.
    #[test]
    fn what_the_pass_says_last_is_in_the_log() {
        const TEST: &str = "pipeline::offline::tests::what_the_pass_says_last_is_in_the_log";
        const CHILD: &str = "JAXE_TEST_LAST_LINE";
        if std::env::var_os(CHILD).is_some() {
            jaxe_core::logging::init();
            // (The thread that writes them runs, as after minutes of a pass.)
            tracing::info!("a line of the pass");
            std::thread::sleep(Duration::from_millis(100));
            super::super::logged(|| tracing::info!("the last line of the pass"));
            std::process::exit(0);
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env(CHILD, "1")
            .env("NO_COLOR", "1")
            .env_remove("JAXE_LOG")
            .env_remove("RUST_LOG")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stderr);
        assert_eq!(log.matches("the last line of the pass").count(), 1, "{log}");
    }

    #[test]
    fn stalled_last_pipeline_reports_the_outstanding_count() {
        let batch = Batch::new(true, (10, 10), (60620, 60621));
        let error = stalled(batch);
        assert!(error.contains("60620 / 60621"), "{error}");
        assert!(error.contains("pipelines outstanding=1"), "{error}");
        assert!(error.contains("pipelines: "), "{error}");
        assert!(!batch.active.complete());
        assert!(Batch::new(true, (10, 10), (60621, 60621)).active.complete());
    }

    #[test]
    fn stalled_translation_reports_both_queues() {
        let error = stalled(Batch::new(true, (8, 10), (102296, 104053)));
        assert!(error.contains("shaders outstanding=2"), "{error}");
        assert!(error.contains("pipelines outstanding=1757"), "{error}");
        assert!(!stalled(Batch::new(false, (0, 0), (0, 0))).contains("outstanding="));
    }

    #[test]
    fn exited_worker_keeps_unfinished_key_separate_from_last_completion() {
        let mut worker = Worker::default();
        worker.start("first");
        worker.finish();
        worker.start("unfinished");
        let handle = std::thread::spawn(|| {});
        let start = Instant::now();
        while !handle.is_finished() {
            assert!(start.elapsed().as_secs() < 5);
            std::thread::yield_now();
        }
        worker.handle = Some(handle);
        let workers = [Mutex::new(worker), Mutex::default()];
        let text = describe(&workers);
        assert!(text.contains("last completed=first"), "{text}");
        assert!(text.contains("worker[0]=exited(unfinished)"), "{text}");
        assert!(text.contains("worker[1]=not started"), "{text}");
        let _busy = workers[0].lock().unwrap();
        assert!(describe(&workers).contains("worker[0]=unavailable"));
    }
}
