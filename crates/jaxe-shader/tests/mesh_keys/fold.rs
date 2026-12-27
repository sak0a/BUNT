//! Small exact integer folds on the fused test arm. Run the same shared
//! cleanup on an ordinary mesh so that key overhead remains attributable.
use super::*;

// All keys, including zero, are in [0, 0x3f800000]. Their difference fits
// signed i32 with room to spare. Adding flat * 2^31 modulo 2^32 toggles the
// sign bit on odd owners. A strict signed positive test then chooses opposite
// orders on adjacent owners. Equal keys produce 0 or INT_MIN, both rejected.
// The caller still checks both triangles and rejects either zero key.
pub(super) fn out_of_order(m: &mut Module, flat: V, a: V, b: V, reverse: bool) -> V {
    let (a, b) = if reverse { (b, a) } else { (a, b) };
    let delta = m.bin(0, Bin::Sub, a, b);
    let sign = m.i32(1 << 31);
    let toggled = lanes::op(m, 49, &[flat, sign, delta]);
    let zero = m.i32(0);
    m.cmp(0, pred::SLT, zero, toggled)
}

// ((flat >> r) << (r+s)) >> s leaves only bits [r,32-s).
// inspect() proved flat < n and n is a power of two. This is a property
// of the emitted integer expression, independent of hardware wave layout.
fn field_mask(m: &Module, v: V, flat: V, n: u32) -> Option<u32> {
    let &Op::Bin(Bin::LShr, left, s) = m.op_of(v)? else {
        return None;
    };
    let &Op::Bin(Bin::Shl, right, sum) = m.op_of(left)? else {
        return None;
    };
    let &Op::Bin(Bin::LShr, input, r) = m.op_of(right)? else {
        return None;
    };
    let r = m.int_k(r)?.1;
    let s = m.int_k(s)?.1;
    if input != flat || r >= 32 || s >= 32 || r + s >= 32 || m.int_k(sum)?.1 != r + s {
        return None;
    }
    Some((n - 1) & (u32::MAX << r) & (u32::MAX >> s))
}

// x | x<<10 | x<<20 is x * 0x100401 if no fields overlap. The addition
// still wraps once across the entire word, including carries into flags.
fn repeated(m: &Module, v: V) -> Option<V> {
    let &Op::Bin(Bin::Or, hi, pair) = m.op_of(v)? else {
        return None;
    };
    let &Op::Bin(Bin::Or, mid, x) = m.op_of(pair)? else {
        return None;
    };
    let shifted = |v, shift| {
        matches!(m.op_of(v), Some(&Op::Bin(Bin::Shl, a, b))
            if a == x && m.int_k(b) == Some((32,shift)))
    };
    (shifted(mid, 10) && shifted(hi, 20) && m.unsigned_max(x, 32, 6) < 1024).then_some(x)
}

pub(super) fn simplify(m: &mut Module, flat: V, n: u32) {
    let mut replace = vec![None; m.insts.len()];
    for id in m.blocks[0].body.clone() {
        let v = V::Inst(id);
        if m.int_bits(m.type_of(v)) != Some(32) {
            continue;
        }
        let i = id as usize;
        if let Some(mask) = field_mask(m, v, flat, n) {
            m.insts[i].op = Op::Bin(Bin::And, flat, m.i32(mask));
        } else if let Op::Bin(Bin::Add, addend, value) = m.insts[i].op
            && let Some(x) = repeated(m, value)
        {
            let k = m.i32(0x10_0401);
            m.insts[i].op = lanes::integer_call(m, 49, &[x, k, addend]);
        } else if let Some(bits) = m.unary_arg(v, "dx.op.unaryBits.i32", 31)
            && let Some(x) = m.countbits_clamp(bits)
            && m.unsigned_max(x, 32, 6) <= 32
        {
            // Reuse the production IDIOMS matcher. Some optimization
            // profiles already perform this fold before the hook runs.
            replace[i] = Some(x);
        }
    }
    m.rewrite_values(&replace);
    m.drop_dead();
}

#[test]
fn requires_integer_proofs() {
    let mut m = Module::default();
    assert_eq!(m.new_block(), 0);
    let zero = m.i32(0);
    let flat = m.bin(0, Bin::Add, zero, zero);
    let hi = imm(&mut m, Bin::LShr, flat, 5);
    for (a, b, expected) in [
        (24, 19, Some(96)),
        (24, 18, None),
        (32, 27, None),
        (24, 32, None),
    ] {
        let middle = imm(&mut m, Bin::Shl, hi, a);
        let x = imm(&mut m, Bin::LShr, middle, b);
        assert_eq!(field_mask(&m, x, flat, 128), expected);
        assert_eq!(field_mask(&m, x, zero, 128), None);
    }
    for (limit, shift, accepted) in [(1023, 20, true), (1024, 20, false), (1023, 19, false)] {
        let x = m.i32(limit);
        let mid = imm(&mut m, Bin::Shl, x, 10);
        let high = imm(&mut m, Bin::Shl, x, shift);
        let pair = m.bin(0, Bin::Or, mid, x);
        let all = m.bin(0, Bin::Or, high, pair);
        assert_eq!(repeated(&m, all), accepted.then_some(x));
        let other = m.bin(0, Bin::Or, high, mid);
        assert_eq!(repeated(&m, other), None);
    }
}
