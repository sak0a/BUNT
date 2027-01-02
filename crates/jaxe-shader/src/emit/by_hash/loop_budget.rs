//! How many passes a lane may make in all the loops of a program together, for single programs.
//!
//! Every loop whose end comes from memory ends after a limit of its own (`lower::LOOP_LIMIT`, 4,096 passes in a compute
//! program), each time it is entered. That holds one loop, and not loops in loops: two may take 16.8 million passes,
//! three 69 billion. CS_HorizonVehicleLightCulling (2cfa4a6ad9ef005a) goes over counts from memory in such loops. When
//! the title gives one world back and loads the next, those counts can be foreign, and an RX 9070 XT then stood in this
//! program until Windows reset it (marks the card wrote, 2027-01-02).
//!
//! A lane that has made [`PASSES`] passes leaves each loop it is in at the loop's end, as at the loop's own limit, and
//! every later loop after one pass. A loop with a group barrier in it, or with an exchange between waves, keeps its own
//! limit alone: lanes that leave it at different passes would wait for one another for ever.
//!
//! This file is a part of the cache key of its programs. `JAXE_SHADER_LOOP_LIMIT` goes before it.

/// Far more than a scene needs, and about a millisecond of a wave.
const PASSES: u32 = 1 << 16;

pub(super) const PROGRAMS: [u64; 1] = [0x2cfa_4a6a_d9ef_005a];

/// Keys the programs of the list, and no other, by the rule as it is written here.
pub(super) fn feed(hash: u64, f: &mut super::Feed) -> bool {
    let selected = PROGRAMS.contains(&hash);
    if selected {
        f.0.update(b"loop-budget-v1");
        f.0.update(include_bytes!("loop_budget.rs"));
    }
    selected
}

/// The passes a lane of the program being lowered ([`super::current_hash`]) has for all loops together, if it is listed.
pub(in crate::emit) fn passes() -> Option<u32> {
    PROGRAMS.contains(&super::current_hash()).then_some(PASSES)
}
