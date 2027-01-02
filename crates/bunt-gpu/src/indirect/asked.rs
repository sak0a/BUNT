//! `BUNT_GROUP_COUNTS=1`, in every build: the most groups in x that a dispatch
//! asked for, by program, over the run, and how often one asked for more than
//! the card allows. Off unless asked for: it adds work of ours to the card,
//! and what that costs is not measured.
//!
//! D3D12 leaves a dispatch of more than 65,535 groups in a dimension
//! undefined, or of more than the driver says it runs with one group in y and
//! z (`crate::cardcaps`). A record is executed as the title made it unless its
//! program is known to pass that ([`super::bounded`]). This says which do.
//! Cards were lost at one that can (docs/amd/ray-binning-hangs.md).
//!
//! A line each minute that has a higher count gives the highest ones. Another
//! names the programs past the limit, or says none was: after a minute, when
//! there are more, and at the end of the run.
//!
//! Ahead of each dispatch one group of ours reads the record and raises the
//! program's words in a buffer the CPU has mapped. The words only grow, so
//! nothing is zeroed, copied back or waited for: they are read when a line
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

/// The words of a program: the most groups in x, and its dispatches past the
/// limit ([`past`]).
const WORDS: usize = 2;

const SHADER: &str = r#"
cbuffer Where : register(b0) { uint at; uint program; uint allowed; };
StructuredBuffer<uint> args : register(t0);
RWStructuredBuffer<uint> words : register(u1);
[numthreads(1, 1, 1)]
void main() {
    uint3 groups = uint3(args[at], args[at + 1u], args[at + 2u]);
    uint was;
    InterlockedMax(words[program * 2u], groups.x, was);
    uint most_x = max(groups.y, groups.z) > 1u ? 65535u : allowed;
    if (groups.x > most_x || max(groups.y, groups.z) > 65535u) {
        InterlockedAdd(words[program * 2u + 1u], 1u, was);
    }
}
"#;

/// Whether a dispatch asks for more than the card runs, `allowed` being its
/// most groups in x with one in y and z: as [`SHADER`] tells it.
fn past([x, y, z]: [u32; 3], allowed: u32) -> bool {
    x > if y.max(z) > 1 { PART } else { allowed } || y.max(z) > PART
}

fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| asked(std::env::var("BUNT_GROUP_COUNTS").ok().as_deref()))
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

impl Words {
    /// The words of program `at`, as the card has them now.
    fn read(&self, at: usize) -> [u32; WORDS] {
        assert!(at < PROGRAMS);
        // SAFETY: within the mapping, which lives as long as the process; the
        // card may raise a word meanwhile, and either value is one it had.
        [0, 1].map(|word| unsafe { self.data.add(at * WORDS + word).read_volatile() })
    }
}

static WORDS_MADE: OnceLock<Option<Words>> = OnceLock::new();

