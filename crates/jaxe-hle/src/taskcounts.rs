//! What each task of the title's update waits for, counted with fewer lines of memory written: `JAXE_TASK_COUNTS`.
//!
//! The update is a graph of up to 4,352 tasks. How many others a task still waits for is a number of seven bits.
//! Each bit lies in a row of its own, and an eighth row says who still waits at all: 4.25 KB. A task that starts adds
//! one to all that wait for it, and one that ends takes it away. The title goes through all of the eight rows each
//! time, 16 bytes after the other, and writes every line of them, though most tasks are waited for by few. It does so
//! under the lock of the graph, which every worker asks for between two tasks. So all of it goes from the cache of one
//! core to that of the next, with each task.
//!
//! With `=1` only the 32 bytes of a row are written that hold a task waiting for this one, and of the three highest
//! bits only what changes. All the others are read, and the eighth row is written where it would change. So every byte
//! is what the title's step makes it, by what the step is and not by what we believe of the table, and the lines
//! nobody changes stay in every core's cache.
//! `=count` leaves the title's step, and tells what it takes and what of the table it is for; of one in 256 it makes
//! ours beside it, and tells whether the bytes are the same. Anything else: nothing is placed.
//!
//! Only on the retail build whose code is byte for byte what was seen, on a processor with AVX2. Measured outside the
//! game, on a Xeon at 2.8 GHz: 127 ns for the title's way on one core, 45 for this; 1,660 cycles against 465, 600 and
//! 800 where two cores take turns and one, two or four tasks wait. What a frame has of it only the game can tell.
//!
//! The places, the codes' hashes, the table and what stands in the loop's place are PengVIn's (`native_jobs`,
//! 868b0c8), by way of Bedrock `apps/larp/src/peng_cpu/jobs.rs`, and Coroq's `title_opt/native_jobs.rs` (074ce0c90,
//! da214ef65). That a step need not write what it does not change is Coroq's (1ea58722b), which leaves those blocks
//! unread and looks after its belief now and then. Mandy's `leonida-sooner/src/waits.rs` (9d858ca1a, OreoFR) has the
//! same step 32 bytes wide. All are GPL-3.0-or-later; this is written anew.

use std::arch::x86_64::*;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// A piece of the title's code: where, its bytes, their BLAKE3.
struct Code(usize, usize, &'static str);
/// The function for a task that ends: `(graph, task)`.
const ENDS: Code = Code(0x04E5_3AD0, 0x14A, "728d93f692d1305d57b3944b1c646f23a5c5ab7aa7c347096745b5a051dbd7f8");
const ENDS_ENTRY: [u8; 11] = [0x48, 0x0F, 0xBF, 0xC2, 0x48, 0xC7, 0xC2, 0xE0, 0xFD, 0xFF, 0xFF];
/// The loop for one that starts, inside another function: the graph in `rcx`, the task in `eax`.
const STARTS: Code = Code(0x04E5_4025, 0x110, "3a4b78fb2563100f6be6e4e2d8270e01d4f676c85fb86f05776803399c2a5c70");

/// Bytes of a row: a bit for each task.
const ROW: usize = 0x220;
/// The rows of the numbers' bits in the graph, lowest first. Behind them who waits at all.
const TABLE: usize = 0x310;
const BITS: usize = 7;
/// A byte that says the table changed.
const CHANGED: usize = 0x1850;
/// Where the rows lie that say who waits for each task.
const WAITING: usize = 0x1AA0;
/// What of the graph these steps touch or read.
const GRAPH: usize = WAITING + 8;

/// The title's function for a task that ends, as it was.
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Nothing,
    Counted,
    Changes,
}

fn asked(value: Option<&str>) -> Asked {
    match value.map(str::trim) {
        Some("1") => Asked::Changes,
        Some("count") => Asked::Counted,
        _ => Asked::Nothing,
    }
}

/// Places what `JAXE_TASK_COUNTS` asks for.
///
/// # Safety
/// `base` is the mapped title image of `size` bytes; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize, size: usize) {
    let asked = asked(std::env::var("JAXE_TASK_COUNTS").ok().as_deref());
    if asked == Asked::Nothing {
        return;
    }
    // SAFETY: the caller's promise.
    match unsafe { place(asked, blake3_hex, base, size) } {
        Ok(()) => tracing::info!(?asked, "what the title's tasks wait for (JAXE_TASK_COUNTS)"),
        Err(why) => tracing::warn!("JAXE_TASK_COUNTS: {why}; the title's own steps run"),
    }
}

/// # Safety
/// As [`install`].
unsafe fn place(asked: Asked, blake3_hex: &str, base: usize, size: usize) -> Result<(), String> {
    if blake3_hex != RETAIL_BUILD {
        return Err("another build of the game".into());
    }
    if !is_x86_feature_detected!("avx2") {
        return Err("the processor has no AVX2".into());
    }
    for Code(at, len, hash) in [ENDS, STARTS] {
        // SAFETY: inside the mapped image.
        let same = at + len <= size
            && blake3::hash(unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) }).to_hex().as_str() == hash;
        if !same {
            return Err(format!("the game's code at {at:#x} is not as expected"));
        }
    }
    // SAFETY: whole functions and a loop that only its own function enters, checked just now, and no thread runs.
    unsafe { place_checked(asked, base) }
}

