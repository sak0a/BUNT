//! Alternative lowering of the exact same key and adjacent-pair exchange.
//! The original pass handles any tuple whose bounds we cannot prove here.
use super::*;

// The unsigned float encodings of 1/16 through 16/16 lie on a coarser
// integer lattice. In units of 2^20 above 0x3d800000 their offsets are
// 0,8,12,16,18,20,22,24..=32. Test bit 31 - offset. The two endpoints
// intentionally share bit 31. Reject all other bits and offsets separately.
const GRID: u32 = 0x8088_aaff;

// Three unsigned seven-bit fields at the source's ten-bit stride.
pub(super) const SHARED_MASK: u32 = 127 | (127 << 10) | (127 << 20);

pub(super) fn key(s: &mut Shader, position: [V; 4], fused: bool, fold: bool, share: bool) -> V {
    let m = &mut s.m;
    let [x, y, z, w] = position.map(|v| {
        // Inspect only the actual position operand. Do not look through
        // arithmetic, numeric conversions or other representations.
        if share
            && let V::Inst(id) = v
            && let Op::Cast(Cast::Bitcast, bits) = m.insts[id as usize].op
            && m.type_of(bits) == s.t.i32
        {
            return bits;
        }
        m.cast(0, Cast::Bitcast, v, s.t.i32)
    });
    let zero = m.i32(0);
    let abs_x = imm(m, Bin::And, x, 0x7fff_ffff);
    let abs_y = imm(m, Bin::And, y, 0x7fff_ffff);
    let xy = if fused {
        let edge = lanes::max(m, abs_x, abs_y);
        m.cmp(0, pred::IULE, edge, w)
    } else {
        let x_ok = m.cmp(0, pred::IULE, abs_x, w);
        let y_ok = m.cmp(0, pred::IULE, abs_y, w);
        m.bin(0, Bin::And, x_ok, y_ok)
    };

    // Subtraction wraps in i32. A valid bias has only bits 23 and 24
    // settable: w is exactly 1, 2, 4 or 8. For any accepted bias the
    // bounded offset below also implies 0 < z <= w, without wraparound.
    let bias = imm(m, Bin::Sub, w, 0x3f80_0000);
    let bad_w = imm(m, Bin::And, bias, !0x0180_0000);
    let depth = m.bin(0, Bin::Sub, z, bias);
    let tail = imm(m, Bin::And, depth, 0x000f_ffff);
    let bad = m.bin(0, Bin::Or, bad_w, tail);
    let fit = if fold {
        xy
    } else {
        let exact = m.cmp(0, pred::EQ, bad, zero);
        m.bin(0, Bin::And, xy, exact)
    };

    let offset = imm(m, Bin::Sub, depth, 0x3d80_0000);
    let end = m.i32(32 << 20);
    let bounded = m.cmp(0, pred::IULE, offset, end);
    let inside = m.bin(0, Bin::And, fit, bounded);
    let shift = if fused {
        lanes::extract(m, offset, 5, 20)
    } else {
        let row = imm(m, Bin::LShr, offset, 20);
        imm(m, Bin::And, row, 31)
    };
    let grid = m.i32(if share { GRID.reverse_bits() } else { GRID });
    let entry = if share {
        // Reversing all 32 bits turns the sign test into a direct Ubfe.
        // The five-bit index above maps the upper endpoint (32) to zero.
        let one = m.i32(1);
        lanes::op(m, 52, &[one, shift, grid])
    } else {
        m.bin(0, Bin::Shl, grid, shift)
    };
    let member = if fold {
        // The extracted bit is either zero or one. An unsigned value
        // is smaller exactly when that bit is one and bad is zero.
        let bit = if share {
            entry
        } else {
            imm(m, Bin::LShr, entry, 31)
        };
        m.cmp(0, pred::IULT, bad, bit)
    } else {
        m.cmp(0, pred::SLT, entry, zero)
    };
    let valid = m.bin(0, Bin::And, inside, member);
    m.select(0, valid, depth, zero)
}

// Recognize lower::emit_indices after the optimizer. A false OR means
// all its operands are false, so select(or(..., i >= N), 0, i) is in
// [0,N). Require the same SSA index. A different shape takes the old path.
pub(super) fn guarded(m: &Module, v: V, n: u32) -> bool {
    fn rejects(m: &Module, guard: V, index: V, n: u32, budget: u8) -> bool {
        let V::Inst(id) = guard else { return false };
        match m.insts[id as usize].op {
            Op::Cmp(pred::IUGE, i, limit) => i == index && m.int_value(limit) == Some(i64::from(n)),
            Op::Bin(Bin::Or, a, b) if budget > 0 => {
                rejects(m, a, index, n, budget - 1) || rejects(m, b, index, n, budget - 1)
            }
            _ => false,
        }
    }
    let V::Inst(id) = v else { return false };
    let Op::Select(guard, zero, index) = m.insts[id as usize].op else {
        return false;
    };
    m.int_value(zero) == Some(0) && rejects(m, guard, index, n, 3)
}

