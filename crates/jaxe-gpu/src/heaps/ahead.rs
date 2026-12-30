//! Heaps of ray tracing's chunks made ahead of need, and what the ones made in need cost.
//!
//! The chunks of the structures' memory and of the positions' pool (`crate::sparse`) are pieces
//! of small heaps. Where none has room, the thread that asked makes one, as a rule a thread that
//! records a frame's structures: a street driven into needs several in a row, and the frame
//! waits for each. With `JAXE_RT_TILE_AHEAD` a thread keeps empty heaps ready instead.
//!
//! The idea and its measure are kratos78230's, hustler-amd-steady 6fa593d47,
//! `crates/hustler-pc/src/render/field.rs` (GPL-3.0): there, with another change, 31 frames over
//! 40 ms became 6 (Ryzen 7 5800X, RX 9070 XT), with 128 heaps of 2 MiB ready in a renderer of
//! its own. Here it is off until it is measured: whether these heaps are what this layer's
//! frames wait for is what [`line`] says, in every build and with the switch off.

use super::*;
use std::sync::OnceLock;

/// Room that stays between the card's use, with the heap, and the layer's target.
const ROOM: u64 = 512 << 20;

/// `JAXE_RT_TILE_AHEAD`: how many empty heaps are kept ready for ray tracing's chunks, 1 or 2.
/// Off (0) by default.
pub(super) fn wanted() -> usize {
    static WANTED: OnceLock<usize> = OnceLock::new();
    *WANTED.get_or_init(|| {
        let n = parse(std::env::var("JAXE_RT_TILE_AHEAD").ok().as_deref());
        if n > 0 {
            tracing::info!(n, "heaps: ray tracing's made ahead on a thread (JAXE_RT_TILE_AHEAD)");
        }
        n
    })
}

fn parse(value: Option<&str>) -> usize {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => 1,
        Some("2") => 2,
        _ => 0,
    }
}

/// How many of `kind`'s heaps are kept ready: [`wanted`] of the kind ray tracing's chunks go to.
pub(super) fn wanted_of(kind: usize) -> usize {
    match wanted() {
        0 => 0,
        n if kind == rt_kind() as usize => n,
        _ => 0,
    }
}

fn rt_kind() -> Kind {
    tile_kind(
        Kind::Card,
        crate::hostmem::Pool::RayTracing,
        STEP,
        configured_card_heap().split_tiles,
    )
}

/// Whether the card has room for a heap of `size` bytes nobody needs yet: known, below the
/// layer's target by [`ROOM`], and memory not being given back (`level`,
/// `crate::cardmem::auto::level`).
fn room(size: u64, card: Option<crate::cardmem::Figures>, level: u8) -> bool {
    level == 0
        && card.is_some_and(|f| f.budget != 0 && f.used.saturating_add(size + ROOM) <= f.target())
}

/// Asks the thread for heaps of `kind` if fewer than `wanted` are empty. Called with no lock
/// held, after a chunk was taken.
pub(super) fn ask(device: &ID3D12Device, kind: Kind, wanted: usize) {
    use std::sync::mpsc;
    if pools()[kind as usize].empties() >= wanted {
        return;
    }
    static THREAD: OnceLock<Option<mpsc::SyncSender<()>>> = OnceLock::new();
    let thread = THREAD.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(1);
        let device = device.clone();
        std::thread::Builder::new()
            .name("jaxe-rt-heaps".into())
            .spawn(move || {
                below_normal();
                let mut refused = crate::oom::Pause::new();
                for () in rx {
                    fill(&device, kind, wanted, &mut refused, |size| {
                        room(size, crate::cardmem::figures(), crate::cardmem::auto::level())
                    });
                }
            })
            .ok()
            .map(|_| tx)
    });
    if let Some(thread) = thread {
        // (Full: it looks again anyway.)
        let _ = thread.try_send(());
    }
}

/// Makes empty heaps of `kind` until `wanted` are, while there is `room` for one more. The host
/// refusing one ends it for a while (`refused`, this thread's own: whoever needs a heap still
/// asks for it).
pub(super) fn fill(
    device: &ID3D12Device,
    kind: Kind,
    wanted: usize,
    refused: &mut crate::oom::Pause,
    room: impl Fn(u64) -> bool,
) {
    let size = heap_size_of(kind, STEP);
    loop {
        let now = crate::host::now_ms();
        {
            let pools = pools();
            let pool = &pools[kind as usize];
            if pool.empties() >= wanted || pool.refused.on(now) || refused.on(now) {
                return;
            }
        }
        if !room(size) {
            return;
        }
        let heap = match create(device, kind, size) {
            Ok(heap) => heap,
            Err(code) => {
                refused.refused(code, crate::host::now_ms());
                return;
            }
        };
        refused.made();
        AHEAD.fetch_add(1, Ordering::Relaxed);
        let made = Heap {
            heap,
            size,
            free: BTreeMap::from([(0, size)]),
            free_bytes: size,
            usable: size,
            reservation: None,
        };
        let spare = {
            let mut pools = pools();
            let pool = &mut pools[kind as usize];
            // (One was given back meanwhile.)
            if pool.empties() >= wanted {
                Some(made)
            } else {
                let number = pool.install(made);
                pool.ahead.push((number, crate::host::now_ms()));
                None
            }
        };
        if let Some(heap) = spare {
            release(kind as usize, heap);
        }
    }
}

