//! Test-only experiment. A shader alone cannot certify order-independent draw state.
//! No cache reads, host feedback or frame-to-frame reuse inside the pass.
use crate::emit::{bitcode::*, shader::Shader};
use std::cell::Cell;

#[path = "compact.rs"]
mod compact;
#[path = "fixture.rs"]
mod fixture;
#[path = "fold.rs"]
mod fold;
#[path = "lanes.rs"]
mod lanes;
#[path = "screen.rs"]
mod screen;

type Outcome = Result<(), &'static str>;
thread_local! {
    static SCREEN: Cell<bool> = const { Cell::new(false) };
    static REQUEST: Cell<Option<bool>> = const { Cell::new(None) };
    static STATUS: Cell<Option<Outcome>> = const { Cell::new(None) };
}

pub(crate) fn apply(s: &mut Shader) {
    if s.mesh.is_none() {
        return;
    }
    if SCREEN.get() {
        // translate() can retry different forms. Do not assign success
        // to an ambiguous translation with more than one finished mesh.
        let result = if STATUS.take().is_none() {
            inspect(s).map(|_| ())
        } else {
            Err("multiple mesh finalizations")
        };
        STATUS.set(Some(result));
    } else if let Some(reverse) = REQUEST.take() {
        let result = inspect(s).map(|site| exchange(s, site, reverse));
        STATUS.set(Some(result));
    } else if STATUS.get().is_some() {
        // A subsequent finalization before the caller consumes the outcome
        // makes attribution of the compiled candidate ambiguous.
        STATUS.set(Some(Err("multiple mesh finalizations")));
    }
}

struct Site {
    lanes: u32,
    flat: V,
    position: [V; 4],
    last_position: u32,
    emit: u32,
    corners: [V; 3],
}

// Complete the proof before allocating even a constant. One converged block,
// one vertex and one final primitive per thread, no shared state to alias.
fn inspect(s: &Shader) -> Result<Site, &'static str> {
    let mesh = s.mesh.ok_or("stage")?;
    let lanes = mesh.max_vertices;
    if mesh.topology != 2
        || !matches!(lanes, 32 | 64 | 128)
        || mesh.max_primitives != lanes
        || s.host_threads() != Some([lanes, 1, 1])
    {
        return Err("capacity");
    }
    if std::env::var("JAXE_MESH_COUNTS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("exact")) {
        return Err("exact");
    }
    let [p] = s.outputs.as_slice() else {
        return Err("signature");
    };
    if !s.prims.is_empty()
        || p.kind != 3
        || p.row != Some(0)
        || p.comp != 9
        || p.col != 0
        || p.cols != 4
        || p.usage != 15
        || p.half
    {
        return Err("signature");
    }
    let m = &s.m;
    if s.lds_dwords != 0 || !m.globals.is_empty() || m.fast.flags != 0 {
        return Err("module");
    }
    if s.entry != 0
        || m.blocks.len() != 1
        || !m.blocks[0].phis.is_empty()
        || !matches!(m.term(0), Some(Term::Ret))
    {
        return Err("control flow");
    }
    let mut flat = None;
    let mut counts = false;
    let mut cleared = false;
    let mut last = None;
    let mut xyzw = [None; 4];
    let mut last_position = None;
    let is = |v: &V, n| m.int_value(*v) == Some(n);
    for &id in &m.blocks[0].body {
        let op = &m.insts[id as usize].op;
        let Op::Call(f, args) = op else {
            if !matches!(
                op,
                Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..)
            ) {
                return Err("memory or phi");
            }
            continue;
        };
        match (m.funcs[*f as usize].name.as_str(), args.as_slice()) {
            ("dx.op.flattenedThreadIdInGroup.i32", [op]) if is(op, 96) && flat.is_none() => {
                flat = Some(V::Inst(id));
            }
            ("dx.op.setMeshOutputCounts", [op, v, p])
                if !counts && is(op, 168) && is(v, lanes.into()) && is(p, lanes.into()) =>
            {
                counts = true
            }
            ("dx.op.emitIndices", [op, slot, a, b, c])
                if counts && is(op, 169) && flat == Some(*slot) && last.is_none() =>
            {
                if !cleared {
                    if !is(a, 0) || !is(b, 0) || !is(c, 0) {
                        return Err("initialization");
                    }
                    cleared = true;
                } else {
                    last = Some((id, [*a, *b, *c]));
                }
            }
            ("dx.op.storeVertexOutput.f32", [op, sig, row, col, value, slot])
                if counts && is(op, 171) && is(sig, 0) && is(row, 0) && flat == Some(*slot) =>
            {
                let Some(i @ 0..=3) = m.int_value(*col) else {
                    return Err("column");
                };
                last_position = Some(id);
                if xyzw[i as usize].replace(*value).is_some() {
                    return Err("duplicate position");
                }
            }
            ("dx.op.unaryBits.i32", [op, _]) if is(op, 31) => {}
            (
                "dx.op.createHandleFromBinding"
                | "dx.op.annotateHandle"
                | "dx.op.cbufferLoadLegacy.i32",
                _,
            ) => {}
            _ => return Err("unsupported call"),
        }
    }
    let [Some(x), Some(y), Some(z), Some(w)] = xyzw else {
        return Err("position");
    };
    let (emit, corners) = last.ok_or("primitive")?;
    Ok(Site {
        lanes,
        flat: flat.ok_or("owner")?,
        position: [x, y, z, w],
        last_position: last_position.ok_or("position")?,
        emit,
        corners,
    })
}