/// # Safety
/// [`ENDS`] and [`STARTS`] of the image at `base` are the code they are for; no title thread runs yet.
unsafe fn place_checked(asked: Asked, base: usize) -> Result<(), String> {
    let changes = asked == Asked::Changes;
    let hook = if changes { ended as *const () } else { counted as *const () };
    let (at, new) = (base + STARTS.0, in_place_of_the_loop(started as *const () as usize));
    // SAFETY: the loop's own bytes; what is left of it behind the jump is never reached.
    let old = unsafe { std::slice::from_raw_parts(at as *const u8, new.len()) }.to_vec();
    if changes {
        // SAFETY: as above.
        unsafe { jaxe_loader::patch(at, &old, &new) }.map_err(|e| format!("the step at a start: {e}"))?;
    }
    // SAFETY: the first two instructions, which name no place of their own; a hook with the same signature.
    let placed = unsafe { jaxe_loader::detour(base + ENDS.0, &ENDS_ENTRY, &[], hook as usize, &ORIGINAL) };
    placed.map_err(|e| {
        // (Both or none. Each is right beside the title's other, so if this fails too, nothing but the word is wrong.)
        // SAFETY: as above.
        let back = if changes { unsafe { jaxe_loader::patch(at, &new, &old) } } else { Ok(()) };
        format!("the step at an end: {e}{}", if back.is_ok() { "" } else { " (the one at a start stays ours)" })
    })
}

/// Calls `step(rcx, eax)` with the registers kept that the title's loop leaves as they are, and goes to its end.
fn in_place_of_the_loop(step: usize) -> Vec<u8> {
    let mut code = vec![
        0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, // push rax, rcx, rdx, r8, r9
        0x48, 0x83, 0xEC, 0x28, // sub rsp, 28h: room for the callee, and the stack at 16 again
        0x89, 0xC2, // mov edx, eax
        0x48, 0xB8, // mov rax, step
    ];
    code.extend(step.to_le_bytes());
    code.extend([
        0xFF, 0xD0, // call rax
        0x48, 0x83, 0xC4, 0x28, // add rsp, 28h
        0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58, // pop r9, r8, rdx, rcx, rax
        0xE9, // jmp the loop's end
    ]);
    let next = code.len() + 4;
    code.extend(((STARTS.1 - next) as u32).to_le_bytes());
    code
}

type Ended = unsafe extern "win64" fn(*mut u8, i16);

/// # Safety
/// As the title calls its own, which [`ORIGINAL`] holds.
unsafe fn title_ended(graph: *mut u8, task: i16) {
    // SAFETY: the function as it was.
    unsafe { std::mem::transmute::<usize, Ended>(ORIGINAL.load(Relaxed))(graph, task) }
}

/// A task ended.
///
/// # Safety
/// As the title calls its own: `graph` is its block, under the graph's lock.
unsafe extern "win64" fn ended(graph: *mut u8, task: i16) {
    // SAFETY: the caller's promise; AVX2 is there, or this is not placed.
    unsafe {
        if !jaxe_gpu::task_counts(true) {
            return title_ended(graph, task);
        }
        step::<false, false>(graph, task as u32);
        graph.add(CHANGED).write(1);
    }
}

/// A task starts.
///
/// # Safety
/// As [`ended`].
unsafe extern "win64" fn started(graph: *mut u8, task: u32) {
    // SAFETY: as above. (The title's loop is gone: by turns all of the table is written, as it did.)
    unsafe {
        if jaxe_gpu::task_counts(true) {
            step::<true, false>(graph, task);
        } else {
            step::<true, true>(graph, task);
        }
    }
}

/// Adds one (`START`) to the number of each task that waits for `task`, or takes one away. `WHOLE`: every byte of the
/// table is written, else what may change.
///
/// # Safety
/// As [`ended`]; the processor has AVX2.
#[target_feature(enable = "avx2")]
unsafe fn step<const START: bool, const WHOLE: bool>(graph: *mut u8, task: u32) {
    // SAFETY: by contract; the table and the row of `task` are the title's. (Both are read at any address.)
    unsafe {
        let none = |v| _mm256_testz_si256(v, v) != 0;
        let waiting = graph.add(WAITING).cast::<*const u8>().read().wrapping_add(task as usize * ROW);
        for at in (0..ROW).step_by(32) {
            let row = |n: usize| graph.add(TABLE + n * ROW + at).cast::<__m256i>();
            let mut carry = _mm256_loadu_si256(waiting.add(at).cast());
            let mut any = _mm256_setzero_si256();
            if !WHOLE && none(carry) {
                for bit in 0..BITS {
                    any = _mm256_or_si256(any, _mm256_loadu_si256(row(bit)));
                }
                if !none(_mm256_xor_si256(any, _mm256_loadu_si256(row(BITS)))) {
                    _mm256_storeu_si256(row(BITS), any);
                }
                continue;
            }
            for bit in 0..BITS {
                let had = _mm256_loadu_si256(row(bit));
                let (has, changes) = (_mm256_xor_si256(had, carry), carry);
                carry = if START { _mm256_and_si256(had, carry) } else { _mm256_andnot_si256(had, carry) };
                any = _mm256_or_si256(any, has);
                // (`changes` is what was carried to this bit. Few tasks wait for 16 others.)
                if WHOLE || bit < 4 || !none(changes) {
                    _mm256_storeu_si256(row(bit), has);
                }
            }
            _mm256_storeu_si256(row(BITS), any);
        }
    }
}

