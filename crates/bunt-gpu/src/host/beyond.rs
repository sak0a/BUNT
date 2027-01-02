//! Counts the waits of one host queue for the other that go beyond what the title asked for, and says why.
//!
//! The title orders its queues by values in memory: a list waits for a value, and the other queue's list that writes it
//! ends a group there (its *mark*). A submission here goes behind that mark, and then further, to the end of the newest
//! submission of the other queue that shares something with it ([`meet`], [`across`]). In one lap graphics stood 253 us
//! at each such place and 15 us where the title's order was all there was. How much of the longer wait is needed cannot
//! be told from times alone. So for each: what the two share, whether it ends in the submission that has the mark or in
//! a later one, and whether it would be there if compares of different copies did not wait for each other.
//!
//! Counted as a wait is put on a queue, on the submitting thread: some additions to atomic counters, no lock and nothing
//! kept. How long a queue stood beyond the mark is told where the card's clock runs with its waits (`BUNT_CARD_CLOCK=1`
//! or debug logging), by the threads of that clock. No order is changed.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Why a submission goes behind another ([`Shared::why`]), bits. The first that holds is what a wait is counted for: the
/// last is one that nothing the title does asks for.
pub(super) const TEXTURE: u8 = 1;
pub(super) const RANGE: u8 = 2;
/// Copies of ours on the card, fills there, or a texture taken to a copy layout and back.
pub(super) const OWN: u8 = 4;
/// One writes a copy, elsewhere than the other, that the other's compare reads.
pub(super) const SAME_COMPARE: u8 = 8;
/// Both have a compare, of whatever copies.
pub(super) const ANY_COMPARE: u8 = 16;

/// The places of these, and then waits that are not for what the lists share: for sends of ours, a setup list, or what
/// the layer cannot tell.
const KINDS: usize = 6;
const SENDS: usize = 5;
const NAMES: [&str; KINDS] = [
    "a texture",
    "a range of a buffer",
    "copies of ours on the card",
    "a compare of the same copy",
    "compares of different copies alone",
    "sends of ours, a setup list or what cannot be told",
];

/// A wait beyond the title's mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Beyond {
    kind: usize,
    /// By how many submissions behind the one with the title's mark it ends. (0: in that one.)
    later: u64,
    /// Whether there would be none beyond the mark if compares of different copies did not count.
    spare: bool,
}

/// Not for what the lists share.
pub(super) const OTHER: Beyond = Beyond {
    kind: SENDS,
    later: 0,
    spare: false,
};

/// Follows [`across`] over the flights of the other queue above the title's order, oldest first.
#[derive(Default)]
pub(super) struct Seen {
    flights: u64,
    /// The first of them has the title's mark in it.
    marked: bool,
    last: Option<(u8, u64)>,
    needed: bool,
}

impl Seen {
    /// A flight whose marks lie above `from`, with why it is waited for (0: it is not). `new`: the queue does not wait
    /// for all of it yet.
    pub(super) fn flight(&mut self, from: u64, floor: u64, why: u8, new: bool) {
        if self.flights == 0 {
            self.marked = floor > from;
        }
        if why != 0 {
            self.last = Some((why, self.flights));
            self.needed |= new && why != ANY_COMPARE;
        }
        self.flights += 1;
    }

    /// Of the newest flight that is waited for.
    pub(super) fn beyond(&self) -> Option<Beyond> {
        self.last.map(|(why, at)| Beyond {
            kind: why.trailing_zeros() as usize,
            later: at + u64::from(!self.marked),
            spare: !self.needed,
        })
    }
}

/// Of a host queue, since the last line.
struct Counts {
    /// The title's own waits. (Compute is told one wait for the furthest of all: with one beyond the mark that is counted
    /// alone. Graphics is told both.)
    title: AtomicU64,
    /// By kind: those that end in the submission with the mark, and later ones.
    waits: [[AtomicU64; 2]; KINDS],
    later: AtomicU64,
    spare: AtomicU64,
    /// Nanoseconds the queue stood at waits up to the title's mark, and beyond it by kind. Written by the clock's threads.
    stood: AtomicU64,
    beyond: [AtomicU64; KINDS],
}

