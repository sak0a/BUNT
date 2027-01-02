use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
fn check(
    sources: &[(usize, usize, Vec<(usize, usize)>)],
    cap: u32,
) -> (usize, usize, usize, usize) {
    let mut ranges = Vec::new();
    let mut at = 7u32;
    let mut old = Vec::new();
    let mut sizes = Vec::new();
    for (id, (start, size, spans)) in sources.iter().enumerate() {
        let shadow = Arc::new(id);
        sizes.push((*start, *size));
        let mut last = 0;
        for &(from, to) in spans {
            assert!(last <= from && from < to && to <= *size);
            last = to;
            let span = card_span_of(*start, from, to);
            let compared = at + span.pieces <= cap;
            ranges.push(CardRange {
                shadow: shadow.clone(),
                declared: (from, to),
                span,
                at,
                compared,
                groups: span.pieces,
            });
            old.push((id, from, to, span, at, compared));
            if compared {
                at += span.pieces
            }
        }
    }
    share_card_pieces(&mut ranges);
    let mut expected = BTreeSet::new();
    let mut dispatch = BTreeMap::new();
    let mut got = BTreeSet::new();
    let mut slices = 0;
    let mut reference = Vec::new();
    let mut actual = Vec::new();
    let all = old.iter().all(|r| r.5);
    for (r, &(id, from, to, span, a, compared)) in ranges.iter().zip(&old) {
        assert_eq!(
            (*r.shadow, r.declared, r.span, r.compared),
            (id, (from, to), span, compared)
        );
        if !all {
            assert_eq!((r.at, r.groups), (a, span.pieces));
        }
        if !compared {
            continue;
        }
        for p in 0..span.pieces {
            expected.insert((id, span.first + p));
            slices += 1;
        }
        for g in 0..r.groups {
            let piece = span.first + g;
            assert!(r.at + g >= 7 && r.at + g < at);
            assert!(
                dispatch
                    .insert(r.at + g, (id, piece, inflight_piece_from(&span, g)))
                    .is_none()
            );
            assert!(got.insert((id, piece)) || !all);
        }
    }
    assert_eq!(expected, got);
    for (r, &(id, from, to, span, _, compared)) in ranges.iter().zip(&old) {
        if !compared {
            continue;
        }
        let (start, size) = sizes[id];
        for p in 0..r.span.pieces {
            let (who, piece, aligned) = dispatch[&(r.at + p)];
            assert_eq!(
                (who, piece, aligned),
                (id, span.first + p, inflight_piece_from(&span, p))
            );
            let (lo, hi) = card_piece_of(start, size, &r.span, p);
            let lower = ((start + from) / PIECE + p as usize) * PIECE;
            let begin = lower.max(start + from) - start;
            let end = (lower + PIECE).min(start + to) - start;
            assert_eq!((lo, hi), (begin, end));
            assert!(lo >= aligned && lo < hi && hi - aligned <= 65552);
            // Representative changed piece and unchanged piece outcomes.
            for pattern in 0..3 {
                let changed = |k: usize, n: u32| match pattern {
                    0 => true,
                    1 => false,
                    _ => (k + n as usize) % 3 == 1,
                };
                if changed(id, span.first + p) {
                    reference.push((id, begin, end, pattern));
                }
                if changed(who, piece) {
                    actual.push((who, lo, hi, pattern));
                }
            }
            let ticket = u32::MAX.wrapping_sub((r.at + p) % 31);
            let floor = u32::MAX - 30;
            let mark = inflight_raise(floor, ticket);
            assert_eq!(inflight_raise(mark, ticket), mark);
        }
    }
    assert_eq!(reference, actual);
    (
        old.iter().filter(|r| r.5).count(),
        ranges.iter().filter(|r| r.compared && r.groups > 0).count(),
        slices,
        dispatch.len(),
    )
}
fn main() {
    let dense: Vec<_> = (0..128).map(|p| (p * 512, p * 512 + 16)).collect();
    let dense_case = (0usize, PIECE, dense);
    assert_eq!(check(&[dense_case.clone()], u32::MAX), (128, 1, 128, 1));
    assert_eq!(
        check(&[dense_case.clone(), dense_case.clone()], u32::MAX),
        (256, 2, 256, 2)
    );
    assert_eq!(check(&[dense_case], 15), (8, 8, 8, 8));
    let many: Vec<_> = (0..128)
        .map(|p| (p * 2 * PIECE, p * 2 * PIECE + 16))
        .collect();
    assert_eq!(
        check(&[(0, 256 * PIECE, many)], u32::MAX),
        (128, 128, 128, 128)
    );
    for skew in [0, 1, 15, 16, 63, 511, 65520, 65534, 65535] {
        check(
            &[(
                skew,
                3 * PIECE,
                vec![
                    (0, 1),
                    (3, 7),
                    (8, PIECE),
                    (PIECE + 1, PIECE + 4),
                    (2 * PIECE + 1, 3 * PIECE),
                ],
            )],
            u32::MAX,
        );
    }
    let mut rng = 371u64;
    let mut roll = |n: usize| {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        (rng >> 24) as usize % n
    };
    for k in 0..10000 {
        let mut v = vec![];
        for _ in 0..roll(4) + 1 {
            let skew = roll(2 * PIECE);
            let mut r = vec![];
            let mut pos = 0;
            for _ in 0..roll(20) + 1 {
                let begin = pos + 1 + roll(2 * PIECE);
                pos = begin + roll(3 * PIECE) + 1;
                r.push((begin, pos));
            }
            v.push((skew, pos + roll(PIECE), r));
        }
        check(
            &v,
            if k % 2 == 0 {
                u32::MAX
            } else {
                roll(90) as u32
            },
        );
    }
    println!(
        "PASS 10000 random plans, 9 boundary skews, hard capacity, distinct owners, sparse controls. 128 isolated writes inside one piece collapse 128 -> 1 groups. No timing."
    );
}