/// Heaps made ahead since the start.
static AHEAD: AtomicU64 = AtomicU64::new(0);

/// What making heaps cost those who waited for them, since the start: how many, their time, the
/// longest (microseconds), those over 4 ms and over 16 ms.
pub(super) struct Waited([AtomicU64; 5]);

pub(super) static RT: Waited = Waited::new();
pub(super) static OTHERS: Waited = Waited::new();

impl Waited {
    const fn new() -> Self {
        Self([const { AtomicU64::new(0) }; 5])
    }

    /// Counts one that took `us`.
    pub(super) fn add(&self, us: u64) {
        let [made, all, most, over_4, over_16] = &self.0;
        made.fetch_add(1, Ordering::Relaxed);
        all.fetch_add(us, Ordering::Relaxed);
        most.fetch_max(us, Ordering::Relaxed);
        over_4.fetch_add(u64::from(us > 4_000), Ordering::Relaxed);
        over_16.fetch_add(u64::from(us > 16_000), Ordering::Relaxed);
    }

    pub(super) fn get(&self) -> [u64; 5] {
        self.0.each_ref().map(|n| n.load(Ordering::Relaxed))
    }
}

/// From here on a heap made in need is told by itself: its taker is late for the frame.
const LONG_US: u64 = 16_000;
/// So many of them at most; [`line`] counts them all.
const LONG_SAID: u64 = 100;

/// Tells a heap that took long: its kind and size, and whether one of the frame's threads
/// waited for it.
pub(super) fn long(kind: Kind, size: u64, us: u64) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if us > LONG_US && SAID.fetch_add(1, Ordering::Relaxed) < LONG_SAID {
        tracing::info!(
            ?kind,
            mib = size >> 20,
            ms = us / 1000,
            frame_thread = crate::freeze::in_the_frame(),
            "a heap was long to make while its taker waited"
        );
    }
}

/// Says what the heaps made in need cost, if any was made since the last call. In every build:
/// it sizes what `JAXE_RT_TILE_AHEAD` can win before it is turned on.
pub(crate) fn line() {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let (rt, others) = (RT.get(), OTHERS.get());
    let made = rt[0] + others[0];
    if SAID.swap(made, Ordering::Relaxed) == made {
        return;
    }
    let ms = |us: u64| us as f64 / 1e3;
    tracing::info!(
        rt = rt[0],
        rt_ms = ms(rt[1]),
        rt_longest_ms = ms(rt[2]),
        rt_over_4_ms = rt[3],
        rt_over_16_ms = rt[4],
        others = others[0],
        others_ms = ms(others[1]),
        others_longest_ms = ms(others[2]),
        others_over_4_ms = others[3],
        others_over_16_ms = others[4],
        ahead = AHEAD.load(Ordering::Relaxed),
        "heaps made while their taker waited, since the start (rt: ray tracing's chunks)"
    );
}

#[cfg(test)]
mod tests {
    use super::super::stand_in::{Bench, GONE, MADE, next};
    use super::*;
    use crate::hostmem::Pool::RayTracing;
    use windows::Win32::Foundation::E_OUTOFMEMORY;

    /// Ray tracing's chunks and heaps here: one chunk fills a heap.
    const CHUNK: u64 = 8 << 20;
    const KIND: Kind = Kind::Card;

    fn calls() -> (usize, usize) {
        (MADE.load(Ordering::Relaxed), GONE.load(Ordering::Relaxed))
    }

    fn empties() -> usize {
        pools()[KIND as usize].empties()
    }

    fn filled(bench: &Bench, wanted: usize, room: bool) {
        fill(&bench.device, KIND, wanted, &mut crate::oom::Pause::new(), |size| {
            assert_eq!(size, CHUNK);
            room
        });
    }

    #[test]
    fn a_chunk_takes_a_heap_made_ahead_and_makes_none() {
        if crate::host::test_card::apart() {
            return;
        }
        for wanted in [1, 2] {
            let bench = Bench::new();
            let take = || tiles(&bench.device, KIND, RayTracing, CHUNK).unwrap();
            let first = take();
            assert_eq!((calls(), empties()), ((1, 0), 0), "without it the taker makes its heap");
            let waited = RT.get()[0];
            filled(&bench, wanted, true);
            assert_eq!((calls(), empties()), ((1 + wanted, 0), wanted));
            filled(&bench, wanted, true);
            assert_eq!(calls().0, 1 + wanted, "no more than asked for");
            let taken: Vec<Tiles> = (0..wanted).map(|_| take()).collect();
            assert_eq!((calls().0, empties()), (1 + wanted, 0));
            assert_eq!(RT.get()[0], waited, "a taker waited for a heap");
            let late = take();
            assert_eq!((calls().0, RT.get()[0]), (2 + wanted, waited + 1));
            // All different heaps.
            let heaps: std::collections::BTreeSet<_> =
                taken.iter().chain([&first, &late]).map(|t| t.heap().as_raw() as usize).collect();
            assert_eq!(heaps.len(), 2 + wanted);
            drop((first, taken, late));
            bench.no_heaps();
            assert_eq!((calls(), empties()), ((2 + wanted, 2 + wanted), 0));
        }
    }

