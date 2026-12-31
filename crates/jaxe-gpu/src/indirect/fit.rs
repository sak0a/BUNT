//! `JAXE_SPLIT_FIT=1`: indirect dispatches are taken in the parts that the picture the title
//! renders can fill, not in those of its output's size.
//!
//! D3D12 runs at most [`PART`] groups in a dimension, and a few programs of the title ask for
//! more. Such a dispatch is a clamp of ours, a barrier and an execution for each part, also for
//! an empty one, and there are [`SPLIT`] of them at every size. Eight in place of two at
//! 2560x1440 took the 99th percentile frame of an RX 7800 XT from 2 to 3 ms longer (Clancy,
//! ka1qux, `CLANCY_INDIRECT_PARTS`, two runs of each). The picture also says when every program
//! nothing bounds is taken in parts ([`super::big_render`]), and there the render size counts
//! only where `JAXE_UPSCALER_SCALE` gives it. The launchers write it into the settings file
//! instead, since 10 December 2026, so a 3840x2160 output drawn at 2560x1440 or less pays for
//! all of them: 12 % of the frame rate where that was seen (MrEikka, `super::bounded_at`).
//!
//! The picture is the largest that the title's living upscaler contexts take in, which is what
//! it renders at while DLSS, FSR or XeSS answers. Mandy goes by the same (`LEONIDA_SMART_SPLIT`,
//! GPL-3.0-or-later), and it and LarpCity read the groups for each tile as we do. Without a
//! context nothing is known, and everything is as without the switch. **Nothing is taken in
//! parts here that is not without it.**

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use super::{PART, SPLIT};

/// Off by default: what it gives is not measured on a card of ours.
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = asked(std::env::var("JAXE_SPLIT_FIT").ok().as_deref());
        if on {
            tracing::info!("indirect: dispatches in the parts the rendered picture fills (JAXE_SPLIT_FIT)");
        }
        on
    })
}

fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// What the title's upscaler contexts take in at most, those it has now.
static CONTEXTS: Mutex<Vec<[u32; 2]>> = Mutex::new(Vec::new());
/// The largest of them along each axis, `width << 32 | height`; 0 for none.
static RENDERS: AtomicU64 = AtomicU64::new(0);

/// The title made an upscaler for pictures of up to `render`. A new one stands beside the one
/// before for a while, and then the larger counts.
pub(crate) fn upscaler_made(render: [u32; 2]) {
    change(|contexts| contexts.push(render));
}

/// The title let one go.
pub(crate) fn upscaler_gone(render: [u32; 2]) {
    change(|contexts| {
        if let Some(at) = contexts.iter().position(|size| *size == render) {
            contexts.swap_remove(at);
        }
    });
}

fn change(how: impl FnOnce(&mut Vec<[u32; 2]>)) {
    let mut contexts = CONTEXTS.lock().unwrap_or_else(|e| e.into_inner());
    how(&mut contexts);
    let now = widest(&contexts);
    if RENDERS.swap(now, Relaxed) != now && on() {
        tracing::info!(width = now >> 32, height = now as u32, "indirect: the picture the parts go by");
    }
}

fn widest(sizes: &[[u32; 2]]) -> u64 {
    // (One without a side says nothing, and then nothing is known.)
    if sizes.iter().any(|size| size.contains(&0)) {
        return 0;
    }
    let [w, h] = sizes.iter().fold([0; 2], |[w, h], size| [w.max(size[0]), h.max(size[1])]);
    u64::from(w) << 32 | u64::from(h)
}

/// The size of the rendered picture the parts go by, where that is asked for and known.
pub(super) fn picture() -> Option<(u32, u32)> {
    let renders = if on() { RENDERS.load(Relaxed) } else { 0 };
    (renders != 0).then_some(((renders >> 32) as u32, renders as u32))
}

/// The groups in x that a program of [`super::OVER`] asks for at most, for each tile of 16 x 16
/// pixels: eight of 32 threads, or four of 8 x 8 pixels. The two others go by what the picture
/// shows.
fn groups_a_tile(hash: &str) -> Option<u32> {
    match hash {
        "2dc364df5d3278b8" | "940c2635dc1312f4" => Some(8),
        "0ea6fac38d096770" | "559d9f0184e15fe3" => None,
        _ => Some(4),
    }
}

/// The parts of a dispatch of program `hash`, one of [`super::OVER`], in a picture of that size:
/// those its most groups fill, and one to spare. Each side is rounded up to 32 pixels first, as
/// for the reflections' filters ([`super::filter_groups`]).
pub(super) fn parts(hash: &str, (width, height): (u32, u32)) -> u32 {
    let Some(each) = groups_a_tile(hash) else { return SPLIT };
    let tiles = |side: u32| u64::from(side.div_ceil(32)) * 2;
    let groups = tiles(width) * tiles(height) * u64::from(each);
    (groups.div_ceil(u64::from(PART)) + 1).min(u64::from(SPLIT)) as u32
}

#[cfg(test)]
mod tests;
