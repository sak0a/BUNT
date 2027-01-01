//! Says a creation from a blob that took as long as a compile, and what can be told
//! of its cause.
//!
//! A driver can take a blob without an error and still compile. On AMD it is a key
//! of under 1 KB, and the program lies in a store of the driver's own. `cause` has
//! what is known at once:
//! - `another key`: the driver now gives another blob for this pipeline than the one
//!   it was created from, so the one on disk is of no use to it and stays there.
//!   Told only if the first [`CONTROLS`] quick loads of that kind gave theirs back
//!   unchanged (`quick_unchanged`): a driver need not.
//! - `compiled here`: the thread worked for most of the time. The driver knew the
//!   blob, and its store was without the program.
//! - `waited`: it did not, and waited for the driver's lock or its store, for another
//!   of its threads (which may have compiled) or for a processor.
//!
//! Two runs tell the rest, by `name`, which is the blob's file too. Slow again: the
//! driver does not keep it. (Look at the next start, not at play: what was drawn is
//! made there.) Quick from then on: what made the blob had ended before the driver's
//! store had the program, or wrote to another store. `blob_age_s` says which run that
//! was, the game's or that of Compile Shaders.

use super::*;

const SLOW: Duration = Duration::from_millis(100);
const QUICK: Duration = Duration::from_millis(20);
const MOST: u64 = 64;
const CONTROLS: u64 = 8;

static SLOW_ONES: AtomicU64 = AtomicU64::new(0);
/// Of each kind, the quick loads whose blob was the same afterwards, and those
/// looked at.
static UNCHANGED: [[AtomicU64; 2]; KINDS.len()] = [const { [const { AtomicU64::new(0) }; 2] }; KINDS.len()];

/// Creations from a blob that took this long, since the start.
pub(super) fn count() -> u64 {
    SLOW_ONES.load(Relaxed)
}

/// A creation from a blob: its name, kind (and place in [`KINDS`]), blob, whether that
/// came from the pack, the driver's time, and the thread's processor time before it.
pub(super) struct Load<'a> {
    pub(super) name: &'a str,
    pub(super) kind: (&'a str, usize),
    pub(super) blob: &'a [u8],
    pub(super) packed: bool,
    pub(super) took: Duration,
    pub(super) cpu: Option<Duration>,
}

/// What the driver gives as a pipeline's blob, next to the one it was created from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Now {
    Same,
    Other,
    Nothing,
}

fn now(made: Option<&ID3D12PipelineState>, blob: &[u8]) -> Now {
    match made.map(cached_blob) {
        Some(Ok(now)) if *now == *blob => Now::Same,
        Some(Ok(now)) if !now.is_empty() => Now::Other,
        _ => Now::Nothing,
    }
}

fn cause(took: Duration, cpu: Option<Duration>, now: Now, quick: [u64; 2]) -> &'static str {
    let [unchanged, looked_at] = quick;
    match cpu {
        _ if now == Now::Other && looked_at > 0 && unchanged >= looked_at => "another key",
        Some(cpu) if cpu * 2 >= took => "compiled here",
        Some(_) => "waited",
        None => "not known",
    }
}

/// `made` is the pipeline, unless the driver refused it. Costs nothing that counts:
/// a slow one has held the thread for 100 ms already, and of the quick ones only the
/// first [`CONTROLS`] of a kind are looked at.
pub(super) fn note(load: &Load<'_>, made: Option<&ID3D12PipelineState>) {
    let &Load { name, kind, blob, packed, took, cpu } = load;
    let quick = &UNCHANGED[kind.1];
    if took < SLOW {
        if took < QUICK && made.is_some() && quick[1].load(Relaxed) < CONTROLS {
            quick[0].fetch_add(u64::from(now(made, blob) == Now::Same), Relaxed);
            quick[1].fetch_add(1, Relaxed);
        }
        return;
    }
    if SLOW_ONES.fetch_add(1, Relaxed) >= MOST {
        return;
    }
    let cpu = cpu.and_then(|before| Some(thread_cpu()?.saturating_sub(before)));
    let blob_now = now(made, blob);
    let quick = quick.each_ref().map(|n| n.load(Relaxed));
    let written = entries().and_then(|dir| std::fs::metadata(path_of(&dir, name)).ok()?.modified().ok());
    let thread = std::thread::current();
    tracing::info!(
        ms = took.as_millis() as u64,
        cpu_ms = cpu.map(|cpu| cpu.as_millis() as u64),
        cause = cause(took, cpu, blob_now, quick),
        kind = kind.0,
        name,
        blob_age_s = written.and_then(|at| at.elapsed().ok()).map(|age| age.as_secs()),
        ?blob_now,
        quick_unchanged = format_args!("{} of {}", quick[0], quick[1]),
        blob_bytes = blob.len(),
        from_pack = packed,
        // Named by us, or a thread of the title.
        thread = thread.name().unwrap_or("title"),
        driver_calls_beside = CALLS.lock().unwrap_or_else(|e| e.into_inner()).len(),
        menu_held = crate::pipeline::make::holding_input(),
        frame = crate::frame::current(),
        in_world = crate::capture::first_world_frame().is_some(),
        shaders = %label_now(),
        "pipeline blobs: the blob was there and the driver took as long as for a compile (the first {MOST})"
    );
}

#[test]
fn a_slow_load_is_put_down_to_what_the_driver_says_and_the_thread_did() {
    let ms = Duration::from_millis;
    let all = [CONTROLS, CONTROLS];
    let of = |cpu: u64, now, quick| cause(ms(800), Some(ms(cpu)), now, quick);
    assert_eq!(of(780, Now::Same, all), "compiled here");
    assert_eq!(of(400, Now::Same, all), "compiled here");
    assert_eq!(of(30, Now::Same, all), "waited");
    assert_eq!(of(780, Now::Other, all), "another key");
    assert_eq!(of(30, Now::Other, all), "another key");
    // No word on the key from a driver whose blobs change anyway, or that was not
    // looked at yet, or that gave none.
    assert_eq!(of(780, Now::Other, [CONTROLS - 1, CONTROLS]), "compiled here");
    assert_eq!(of(30, Now::Other, [0, 0]), "waited");
    assert_eq!(of(30, Now::Nothing, all), "waited");
    assert_eq!(cause(ms(800), None, Now::Same, all), "not known");
}
