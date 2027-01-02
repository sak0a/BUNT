//! One tracing setup for every binary.
//!
//! Filter with `BUNT_LOG` (falls back to `RUST_LOG`), e.g.
//! `BUNT_LOG=bunt_loader=trace,info`. A plain release build logs info
//! and above whatever the filter asks for; a build with the `diagnostics`
//! feature can log every level and by default logs the layer's own debug
//! lines too.
//!
//! # Levels
//!
//! - `error`: something failed and has consequences the layer cannot
//!   cover (the device is removed, a call with no fallback fails).
//! - `warn`: something went wrong or is not supported and the layer fell
//!   back in a way that may show (a feature refused, a file missing, a view
//!   left null). Once per kind, with a count if it repeats; never for an
//!   expected event.
//! - `info`, what a release build shows: what is running (build, console,
//!   title, device, the settings and switches in effect, the upscaler),
//!   milestones (the world is running, the title exited), and the periodic
//!   frame line with the presents' timing. A few dozen lines at the start,
//!   then a few lines each report.
//! - `debug`, what a diagnostics build shows: the periodic reports of
//!   counters, once-per-kind notes, the debugging switches' states, and
//!   events that come at most a few hundred times a run.
//! - `trace`: one line per object, call or frame beyond that; shown only
//!   when `BUNT_LOG` asks for it.
//!
//! # Form
//!
//! - A message starts with its subject and a colon (`copy queue: ...`,
//!   `pipelines: ...`): the thing it is about, in plain words, not the
//!   module, which the target already names.
//! - Then what happened, in plain words. A report says what it counts and
//!   over what (`per frame`, `since the last line`).
//! - Every number has a label and a unit (`sent 12.3 MB/frame`,
//!   `waited 0.4 ms`); identifiers are fields (`hash=...`).
//! - No history and no commentary: no "as before", run names, or why the
//!   code is as it is. That is for comments.
//! - A count that shows a wrong premise when it is not 0 says `expected 0`.
//! - A long report continues on lines indented two spaces; no line much
//!   past 200 characters.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

/// The filter without `BUNT_LOG`: info, and in a diagnostics build the
/// debug lines of the layer's own crates (every target starting `bunt`).
const DEFAULT: &str = if cfg!(feature = "diagnostics") {
    "info,bunt=debug"
} else {
    "info"
};

/// Errors and warnings logged so far, counted by [`Counter`] for the performance panel.
static ERRORS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static WARNINGS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The errors and the warnings logged since the start (those the filter lets through).
pub fn counts() -> (u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (ERRORS.load(Relaxed), WARNINGS.load(Relaxed))
}

/// Counts each error and warning event it is given; writes nothing.
struct Counter;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Counter {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        use std::sync::atomic::Ordering::Relaxed;
        match *event.metadata().level() {
            tracing::Level::ERROR => {
                ERRORS.fetch_add(1, Relaxed);
            }
            tracing::Level::WARN => {
                WARNINGS.fetch_add(1, Relaxed);
            }
            _ => {}
        }
    }
}

pub fn init() {
    let asked = std::env::var("BUNT_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .ok();
    // A filter asked for lifts a release build's cap to debug: its counters' reports (pipelines, blobs) are debug.
    let cap = if asked.is_some() {
        CAP.max(LevelFilter::DEBUG)
    } else {
        CAP
    };
    let filter = asked
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new(DEFAULT));
    let _ = tracing_subscriber::registry()
        .with(cap)
        .with(filter)
        .with(Counter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_writer(Lines),
        )
        .try_init();
}

/// The lines not yet written, and how far [`Lines`]' thread is.
#[derive(Default)]
struct Waiting {
    lines: VecDeque<Vec<u8>>,
    /// Lines handed in and lines written, since the start.
    came: u64,
    written: u64,
    /// The last line a warning stopped waiting for ([`WARNING_WAITS`]).
    given_up: u64,
}

impl Waiting {
    fn add(&mut self, line: &[u8]) -> u64 {
        self.lines.push_back(line.to_vec());
        self.came += 1;
        self.came
    }
}

static WAITING: Mutex<Waiting> =
    Mutex::new(Waiting { lines: VecDeque::new(), came: 0, written: 0, given_up: 0 });
/// A line came; one is written.
static CAME: Condvar = Condvar::new();
static WRITTEN: Condvar = Condvar::new();

/// How long a warning waits for the file. A write takes microseconds, but
/// now and then a tenth of a second and more, and most warnings are said on
/// a frame's thread, which stood that long, for two seconds and longer
/// behind a file that hangs.
const WARNING_WAITS: Duration = Duration::from_millis(20);

