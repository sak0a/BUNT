//! Group memory fences for the translated programs that draw the lamps' shadows by tiles of 4 x 8
//! pixels.
//!
//! One lane takes a place in the shadow atlas for its tile and leaves it in group memory for the
//! others, behind a branch it alone enters. Every lane reads it where the branch ends, with no
//! `s_barrier` between the two: the lanes of a console wave run in step. The host's compiler sees
//! a store and a read of one thread with nothing between them that keeps the read behind the
//! stores of other lanes. A fence of group memory before each access does. No lane waits at one.
//!
//! The list and what is said of the programs is LarpCity's (`by_hash/lamp_shadow_fence.rs`,
//! ef8cd857, GPL-3.0-or-later). The programs are not in this repository, so neither was checked
//! here against their code. `BUNT_LAMP_SHADOW_FENCE=0` translates them as before.
use super::{Feed, code_key};

/// (code length, [`code_key`]), with the program's hash where it is known.
pub(super) const PROGRAMS: &[(usize, u64)] = &[
    (35712, 0xb6e6_48d7_6401_6f9a), // 5cf00dc39042edaf, CS_GenerateShadowMasks_Checkerboard_NoHair
    (35648, 0x12d7_c9c6_f710_dfbd), // 208e39fafbdf639d, CS_GenerateShadowMasks_Checkerboard
    (35264, 0x2dd6_71a2_93de_3418), // b53dd5baea7ac7da, CS_GenerateShadowMasks_RaytracedCheckerboard
    (33280, 0x75fa_1cca_ffc1_71fd),
    (32896, 0x342a_9848_c7dc_1377), // e6ac855a4cddb16d, CS_TraceShadowRays_ScreenSpaceOnlyCheckerboard
];

/// Whether the program of `code` (its GFX10 code as stored) has the fences.
pub fn fenced(code: &[u8]) -> bool {
    #[cfg(test)]
    if let Some((on, len, fnv)) = TEST_PROGRAM.get() {
        return on && (len, fnv) == (code.len(), code_key(code));
    }
    crate::native::lamp_shadow_fence_enabled()
        && PROGRAMS.iter().any(|p| p.0 == code.len())
        && PROGRAMS.contains(&(code.len(), code_key(code)))
}

/// Keys the programs with the fences, and no other. The tag changes with what the lowering does
/// for them (`Lower::lds_fence`).
pub(super) fn feed(code: &[u8], f: &mut Feed) -> bool {
    let any = fenced(code);
    if any {
        f.0.update(b"lamp-shadow-fences-v1");
    }
    any
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread, in place of the switch and the list: the switch and one program.
    pub(super) static TEST_PROGRAM: std::cell::Cell<Option<(bool, usize, u64)>> =
        const { std::cell::Cell::new(None) };
}
