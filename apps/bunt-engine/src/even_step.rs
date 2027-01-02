//! The title's clocks go by even steps where asked (`BUNT_EVEN_STEP`,
//! `bunt_gpu::evenstep` has why and how).
//!
//! `+0x22264d0` moves the title's clocks once a frame: it takes the time since
//! it did so last and hands it to `+0x2226040(clock, seconds, scale, bounded)`
//! for one after the other. (There are seven clocks and nine such calls: a
//! clock is moved at one place or another.) Those calls come here first, and
//! the function gets the step it is to take. What it does with it stays the title's: the pause,
//! the scale, the longest step of 1/15 s. All calls are held or none: clocks
//! that go by different steps would drift apart.
//!
//! What the function is, its arguments and two of the calls are from Coroq
//! (`title_opt/clock.rs` and `hooks/save_wait.rs`, 169824f2,
//! GPL-3.0-or-later). No code was taken.

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

use bunt_gpu::evenstep::{Mode, SWITCH, asked, held, stepped};

/// BLAKE3 of build 1.0.2.1's image, the only one the offsets describe.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// Where things are in an image.
struct Places {
    /// The function that moves one clock, its length and its bytes' BLAKE3.
    moves: Range<usize>,
    blake3: &'static str,
    /// The function that calls it for each.
    caller: Range<usize>,
    /// How many such calls it has, and three of them: the first, one between and the last.
    calls: usize,
    known: [usize; 3],
}

const TITLE: Places = Places {
    moves: 0x222_6040..0x222_6126,
    blake3: "300868d8f615d4bdde3cd6e8ba182e08dc90dc9422a2878c1e4d1225a4dae3fb",
    caller: 0x222_64D0..0x222_6990,
    calls: 9,
    known: [0x222_670B, 0x222_679C, 0x222_68F2],
};

static MOVES: AtomicUsize = AtomicUsize::new(0);

extern "system" fn moved(clock: usize, seconds: f32, scale: f32, bounded: u32) {
    // SAFETY: the title's function, found and compared at the install, as its own call has it.
    let own: extern "system" fn(usize, f32, f32, u32) = unsafe { std::mem::transmute(MOVES.load(Ordering::Relaxed)) };
    own(clock, stepped(seconds), scale, bounded);
}

/// The calls of the function in the image at `base`, if all is as expected.
///
/// # Safety
/// Both functions of `p` are mapped at `base`.
unsafe fn calls(base: usize, p: &Places) -> Result<Vec<usize>, String> {
    // SAFETY: mapped code, by contract.
    let code = |r: &Range<usize>| unsafe { std::slice::from_raw_parts((base + r.start) as *const u8, r.len()) };
    if blake3::hash(code(&p.moves)).to_hex().as_str() != p.blake3 {
        return Err(format!("title+{:#x} is not the code expected", p.moves.start));
    }
    let found: Vec<usize> = code(&p.caller)
        .windows(5)
        .enumerate()
        .filter(|(i, call)| {
            let away = i32::from_le_bytes([call[1], call[2], call[3], call[4]]);
            call[0] == 0xE8 && (p.caller.start + i + 5).wrapping_add_signed(away as isize) == p.moves.start
        })
        .map(|(i, _)| p.caller.start + i)
        .collect();
    let [first, between, last] = &p.known;
    let expected = found.len() == p.calls && found.contains(between);
    if !expected || [found.first(), found.last()] != [Some(first), Some(last)] {
        return Err(format!("title+{:#x} moves the clocks at other places: {found:x?}", p.caller.start));
    }
    Ok(found)
}

/// Holds the title's clocks in the image at `base`, if asked. Whether it does.
///
/// # Safety
/// The image of the title with this hash is mapped at `base`, stays so, and no thread runs its
/// code yet.
pub unsafe fn install(blake3_hex: &str, base: usize) -> bool {
    let mode = asked();
    if mode == Mode::Off {
        return false;
    }
    if !blake3_hex.eq_ignore_ascii_case(BUILD) {
        tracing::warn!("even steps ({SWITCH}): none for this build");
        return false;
    }
    // SAFETY: as this function's.
    unsafe { install_at(mode, base, &TITLE) }
}

/// # Safety
/// As [`install`], with the places of `p` in the image.
unsafe fn install_at(mode: Mode, base: usize, p: &Places) -> bool {
    let refused = |why: String| {
        tracing::warn!("even steps ({SWITCH}): {why}: the title's own steps stay");
        false
    };
    // SAFETY: by contract.
    let calls = match unsafe { calls(base, p) } {
        Ok(calls) => calls,
        Err(why) => return refused(why),
    };
    MOVES.store(base + p.moves.start, Ordering::Relaxed);
    // SAFETY: a call found above.
    let bytes = |at: usize| unsafe { ((base + at) as *const [u8; 5]).read_unaligned() };
    let mut done: Vec<(usize, [u8; 5])> = Vec::new();
    for &at in &calls {
        let was = bytes(at);
        // SAFETY: a call of a function with the signature of `moved`, and nothing runs it yet.
        if let Err(e) = unsafe { bunt_loader::call_site(base + at, &was, moved as *const () as usize) } {
            for (at, was) in done {
                // SAFETY: put there just now.
                if let Err(e) = unsafe { bunt_loader::patch(base + at, &bytes(at), &was) } {
                    // (It goes to the title's function with the title's step.)
                    tracing::warn!("even steps ({SWITCH}): title+{at:#x} is not put back: {e}");
                }
            }
            return refused(format!("title+{at:#x} is not held: {e}"));
        }
        done.push((at, was));
    }
    held(mode);
    tracing::info!(
        calls = done.len(),
        even = mode == Mode::On,
        "even steps ({SWITCH}): the title's clocks are held; a line every 10 s"
    );
    true
}

#[cfg(test)]
mod tests;