fn imm(m: &mut Module, op: Bin, a: V, n: u32) -> V {
    let c = m.i32(n);
    m.bin(0, op, a, c)
}
fn all(m: &mut Module, bits: &[V]) -> V {
    bits[1..]
        .iter()
        .fold(bits[0], |a, &b| m.bin(0, Bin::And, a, b))
}

// A positive normal IEEE-754 key is already unsigned-sortable. Division by
// w in {1,2,4,8} subtracts an exponent. Keep only the exact k/16 grid,
// k=1..16. Never shift by an unchecked exponent, even on a rejected lane.
fn key(s: &mut Shader, position: [V; 4]) -> V {
    let m = &mut s.m;
    let [x, y, z, w] = position.map(|v| m.cast(0, Cast::Bitcast, v, s.t.i32));
    let zero = m.i32(0);
    let one = m.i32(1);
    let unit = m.i32(0x3f800000);
    let eight = m.i32(0x41000000);
    let min = m.i32(0x3d800000);
    let xy = [x, y].map(|v| {
        let abs = imm(m, Bin::And, v, 0x7fffffff);
        m.cmp(0, pred::IULE, abs, w)
    });
    let frac = imm(m, Bin::And, w, 0x007fffff);
    let bias = m.bin(0, Bin::Sub, w, unit);
    let depth = m.bin(0, Bin::Sub, z, bias);
    let exponent = imm(m, Bin::LShr, depth, 23);
    let scale = m.i32(146); // 127 + 23 - log2(16)
    let low = m.bin(0, Bin::Sub, scale, exponent);
    let shift = imm(m, Bin::And, low, 31);
    let step = m.bin(0, Bin::Shl, one, shift);
    let mask = m.bin(0, Bin::Sub, step, one);
    let tail = m.bin(0, Bin::And, depth, mask);
    let tests = [
        xy[0],
        xy[1],
        m.cmp(0, pred::IUGE, w, unit),
        m.cmp(0, pred::IULE, w, eight),
        m.cmp(0, pred::EQ, frac, zero),
        m.cmp(0, pred::IULE, z, w),
        m.cmp(0, pred::IUGE, depth, min),
        m.cmp(0, pred::IULE, depth, unit),
        m.cmp(0, pred::EQ, tail, zero),
    ];
    let valid = all(m, &tests);
    m.select(0, valid, depth, zero)
}

fn pack(
    m: &mut Module,
    [a, b, c]: [V; 3],
    lanes: u32,
    bounded: bool,
    fused: bool,
    guarded_word: Option<V>,
) -> (V, V) {
    let n = m.i32(lanes);
    let zero = m.i32(0);
    let bounds = (!bounded).then(|| [a, b, c].map(|i| m.cmp(0, pred::IULT, i, n)));
    let ab = m.cmp(0, pred::NE, a, b);
    let bc = m.cmp(0, pred::NE, b, c);
    let ac = m.cmp(0, pred::NE, a, c);
    let valid = match bounds {
        Some([x, y, z]) => all(m, &[x, y, z, ab, bc, ac]),
        None => all(m, &[ab, bc, ac]),
    };
    let abc = if let Some(word) = guarded_word {
        // Share the export's spacing. Remove edge flags and padding only
        // after the full reject mask has run, including the cull bit.
        imm(m, Bin::And, word, compact::SHARED_MASK)
    } else if fused {
        lanes::pack(m, a, b, c)
    } else {
        let b = imm(m, Bin::Shl, b, 7);
        let c = imm(m, Bin::Shl, c, 14);
        let ab = m.bin(0, Bin::Or, a, b);
        m.bin(0, Bin::Or, ab, c)
    };
    (m.select(0, valid, abc, zero), valid)
}

fn read(m: &mut Module, lds: V, index: V) -> V {
    let p = m.element(0, lds, index);
    m.load(0, p)
}

fn triangle(m: &mut Module, lds: V, packed: V, lanes: u32) -> ([V; 3], V) {
    let zero = m.i32(0);
    let corners = [0, 7, 14].map(|shift| {
        let v = imm(m, Bin::LShr, packed, shift);
        imm(m, Bin::And, v, lanes - 1)
    });
    let [a, b, c] = corners.map(|i| read(m, lds, i));
    let tests = [
        m.cmp(0, pred::NE, packed, zero),
        m.cmp(0, pred::EQ, a, b),
        m.cmp(0, pred::EQ, a, c),
    ];
    let valid = all(m, &tests);
    (corners, m.select(0, valid, a, zero))
}