    #[test]
    fn none_is_made_ahead_without_room_or_while_heaps_are_refused() {
        if crate::host::test_card::apart() {
            return;
        }
        let bench = Bench::new();
        filled(&bench, 2, false);
        assert_eq!(calls(), (0, 0));
        // Refused: not asked again at once, and whoever needs one still gets it.
        next(|| E_OUTOFMEMORY);
        let mut refused = crate::oom::Pause::new();
        for _ in 0..3 {
            fill(&bench.device, KIND, 2, &mut refused, |_| true);
        }
        assert_eq!((calls(), empties()), ((0, 0), 0));
        assert!(refused.on(crate::host::now_ms()));
        assert!(tiles(&bench.device, KIND, RayTracing, CHUNK).is_some());
        assert_eq!(calls().0, 1);
        bench.no_heaps();
    }

    #[test]
    fn room_is_kept_under_the_target_and_none_is_made_while_memory_is_short() {
        use crate::cardmem::Figures;
        let (budget, size) = (16 << 30, 4 << 20);
        let used = |used| Some(Figures { budget, system: budget, used });
        let most = used(0).unwrap().target() - ROOM - size;
        assert!(room(size, used(most), 0));
        assert!(!room(size, used(most + 1), 0));
        assert!(!room(size, used(most), 1));
        assert!(!room(size, None, 0));
        assert!(!room(size, Some(Figures { budget: 0, system: 0, used: 0 }), 0));
    }

    #[test]
    fn heaps_made_ahead_go_when_the_card_is_short() {
        if crate::host::test_card::apart() {
            return;
        }
        let bench = Bench::new();
        filled(&bench, 2, true);
        let now = crate::host::now_ms();
        // The regular trim leaves what became ready a moment ago, the urgent one nothing.
        assert_eq!(trim_empty(now, Some(60_000), false).0, 0);
        assert_eq!(empties(), 2);
        assert_eq!(trim_empty(now, None, true).0, 2);
        assert_eq!((calls(), empties()), ((2, 2), 0));
        filled(&bench, 2, true);
        assert_eq!(trim_empty(now + 60_000, Some(1_000), false).0, 2);
        assert_eq!((calls(), empties()), ((4, 4), 0));
    }

    /// A heap that takes long is told with its kind and with who waited, and
    /// a quick one is not.
    #[test]
    fn a_heap_that_holds_a_frame_s_thread_is_named() {
        if let Some(log) =
            crate::host::test_card::apart_log(&[("JAXE_LOG", "info"), ("NO_COLOR", "1")])
        {
            let told: Vec<_> =
                log.lines().filter(|l| l.contains("a heap was long to make")).collect();
            assert_eq!(told.len(), 2, "{log}");
            assert!(told[0].contains("kind=Upload mib=128 ms="), "{log}");
            assert!(told[0].ends_with("frame_thread=true"), "{log}");
            assert!(told[1].ends_with("frame_thread=false"), "{log}");
            return;
        }
        let bench = Bench::new();
        jaxe_core::logging::init();
        let slow = || {
            next(|| {
                std::thread::sleep(std::time::Duration::from_millis(30));
                windows::Win32::Foundation::S_OK
            });
        };
        let upload = || take(&bench.device, Kind::Upload, MOST, &OTHERS).unwrap();
        crate::freeze::i_am(crate::freeze::Role::Submit);
        slow();
        let first = upload();
        // Room for three more in that one, then one that is quick to make.
        let rest: Vec<_> = (0..4).map(|_| upload()).collect();
        assert_eq!(calls().0, 2);
        std::thread::scope(|s| {
            s.spawn(|| {
                slow();
                assert!(tiles(&bench.device, KIND, RayTracing, CHUNK).is_some());
            });
        });
        drop((first, rest));
        jaxe_core::logging::flush();
    }

    #[test]
    fn waits_are_counted_by_their_length() {
        let waited = Waited::new();
        for us in [100, 4_000, 4_001, 16_000, 16_001, 51_400] {
            waited.add(us);
        }
        assert_eq!(waited.get(), [6, 91_502, 51_400, 4, 2]);
        assert_eq!([None, Some("0"), Some("3"), Some(" 1 "), Some("on"), Some("2")].map(parse), [0, 0, 0, 1, 1, 2]);
    }
}
