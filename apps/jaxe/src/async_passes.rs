//! `JAXE_ASYNC_PASSES=<hex>`: which of the title's passes may run beside the drawing. Unset: the title's own choice, and
//! nothing of the title is touched.
//!
//! The title sends some of a frame's compute passes to its compute queues (skinning, ray tracing structures, the
//! lighting's rays, wind, ocean and others), as on the console. It has a word with a bit for each and a path of its own
//! for both answers, signals and waits included, so another word changes where a pass runs and nothing about what it
//! does. How much each is worth there depends on the card: what runs beside the drawing takes shader units from it.
//! Tequila measured some passes on an RTX 4080, beside other compute work of its own: from 0.25 ms won to 0.44 ms lost.
//!
//! - `0`: none, everything in the order of the drawing. The word the title starts with is `DE4F`.
//! - `FFEF`: also the four kinds it has a path for and leaves out.
//! - With `JAXE_TURNS=async-passes` the title's own word and this one take turns within a lap (`docs/turns.md`).
//!
//! It needs the title's five recording threads: with more its async compute is off, and so is this.
//!
//! **When the word may change.** All that ask about one frame have to get the same answer, or somebody waits for a mark
//! that nobody leaves. So it is written once a frame, right behind the title's own call that copies it for the threads
//! that record: nobody asks for the old word any more then, nor yet for the next.
//!
//! The word, the place and that rule are after Tequila (recompdev/tequila, `native/docs/PC_RENDER.md`) and Shiraz
//! (`crates/shiraz-fixes/src/beside.rs`, 6789119), the check of the copying function after QFV
//! (`title_hooks/async_compute_mask.rs`), all GPL-3.0-or-later. The code here is Jaxe's own.

use std::sync::{Mutex, OnceLock, PoisonError};

use jaxe_game::subrender::AsyncPasses;

const SWITCH: &str = "JAXE_ASYNC_PASSES";

/// `text` as passes, a bit each. None: no hexadecimal number, or a bit the title has no path for.
fn parse(text: &str, paths: u32) -> Option<u32> {
    let text = text.trim();
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    // (`from_str_radix` takes a sign.)
    let hex = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit());
    u32::from_str_radix(digits, 16)
        .ok()
        .filter(|passes| hex && passes & !paths == 0)
}

/// Frames after which the title's async compute is on if it is ever: it switches that on as it starts.
const STARTED: u32 = 600;

/// The title's own word, kept while ours stands in its place.
struct Word {
    own: u32,
    /// What we left there.
    left: Option<u32>,
    frames: u32,
    /// How many frames found it changed.
    changed: u32,
}

impl Word {
    const fn new() -> Word {
        Word { own: 0, left: None, frames: 0, changed: 0 }
    }

    /// What the word is to be for the next frame, `asked` or the title's own. `found`: what it holds now. Bits that
    /// changed since we wrote it were changed by the title (it adds two of them later in its start) and count for its
    /// own word.
    fn next(&mut self, found: u32, asked: Option<u32>) -> u32 {
        let left = self.left.unwrap_or(found);
        self.changed += u32::from(left != found);
        let own = if self.left.is_none() { found } else { self.own };
        self.own = own & !(left & !found) | found & !left;
        let next = asked.unwrap_or(self.own);
        self.left = Some(next);
        next
    }
}

static WORD: Mutex<Word> = Mutex::new(Word::new());
static ASKED: OnceLock<u32> = OnceLock::new();

/// Behind the title's copy, on the thread that hands the frame over. `at`: the word's address.
fn handed_over(_: usize, at: usize) {
    let Some(&passes) = ASKED.get() else { return };
    let word = at as *mut u32;
    // SAFETY: the title's word and its copy, checked in `place`; the title reads neither now (see the module's head).
    let (found, copy) = unsafe { (word.read_volatile(), word.add(1).read_volatile()) };
    let mut held = WORD.lock().unwrap_or_else(PoisonError::into_inner);
    let before = held.left.map(|_| held.own);
    let next = held.next(found, jaxe_gpu::async_passes(true).then_some(passes));
    if next != held.own {
        jaxe_gpu::async_passes_differ();
    }
    // SAFETY: as above.
    unsafe { word.write_volatile(next) };
    if before != Some(held.own) {
        tracing::info!("the title's own passes beside the drawing: {:#06x} ({SWITCH})", held.own);
    }
    held.frames = held.frames.saturating_add(1);
    if held.frames != STARTED {
        return;
    }
    if copy == 0 && found != 0 {
        tracing::warn!(
            "{SWITCH} does nothing: the title's async compute is off (it needs its own five recording threads, \
             JAXE_SUBRENDER_WORKERS=5)"
        );
    } else {
        tracing::info!(
            "{SWITCH}: {STARTED} frames handed over, the last with the passes {copy:#06x}; the title changed the word \
             itself in {} of them",
            held.changed
        );
    }
}

/// Hooks the title in the image at `base` where the switch asks for it. Before the title runs.
pub fn install(blake3_hex: &str, base: usize) {
    let Some(text) = std::env::var(SWITCH).ok().filter(|v| !v.trim().is_empty()) else {
        return;
    };
    let Some(s) = jaxe_game::hooks::hooks(blake3_hex).and_then(|h| h.subrender) else {
        tracing::warn!("hook: none for this build ({SWITCH})");
        return;
    };
    let table = &s.async_passes;
    let Some(passes) = parse(&text, table.paths) else {
        tracing::warn!("{SWITCH}={text:?} is not done: it is a hexadecimal number within {:#06x}", table.paths);
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at `base`; no title code runs yet.
    match unsafe { place(table, base) } {
        Ok(()) => {
            let _ = ASKED.set(passes);
            tracing::info!("the title's passes beside the drawing: {passes:#06x} ({SWITCH})");
        }
        Err(e) => tracing::warn!("{SWITCH} is not done: {e}; the title keeps its own passes"),
    }
}

/// # Safety
/// `table` is of the image mapped at `base`, and no code of it runs yet.
unsafe fn place(table: &AsyncPasses, base: usize) -> Result<(), String> {
    let copy = &table.copy;
    // SAFETY: mapped code, by contract.
    if unsafe { std::slice::from_raw_parts((base + copy.rva) as *const u8, copy.old.len()) } != copy.old {
        return Err(format!("the function at title+{:#x} is another", copy.rva));
    }
    // SAFETY: by contract; the function returns to its caller.
    unsafe { jaxe_loader::call_after(base + table.handed.rva, &table.handed.bytes, handed_over, base + table.word) }
        .map_err(|e| format!("the call at title+{:#x} not replaced: {e}", table.handed.rva))
}

#[cfg(test)]
mod tests;