fn exchange(s: &mut Shader, site: Site, reverse: bool) {
    let Site {
        lanes,
        flat,
        position,
        last_position,
        emit,
        corners,
    } = site;
    let enabled = |flag| std::env::var(flag).as_deref() == Ok("1");
    // Never let an unmatched ordinary control fall through to sorting.
    // Test the request before take_suffix can remove any instructions.
    let ordinary = enabled("JAXE_TEST_FOLD_BASE");
    if ordinary && !enabled("JAXE_TEST_FOLD_KEY") {
        return;
    }
    let compact = enabled("JAXE_TEST_COMPACT_KEY");
    let direct = compact && corners.iter().all(|&i| compact::guarded(&s.m, i, lanes));
    let word = if direct && enabled("JAXE_TEST_EARLY_KEY") && enabled("JAXE_TEST_LANES_KEY") {
        lanes::take_suffix(&mut s.m, corners, lanes, emit)
    } else {
        None
    };
    // Keep initialization and position stores. A matched leaf suffix
    // includes the final index export. Otherwise replace only that export.
    let fused = word.is_some();
    let fold = fused && enabled("JAXE_TEST_FOLD_KEY");
    if ordinary {
        let Some(word) = word else { return };
        // Charge the same integer cleanup and guard to the ordinary control.
        // Keep the original initialization and emit the unchanged final tuple.
        let ([i, j, k], _) = word.decode(&mut s.m, lanes);
        s.op(
            0,
            "emitIndices",
            Attr::NoUnwind,
            s.t.void,
            169,
            &[flat, i, j, k],
        );
        fold::simplify(&mut s.m, flat, lanes);
        return;
    }
    if !fused {
        s.m.blocks[0].body.retain(|&id| id != emit);
    }
    s.lds_dwords = 2 * lanes;
    let lds = s.lds();
    // Compare computing the key in the epilogue with publishing it as
    // soon as all four clip coordinates are available. Original operations
    // stay in order. Only the newly allocated private LDS bank is written.
    let body = &mut s.m.blocks[0].body;
    let tail = if std::env::var_os("JAXE_TEST_EARLY_KEY").is_some() {
        let at = body.iter().position(|&id| id == last_position).unwrap();
        body.split_off(at + 1)
    } else {
        Vec::new()
    };
    let share = fold && enabled("JAXE_TEST_SHARE_KEY");
    let depth = if compact {
        compact::key(s, position, fused, fold, share)
    } else {
        key(s, position)
    };
    let p = s.m.element(0, lds, flat);
    s.m.store(0, p, depth);
    s.m.blocks[0].body.extend(tail);
    let (corners, guarded_word) = match word {
        Some(w) => {
            let (decoded, guarded) = w.decode(&mut s.m, lanes);
            (decoded, share.then_some(guarded))
        }
        None => (corners, None),
    };
    let (packed, distinct) = pack(&mut s.m, corners, lanes, direct, fused, guarded_word);
    let slot = imm(&mut s.m, Bin::Add, flat, lanes);
    let p = s.m.element(0, lds, slot);
    s.m.store(0, p, packed);
    let mode = s.m.i32(9); // group sync + TGSM fence
    s.op(0, "barrier", Attr::NoDuplicate, s.t.void, 80, &[mode]);

    let m = &mut s.m;
    let peer = imm(m, Bin::Xor, slot, 1);
    let other = read(m, lds, peer);
    let (their, a, b, valid) = if direct {
        let (their, a, b, valid) = compact::pair(m, lds, distinct, corners, other, fused, share);
        (their, a, b, Some(valid))
    } else {
        let (_, a) = triangle(m, lds, packed, lanes);
        let (their, b) = triangle(m, lds, other, lanes);
        (their, a, b, None)
    };
    let zero = m.i32(0);
    let out_of_order = if fold {
        fold::out_of_order(m, flat, a, b, reverse)
    } else {
        let parity = imm(m, Bin::And, flat, 1);
        let even = m.cmp(0, pred::EQ, parity, zero);
        let (lo, hi) = if reverse {
            (pred::IULT, pred::IUGT)
        } else {
            (pred::IUGT, pred::IULT)
        };
        let left = m.cmp(0, lo, a, b);
        let right = m.cmp(0, hi, a, b);
        m.select(0, even, left, right)
    };
    let swap = if let Some(valid) = valid {
        m.bin(0, Bin::And, valid, out_of_order)
    } else {
        let tests = [
            out_of_order,
            m.cmp(0, pred::NE, a, zero),
            m.cmp(0, pred::NE, b, zero),
        ];
        all(m, &tests)
    };
    let [i, j, k] = std::array::from_fn(|c| m.select(0, swap, their[c], corners[c]));
    s.op(
        0,
        "emitIndices",
        Attr::NoUnwind,
        s.t.void,
        169,
        &[flat, i, j, k],
    );
    if fold {
        fold::simplify(&mut s.m, flat, lanes);
    }
}
