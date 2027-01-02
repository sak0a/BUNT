use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
const PIECE: usize = 65536;
const INFLIGHT_SLOT: u64 = 65552;
const INFLIGHT_NONE: u32 = u32::MAX;
static INFLIGHT_STATS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static COPY_BACK: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
struct CardPlan {
    ranges: Vec<CardRange>,
    sent_as: u64,
    inflight: bool,
    inflight_landed: u32,
}
struct CardInflight {
    table: ((), usize),
    fetched: ((), usize, u32),
    landed: u32,
    brought: Vec<(Arc<shadow::Shadow>, usize, usize, u64)>,
}
struct CardWork {
    differs: ((), usize, u64),
    inflight: Option<CardInflight>,
}
static CARD_WORK: Mutex<Option<CardWork>> = Mutex::new(None);
mod shadow {
    use super::*;
    pub struct Shadow {
        pub id: u8,
        pub skew: usize,
        pub received: Mutex<Vec<(usize, u64, Vec<u8>)>>,
    }
    impl Shadow {
        pub fn card_piece(&self, s: &CardSpan, p: u32) -> (usize, usize) {
            card_piece_of(self.skew, 3 * PIECE, s, p)
        }
        pub fn card_merge_relay(
            &self,
            lo: usize,
            gpu: &[u8],
            after: u64,
            _: &mut Vec<u8>,
        ) -> usize {
            self.received
                .lock()
                .unwrap()
                .push((lo, after, gpu.to_vec()));
            gpu.len()
        }
    }
    pub fn relay_fetched(_: u64) {}
    pub static CARD_STATS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
    // REPLACE_OUTSIDE
}
struct Host;
impl Host {
    // REPLACE_RELAY
}
fn value(owner: u8, send: u64, offset: usize) -> u8 {
    ((owner as usize * 57 + send as usize * 11 + offset) % 251) as u8
}
fn simulate(skew: usize, floor: u32, slots: u32, mask: u8, reverse: bool) -> bool {
    let new = |id| {
        Arc::new(shadow::Shadow {
            id,
            skew,
            received: Mutex::new(vec![]),
        })
    };
    let owners = [new(0), new(1)];
    let windows = [
        (0, 7),
        (18, 72),
        (92, 156),
        (PIECE - 6, PIECE + 64),
        (PIECE + 67, PIECE + 74),
    ];
    let mut plans = vec![];
    let mut count = 3u32;
    for send in [10u64, 11] {
        let mut ranges = vec![];
        for s in &owners {
            for (lo, hi) in windows {
                let span = card_span_of(skew, lo, hi);
                ranges.push(CardRange {
                    shadow: s.clone(),
                    declared: (lo, hi),
                    span,
                    at: count,
                    compared: true,
                    groups: span.pieces,
                });
                count += span.pieces;
            }
        }
        share_card_pieces(&mut ranges);
        for (i, range) in ranges.iter().enumerate() {
            assert_eq!(range.declared, windows[i % windows.len()]);
        }
        plans.push(CardPlan {
            sent_as: send,
            ranges,
            inflight: true,
            inflight_landed: floor,
        });
    }
    // Poison all holes left by compacted runs, including gaps to the next plan.
    let mut flags = vec![0x1u32; count as usize];
    let mut table = vec![floor.wrapping_add(1000); count as usize + 1];
    let mut data = vec![255u8; INFLIGHT_SLOT as usize * slots as usize];
    let mut counter = floor;
    let mut expected_floor = floor;
    let mut valid = true;
    let changed =
        |s: u8, send: u64, p: usize| (mask >> ((s as usize + send as usize + p) % 5)) & 1 != 0;
    for plan in &plans {
        let mut work = vec![];
        for r in &plan.ranges {
            for p in 0..r.groups {
                work.push((r, p));
            }
        }
        if reverse {
            work.reverse();
        }
        for (r, p) in work {
            let i = (r.at + p) as usize;
            let piece = (r.span.first + p) as usize;
            let dirty = changed(r.shadow.id, plan.sent_as, piece);
            flags[i] = dirty as u32;
            table[i + 1] = INFLIGHT_NONE;
            if dirty {
                let k = counter;
                counter = counter.wrapping_add(1);
                table[i + 1] = k;
                if k != INFLIGHT_NONE {
                    expected_floor = k.wrapping_add(1);
                }
                if k == INFLIGHT_NONE || k.wrapping_sub(floor) >= slots {
                    valid = false;
                    continue;
                }
                let start = (piece * PIECE).saturating_sub(skew) & !15;
                let end = (((piece + 1) * PIECE - skew + 15) & !15).min(3 * PIECE);
                let target = (k % slots) as usize * INFLIGHT_SLOT as usize;
                for off in start..end {
                    data[target + off - start] = value(r.shadow.id, plan.sent_as, off);
                }
            }
        }
    }
    let inflight = CardInflight {
        table: ((), table.as_ptr() as usize),
        fetched: ((), data.as_ptr() as usize, slots),
        landed: floor,
        brought: vec![(owners[1].clone(), 21, 40, 10)],
    };
    *CARD_WORK.lock().unwrap() = Some(CardWork {
        differs: ((), flags.as_ptr() as usize, count as u64 * 4),
        inflight: Some(inflight),
    });
    let refs: Vec<_> = plans.iter().collect();
    assert_eq!(Host.relay_card_inflight(&refs), valid);
    for o in owners {
        let mut seen = vec![];
        for (lo, send, bytes) in o.received.lock().unwrap().iter() {
            for (j, &v) in bytes.iter().enumerate() {
                assert_eq!(v, value(o.id, *send, *lo + j));
                seen.push((*send, *lo + j));
            }
        }
        let mut expected = vec![];
        if valid {
            for send in [10u64, 11] {
                for (lo, hi) in windows {
                    for i in lo..hi {
                        if changed(o.id, send, (skew + i) / PIECE)
                            && !(send == 10 && o.id == 1 && (21..40).contains(&i))
                        {
                            expected.push((send, i));
                        }
                    }
                }
            }
        }
        assert_eq!(seen, expected);
    }
    inflight_tickets_landed(&refs);
    let landed = CARD_WORK.lock().unwrap().take().unwrap().inflight.unwrap();
    assert_eq!(landed.landed, expected_floor);
    assert!(landed.brought.is_empty());
    valid
}
fn main() {
    let mut result = [0usize; 2];
    for skew in [0, 1, 7, 65535] {
        for floor in [0, 42, u32::MAX - 2, u32::MAX, u32::MAX - 7] {
            for slots in [1, 4, 16] {
                for mask in [0, 3, 7, 31] {
                    for reverse in [false, true] {
                        result[simulate(skew, floor, slots, mask, reverse) as usize] += 1;
                    }
                }
            }
        }
    }
    assert_eq!(result, [274, 206]);
    println!(
        "PASS {} fallback without partial merge, {} exact landing checks",
        result[0], result[1]
    );
}