static COUNTS: [Counts; 2] = [const {
    Counts {
        title: AtomicU64::new(0),
        waits: [const { [const { AtomicU64::new(0) }; 2] }; KINDS],
        later: AtomicU64::new(0),
        spare: AtomicU64::new(0),
        stood: AtomicU64::new(0),
        beyond: [const { AtomicU64::new(0) }; KINDS],
    }
}; 2];

/// A wait was put on host queue `queue`: the title's (`None`) or one beyond its mark.
pub(super) fn waited(queue: usize, beyond: Option<Beyond>) {
    let counts = &COUNTS[queue];
    let Some(b) = beyond else {
        counts.title.fetch_add(1, Relaxed);
        return;
    };
    counts.waits[b.kind][usize::from(b.later != 0)].fetch_add(1, Relaxed);
    if b.later != 0 {
        counts.later.fetch_add(b.later, Relaxed);
    }
    if b.spare {
        counts.spare.fetch_add(1, Relaxed);
    }
}

/// A wait the card's clock follows ([`card_clock_held`]): what was signalled to the queue before it, the value of the
/// other queue it is for and the title's mark below that (0: none, or a wait of its own was put for it).
pub(super) struct Watched {
    pub(super) before: u64,
    pub(super) value: u64,
    pub(super) mark: u64,
    pub(super) beyond: Option<Beyond>,
}

impl Watched {
    /// The queue `queue` stands at it now. Returns once the other has `reached` its value.
    pub(super) fn stand(&self, queue: usize, reached: impl Fn(u64)) {
        let from = std::time::Instant::now();
        if self.mark != 0 {
            reached(self.mark);
        }
        let mark = from.elapsed();
        reached(self.value);
        let all = from.elapsed();
        let counts = &COUNTS[queue];
        let add = |to: &AtomicU64, time: std::time::Duration| {
            to.fetch_add(time.as_nanos() as u64, Relaxed)
        };
        match self.beyond {
            None => add(&counts.stood, all),
            Some(b) => {
                if self.mark != 0 {
                    add(&counts.stood, mark);
                    add(&counts.beyond[b.kind], all - mark)
                } else {
                    add(&counts.beyond[b.kind], all)
                }
            }
        };
    }
}

fn told(queue: usize, frames: f64, timed: bool) -> Option<String> {
    let counts = &COUNTS[queue];
    let take = |c: &AtomicU64| c.swap(0, Relaxed);
    let title = take(&counts.title);
    let waits = counts.waits.each_ref().map(|k| k.each_ref().map(take));
    let (later_by, spare, stood) = (
        take(&counts.later),
        take(&counts.spare),
        take(&counts.stood),
    );
    let beyond = counts.beyond.each_ref().map(take);
    let shared: [u64; 2] = std::array::from_fn(|end| waits[..SENDS].iter().map(|k| k[end]).sum());
    let all = waits.iter().flatten().sum::<u64>();
    if title + all == 0 {
        return None;
    }
    let per = |n: u64| n as f64 / frames;
    let ms = |ns: u64| {
        if timed {
            format!(" ({:.3} ms)", ns as f64 / 1e6 / frames)
        } else {
            String::new()
        }
    };
    let kinds: Vec<String> = (0..KINDS)
        .filter(|&k| waits[k] != [0; 2] || beyond[k] != 0)
        .map(|k| {
            format!(
                "{:.2}{} {}",
                per(waits[k].iter().sum()),
                ms(beyond[k]),
                NAMES[k]
            )
        })
        .collect();
    Some(format!(
        "{}: {:.2}{} the title's own, {:.2}{} beyond its mark, for: {}. Of those for what lists share {:.2} end in the \
         submission with the mark and {:.2} later, by {:.1} submissions on average. {:.2} would not be there if compares \
         waited only for one of the same copy",
        crate::queues::name(queue),
        per(title),
        ms(stood),
        per(all),
        ms(beyond.iter().sum()),
        if kinds.is_empty() {
            "nothing".into()
        } else {
            kinds.join(", ")
        },
        per(shared[0]),
        per(shared[1]),
        later_by as f64 / shared[1].max(1) as f64,
        per(spare),
    ))
}