/// Writes the log on a thread of its own: a write to the log's file now and
/// then takes a tenth of a second, and the threads that log are a frame's.
/// An error is on the file when its call returns, with all before it, for
/// the case that nothing runs after it. So is a warning, unless the file
/// takes longer than [`WARNING_WAITS`]: the thread then writes it behind it.
struct Lines;
struct Line {
    when: When,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum When {
    /// By the thread, in its turn.
    Later,
    /// As that, and waited for a moment.
    Soon,
    /// By the caller, behind all lines before it.
    Now,
}

/// Whether the thread runs (else every line is written by its caller).
fn thread() -> bool {
    static RUNS: OnceLock<bool> = OnceLock::new();
    *RUNS.get_or_init(|| {
        let write = || {
            let mut waiting = lock();
            loop {
                let Some(line) = waiting.lines.pop_front() else {
                    waiting = CAME.wait(waiting).unwrap_or_else(|e| e.into_inner());
                    continue;
                };
                drop(waiting);
                let _ = std::io::stderr().write_all(&line);
                waiting = lock();
                waiting.written += 1;
                WRITTEN.notify_all();
            }
        };
        std::thread::Builder::new().name("bunt-log".into()).spawn(write).is_ok()
    })
}

fn lock() -> std::sync::MutexGuard<'static, Waiting> {
    WAITING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Waits until the lines logged so far are written, two seconds at most.
/// Call before the process ends.
pub fn flush() {
    let waiting = lock();
    let last = waiting.came;
    let limit = Duration::from_secs(2);
    drop(WRITTEN.wait_timeout_while(waiting, limit, |w| w.written < last));
}

/// The longest a process that ends by a fault waits for the lines before it.
const CRASH_WAITS: Duration = Duration::from_millis(500);

/// [`flush`] for the crash path: the last warnings may still wait behind a
/// slow file, and the process takes them with it. Half a second at most, and
/// never blocked: the thread that faults can be the one that holds the
/// lines, or the one that writes them, so nothing is waited for but time.
pub fn flush_at_crash() {
    let until = std::time::Instant::now() + CRASH_WAITS;
    let mut last = None;
    loop {
        let waiting = match WAITING.try_lock() {
            Ok(waiting) => Some(waiting),
            Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        };
        if let Some(w) = waiting
            && w.written >= *last.get_or_insert(w.came)
        {
            return;
        }
        if std::time::Instant::now() >= until {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Hands `line` to the thread and waits a moment until it is written. Not
/// again while the file still hangs at a line a warning gave up on.
fn soon(line: &[u8]) {
    let mut waiting = lock();
    let mine = waiting.add(line);
    CAME.notify_one();
    if waiting.written < waiting.given_up {
        return;
    }
    let (mut waiting, _) = WRITTEN
        .wait_timeout_while(waiting, WARNING_WAITS, |w| w.written < mine)
        .unwrap_or_else(|e| e.into_inner());
    if waiting.written < mine {
        waiting.given_up = mine;
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Lines {
    type Writer = Line;

    fn make_writer(&'a self) -> Line {
        Line { when: When::Now }
    }

    fn make_writer_for(&'a self, meta: &tracing::Metadata<'_>) -> Line {
        let when = match *meta.level() {
            tracing::Level::ERROR => When::Now,
            _ if !thread() => When::Now,
            tracing::Level::WARN => When::Soon,
            _ => When::Later,
        };
        Line { when }
    }
}

impl Write for Line {
    fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
        match self.when {
            When::Now => {
                flush();
                // An error here would make the subscriber print it, and panic.
                let _ = std::io::stderr().write_all(line);
            }
            When::Soon => soon(line),
            When::Later => {
                lock().add(line);
                CAME.notify_one();
            }
        }
        Ok(line.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flush_waits_for_every_line() {
        assert!(thread());
        for _ in 0..100 {
            Line { when: When::Later }.write_all(b"").unwrap();
        }
        let last = lock().came;
        flush();
        assert!(lock().written >= last);
    }

    /// The thread that faults may hold the lines itself.
    #[test]
    fn a_crash_goes_on_where_its_own_thread_holds_the_lines() {
        let _mine = lock();
        let began = std::time::Instant::now();
        flush_at_crash();
        let took = began.elapsed();
        assert!((CRASH_WAITS..CRASH_WAITS * 4).contains(&took), "{took:?}");
    }

    /// The log's reader hangs, as a slow disk does. A frame's thread that
    /// warns goes on, and nothing is lost or out of order once it reads.
    #[test]
    fn a_warning_does_not_wait_for_a_file_that_hangs() {
        use std::io::{BufRead, Read};
        const CHILD: &str = "BUNT_TEST_LOG_HANGS";
        if std::env::var_os(CHILD).is_some() {
            init();
            let warned = |n: u32| {
                let began = std::time::Instant::now();
                tracing::warn!(n, "a warning");
                began.elapsed().as_millis()
            };
            println!("free {}", warned(0));
            // More than a pipe holds.
            for i in 0..3000 {
                tracing::info!(i, "a line of some eighty characters to fill what the pipe can hold of them");
            }
            println!("first {}", warned(1));
            println!("burst {}", (2..50).map(warned).sum::<u128>());
            let mut go = String::new();
            std::io::stdin().read_line(&mut go).unwrap();
            tracing::error!("the end");
            return;
        }
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture", "logging::tests::a_warning_does_not_wait_for_a_file_that_hangs"])
            .env(CHILD, "1")
            .env("BUNT_LOG", "info")
            .env("NO_COLOR", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                if let Some((name, ms)) = line.split_once(' ')
                    && let Ok(ms) = ms.parse::<u64>()
                {
                    let _ = tx.send((name.to_owned(), ms));
                }
            }
        });
        let took = |name: &str| {
            let (said, ms) = rx.recv_timeout(Duration::from_secs(8)).unwrap_or_else(|_| panic!("{name}: held"));
            assert_eq!(said, name);
            ms
        };
        took("free");
        let (first, burst) = (took("first"), took("burst"));
        // Now it is read.
        let mut err = child.stderr.take().unwrap();
        let log = std::thread::spawn(move || {
            let mut all = String::new();
            err.read_to_string(&mut all).unwrap();
            all
        });
        child.stdin.take().unwrap().write_all(b"go\n").unwrap();
        assert!(child.wait().unwrap().success());
        let log = log.join().unwrap();
        assert!(first < 1000 && burst < 1000, "first {first} ms, the burst after it {burst} ms");
        let warnings: Vec<_> = log.lines().filter(|l| l.contains("a warning n=")).collect();
        assert_eq!(warnings.len(), 50);
        assert!(warnings[49].ends_with("n=49"));
        assert_eq!(log.lines().filter(|l| l.contains("eighty characters")).count(), 3000);
        assert!(log.lines().last().unwrap().contains("the end"));
    }
}