fn words() -> Option<&'static Words> {
    WORDS_MADE
        .get_or_init(|| {
            let host = host()?;
            let shader = make_from(&host.device, SHADER)
                .map_err(|e| tracing::warn!(%e, "BUNT_GROUP_COUNTS: not available"))
                .ok()?;
            let bytes = 4 * (WORDS * PROGRAMS) as u64;
            let (buffer, data) = host.shared_buffer(crate::hostmem::Pool::Bind, bytes)?;
            crate::host::name(&buffer, || "the most groups dispatched by program".into());
            // SAFETY: a fresh mapping of that many bytes, and a live buffer.
            let gpu = unsafe {
                std::ptr::write_bytes(data, 0, bytes as usize);
                buffer.GetGPUVirtualAddress()
            };
            tracing::info!(
                allowed = crate::cardcaps::most_groups(),
                "indirect: the most groups by program are counted (BUNT_GROUP_COUNTS)"
            );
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
    /// With whether the title's own record is what runs, not a copy of ours in
    /// parts or cut to the limit.
    programs: Vec<(Box<str>, bool)>,
    said: Vec<u32>,
    /// Of dispatches whose groups the title gave itself, those past the limit:
    /// the program, how many, and their most groups in x.
    direct: Vec<(Box<str>, u32, u32)>,
    /// The dispatches past the limit that [`Seen::verdict`] said last.
    past_said: Option<u64>,
}

static SEEN: Mutex<Seen> = Mutex::new(Seen {
    programs: Vec::new(),
    said: Vec::new(),
    direct: Vec::new(),
    past_said: None,
});

impl Seen {
    fn word(&mut self, hash: &str, as_made: bool) -> Option<u32> {
        let at = match self.programs.iter().position(|(p, made)| &**p == hash && *made == as_made) {
            Some(at) => at,
            None if self.programs.len() < PROGRAMS => {
                self.programs.push((hash.into(), as_made));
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
            .map(|(n, (p, as_made))| format!("{p} {n}{}", if *as_made { "" } else { " in parts or cut" }))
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

    fn note_direct(&mut self, hash: &str, x: u32) {
        if let Some((_, times, most)) = self.direct.iter_mut().find(|(p, ..)| &**p == hash) {
            *times = times.saturating_add(1);
            *most = x.max(*most);
        } else if self.direct.len() < PROGRAMS {
            self.direct.push((hash.into(), 1, x));
        }
    }

    /// The dispatches past the `allowed` groups by program, or that there was
    /// none, `words` being what the card counted: [the most groups in x, the
    /// dispatches past the limit]. Those run in parts or cut to the limit do not
    /// count. Nothing if no program was looked at, or if not `again` and no
    /// dispatch past it is new.
    fn verdict(
        &mut self,
        words: impl Fn(usize) -> [u32; WORDS],
        allowed: u32,
        again: bool,
    ) -> Option<String> {
        let seen: Vec<_> = self
            .programs
            .iter()
            .enumerate()
            .filter(|(_, (_, as_made))| *as_made)
            .map(|(at, (program, _))| (&**program, words(at)))
            .filter(|(_, [most, _])| *most != 0)
            .collect();
        let mut over: Vec<_> = seen
            .iter()
            .map(|&(program, [most, times])| (times, program, most, ""))
            .chain(self.direct.iter().map(|(p, times, most)| (*times, &**p, *most, " direct")))
            .filter(|(times, ..)| *times != 0)
            .collect();
        over.sort_by_key(|&(times, program, ..)| (std::cmp::Reverse(times), program));
        let total: u64 = over.iter().map(|(times, ..)| u64::from(*times)).sum();
        if (seen.is_empty() && over.is_empty())
            || (!again && self.past_said.is_some_and(|said| total <= said))
        {
            return None;
        }
        let of = seen.len();
        let line = if let Some(&(program, [most, _])) = seen.iter().max_by_key(|(_, [m, _])| *m)
            && over.is_empty()
        {
            format!(
                "indirect: no dispatch past the {allowed} groups in x the card allows, {of} programs \
                 looked at; the most were {most}, of {program}"
            )
        } else {
            let named: Vec<_> = over
                .iter()
                .take(NAMED)
                .map(|(times, program, most, how)| format!("{program} {times}{how} (most {most})"))
                .collect();
            format!(
                "indirect: {total} dispatches past the {allowed} groups in x the card allows: {} ({of} \
                 programs looked at)",
                named.join(", ")
            )
        };
        self.past_said = Some(total);
        Some(line)
    }
}

/// Notes a dispatch the title gave `groups` for itself and that is executed as
/// made, if it is past what the card allows.
pub(crate) fn direct(groups: [u32; 3], hash: impl FnOnce() -> Option<Box<str>>) {
    if groups.into_iter().all(|n| n <= PART)
        || !past(groups, crate::cardcaps::most_groups())
        || !on()
    {
        return;
    }
    if let Some(hash) = hash() {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        seen.note_direct(&hash, groups[0]);
    }
}

/// At the end of a run, which the loss of the card is too: what became of the
/// dispatches looked at.
pub(crate) fn say_at_the_end() {
    let line = {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        // (Asks for no words of its own: with none made, nothing was counted.)
        let counted = WORDS_MADE.get().and_then(Option::as_ref);
        let read = |at| counted.map_or([0; WORDS], |words| words.read(at));
        seen.verdict(read, crate::cardcaps::most_groups(), true)
    };
    if let Some(line) = line {
        tracing::info!("{line}, by the end of the run");
    }
}

/// Records, in `list`, the look at the record at `src` of a dispatch of
/// program `hash`. `as_made`: that record is what runs, not a copy of ours in
/// parts or cut to the limit. Leaves the list's compute root signature and
/// pipeline ours: true if it did, for the caller to bind its own again.
pub(crate) fn record(
    list: &HostList,
    (src, offset): (&ID3D12Resource, u64),
    hash: &str,
    as_made: bool,
) -> bool {
    let Some(words) = words() else { return false };
    if validate_layout((2, 12, 1), offset, None).is_none() {
        return false;
    }
    let program = {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        look(&mut seen, words);
        seen.word(hash, as_made)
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
    crate::cardzones::arguments(list);
    // SAFETY: an open list; our root signature and pipeline; the record's
    // buffer, which the caller's list holds, and ours, live. Only the
    // program's words are written, by atomics.
    unsafe {
        let l = &list.list;
        l.SetComputeRootSignature(&words.shader.root);
        l.SetPipelineState(&words.shader.pso);
        let constants = [0, program, crate::cardcaps::most_groups()];
        l.SetComputeRoot32BitConstants(0, 3, constants.as_ptr().cast(), 0);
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
    let highest = seen.line(|at| words.read(at)[0]);
    let past = seen.verdict(|at| words.read(at), crate::cardcaps::most_groups(), false);
    for line in highest.into_iter().chain(past) {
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
        .map(|hash| seen.word(hash, true).unwrap())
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
        assert_eq!(seen.word("c", true), Some(4));
        assert_eq!(seen.line(|at| most.get(at).copied().unwrap_or(0)), None);
        assert!(seen.line(|at| most.get(at).copied().unwrap_or(1)).is_some());
    }

    #[test]
    fn nothing_is_counted_unless_asked_for() {
        for value in [None, Some(""), Some("0"), Some("2"), Some("on")] {
            assert!(!asked(value), "{value:?}");
        }
        assert!(asked(Some("1")) && asked(Some(" 1 ")));
        assert!(std::env::var_os("BUNT_GROUP_COUNTS").is_none());
        assert!(!on(), "a dispatch gets one of ours ahead of it");
    }

    /// The reflections' filters ask for more by design and run in parts.
    #[test]
    fn a_dispatch_run_in_parts_is_none_past_the_limit() {
        let mut seen = Seen::default();
        assert_eq!([seen.word("a", false), seen.word("a", true)], [Some(0), Some(1)]);
        let card = [[90_000, 12], [65_535, 0]];
        let line = seen.verdict(|at| card[at], PART, false).unwrap();
        assert!(line.contains("no dispatch past") && line.contains("were 65535, of a"), "{line}");
        let line = seen.line(|at| card[at][0]).unwrap();
        assert!(line.contains(": a 90000 in parts or cut, a 65535 (2 programs, 1 past"), "{line}");
        // The same counts of a record that ran as made.
        let line = seen.verdict(|at| card[1 - at], PART, false).unwrap();
        assert!(line.contains(" 12 dispatches past ") && line.contains(": a 12 (most 90000)"), "{line}");
    }

    #[test]
    fn more_groups_are_allowed_in_x_alone_and_only_by_the_driver() {
        assert!(!past([65_535, 65_535, 65_535], PART));
        assert!(past([65_536, 1, 1], PART));
        // d3d12.h: Max1DDispatchSize holds with one group in y and z.
        let more = 200_000;
        assert!(!past([200_000, 1, 1], more) && past([200_001, 1, 1], more));
        assert!(past([65_536, 2, 1], more) && past([65_536, 1, 2], more));
        assert!(past([1, 65_536, 1], more) && past([1, 1, 65_536], more));
        assert!(!past([0, 0, 0], PART));
    }

    #[test]
    fn the_verdict_comes_once_then_for_each_new_one_and_at_the_end() {
        let mut seen = Seen::default();
        assert_eq!(seen.verdict(|_| [9, 9], PART, true), None, "nothing looked at");
        for hash in ["6d7fe7745ab9c6d8", "f22a76fcb967ee59", "a"] {
            seen.word(hash, true).unwrap();
        }
        assert_eq!(seen.verdict(|_| [0; 2], PART, false), None, "nothing counted yet");
        let mut card = [[32_640, 0], [8_160, 0], [0, 0]];
        let none = "indirect: no dispatch past the 65535 groups in x the card allows, 2 programs \
                    looked at; the most were 32640, of 6d7fe7745ab9c6d8";
        assert_eq!(seen.verdict(|at| card[at], PART, false).as_deref(), Some(none));
        card[0][0] = 40_000;
        assert_eq!(seen.verdict(|at| card[at], PART, false), None, "still none");
        assert!(seen.verdict(|at| card[at], PART, true).unwrap().contains("were 40000"));
        // One passes it: said, named, and not again until there are more.
        (card[0], card[2]) = ([70_000, 30], [66_000, 7]);
        let some = "indirect: 37 dispatches past the 65535 groups in x the card allows: \
                    6d7fe7745ab9c6d8 30 (most 70000), a 7 (most 66000) (3 programs looked at)";
        assert_eq!(seen.verdict(|at| card[at], PART, false).as_deref(), Some(some));
        assert_eq!(seen.verdict(|at| card[at], PART, false), None);
        assert_eq!(seen.verdict(|at| card[at], PART, true).as_deref(), Some(some));
        // One the title gave the groups for itself.
        seen.note_direct("b", 80_000);
        seen.note_direct("b", 70_000);
        let line = seen.verdict(|at| card[at], PART, false).unwrap();
        assert!(line.contains(" 39 dispatches ") && line.contains("b 2 direct (most 80000)"), "{line}");
    }

    #[test]
    fn a_direct_dispatch_alone_is_said_too() {
        let mut seen = Seen::default();
        seen.note_direct("b", 65_536);
        let line = seen.verdict(|_| [0; 2], PART, false).unwrap();
        assert!(line.contains(": b 1 direct (most 65536) (0 programs"), "{line}");
    }

    /// The counts reach a log: at each place a dispatch is made, and at the end.
    #[test]
    fn every_dispatch_is_looked_at_where_it_is_made() {
        let code = |source: &str| -> String {
            source.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
        };
        let draw = code(include_str!("../draw.rs"));
        let (before, _) = draw.split_once("asked::record(").expect("no indirect one");
        assert_eq!(draw.matches("asked::record(").count(), 1);
        // Only where asked for.
        assert!(before.rfind("&& crate::indirect::asked::on()").is_some_and(|at| before.len() - at < 400));
        let (_, after) = draw.split_once("asked::direct([x, y, z]").expect("no direct one");
        assert!(after.find(".Dispatch(x, y, z)").is_some_and(|at| at < 300));
        let blobs = code(include_str!("../pipeline/blobs.rs"));
        let (_, end) = blobs.split_once("pub(crate) fn end() {").unwrap();
        let end = &end[..end.find("\n}").unwrap()];
        assert!(end.contains("crate::indirect::asked::say_at_the_end();"), "{end}");
    }

    #[test]
    fn a_program_past_the_last_word_is_left_out() {
        let mut seen = Seen::default();
        for i in 0..PROGRAMS {
            assert_eq!(seen.word(&i.to_string(), true), Some(i as u32));
        }
        assert_eq!(seen.word("one more", true), None);
        assert_eq!(seen.word("0", true), Some(0));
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
