//! Gives an AMD driver the pipelines again that it no longer has
//! (`JAXE_DRIVER_CACHE_FILL=1`, off by default).
//!
//! On AMD a pipeline's blob on disk is a reference to what the driver keeps in a
//! cache of its own. A cleaning tool, a full cache or a moved game folder leave
//! the blobs and take the code away. The start does not see that: it passes over
//! every pipeline whose blob is there, and each first draw then waits for the
//! driver to compile. Only the pipelines earlier runs drew are made at the start
//! anyway ([`warms_driver`]).
//!
//! So once the menu is let go, a [`SAMPLE`] of what was passed over is created
//! from its blobs and timed. If the driver has it, nothing else happens. If not,
//! all of them are created, on the terms of [`extra`]: with nothing waiting for
//! them, two at a time in play. A run that ends before leaves the rest to the
//! next one, which finds what is done and passes through it quickly.
//!
//! A driver that keeps nothing would get this at every start. [`FILE`] has what
//! the last run gave it, and after [`LOSSES`] whole losses with nothing kept in
//! between it gets no more.
//!
//! The idea and the measures of a cold driver are those of larpcity (commits
//! 40ea293 and 2de537e) and clancy-larp (10b6c42e), both GPL-3.0-or-later. The
//! code is ours.

use super::*;
use std::path::Path;

/// Pipelines timed to tell whether the driver has them.
const SAMPLE: usize = 96;
/// A creation from a blob that takes the driver this long was a compile: one it
/// has takes a few milliseconds.
const SLOW: Duration = Duration::from_millis(40);
/// The driver is without them if at least one in this many was slow. Many are
/// small enough to be compiled quickly, and a few in a hundred are slow anyway.
const SLOW_ONE_IN: usize = 7;
const LOSSES: u32 = 2;
const FILE: &str = "driver-fill-v1.txt";
/// How often what was given is written down.
const NOTE_EVERY: Duration = Duration::from_secs(20);

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("JAXE_DRIVER_CACHE_FILL").is_ok_and(|v| v.trim() == "1")
            && amd_host()
            && !crate::host::on_wine()
            && !strict_start()
            && crate::pipeline::blobs::dir().is_some()
    })
}

/// Which of `len` are timed: spread evenly, moved by `offset`, which differs
/// between runs, so that one cut short has not given the driver just those.
fn sampled(len: usize, offset: usize) -> impl Iterator<Item = usize> {
    let n = len.min(SAMPLE);
    (0..n).map(move |i| (i * len / n + offset % len) % len)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    /// Too few could be timed.
    Unknown,
    Kept,
    Fill,
    /// It did not keep what it was given, [`LOSSES`] times over.
    GivenUp,
}

/// What a run wrote down of this driver, card and folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Note {
    /// Pipelines given by the last run that gave any, and of how many.
    given: usize,
    of: usize,
    losses: u32,
}

/// Whether the driver is without them, by `slow` of `timed` creations of a `sample`.
/// `None`: too few could be timed.
pub(in crate::pipeline) fn without(sample: usize, timed: usize, slow: usize) -> Option<bool> {
    (timed != 0 && timed * 2 >= sample).then_some(slow * SLOW_ONE_IN >= timed)
}

/// What follows from `slow` of `timed` creations, and the note from there on.
fn judge(sample: usize, timed: usize, slow: usize, before: Note) -> (Verdict, Note) {
    let Some(is_without) = without(sample, timed, slow) else {
        return (Verdict::Unknown, before);
    };
    if !is_without {
        return (
            Verdict::Kept,
            Note {
                losses: 0,
                ..before
            },
        );
    }
    // A run cut short gave a part, and the rest is slow as it should be. Only a
    // whole one that is gone is a loss.
    let losses = before.losses + u32::from(before.of > 0 && before.given * 10 >= before.of * 9);
    let verdict = if losses >= LOSSES {
        Verdict::GivenUp
    } else {
        Verdict::Fill
    };
    (
        verdict,
        Note {
            given: 0,
            of: 0,
            losses,
        },
    )
}

/// The note in `text`, if it is of `place`.
fn parse(text: &str, place: &str) -> Option<Note> {
    let mut words = text.split_ascii_whitespace();
    if words.next()? != "JAXE-FILL-1" || words.next()? != place {
        return None;
    }
    let note = Note {
        given: words.next()?.parse().ok()?,
        of: words.next()?.parse().ok()?,
        losses: words.next()?.parse().ok()?,
    };
    words.next().is_none().then_some(note)
}

fn write(dir: &Path, place: &str, note: Note) {
    let tmp = dir.join(format!("{FILE}.{}.tmp", std::process::id()));
    let text = format!(
        "JAXE-FILL-1 {place} {} {} {}\n",
        note.given, note.of, note.losses
    );
    if let Err(error) =
        std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, dir.join(FILE)))
    {
        let _ = std::fs::remove_file(&tmp);
        tracing::debug!(%error, "driver cache: what it was given is not written down");
    }
}

