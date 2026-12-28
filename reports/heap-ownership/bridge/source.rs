//! Single-PS, one-recording experiment. Neither the source nor a snapshot
//! exposes a writable GPU resource. There is deliberately no constructor
//! from live (keys, mirrors) alone.
use super::{
    capture::{Identity, N, PrefixCapture},
    owner::{self, Scene, Slot},
    raw_window,
};
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicU8, AtomicU32, Ordering::Relaxed},
};

const MAX_GENERATIONS: usize = 3;

pub(crate) struct View {
    stride: u32,
    shift: u32,
    words: Box<[u32]>,
}

impl View {
    /// Structured guest views lowered to raw host SRVs only. Guest RAW
    /// byte addressing has a different metadata stride and is unsupported.
    /// Use the real host raw window calculation, including prefix padding.
    /// Input is owned CPU data, not a dereferenced guest or GPU address.
    pub(crate) fn from_structured(
        words: Box<[u32]>,
        offset: u64,
        first: u64,
        count: u32,
        stride: u32,
    ) -> Option<Self> {
        if count == 0 || !(4..=65536).contains(&stride) || stride % 4 != 0 {
            return None;
        }
        let (start, width, shift) = raw_window(offset, first, count, stride)?;
        if !(1..=512).contains(&width) {
            return None;
        }
        let begin = usize::try_from(start).ok()?;
        let data = words.get(begin..begin.checked_add(width as usize)?)?;
        let mut copy = Vec::new();
        copy.try_reserve_exact(data.len()).ok()?;
        copy.extend_from_slice(data);
        Some(Self {
            stride,
            shift,
            words: copy.into_boxed_slice(),
        })
    }
}

struct Row {
    key: u64,
    raw: View,
}

struct Mutable {
    revision: u32,
    // These are the only writable references to our source publication.
    made: Mutex<Vec<u64>>,
    stride: Vec<AtomicU32>,
    shift: Vec<AtomicU8>,
    live: Vec<Option<Arc<Row>>>,
    cache: Option<Arc<Frozen>>,
    outstanding: Vec<Weak<Frozen>>,
}

pub(crate) struct Source {
    id: Identity,
    state: Mutex<Mutable>,
}

pub(crate) struct Frozen {
    proof: PrefixCapture,
    rows: Vec<Option<Arc<Row>>>,
}

impl Source {
    pub(crate) fn new() -> Self {
        Self {
            id: Identity::new(),
            state: Mutex::new(Mutable {
                revision: 0,
                made: Mutex::new(vec![0; N]),
                stride: (0..N).map(|_| AtomicU32::new(0)).collect(),
                shift: (0..N).map(|_| AtomicU8::new(0)).collect(),
                live: vec![None; N],
                cache: None,
                outstanding: Vec::new(),
            }),
        }
    }

    /// Validate the complete edit set before its first write. Do not recover
    /// poisoned state. A partial write from a panic cannot be published.
    pub(crate) fn publish(&self, edits: Vec<(usize, Option<View>)>) -> Option<u32> {
        if edits.is_empty() || edits.len() > N {
            return None;
        }
        let mut seen = [false; N];
        for &(i, _) in &edits {
            if std::mem::replace(seen.get_mut(i)?, true) {
                return None;
            }
        }
        let mut guard = self.state.try_lock().ok()?;
        let state = &mut *guard;
        let version = state.revision.checked_add(1)?;
        let made = state.made.get_mut().ok()?;
        for (i, view) in edits {
            let key = (u64::from(version) << 32) | i as u64;
            let (id, x, y) = match &view {
                None => (0, 0, 0),
                Some(v) => (key, v.stride, v.shift as u8),
            };
            state.live[i] = view.map(|raw| Arc::new(Row { key, raw }));
            made[i] = id;
            state.stride[i].store(x, Relaxed);
            state.shift[i].store(y, Relaxed);
        }
        state.revision = version;
        state.cache = None;
        Some(version)
    }

    /// The guard covers the payload AND both metadata fields. No source
    /// lock crosses submission, a callback, a wait or scene allocation.
    pub(crate) fn freeze(&self) -> Option<Arc<Frozen>> {
        let mut state = self.state.try_lock().ok()?;
        if let Some(ref cached) = state.cache {
            return Some(cached.clone());
        }
        state.outstanding.retain(|v| v.strong_count() != 0);
        if state.outstanding.len() >= MAX_GENERATIONS {
            return None;
        }
        let proof = self.id.capture(&state.made, &state.stride, &state.shift)?;
        let mut rows = Vec::new();
        rows.try_reserve_exact(N).ok()?;
        for (i, row) in state.live.iter().enumerate() {
            let (key, pair) = row
                .as_ref()
                .map_or((0, [0, 0]), |r| (r.key, [r.raw.stride, r.raw.shift]));
            if proof.keys[i] != key || proof.pairs[i] != pair {
                return None;
            }
            rows.push(row.clone());
        }
        let generation = Arc::new(Frozen { proof, rows });
        state.outstanding.push(Arc::downgrade(&generation));
        state.cache = Some(generation.clone());
        Some(generation)
    }
}

impl Frozen {
    pub(crate) fn provenance(&self) -> (u64, u64) {
        (self.proof.heap, self.proof.serial)
    }

    /// The caller can select only the exact, hash-checked PS of this kit.
    /// Its single metadata and heap reads use the same b0[1] & 1023.
    /// Other descriptors become private nulls, never mutated live slots.
    /// This is a new, self-consistent projected generation. Never submit
    /// with a second draw, alternate roots, a different PS or indirect args.
    pub(crate) fn materialize(&self, b0: [u32; 4], selected_only: bool) -> Option<Scene> {
        let i = (b0[1] & 1023) as usize;
        let mut slots = Vec::new();
        slots.try_reserve_exact(N).ok()?;
        slots.resize_with(N, || Slot::Null);
        let range = if selected_only { i..i + 1 } else { 0..N };
        for j in range {
            if let Some(row) = &self.rows[j] {
                let v = &row.raw;
                let mut copy = Vec::new();
                copy.try_reserve_exact(v.words.len()).ok()?;
                copy.extend_from_slice(&v.words);
                slots[j] = Slot::Raw {
                    stride: v.stride,
                    shift: v.shift,
                    words: copy.into_boxed_slice(),
                };
            }
        }
        let scene = owner::seal(slots, b0)?;
        if scene.root() != b0 || scene.rows()[i] != self.proof.pairs[i] {
            return None;
        }
        Some(scene)
    }
}

// The only native consumer of an observed source is the sealed replay
// source. No raw resources, roots or generation IDs can be replaced
// between materialization and this private direct-list submission.
#[cfg(windows)]
impl Source {
    pub(crate) fn submit(
        &self,
        trial: &mut super::d3d12::owned::Trial,
        root: [u32; 4],
        budget: usize,
    ) -> super::Route {
        use super::{Route, d3d12::Progress};
        match trial.poll() {
            Progress::Stop => return Route::Stop,
            Progress::Pending => return Route::Original,
            Progress::Idle => (),
        }
        let Some(scene) = self.freeze().and_then(|v| v.materialize(root, true)) else {
            return if trial.poll() == Progress::Stop {
                Route::Stop
            } else {
                Route::Original
            };
        };
        trial.submit(scene, budget)
    }
}
