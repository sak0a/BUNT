//! How many passes a lane may make in all the loops of a program together (`JAXE_LOOP_BUDGET`, off).
//!
//! Every loop whose end comes from memory ends after a limit of its own (`lower::LOOP_LIMIT`, 4,096 passes in a compute
//! program), each time it is entered. That holds one loop, and not loops in loops: two may take 16.8 million passes,
//! three 69 billion. When the title gives one world back and loads the next, the counts such loops go by can be foreign.
//!
//! A lane that has made [`PASSES`] passes leaves each loop it is in at the loop's end, as at the loop's own limit, and
//! every later loop after one pass. A loop with a group barrier in it, or with an exchange between waves, keeps its own
//! limit alone: lanes that leave it at different passes would wait for one another for ever.
//!
//! Off: how many passes a whole scene needs is not counted yet. `1` is for CS_HorizonVehicleLightCulling
//! (2cfa4a6ad9ef005a), which marks the card wrote named among the work it stood in (2027-01-02), `all` for every
//! program with such loops in each other ([`deepest`]). `JAXE_LOOP_REPORT=1` names the loops a lane was stopped in.
//!
//! This file is a part of the cache key of the programs the switch is on for. `JAXE_SHADER_LOOP_LIMIT` goes before it.
use crate::ir::Program;

const PASSES: u32 = 1 << 16;

pub(super) const PROGRAMS: [u64; 1] = [0x2cfa_4a6a_d9ef_005a];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Asked {
    Off,
    Listed,
    All,
}

pub(super) fn parse(value: Option<&str>) -> Asked {
    match value.map(str::trim) {
        Some("1") => Asked::Listed,
        Some("all") => Asked::All,
        _ => Asked::Off,
    }
}

fn asked() -> Asked {
    #[cfg(test)]
    if let Some(asked) = TEST.get() {
        return asked;
    }
    static ASKED: std::sync::OnceLock<Asked> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| parse(std::env::var("JAXE_LOOP_BUDGET").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    /// What the switch says on this thread.
    pub(super) static TEST: std::cell::Cell<Option<Asked>> = const { std::cell::Cell::new(None) };
}

/// Keys the programs the switch is on for, and no other, by the rule as it is written here. `program`: as it is built.
pub(super) fn feed(hash: u64, f: &mut super::Feed, program: impl FnOnce() -> Option<Program>) -> bool {
    let selected = match asked() {
        Asked::Off => false,
        Asked::Listed => PROGRAMS.contains(&hash),
        Asked::All => program().is_some_and(|p| deepest(&p) > 1),
    };
    if selected {
        f.0.update(b"loop-budget-v2");
        f.0.update(include_bytes!("loop_budget.rs"));
    }
    selected
}

/// The passes a lane of `p`, the program being lowered ([`super::current_hash`]), has for all loops together, if it is
/// to have a budget.
pub(in crate::emit) fn passes(p: &Program) -> Option<u32> {
    let has = match asked() {
        Asked::Off => false,
        Asked::Listed => PROGRAMS.contains(&super::current_hash()),
        Asked::All => deepest(p) > 1,
    };
    has.then_some(PASSES)
}

/// A loop no number in the code ends (`emit/counted.rs`).
pub(super) struct Open {
    /// How many such loops it is in, itself counted.
    pub depth: usize,
    /// A group barrier in it.
    pub waits: bool,
    /// It looks for the lowest bit of a word, as a walk over bits does: 32 passes, or 64, then hold it as a rule.
    pub bits: bool,
}

/// How many loops without an end in the code lie in one another, at the most.
pub(super) fn deepest(p: &Program) -> usize {
    opens(p).iter().map(|l| l.depth).max().unwrap_or(0)
}

pub(super) fn opens(p: &Program) -> Vec<Open> {
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut place = vec![usize::MAX; p.blocks.len()];
    for (n, &b) in order.iter().enumerate() {
        place[b] = n;
    }
    let counted = std::cell::OnceCell::new();
    let mut bodies: Vec<(usize, Vec<bool>)> = Vec::new();
    for &h in &order {
        let back = |q: usize| place[q] != usize::MAX && place[h] <= place[q];
        let mut work: Vec<usize> = p.blocks[h].preds.iter().copied().filter(|&q| back(q)).collect();
        let ends = || counted.get_or_init(|| crate::emit::counted::Counted::new(p)).passes(h, back).is_some();
        if work.is_empty() || ends() {
            continue;
        }
        let mut body = vec![false; p.blocks.len()];
        body[h] = true;
        while let Some(b) = work.pop() {
            if place[b] != usize::MAX && !std::mem::replace(&mut body[b], true) {
                work.extend(p.blocks[b].preds.iter().copied());
            }
        }
        bodies.push((h, body));
    }
    let has = |body: &[bool], names: &[&str]| {
        (0..body.len()).filter(|&b| body[b]).any(|b| p.blocks[b].insts.iter().any(|i| names.contains(&i.name())))
    };
    let of = |(h, body): &(usize, Vec<bool>)| {
        // Of the loop itself, without the loops in it.
        let own: Vec<bool> = (0..body.len())
            .map(|b| body[b] && !bodies.iter().any(|(inner, blocks)| inner != h && body[*inner] && blocks[b]))
            .collect();
        Open {
            depth: bodies.iter().filter(|(_, blocks)| blocks[*h]).count(),
            waits: has(body, &["s_barrier"]),
            bits: has(&own, &["s_ff1_i32_b32", "s_ff1_i32_b64", "v_ffbl_b32"]),
        }
    };
    bodies.iter().map(of).collect()
}
