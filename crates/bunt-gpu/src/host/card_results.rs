//! Who has which dwords of the card compare's results ([`super::CardWork`]`::differs`, one a
//! piece compared).
//!
//! A plan takes one stretch as it is made; the card writes it, the landing of its submission reads
//! it, and then it is free. Plans land in the order they were made, so the stretches in use lie one
//! behind the other and the area is a ring: the next plan goes behind the last one, or to the start
//! of the area where the rest is too short.
//!
//! The area started over only once no plan was left. A card that is never without work always has
//! one, so half of the area filled up however little was in the air, and the submitting thread then
//! waited until every flight had landed.
//!
//! Own code after LarpCity crates/larp-gpu/src/host/card_results.rs at 493bb9d (gamingwithhomie),
//! GPL-3.0-or-later.

use std::collections::VecDeque;

/// The bytes of the area: 262,144 pieces, 16 GB of declared ranges.
pub(super) const BYTES: u64 = 1 << 20;

/// The dwords the largest plan needs, were every copy in the card's memory written whole: the
/// pieces of all their bytes, and two more a copy, which need not begin and end at a piece's edge.
pub(super) const MOST_OF_A_PLAN: u32 = {
    use crate::shadow::{CARD_LEAST, CARD_MOST};
    let most = CARD_MOST / (64 << 10) + 2 * (CARD_MOST / CARD_LEAST);
    // (Three of them have room at once.)
    assert!(most * 3 * 4 <= BYTES);
    most as u32
};

pub(super) struct Results {
    /// The area's dwords.
    size: u32,
    /// Those of the largest plan.
    most: u32,
    /// The dword behind the last plan's.
    next: u32,
    /// The stretches in use, oldest first.
    held: VecDeque<Held>,
    /// The number of the last plan that took one, from 1 on.
    last: u64,
}

struct Held {
    number: u64,
    from: u32,
    /// Given back, while an older one is not.
    done: bool,
}

impl Results {
    pub(super) fn new(size: u32, most: u32) -> Self {
        Self {
            size,
            most: most.min(size),
            next: 0,
            held: VecDeque::new(),
            last: 0,
        }
    }

    /// The free stretches (from, to) were the `gone` oldest plans done with: behind the last plan,
    /// and at the area's start.
    fn free(&self, gone: usize) -> [(u32, u32); 2] {
        match self.held.get(gone) {
            None => [(0, self.size), (0, 0)],
            Some(oldest) if self.next > oldest.from => [(self.next, self.size), (0, oldest.from)],
            // The last plan stands ahead of the oldest: round the area's end once.
            Some(oldest) => [(self.next, oldest.from), (0, 0)],
        }
    }

    /// Where the next plan's dwords go (from, to): behind the last plan's while the largest plan
    /// fits there, else to the longer stretch.
    pub(super) fn room(&self) -> (u32, u32) {
        let [behind, start] = self.free(0);
        let dwords = |(from, to): (u32, u32)| to - from;
        if dwords(behind) >= self.most.min(dwords(start)) {
            behind
        } else {
            start
        }
    }

    /// The plan whose submission has to land before the largest plan surely fits, no later one than
    /// it takes; `None` if it fits now.
    pub(super) fn short(&self) -> Option<u64> {
        let fits = |gone: usize| self.free(gone).iter().any(|(from, to)| to - from >= self.most);
        let gone = (0..=self.held.len()).find(|&gone| fits(gone))?;
        Some(self.held[gone.checked_sub(1)?].number)
    }

    /// The first `dwords` of [`Results::room`] are the next plan's. Its number, to give them back
    /// with; 0 for a plan that compares nothing.
    pub(super) fn take(&mut self, dwords: u32) -> u64 {
        if dwords == 0 {
            return 0;
        }
        let (from, to) = self.room();
        debug_assert!(dwords <= to - from);
        self.next = from + dwords;
        self.last += 1;
        self.held.push_back(Held {
            number: self.last,
            from,
            done: false,
        });
        self.last
    }

    /// The results of plan `number` were read, or never will be.
    pub(super) fn give_back(&mut self, number: u64) {
        if let Some(held) = self.held.iter_mut().find(|held| held.number == number) {
            held.done = true;
        }
        while self.held.front().is_some_and(|held| held.done) {
            self.held.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dice(mut seed: u64) -> impl FnMut(u64) -> u64 {
        move |n| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        }
    }

    /// With work always on the card no two plans in the air have a dword in common, each has the
    /// room it asked for, and nothing is waited for while the largest plan still fits.
    #[test]
    fn a_card_that_is_never_idle_goes_round_the_area_without_a_wait() {
        let mut below = dice(0x9E37_79B9_7F4A_7C15);
        let mut results = Results::new(1000, 100);
        let mut air: VecDeque<(u64, u32, u32)> = VecDeque::new();
        let (mut handed, mut round) = (0u64, 0);
        for step in 0..20_000 {
            assert_eq!(results.short(), None, "waits at step {step} with {} in the air", air.len());
            let dwords = 1 + below(100) as u32;
            let (from, to) = results.room();
            assert!(to - from >= dwords, "{dwords} into {from}..{to}");
            for &(_, other, len) in &air {
                assert!(from + dwords <= other || other + len <= from, "a stretch in use is given again");
            }
            round += u32::from(air.back().is_some_and(|&(_, last, _)| from < last));
            air.push_back((results.take(dwords), from, dwords));
            handed += u64::from(dwords);
            // One to four flights in the air, never none.
            while air.len() > 1 + below(4) as usize {
                results.give_back(air.pop_front().unwrap().0);
            }
        }
        assert!(round > 500 && handed > 500_000, "{round} times round, {handed} dwords");
    }

    #[test]
    fn a_full_area_waits_for_the_oldest_plans_that_make_room_and_for_no_later_one() {
        let mut results = Results::new(100, 30);
        let plans = [10, 15, 20, 40].map(|dwords| results.take(dwords));
        // 15 are left behind them; the first leaves 10 at the start, the second 25, the third 45.
        assert_eq!(results.short(), Some(plans[2]));
        // One done ahead of an older one frees nothing yet.
        results.give_back(plans[1]);
        assert_eq!((results.short(), results.room()), (Some(plans[2]), (85, 100)));
        results.give_back(plans[0]);
        assert_eq!((results.short(), results.room()), (Some(plans[2]), (0, 25)));
        results.give_back(plans[2]);
        assert_eq!((results.short(), results.room()), (None, (0, 45)));
        let over = results.take(45);
        // It ends where the oldest begins: full, not empty.
        assert_eq!((results.short(), results.room()), (Some(plans[3]), (45, 45)));
        results.give_back(plans[3]);
        assert_eq!((results.short(), results.room()), (None, (45, 100)));
        results.give_back(over);
        assert_eq!(results.room(), (0, 100));
    }

    #[test]
    fn a_plan_that_compares_nothing_takes_and_gives_nothing() {
        let mut results = Results::new(64, 16);
        assert_eq!(results.take(0), 0);
        let one = results.take(8);
        results.give_back(0);
        assert_eq!(results.room(), (8, 64));
        results.give_back(one);
        assert_eq!((results.short(), results.room()), (None, (0, 64)));
    }

    #[test]
    fn the_real_area_holds_several_of_the_largest_plan() {
        let mut results = Results::new((BYTES / 4) as u32, MOST_OF_A_PLAN);
        for _ in 0..3 {
            assert_eq!(results.short(), None);
            results.take(MOST_OF_A_PLAN);
        }
    }
}
