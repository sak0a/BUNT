//! Fuse the packed export guard and use integer DXIL operations, without
//! assuming that adjacent group threads occupy adjacent hardware lanes.
use super::*;

pub(super) struct Word {
    value: V,
    reject_mask: u32,
}

// inspect() already proved one straight-line block, return, and owned emit.
// Require the entire 15-operation guard immediately before that final emit.
// Thus no retained instruction can use a removed SSA definition. Never edit
// on a partial match, and derive the edge policy from the actual masks.
pub(super) fn take_suffix(m: &mut Module, corners: [V; 3], n: u32, emit: u32) -> Option<Word> {
    let body = &m.blocks[0].body;
    let cut = body.len().checked_sub(16)?;
    if body.last() != Some(&emit) || !matches!(n, 32 | 64 | 128) {
        return None;
    }
    let mut ops = body[cut..body.len() - 1]
        .iter()
        .map(|&id| (V::Inst(id), m.insts[id as usize].op.clone()));
    let (mut reject, Op::Cmp(pred::SLT, value, zero)) = ops.next()? else {
        return None;
    };
    if m.int_value(zero) != Some(0) {
        return None;
    }
    let mut fields = [value; 3];
    let mut mask = None;
    for (i, field) in fields.iter_mut().enumerate() {
        let source = if i == 0 {
            value
        } else {
            let (v, Op::Bin(Bin::LShr, from, shift)) = ops.next()? else {
                return None;
            };
            if from != value || m.int_value(shift) != Some(10 * i as i64) {
                return None;
            }
            v
        };
        let (x, Op::Bin(Bin::And, bits, k)) = ops.next()? else {
            return None;
        };
        let width_mask = m.int_value(k)?;
        if bits != source
            || !matches!(width_mask, 511 | 1023)
            || mask.is_some_and(|old| old != width_mask)
        {
            return None;
        }
        mask = Some(width_mask);
        let (bad, Op::Cmp(pred::IUGE, index, limit)) = ops.next()? else {
            return None;
        };
        let (combined, Op::Bin(Bin::Or, prior, added)) = ops.next()? else {
            return None;
        };
        if index != x || m.int_value(limit) != Some(i64::from(n)) || prior != reject || added != bad
        {
            return None;
        }
        *field = x;
        reject = combined;
    }
    for (expected, field) in corners.into_iter().zip(fields) {
        let (v, Op::Select(cond, invalid, valid)) = ops.next()? else {
            return None;
        };
        if expected != v || cond != reject || invalid != zero || valid != field {
            return None;
        }
    }
    // As in #31, n is a power of two: any high field bit means >= n.
    // Bit 31 kills the primitive; bit 30 and excluded edge flags are inert.
    let high = mask? as u32 & !(n - 1);
    let reject_mask = (1 << 31) | high | (high << 10) | (high << 20);
    m.blocks[0].body.truncate(cut);
    Some(Word { value, reject_mask })
}

impl Word {
    pub(super) fn decode(self, m: &mut Module, n: u32) -> ([V; 3], V) {
        let zero = m.i32(0);
        let high = imm(m, Bin::And, self.value, self.reject_mask);
        let ok = m.cmp(0, pred::EQ, high, zero);
        let word = m.select(0, ok, self.value, zero);
        let corners = [0, 10, 20].map(|offset| extract(m, word, n.trailing_zeros(), offset));
        (corners, word)
    }
}

pub(super) fn integer_call(m: &mut Module, code: u32, operands: &[V]) -> Op {
    let ty = m.int(32);
    let sig = m.func_ty(ty, vec![ty; operands.len() + 1]);
    let name = if code == 39 {
        "dx.op.binary.i32"
    } else {
        "dx.op.tertiary.i32"
    };
    let f = m.function(name, sig, Some(Attr::ReadNone), false);
    let mut args = vec![m.i32(code)];
    args.extend_from_slice(operands);
    let V::Func(f) = f else { unreachable!() };
    Op::Call(f, args)
}

pub(super) fn op(m: &mut Module, code: u32, operands: &[V]) -> V {
    let call = integer_call(m, code, operands);
    let ty = m.int(32);
    m.push(0, ty, call)
}

pub(super) fn max(m: &mut Module, a: V, b: V) -> V {
    op(m, 39, &[a, b]) // UMax
}

pub(super) fn extract(m: &mut Module, word: V, width: u32, offset: u32) -> V {
    let width = m.i32(width);
    let offset = m.i32(offset);
    op(m, 52, &[width, offset, word]) // Ubfe
}

pub(super) fn pack(m: &mut Module, a: V, b: V, c: V) -> V {
    // UMad on proven 7-bit fields. The sums have no carries across fields.
    let shift = m.i32(128);
    let bc = op(m, 49, &[c, shift, b]);
    op(m, 49, &[bc, shift, a])
}

#[test]
fn requires_exact_suffix() {
    for (n, mask) in [(32, 511), (64, 1023), (128, 511), (128, 1023)] {
        let mut m = Module::default();
        assert_eq!(m.new_block(), 0);
        let zero = m.i32(0);
        let limit = m.i32(n);
        let word = m.bin(0, Bin::Add, limit, limit);
        let mut bad = m.cmp(0, pred::SLT, word, zero);
        let mut fields = [word; 3];
        for (i, field) in fields.iter_mut().enumerate() {
            if i > 0 {
                *field = imm(&mut m, Bin::LShr, word, i as u32 * 10);
            }
            *field = imm(&mut m, Bin::And, *field, mask);
            let range = m.cmp(0, pred::IUGE, *field, limit);
            bad = m.bin(0, Bin::Or, bad, range);
        }
        let [a, b, c] = fields.map(|x| m.select(0, bad, zero, x));
        // Stand-in for the already inspected index export.
        let V::Inst(end) = m.bin(0, Bin::Add, a, b) else {
            unreachable!()
        };
        let before = m.blocks[0].body.clone();
        assert!(take_suffix(&mut m, [b, a, c], n, end).is_none());
        assert!(take_suffix(&mut m, [a, b, c], 96, end).is_none());
        let ten = m.i32(10);
        let other_mask = m.i32(mask ^ 512);
        for (offset, wrong) in [
            (0, Op::Cmp(pred::SLT, word, limit)),
            (1, Op::Bin(Bin::And, word, other_mask)),
            (2, Op::Cmp(pred::IUGE, fields[1], limit)),
            (3, Op::Bin(Bin::And, bad, bad)),
            (4, Op::Bin(Bin::LShr, limit, ten)),
            (8, Op::Bin(Bin::LShr, word, ten)),
            (14, Op::Select(bad, zero, fields[1])),
        ] {
            let id = before[1 + offset] as usize;
            let old = std::mem::replace(&mut m.insts[id].op, wrong);
            assert!(take_suffix(&mut m, [a, b, c], n, end).is_none());
            m.insts[id].op = old;
        }
        assert_eq!(m.blocks[0].body, before);
        let matched = take_suffix(&mut m, [a, b, c], n, end).unwrap();
        assert_eq!(m.blocks[0].body, before[..1]);
        assert_eq!(matched.value, word);
        for bit in 0..32 {
            let flag = 1 << bit;
            let invalid = bit == 31 || [0, 10, 20].into_iter().any(|k| (flag >> k) & mask >= n);
            assert_eq!(matched.reject_mask & flag != 0, invalid);
        }
    }
}
