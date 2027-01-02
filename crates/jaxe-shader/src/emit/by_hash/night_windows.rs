//! The material of a far window or lamp, read back as the number the title wrote (`JAXE_NIGHT_WINDOWS`).
//!
//! The title keeps the number of each pixel's material, 0 to 31, in a 16-bit depth with a stencil. It writes the number
//! times the float nearest 1/65535, and the three programs here read it back as the depth times 65535, cut to a whole
//! number. No PC has such a depth, so one of 24 bits stands in (`jaxe-gpu`, `resource::pc_format`). Its steps are not
//! those of 16 bits: number 4 comes back as 3.99994, and the cut makes it 3. On such a card every material but 0 is taken
//! for the one before it. At night all far windows then have the same cold white.
//!
//! Where it is on, the product goes to the nearest whole number. On 16 bits that is the same number as before.
//!
//! Off by default. Nobody knows yet whether a Radeon keeps 24 bits for that depth: a card that keeps a 32-bit float gives
//! every number back whole, and nothing changes there. `jaxe-gpu` has a test that asks the card
//! (`which_materials_come_back_from_the_cards_depth`).
//!
//! Cause, programs and the shape of the product: VODKA PR #5124 (Baboi2), which saw it mended on an RTX 5090, after
//! larp-ultimate 0.7, and Mandy 956546b48 (OreoFR), which looked through all programs and found these three. All
//! GPL-3.0-or-later. They add 1/64 before the cut. This file is a part of each program's cache key while it is on. What
//! calls it is not in the key (`key_sources::DORMANT`), so no other program's key changes.
use std::sync::OnceLock;

use crate::gfx10::{Fields, Operand, Valu};
use crate::ir::{Inst, Reg, Value};

pub(super) const PROGRAMS: [u64; 3] = [
    0x98d6_4e44_9af3_9d03, // PS_DistantQuadLodLights
    0xa09d_cf11_2c93_45a7, // PS_DistantWindowEmissives, deferred
    0xb611_cae9_27f4_1d36, // PS_DistantWindowEmissives
];

/// The steps of a 16-bit depth, as the title multiplies by them.
const STEPS: u32 = 65535.0f32.to_bits();

/// `JAXE_NIGHT_WINDOWS=1`.
fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = ON.get() {
        return on;
    }
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| std::env::var("JAXE_NIGHT_WINDOWS").is_ok_and(|v| v.trim() == "1"))
}

#[cfg(test)]
thread_local! {
    /// The switch, for the tests of this thread.
    pub(super) static ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn listed(hash: u64) -> bool {
    PROGRAMS.contains(&hash) && on()
}

/// Whether the program being lowered is one of the three, and the switch is on.
pub(in crate::emit) fn here() -> bool {
    listed(super::current_hash())
}

/// Keys the three programs by the rule as it is written here, where it is on.
pub(super) fn feed(hash: u64, f: &mut super::Feed) -> bool {
    let listed = listed(hash);
    if listed {
        f.0.update(b"night-windows-v1");
        f.0.update(include_bytes!("night_windows.rs"));
    }
    listed
}

/// What `inst` reads and how, if that is its operands as they are: no sign, clamp, scale or part of one.
fn plain(inst: &Inst) -> Option<&Valu> {
    match &inst.fields {
        Fields::Valu(v)
            if v.neg | v.abs | v.neg_hi | v.opsel | v.omod == 0 && !v.clamp && v.sdwa.is_none() && v.dpp.is_none() =>
        {
            Some(v)
        }
        _ => None,
    }
}

/// Whether the conversion `inst` reads a material: the one part a texel was loaded for, times 65535. `maker` gives the
/// instruction that made a value.
pub(in crate::emit) fn reads_material<'p>(inst: &Inst, maker: impl Fn(Value) -> Option<&'p Inst>) -> bool {
    let made = |by: &Inst, of: &Operand| match *of {
        Operand::Vector { reg, .. } => maker(by.read(Reg::V(reg))?),
        _ => None,
    };
    let loaded = || {
        let product = made(inst, plain(inst)?.src.first()?)?;
        let texel = match plain(product)?.src[..] {
            [Operand::Literal(STEPS), ref texel] | [ref texel, Operand::Literal(STEPS)] => texel,
            _ => return None,
        };
        matches!(product.name(), "v_mul_f32" | "v_mul_legacy_f32").then(|| made(product, texel))?
    };
    inst.name() == "v_cvt_u32_f32"
        && loaded().is_some_and(|load| {
            matches!(load.name(), "image_load" | "image_load_mip")
                && matches!(load.fields, Fields::Image { dmask: 1, d16: false, tfe: false, .. })
        })
}
