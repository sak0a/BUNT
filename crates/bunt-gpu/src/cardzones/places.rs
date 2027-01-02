//! Where the time between lists lies, and which barriers take longest, by what stands around them: for the full card
//! times in a build with the `bench` feature ([`super::counting`]).

use super::kinds::Told;
use super::{Kind, Mark, START, Sum};
use std::collections::HashMap;

/// What begins at the end of a stretch between two lists.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Begins {
    /// Another list of the same `ExecuteCommandLists` call.
    List,
    /// Another call of the same submission: the list ahead ended at a value another queue waits for.
    Call,
    /// A submission with no wait put on the queue for it, and one behind a wait.
    Submission,
    Behind,
}

const BEGINS: [(Begins, &str); 4] = [
    (Begins::Submission, "a submission with no wait ahead"),
    (Begins::Behind, "a submission behind a wait"),
    (Begins::Call, "a further call of one submission"),
    (Begins::List, "a list of the same call"),
];

/// The upper ends of the lengths told apart, in microseconds; what is longer stands by itself.
const UP_TO: [f64; 6] = [5.0, 10.0, 20.0, 50.0, 100.0, 200.0];

#[derive(Default)]
pub(super) struct Gaps {
    lengths: HashMap<Begins, [Sum; UP_TO.len() + 1]>,
    around: HashMap<(Begins, String, String), Sum>,
}

impl Gaps {
    /// A stretch of `ticks`, `us` microseconds, behind a list that did `ahead` last and before one that does `behind`.
    pub(super) fn add(&mut self, begins: Begins, ticks: u64, us: f64, ahead: &str, behind: &str) {
        let length = UP_TO.iter().position(|&to| us < to).unwrap_or(UP_TO.len());
        self.lengths.entry(begins).or_default()[length].add(ticks);
        self.around.entry((begins, ahead.to_owned(), behind.to_owned())).or_default().add(ticks);
    }

    /// For the log: `ms` of a number of ticks, `frames` what all is over, `most` rows.
    pub(super) fn line(&self, ms: impl Fn(u64) -> f64, frames: f64, most: usize) -> Option<String> {
        let told = |s: &Sum| format!("{:.3} ({:.1})", ms(s.ticks) / frames, s.stretches as f64 / frames);
        let lengths: Vec<String> = BEGINS
            .iter()
            .filter_map(|(begins, name)| {
                let by = self.lengths.get(begins)?;
                let mut all = Sum::default();
                let parts: Vec<String> = by
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.stretches > 0)
                    .map(|(i, s)| {
                        (all.stretches, all.ticks) = (all.stretches + s.stretches, all.ticks + s.ticks);
                        match UP_TO.get(i) {
                            Some(to) => format!("under {to} us {}", told(s)),
                            None => format!("longer {}", told(s)),
                        }
                    })
                    .collect();
                Some(format!("{name} {}: {}", told(&all), parts.join(", ")))
            })
            .collect();
        if lengths.is_empty() {
            return None;
        }
        let mut around: Vec<_> = self.around.iter().collect();
        around.sort_by(|a, b| b.1.ticks.cmp(&a.1.ticks).then_with(|| (&a.0.1, &a.0.2).cmp(&(&b.0.1, &b.0.2))));
        let name = |b: Begins| BEGINS.iter().find(|n| n.0 == b).unwrap().1;
        let around: Vec<String> = around
            .into_iter()
            .take(most)
            .map(|((begins, ahead, behind), s)| {
                format!("{ahead} > {behind}, {}, {}, longest {:.3}", name(*begins), told(s), ms(s.longest))
            })
            .collect();
        Some(format!(
            "the time between lists by what begins and how long it was, as ms (stretches): {}; by what lies ahead > behind: {}",
            lengths.join("; "),
            around.join("; ")
        ))
    }
}

/// Whether a mark tells a place in the frame: a program, or work of the layer's.
fn tells(name: &str) -> bool {
    name != START && !name.starts_with("title:")
}

/// The first and the last mark of a list that tell where in the frame it is; else its first and its last.
pub(super) fn ends(marks: &[Mark]) -> [&Mark; 2] {
    let told = |m: &&Mark| tells(&m.name);
    let (first, last) = (&marks[0], &marks[marks.len() - 1]);
    [marks.iter().find(told).unwrap_or(first), marks.iter().rev().find(told).unwrap_or(last)]
}

/// Barriers by kind, the program before, the program behind and what the call moves.
pub(super) type Barriers = HashMap<(Kind, String, String, String), Told>;

/// A landed list's barriers ([`super::told`]), `t` its timestamps.
pub(super) fn barriers(all: &mut Barriers, marks: &[Mark], t: &[u64]) {
    for (k, mark) in marks.iter().enumerate() {
        let Some(kind @ Kind::Barrier(_)) = mark.kind else { continue };
        let name = |m: Option<&Mark>, none: &str| m.map_or(none.to_owned(), |m| m.name.to_string());
        let told = |m: &&Mark| tells(&m.name);
        let before = name(marks[..k].iter().rev().find(told), "the list's start");
        let behind = name(marks[k + 1..].iter().find(told), "the list's end");
        let moves = mark.detail.as_deref().unwrap_or_default().to_owned();
        let ticks = t[k + 1].saturating_sub(t[k]);
        let sum = all.entry((kind, before, behind, moves)).or_default();
        sum.join(Told { ticks, stretches: 1, longest: ticks, calls: mark.calls, parts: mark.parts });
    }
}

/// The heaviest of them for the log.
pub(super) fn barriers_line(all: &Barriers, ms: impl Fn(u64) -> f64, frames: f64, most: usize) -> Option<String> {
    let mut all: Vec<_> = all.iter().collect();
    all.sort_by(|a, b| b.1.ticks.cmp(&a.1.ticks).then_with(|| (&a.0.1, &a.0.2, &a.0.3).cmp(&(&b.0.1, &b.0.2, &b.0.3))));
    let rows: Vec<String> = all
        .into_iter()
        .take(most)
        .map(|((kind, before, behind, moves), t)| {
            format!(
                "{before} > {behind} [{}] [{moves}] {:.3} ({:.1}, longest {:.3})",
                kind.text(),
                ms(t.ticks) / frames,
                t.calls as f64 / frames,
                ms(t.longest)
            )
        })
        .collect();
    (!rows.is_empty()).then(|| {
        format!("the heaviest barriers by the programs before > behind [kind] [what the call moves], as ms (calls): {}", rows.join("; "))
    })
}

#[cfg(test)]
mod tests;