/// Of one step in so many ours is made beside the title's.
const BESIDE: u64 = 256;
const REPORT: Duration = Duration::from_secs(30);

/// What the title's steps at an end came to since the last line.
#[derive(Default)]
struct Steps {
    steps: AtomicU64,
    ticks: AtomicU64,
    /// Blocks of 32 bytes that name a task, of [`BLOCKS`] each.
    named: AtomicU64,
    /// Those of another thread than the last in the same graph.
    moved: AtomicU64,
    beside: AtomicU64,
    other: AtomicU64,
}

const BLOCKS: usize = ROW / 32;
static STEPS: Steps = Steps {
    steps: AtomicU64::new(0),
    ticks: AtomicU64::new(0),
    named: AtomicU64::new(0),
    moved: AtomicU64::new(0),
    beside: AtomicU64::new(0),
    other: AtomicU64::new(0),
};
/// The thread that ended a task last, by graph.
static LAST: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];

/// The title's step at an end, looked at.
///
/// # Safety
/// As [`ended`].
unsafe extern "win64" fn counted(graph: *mut u8, task: i16) {
    // SAFETY: the caller's promise.
    unsafe {
        let n = STEPS.steps.fetch_add(1, Relaxed);
        let waiting = graph.add(WAITING).cast::<*const u8>().read().wrapping_add(task as u32 as usize * ROW);
        let named = std::slice::from_raw_parts(waiting, ROW).chunks(32).filter(|b| b.iter().any(|&b| b != 0)).count();
        STEPS.named.fetch_add(named as u64, Relaxed);
        let me = windows_sys::Win32::System::Threading::GetCurrentThreadId();
        if LAST[(graph as usize >> 6) % LAST.len()].swap(me, Relaxed) != me {
            STEPS.moved.fetch_add(1, Relaxed);
        }
        let ours = n.is_multiple_of(BESIDE).then(|| {
            let mut ours = Graph([0; GRAPH]);
            ours.0.as_mut_ptr().copy_from_nonoverlapping(graph, GRAPH);
            step::<false, false>(ours.0.as_mut_ptr(), task as u32);
            ours
        });
        let from = _rdtsc();
        title_ended(graph, task);
        STEPS.ticks.fetch_add(_rdtsc().wrapping_sub(from), Relaxed);
        if let Some(ours) = ours {
            let theirs = std::slice::from_raw_parts(graph, GRAPH);
            let table = TABLE..TABLE + (BITS + 1) * ROW;
            STEPS.beside.fetch_add(1, Relaxed);
            STEPS.other.fetch_add(u64::from(ours.0[table.clone()] != theirs[table] || theirs[CHANGED] != 1), Relaxed);
            tell();
        }
    }
}

#[repr(C, align(32))]
struct Graph([u8; GRAPH]);

/// Writes a line each [`REPORT`].
fn tell() {
    static SINCE: Mutex<Option<(Instant, u64, u64)>> = Mutex::new(None);
    let Ok(mut since) = SINCE.try_lock() else { return };
    // SAFETY: every processor this runs on has the counter.
    let now = (Instant::now(), unsafe { _rdtsc() }, jaxe_gpu::frame::current());
    let Some((at, ticks, frame)) = *since else {
        *since = Some(now);
        return;
    };
    let took = now.0 - at;
    if took >= REPORT {
        *since = Some(now);
        let a_second = now.1.wrapping_sub(ticks) as f64 / took.as_secs_f64();
        tracing::info!("tasks that end: {} (JAXE_TASK_COUNTS=count)", STEPS.line(now.2 - frame, a_second));
    }
}

impl Steps {
    /// Of `frames` frames, with so many ticks a second. The counts begin anew.
    fn line(&self, frames: u64, ticks: f64) -> String {
        let [steps, took, named, moved, beside, other] =
            [&self.steps, &self.ticks, &self.named, &self.moved, &self.beside, &self.other].map(|n| n.swap(0, Relaxed));
        let (frames, each) = (frames.max(1) as f64, steps.max(1) as f64);
        format!(
            "{:.0} a frame, {:.3} ms a frame in the game's own step, {:.0} ns each (as many start, at much the same \
             cost); {:.1} of {BLOCKS} blocks of the table are for a task; {:.0} % come from another thread than the \
             one before; ours gave other bytes {other} of {beside} times",
            steps as f64 / frames,
            took as f64 / ticks * 1e3 / frames,
            took as f64 / ticks * 1e9 / each,
            named as f64 / each,
            moved as f64 / each * 100.0,
        )
    }
}

#[cfg(test)]
mod tests;
