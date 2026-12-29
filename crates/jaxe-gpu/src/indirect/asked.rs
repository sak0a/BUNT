//! `JAXE_GROUP_COUNTS=1`, in every build: the most groups in x that an
//! indirect dispatch asked for, by program, over the run. Off by default.
//!
//! D3D12 leaves a dispatch of more than 65,535 groups in a dimension
//! undefined, and a record is executed as the title made it unless its
//! program is known to pass that ([`super::bounded`]). This says which do.
//!
//! Ahead of each dispatch one group of ours reads the record and raises the
//! program's word in a buffer the CPU has mapped. The words only grow, so
//! nothing is zeroed, copied back or waited for: they are read when the line
//! is due, a few frames late. The title's barrier ahead of the execution
//! orders the read (`crate::barriers` `Read::widen`), as it does the clamp's.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

use super::{Clamp, PART, make_from, validate_layout};
use crate::host::{HostList, host};

/// Programs told apart. The title has about 150 with indirect dispatches;
/// one past this is left out.
const PROGRAMS: usize = 256;
/// Milliseconds between two looks at the words. A look that finds nothing
/// higher says nothing.
const EACH_MS: u64 = 60_000;
/// Programs the line names.
const NAMED: usize = 16;

const SHADER: &str = r#"
cbuffer Where : register(b0) { uint at; uint program; };
StructuredBuffer<uint> args : register(t0);
RWStructuredBuffer<uint> most : register(u1);
[numthreads(1, 1, 1)]
void main() {
    uint was;
    InterlockedMax(most[program], args[at], was);
}
"#;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("JAXE_GROUP_COUNTS").is_ok_and(|v| v.trim() == "1"))
}

struct Words {
    shader: Clamp,
    buffer: ID3D12Resource,
    gpu: u64,
    data: *const u32,
}
// SAFETY: D3D12 objects are free-threaded, and the mapping is only read.
unsafe impl Send for Words {}
// SAFETY: as above.
unsafe impl Sync for Words {}

fn words() -> Option<&'static Words> {
    static WORDS: OnceLock<Option<Words>> = OnceLock::new();
    WORDS
        .get_or_init(|| {
            let host = host()?;
            let shader = make_from(&host.device, SHADER)
                .map_err(|e| tracing::warn!(%e, "JAXE_GROUP_COUNTS: not available"))
                .ok()?;
            let bytes = 4 * PROGRAMS as u64;
            let (buffer, data) = host.shared_buffer(crate::hostmem::Pool::Bind, bytes)?;
            crate::host::name(&buffer, || "the most groups dispatched by program".into());
            // SAFETY: a fresh mapping of that many bytes, and a live buffer.
            let gpu = unsafe {
                std::ptr::write_bytes(data, 0, bytes as usize);
                buffer.GetGPUVirtualAddress()
            };
            tracing::info!("indirect: the most groups by program are counted (JAXE_GROUP_COUNTS)");
            Some(Words {
                shader,
                buffer,
                gpu,
                data: data.cast(),
            })
        })
        .as_ref()
}

/// The programs seen, in the order of their words, and the counts said last.
#[derive(Default)]
struct Seen {
    programs: Vec<Box<str>>,
    said: Vec<u32>,
}

static SEEN: Mutex<Seen> = Mutex::new(Seen {
    programs: Vec::new(),
    said: Vec::new(),
});

impl Seen {
    fn word(&mut self, hash: &str) -> Option<u32> {
        let at = match self.programs.iter().position(|p| &**p == hash) {
            Some(at) => at,
            None if self.programs.len() < PROGRAMS => {
                self.programs.push(hash.into());
                self.programs.len() - 1
            }
            None => return None,
        };
        Some(at as u32)
    }

    /// The line for what `most` gives by word, if a count has grown since the
    /// last one: how many programs passed the limit, and the highest counts.
    fn line(&mut self, most: impl Fn(usize) -> u32) -> Option<String> {
        let now: Vec<u32> = (0..self.programs.len()).map(most).collect();
        if now
            .iter()
            .zip(self.said.iter().chain(std::iter::repeat(&0)))
            .all(|(n, s)| n <= s)
        {
            return None;
        }
        let mut by_count: Vec<_> = now
            .iter()
            .zip(&self.programs)
            .filter(|(n, _)| **n != 0)
            .collect();
        by_count.sort_by_key(|&(&n, program)| (std::cmp::Reverse(n), program));
        let over = by_count.iter().filter(|(n, _)| **n > PART).count();
        let named: Vec<_> = by_count
            .iter()
            .take(NAMED)
            .map(|(n, p)| format!("{p} {n}"))
            .collect();
        let line = format!(
            "indirect: most groups in x of one dispatch, since the start: {} ({} programs, {over} past the \
             {PART} D3D12 defines)",
            named.join(", "),
            by_count.len(),
        );
        self.said = now;
        Some(line)
    }
}