/// Beside the frame line.
pub(super) fn report(frames: f64) {
    if frames <= 0.0 {
        return;
    }
    let timed = Host::card_clock_held_enabled();
    let queues: Vec<String> = [crate::queues::GRAPHICS, crate::queues::COMPUTE]
        .into_iter()
        .filter_map(|q| told(q, frames, timed))
        .collect();
    if !queues.is_empty() {
        tracing::info!(
            "waits of one host queue for the other, a frame ({}): {}",
            if timed {
                "with how long the queue stood"
            } else {
                "times with BUNT_CARD_CLOCK=1"
            },
            queues.join("; ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queues::{COMPUTE, GRAPHICS};

    type Ranges = Vec<(usize, usize)>;

    /// The rule as it was before anything was noted of it.
    fn as_before(a: &Touch, b: &Touch) -> bool {
        let textures = a.textures.iter().any(|(k, u)| {
            b.textures
                .get(k)
                .is_some_and(|v| u.write || v.write || u.bracket || v.bracket)
        });
        let one_way = |x: &Touch, y: &Touch| {
            let met = |of: &FastMap<usize, Ranges>, k: &usize, w: &Ranges| {
                of.get(k).is_some_and(|r| ranges_meet(r, w))
            };
            x.writes.iter().any(|(k, w)| {
                met(&y.reads, k, w)
                    || met(&y.writes, k, w)
                    || met(&y.steps, k, w)
                    || y.card.contains(k)
                    || y.fills.contains(k)
            }) || x.fills.iter().any(|k| y.card.contains(k))
        };
        textures || one_way(a, b) || one_way(b, a) || (!a.card.is_empty() && !b.card.is_empty())
    }

    #[test]
    fn the_order_is_the_same_as_before_and_each_has_a_reason() {
        let mut lot = 11u64;
        let mut draw = |of: u64| {
            lot = lot
                .wrapping_mul(0x5851_f42d_4c95_7f2d)
                .wrapping_add(0x1405_7b7e_f767_814f);
            (lot >> 33) % of
        };
        let mut seen = [0; 6];
        for _ in 0..20_000 {
            let mut touch = || {
                let mut t = Touch::default();
                for _ in 0..draw(4) {
                    let key = draw(4) as usize;
                    let at = draw(4) as usize * 0x100;
                    let range = vec![(at, at + 0x100)];
                    match draw(8) {
                        0 => drop(t.textures.insert(
                            key,
                            TexUse {
                                write: true,
                                bracket: false,
                            },
                        )),
                        1 => drop(t.textures.insert(
                            key,
                            TexUse {
                                write: false,
                                bracket: draw(3) == 0,
                            },
                        )),
                        2 => drop(t.reads.insert(key, range)),
                        3 => drop(t.writes.insert(key, range)),
                        4 => drop(t.steps.insert(key, range)),
                        5 => drop(t.fills.insert(key)),
                        _ => {
                            t.writes.insert(key, range);
                            t.card.insert(key);
                        }
                    }
                }
                t
            };
            let (a, b) = (touch(), touch());
            let s = meet(&a, &b);
            assert_eq!(s.order, as_before(&a, &b));
            assert_eq!(s.order, s.why != 0);
            assert_eq!(
                (s.textures, s.ranges),
                (s.why & TEXTURE != 0, s.why & RANGE != 0)
            );
            seen[s.why.trailing_zeros().min(5) as usize] += 1;
        }
        assert!(seen.iter().all(|&n| n > 100), "{seen:?}");
    }

    fn writes(key: usize, at: usize) -> Touch {
        Touch {
            writes: [(key, vec![(at, at + 0x100)])].into_iter().collect(),
            ..Touch::default()
        }
    }

    /// Stores into copy `key` at `at`, and what it stored is compared.
    fn compares(key: usize, at: usize) -> Touch {
        Touch {
            card: [key].into_iter().collect(),
            ..writes(key, at)
        }
    }

    fn draws_into(texture: usize) -> Touch {
        let textures = [(
            texture,
            TexUse {
                write: true,
                bracket: false,
            },
        )]
        .into_iter()
        .collect();
        Touch {
            textures,
            ..Touch::default()
        }
    }

    fn sent(from: u64, touch: Touch) -> Touch {
        Touch { from, ..touch }
    }

    #[test]
    fn a_wait_is_told_by_what_is_shared_and_where_the_titles_mark_is() {
        // Flights of the other queue that end at 10, 20 and 30.
        let ask = |mine: &Touch, theirs: [Touch; 3], waited: u64, floor: u64| {
            let theirs = [(10, 0), (20, 10), (30, 20)]
                .into_iter()
                .zip(theirs)
                .map(|((to, from), t)| (to, sent(from, t)));
            let theirs: Vec<_> = theirs.collect();
            let flights: Vec<_> = theirs
                .iter()
                .filter(|f| f.0 > floor)
                .map(|f| (f.0, Some(&f.1)))
                .collect();
            let (value, _, beyond) = across(GRAPHICS, mine, &flights, waited, floor);
            (value, beyond)
        };
        let nothing = Touch::default;
        let some = |kind: u8, later, spare| {
            Some(Beyond {
                kind: kind.trailing_zeros() as usize,
                later,
                spare,
            })
        };
        // The mark is at 5, inside the first. That one or the third shares a texture.
        assert_eq!(
            ask(&draws_into(1), [draws_into(1), nothing(), nothing()], 5, 5),
            (10, some(TEXTURE, 0, false))
        );
        assert_eq!(
            ask(&draws_into(1), [nothing(), nothing(), draws_into(1)], 5, 5),
            (30, some(TEXTURE, 2, false))
        );
        assert_eq!(
            ask(&draws_into(1), [draws_into(2), nothing(), nothing()], 5, 5),
            (0, None)
        );
        // At the end of the first, the second is one later.
        assert_eq!(
            ask(&writes(1, 0), [nothing(), writes(1, 0), nothing()], 10, 10),
            (20, some(RANGE, 1, false))
        );
        // Compares: elsewhere in the same copy, and of different ones alone.
        assert_eq!(
            ask(
                &writes(1, 0),
                [compares(1, 0x800), nothing(), nothing()],
                5,
                5
            ),
            (10, some(SAME_COMPARE, 0, false))
        );
        assert_eq!(
            ask(
                &compares(1, 0),
                [compares(2, 0), nothing(), nothing()],
                5,
                5
            ),
            (10, some(ANY_COMPARE, 0, true))
        );
        // Without those it would still wait for the first, unless the queue does that already.
        let theirs = || [compares(1, 0), nothing(), compares(2, 0)];
        assert_eq!(
            ask(&compares(1, 0), theirs(), 5, 5),
            (30, some(ANY_COMPARE, 2, false))
        );
        assert_eq!(
            ask(&compares(1, 0), theirs(), 10, 5),
            (30, some(ANY_COMPARE, 2, true))
        );
        // One whose uses are not known counts as needed.
        let unknown = across(GRAPHICS, &nothing(), &[(10, None)], 5, 5);
        assert_eq!((unknown.0, unknown.2), (10, some(OWN, 1, false)));
    }

    fn counted(queue: usize) -> (u64, [[u64; 2]; KINDS], [u64; 2]) {
        let c = &COUNTS[queue];
        let take = |c: &AtomicU64| c.swap(0, Relaxed);
        (
            take(&c.title),
            c.waits.each_ref().map(|k| k.each_ref().map(take)),
            [take(&c.later), take(&c.spare)],
        )
    }

    /// The queues are told the same waits as ever, and each is counted once.
    #[test]
    fn a_wait_put_on_a_queue_is_counted_and_one_it_has_is_not() {
        if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
            return;
        }
        let host = stand_in::install();
        let fly = |queue: usize, fence: u64, touch: Touch| {
            let mut flight = stand_in::flight(queue, fence, &[]);
            let Late::Run(f) = &mut flight else {
                unreachable!()
            };
            f.touch = Some(Box::new(touch));
            line().line.push(flight);
            host.signalled[queue].store(fence, Ordering::Release);
        };
        let waited = |queue: usize| host.waited.lock().unwrap()[queue];
        let one = |kind: u8, end: usize| {
            let mut waits = [[0; 2]; KINDS];
            waits[kind.trailing_zeros() as usize][end] = 1;
            waits
        };
        fly(COMPUTE, 4, sent(1, compares(1, 0)));
        fly(COMPUTE, 6, sent(4, compares(2, 0)));
        // The title's mark is at 3, inside the first. Then ours for the second, which is a compare of another copy.
        assert!(host.order(GRAPHICS, 3, crate::queues::WHY_TITLE));
        host.graphics_lists(&compares(3, 0), 3);
        assert_eq!(waited(GRAPHICS), 6);
        assert_eq!(counted(GRAPHICS), (1, one(ANY_COMPARE, 1), [1, 1]));
        // It waits for all that by now.
        host.graphics_lists(&compares(1, 0), 3);
        assert_eq!(counted(GRAPHICS), (0, [[0; 2]; KINDS], [0; 2]));

        // Compute is told one wait, for the furthest: ours, or the title's own.
        fly(GRAPHICS, 8, sent(2, draws_into(1)));
        host.compute_lists(&draws_into(1), 5, 5, false);
        assert_eq!(
            (waited(COMPUTE), counted(COMPUTE)),
            (8, (0, one(TEXTURE, 0), [0; 2]))
        );
        fly(GRAPHICS, 12, sent(8, Touch::default()));
        host.compute_lists(&draws_into(1), 12, 12, false);
        assert_eq!(
            (waited(COMPUTE), counted(COMPUTE)),
            (12, (1, [[0; 2]; KINDS], [0; 2]))
        );
        // One for a send of ours is neither, also where they share something further back.
        let sends = (0, one(1 << SENDS, 0), [0; 2]);
        fly(GRAPHICS, 15, sent(12, draws_into(1)));
        fly(GRAPHICS, 18, sent(15, Touch::default()));
        host.sends_at.store(18, Ordering::Release);
        host.compute_lists(&draws_into(1), 12, 12, false);
        assert_eq!((waited(COMPUTE), counted(COMPUTE)), (18, sends));
        fly(GRAPHICS, 21, sent(18, Touch::default()));
        assert!(host.order(COMPUTE, 21, crate::queues::WHY_SEND));
        assert_eq!(counted(COMPUTE), sends);
    }

    #[test]
    fn the_time_at_a_wait_is_parted_at_the_titles_mark() {
        let nap = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        let texture = Some(Beyond {
            kind: 0,
            later: 0,
            spare: false,
        });
        let stood = |mark, beyond| {
            Watched {
                before: 0,
                value: 9,
                mark,
                beyond,
            }
            .stand(COMPUTE, |value| nap(if value == 9 { 10 } else { 30 }));
            [&COUNTS[COMPUTE].stood, &COUNTS[COMPUTE].beyond[0]]
                .map(|c| c.swap(0, Relaxed) / 1_000_000)
        };
        let [title, ours] = stood(5, texture);
        assert!(title >= 30 && (10..30).contains(&ours), "{title} {ours}");
        let [title, ours] = stood(0, texture);
        assert!(title == 0 && ours >= 10, "{title} {ours}");
        let [title, ours] = stood(0, None);
        assert!(title >= 10 && ours == 0, "{title} {ours}");
    }

    #[test]
    fn the_line_says_how_many_and_why() {
        let queue = GRAPHICS;
        (0..4).for_each(|_| super::waited(queue, None));
        let wait = |kind: u8, later, spare| {
            super::waited(
                queue,
                Some(Beyond {
                    kind: kind.trailing_zeros() as usize,
                    later,
                    spare,
                }),
            )
        };
        wait(TEXTURE, 0, false);
        wait(ANY_COMPARE, 1, true);
        wait(ANY_COMPARE, 4, true);
        super::waited(queue, Some(OTHER));
        COUNTS[queue].beyond[4].store(3_000_000, Relaxed);
        COUNTS[queue].stood.store(500_000, Relaxed);
        assert_eq!(
            told(queue, 2.0, true).unwrap(),
            "graphics: 2.00 (0.250 ms) the title's own, 2.00 (1.500 ms) beyond its mark, for: 0.50 (0.000 ms) a texture, 1.00 \
             (1.500 ms) compares of different copies alone, 0.50 (0.000 ms) sends of ours, a setup list or what cannot be \
             told. Of those for what lists share 0.50 end in the submission with the mark and 1.00 later, by 2.5 submissions \
             on average. 1.00 would not be there if compares waited only for one of the same copy"
        );
        assert_eq!(told(queue, 2.0, true), None);
    }
}