// All lookups are in bounds even for repeated own corners. A zero packed
// word still invalidates the triangle before its depth can affect a swap.
fn triangle(m: &mut Module, lds: V, indices: [V; 3]) -> (V, V, V) {
    let [a, b, c] = indices.map(|i| read(m, lds, i));
    let ab = m.cmp(0, pred::EQ, a, b);
    let ac = m.cmp(0, pred::EQ, a, c);
    (a, ab, ac)
}

pub(super) fn pair(
    m: &mut Module,
    lds: V,
    distinct: V,
    corners: [V; 3],
    other: V,
    fused: bool,
    share: bool,
) -> ([V; 3], V, V, V) {
    let (a, ay, az) = triangle(m, lds, corners);
    let first = all(m, &[distinct, ay, az]);
    // Both packings clear all bits beyond the last seven-bit field.
    let stride = if share { 10 } else { 7 };
    let x = imm(m, Bin::And, other, 127);
    let y = if fused {
        lanes::extract(m, other, 7, stride)
    } else {
        let y = imm(m, Bin::LShr, other, 7);
        imm(m, Bin::And, y, 127)
    };
    let z = imm(m, Bin::LShr, other, 2 * stride);
    let their = [x, y, z];
    if share {
        let (b, by, bz) = triangle(m, lds, their);
        let equal = all(m, &[first, by, bz]);
        // A nonzero pair of grid keys shares at least 0x3c000000.
        // That's greater than every legal packed word. Subtraction wraps
        // a rejected peer to UINT_MAX, and no unsigned value is < zero.
        let common = m.bin(0, Bin::And, a, b);
        let prior = imm(m, Bin::Sub, other, 1);
        let known = m.cmp(0, pred::IULT, prior, common);
        return (their, a, b, m.bin(0, Bin::And, equal, known));
    }
    let zero = m.i32(0);
    let nonzero = m.cmp(0, pred::NE, other, zero);
    let (b, by, bz) = triangle(m, lds, their);
    let second = all(m, &[nonzero, by, bz]);
    // Every positive key in [1/16,1] has common exponent bits set. Thus
    // a & b is nonzero iff neither of these two keys is the sentinel.
    let common = m.bin(0, Bin::And, a, b);
    let known = m.cmp(0, pred::NE, common, zero);
    (their, a, b, all(m, &[first, second, known]))
}

#[test]
fn share_contract() {
    for row in 0..=32 {
        let shift = row & 31;
        assert_eq!((GRID << shift) >> 31, (GRID.reverse_bits() >> shift) & 1);
    }
    for shift in [0, 10, 20] {
        for field in 0..1024 {
            let raw = (field << shift) | 0xc000_0000;
            assert_eq!(raw & SHARED_MASK, (field & 127) << shift);
        }
    }
    for i in 0..=16 {
        for j in 0..=16 {
            let common = (i as f32 / 16.).to_bits() & (j as f32 / 16.).to_bits();
            for other in [0, 1, SHARED_MASK] {
                assert_eq!(
                    other.wrapping_sub(1) < common,
                    other != 0 && i != 0 && j != 0
                );
            }
        }
    }
}

#[test]
fn requires_matching_bounds() {
    let mut m = Module::default();
    assert_eq!(m.new_block(), 0);
    let zero = m.i32(0);
    let limit = m.i32(64);
    let one = m.i32(1);
    let a = m.bin(0, Bin::Add, limit, one);
    let b = m.bin(0, Bin::Add, limit, one);
    let bad = m.cmp(0, pred::IUGE, a, limit);
    let unrelated = m.cmp(0, pred::NE, b, limit);
    let either = m.bin(0, Bin::Or, unrelated, bad);
    let guarded_a = m.select(0, either, zero, a);
    assert!(guarded(&m, guarded_a, 64));
    assert!(!guarded(&m, guarded_a, 32));
    let both = m.bin(0, Bin::And, unrelated, bad);
    let loose = m.cmp(0, pred::IUGT, a, limit);
    for index in [
        a,
        m.select(0, either, zero, b),
        m.select(0, either, limit, a),
        m.select(0, both, zero, a),
        m.select(0, loose, zero, a),
        m.select(0, unrelated, zero, a),
    ] {
        assert!(!guarded(&m, index, 64));
    }
}