/// Records, in `list`, the look at the record at `src` of a dispatch of
/// program `hash`. Leaves the list's compute root signature and pipeline
/// ours: true if it did, for the caller to bind its own again.
pub(crate) fn record(list: &HostList, (src, offset): (&ID3D12Resource, u64), hash: &str) -> bool {
    let Some(words) = words() else { return false };
    if validate_layout((2, 12, 1), offset, None).is_none() {
        return false;
    }
    let program = {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        look(&mut seen, words);
        seen.word(hash)
    };
    let Some(program) = program else { return false };
    // SAFETY: a live buffer.
    let from = unsafe { src.GetGPUVirtualAddress() } + offset;
    if !from.is_multiple_of(4) {
        return false;
    }
    list.keep(&words.buffer);
    #[cfg(feature = "diagnostics")]
    list.note_op(|| "the groups of the next dispatch counted (ours)".to_owned());
    // SAFETY: an open list; our root signature and pipeline; the record's
    // buffer, which the caller's list holds, and ours, live. Only the
    // program's word is written, by an atomic.
    unsafe {
        let l = &list.list;
        l.SetComputeRootSignature(&words.shader.root);
        l.SetPipelineState(&words.shader.pso);
        l.SetComputeRoot32BitConstants(0, 2, [0u32, program].as_ptr().cast(), 0);
        l.SetComputeRootShaderResourceView(1, from);
        l.SetComputeRootUnorderedAccessView(4, words.gpu);
        l.Dispatch(1, 1, 1);
    }
    list.note_gpu_work();
    true
}

fn look(seen: &mut Seen, words: &Words) {
    static NEXT: AtomicU64 = AtomicU64::new(EACH_MS);
    let now = crate::host::now_ms();
    if now < NEXT.load(Relaxed) {
        return;
    }
    NEXT.store(now + EACH_MS, Relaxed);
    // SAFETY: within the mapping, which lives as long as the process; the
    // card may raise a word meanwhile, and either value is one it had.
    if let Some(line) = seen.line(|at| unsafe { words.data.add(at).read_volatile() }) {
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_the_most_groups_first_and_comes_only_when_one_grew() {
        let mut seen = Seen::default();
        assert_eq!(seen.line(|_| 7), None, "no program yet");
        let words: Vec<_> = [
            "6d7fe7745ab9c6d8",
            "2dc364df5d3278b8",
            "6d7fe7745ab9c6d8",
            "a",
            "b",
        ]
        .map(|hash| seen.word(hash).unwrap())
        .into();
        assert_eq!(words, [0, 1, 0, 2, 3]);
        let mut most = [65_535, 65_536, 0, 5];
        let line = seen.line(|at| most[at]).unwrap();
        assert!(
            line.contains(
                ": 2dc364df5d3278b8 65536, 6d7fe7745ab9c6d8 65535, b 5 (3 programs, 1 past"
            ),
            "{line}"
        );
        assert_eq!(seen.line(|at| most[at]), None);
        most[0] = 70_000;
        let line = seen.line(|at| most[at]).unwrap();
        assert!(
            line.contains(": 6d7fe7745ab9c6d8 70000, ") && line.contains("2 past"),
            "{line}"
        );
        // A program seen since then counts from nothing.
        assert_eq!(seen.word("c"), Some(4));
        assert_eq!(seen.line(|at| most.get(at).copied().unwrap_or(0)), None);
        assert!(seen.line(|at| most.get(at).copied().unwrap_or(1)).is_some());
    }

    #[test]
    fn a_program_past_the_last_word_is_left_out() {
        let mut seen = Seen::default();
        for i in 0..PROGRAMS {
            assert_eq!(seen.word(&i.to_string()), Some(i as u32));
        }
        assert_eq!(seen.word("one more"), None);
        assert_eq!(seen.word("0"), Some(0));
    }

    #[test]
    fn the_count_shader_compiles() {
        if crate::host::on_wine() {
            eprintln!("skipped: Wine's compiler may be a stub");
            return;
        }
        use windows::Win32::Graphics::Direct3D::{Fxc::D3DCompile, ID3DBlob};
        use windows::core::s;
        let mut code: Option<ID3DBlob> = None;
        // SAFETY: the source and names live through the call.
        let done = unsafe {
            D3DCompile(
                SHADER.as_ptr().cast(),
                SHADER.len(),
                None,
                None,
                None,
                s!("main"),
                s!("cs_5_1"),
                0,
                0,
                &mut code,
                None,
            )
        };
        assert!(done.is_ok() && code.is_some(), "{done:?}");
    }
}
