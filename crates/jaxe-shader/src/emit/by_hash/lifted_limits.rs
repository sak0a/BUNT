//! Limits of single programs that leave out what the picture needs.
//!
//! CS_RTConstantCostShadowsTileClassificationNormalCones (2620618869072a85) picks, for each tile of
//! 16 x 16 pixels, the lamps whose shadows are traced there and with how many rays. It keeps the weights
//! of 16 lamps with a shadow and leaves out every further one (0x255c). Nothing then writes such a lamp's
//! entry in the table of the shadow mask: it keeps the clear value, all ones, which the lighting
//! (48e74d16cbfa45e3, 0x1c54) takes for a block far outside the mask, where a load gives 0, all in shadow.
//! On a night road with many headlights that is a dark box of 16 pixels, and it comes and goes with the
//! lamps.
//!
//! Here a lamp past the sixteenth is traced as the dimmest ones are, one ray for eight pixels: it is
//! below 0.75 (0x2714), 0.25 (0x2720) and 0.5 (0x2734) of the tile's light, above both bounds for no ray at
//! all (0x2754, 0x275c), and not one that counts by itself (0x2764). The first sixteen keep their weights
//! and their rays.
//!
//! The cause and the compares are r3d's, from LarpCity 4858d5f9 (GPL-3.0-or-later). This file is a part of
//! the program's cache key.
use crate::emit::bitcode::V;
use crate::ir::Program;

/// A limit a program keeps by one compare, true within it, and what the compares behind it come out as
/// for whatever is over it; each by the byte offset of its vector compare.
struct Limit {
    hash: u64,
    within: usize,
    over: &'static [(usize, bool)],
}

const LIMITS: &[Limit] = &[Limit {
    hash: 0x2620_6188_6907_2a85,
    within: 0x255c,
    over: &[
        (0x2714, true),
        (0x2720, true),
        (0x2734, true),
        (0x2754, false),
        (0x275c, false),
        (0x2764, false),
    ],
}];

/// Keys the programs of the list, and no other, by the rule as it is written here.
pub(super) fn feed(hash: u64, f: &mut super::Feed) -> bool {
    let selected = LIMITS.iter().any(|l| l.hash == hash);
    if selected {
        f.0.update(b"lifted-limits-v1");
        f.0.update(include_bytes!("lifted_limits.rs"));
    }
    selected
}

/// The limit lifted in the program being lowered, and what its compare gave.
pub struct Lift {
    limit: &'static Limit,
    within: Option<V>,
}

/// What a compare comes out as.
pub enum Outcome {
    /// As the title has it.
    Own,
    /// True: whatever is over the limit goes on as well.
    Lifted,
    /// As the title has it where the value held, and the constant elsewhere.
    Within(V, bool),
}

impl Lift {
    /// For the program being lowered ([`super::current_hash`]), if its compares are where the list has
    /// them: the limit's once, and the others only behind it on every path. A build with other code keeps
    /// its limit.
    pub fn of(p: &Program) -> Option<Self> {
        let hash = super::current_hash();
        let limit = LIMITS.iter().find(|l| l.hash == hash)?;
        let places = |offset: usize| -> Vec<(usize, usize)> {
            let of_block = |b: usize| p.blocks[b].insts.iter().enumerate().map(move |(i, inst)| (b, i, inst));
            (0..p.blocks.len())
                .flat_map(of_block)
                .filter(|(_, _, inst)| inst.machine.offset == offset && inst.name().starts_with("v_cmp"))
                .map(|(b, i, _)| (b, i))
                .collect()
        };
        let [(home, first)] = places(limit.within)[..] else { return None };
        // The blocks some path reaches without the limit's compare.
        let mut around = vec![false; p.blocks.len()];
        let mut next = vec![0];
        while let Some(b) = next.pop() {
            if b != home && !std::mem::replace(&mut around[b], true) {
                next.extend(p.blocks[b].exit.successors());
            }
        }
        let behind = |&(b, i): &(usize, usize)| if b == home { i > first } else { !around[b] };
        let all_behind = limit.over.iter().all(|&(offset, _)| {
            let at = places(offset);
            !at.is_empty() && at.iter().all(behind)
        });
        all_behind.then_some(Self { limit, within: None })
    }

    /// The vector compare at `offset` gave `r`.
    pub fn compare(&mut self, offset: usize, r: V) -> Outcome {
        if offset == self.limit.within {
            self.within = Some(r);
            return Outcome::Lifted;
        }
        match (self.within, self.limit.over.iter().find(|o| o.0 == offset)) {
            (Some(within), Some(&(_, over))) => Outcome::Within(within, over),
            _ => Outcome::Own,
        }
    }
}