/// The card and the program's path: the driver's cache goes by both.
fn place() -> String {
    let mut name = blake3::Hasher::new();
    let ids = crate::host::host().and_then(|h| h.adapter_ids());
    name.update(format!("{ids:?} ").as_bytes());
    if let Ok(exe) = std::env::current_exe() {
        name.update(exe.to_string_lossy().to_lowercase().as_bytes());
    }
    name.finalize().to_hex()[..32].to_owned()
}

/// How far this run is. Only the progress thread goes on from one to the next
/// ([`tick`]), and it alone reads and writes the note.
enum Stage {
    Start,
    /// The sample is being created. All of them, and how many are in it.
    Sampling(Vec<Arc<Pending>>, usize),
    Filling {
        note: Note,
        written: Instant,
    },
    Over,
}

static STAGE: Mutex<Stage> = Mutex::new(Stage::Start);
/// Of the sample: created, and slow of those. Then those created of all.
static TIMED: AtomicUsize = AtomicUsize::new(0);
static SLOW_ONES: AtomicUsize = AtomicUsize::new(0);
static GIVEN: AtomicUsize = AtomicUsize::new(0);

/// One of the sample took the driver this long.
pub(super) fn timed(driver: Duration) {
    TIMED.fetch_add(1, Ordering::Relaxed);
    SLOW_ONES.fetch_add(usize::from(driver >= SLOW), Ordering::Relaxed);
}

/// One more was created for the driver.
pub(super) fn gave_one() {
    GIVEN.fetch_add(1, Ordering::Relaxed);
}

/// Whether the start let go of `p` with its blob on disk, and nothing wants it.
fn let_go(p: &Pending) -> bool {
    p.warmed.load(Ordering::Relaxed)
        && p.made.get().is_none()
        && p.queue_state.load(Ordering::Relaxed) == NOT_QUEUED
}

/// What the start passed over, the shipped list first: play stands still for those.
fn passed_over() -> Vec<Arc<Pending>> {
    let known = crate::pipeline::known::keys();
    let mut all: Vec<Arc<Pending>> = SHARED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .flatten()
        .map(|(_, p)| p)
        .filter(|p| !p.computes() && p.base.is_none() && let_go(p))
        .cloned()
        .collect();
    all.sort_by_cached_key(|p| (!known.contains(&p.key), p.key.clone()));
    all
}

/// Called by the progress thread while the title has its input and nothing is
/// queued.
pub(super) fn tick() {
    if !enabled() {
        return;
    }
    let Some(dir) = crate::pipeline::blobs::dir() else {
        return;
    };
    let mut stage = STAGE.lock().unwrap_or_else(|e| e.into_inner());
    match &mut *stage {
        Stage::Start => {
            let all = passed_over();
            let sample: Vec<_> = sampled(all.len(), crate::host::now_us() as usize)
                .map(|at| all[at].clone())
                .collect();
            *stage = Stage::Sampling(all, sample.len());
            extra::again(sample, extra::Why::Sample);
        }
        Stage::Sampling(all, sample) if extra::idle() => {
            let place = place();
            let before = std::fs::read_to_string(dir.join(FILE))
                .ok()
                .and_then(|text| parse(&text, &place));
            let (timed, slow) = (
                TIMED.load(Ordering::Relaxed),
                SLOW_ONES.load(Ordering::Relaxed),
            );
            let (verdict, note) = judge(*sample, timed, slow, before.unwrap_or_default());
            tracing::info!(
                timed,
                slow,
                slow_from_ms = SLOW.as_millis() as u64,
                passed_over = all.len(),
                losses = note.losses,
                ?verdict,
                "driver cache: a sample of the pipelines passed over at the start was created from their blobs \
                 (JAXE_DRIVER_CACHE_FILL)"
            );
            if verdict == Verdict::Fill {
                let all = std::mem::take(all);
                let note = Note {
                    of: all.len(),
                    ..note
                };
                write(dir, &place, note);
                *stage = Stage::Filling {
                    note,
                    written: Instant::now(),
                };
                extra::again(all, extra::Why::Fill);
            } else {
                if before.is_some_and(|before| before != note) {
                    write(dir, &place, note);
                }
                *stage = Stage::Over;
            }
        }
        Stage::Filling { note, written } => {
            let idle = extra::idle();
            if idle || written.elapsed() >= NOTE_EVERY {
                *written = Instant::now();
                note.given = GIVEN.load(Ordering::Relaxed);
                write(dir, &place(), *note);
            }
            if idle {
                tracing::info!(
                    given = note.given,
                    of = note.of,
                    "driver cache: the driver was given what it had lost"
                );
                *stage = Stage::Over;
            }
        }
        Stage::Sampling(..) | Stage::Over => {}
    }
}

#[cfg(test)]
mod tests;
