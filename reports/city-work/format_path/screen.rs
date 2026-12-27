// CPU-side survey model. All offsets are bytes of the *actual* selected D3D12
// resource (including any grid choice). The host supplies nonzero stable IDs,
// monotone write epochs and positive evidence, never inferred from stride.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Raw {
    Exact,
    Fed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Observation {
    // All relevant writes across all queues, including slot ABA changes,
    // must increment epoch. Reject wraps or gaps in the observation stream.
    epoch: u64,
    resource: u64,
    alias_resource: u64,
    heap: u64,
    alias_heap: u64,
    logical_slot: u32,
    raw_slot: u32,
    // Range of allocatable singles after all private diagnostic reservations.
    free_first: u32,
    free_end: u32,
    leased_to_list: bool,
    count: u32,
    title_limit: u32,
    heap_limit: u32,
    format: i32,
    width: u64,
    first: u64,
    typed_count: u32,
    raw_first: u64,
    raw_dwords: u32,
    kind: Raw,
    slot_word: u32,
    groups_x: u32,
    // All are positive attestations. Missing or unknown is false.
    recognized_site: bool,
    direct: bool,
    actual_views_live: bool,
    default_mapping: bool,
    float_x_bit_exact: bool,
    identical_snapshot: bool,
    held_to_fence: bool,
    no_possible_writer: bool,
    epoch_complete: bool,
    branch_taken: bool,
}

// Return the displacement and stride of the raw load, for observation only.
fn screen(start: Observation, end: Observation) -> Result<(u32, u32), &'static str> {
    let v = start;
    if start != end
        || !v.epoch_complete
        || v.epoch == 0
        || v.epoch == u64::MAX
        || !v.held_to_fence
        || !v.no_possible_writer
        || !v.identical_snapshot
    {
        return Err("unproven lifetime");
    }
    if !v.recognized_site || !v.direct || !v.branch_taken || !(1..=65535).contains(&v.groups_x) {
        return Err("unknown or inactive site");
    }
    if !v.actual_views_live
        || !v.default_mapping
        || v.resource == 0
        || v.resource != v.alias_resource
        || v.heap == 0
        || v.heap != v.alias_heap
        || v.logical_slot != v.slot_word & 1023
        || v.logical_slot >= v.count
        || v.count > v.title_limit
        || v.title_limit >= v.heap_limit
        || v.raw_slot >= v.heap_limit
        || v.raw_slot == v.logical_slot
    {
        return Err("descriptor mismatch");
    }
    // Post-normalization DXGI_FORMAT_R32{G32{B32{A32}}}_FLOAT only.
    if !v.float_x_bit_exact || !matches!(v.format, 2 | 6 | 16 | 41) {
        return Err("unknown conversion");
    }
    let stride = resource::element(v.format as u32).ok_or("format")?.0;
    let count = elements_inside(v.first, v.typed_count, stride, v.width);
    if !buffer_view_ok(DXGI_FORMAT(v.format), v.first, count, 0, false, v.width)
        || !buffer_view_ok(
            DXGI_FORMAT_R32_TYPELESS,
            v.raw_first,
            v.raw_dwords,
            0,
            true,
            v.width,
        )
    {
        return Err("invalid host range");
    }
    let first = v.first * stride;
    let bytes = u64::from(count) * stride;
    let raw = v.raw_first * 4;
    let length = u64::from(v.raw_dwords) * 4;
    if first + bytes > LIMIT || raw + length > LIMIT || !first.is_multiple_of(16) {
        return Err("alignment or range");
    }
    match v.kind {
        Raw::Exact => {
            // A distinct ticket pinned to this list, beyond the heap view and
            // loop report. Never reinterpret the typed slot in place.
            let expected = raw_window(0, v.first, count, stride as u32).ok_or("no raw window")?;
            if !v.leased_to_list
                || v.free_first <= v.title_limit.saturating_add(1)
                || v.free_end > v.heap_limit
                || !(v.free_first..v.free_end).contains(&v.raw_slot)
                || expected != (v.raw_first, v.raw_dwords, 0)
            {
                return Err("different extent");
            }
        }
        Raw::Fed => {
            if v.raw_slot != v.title_limit + 1
                || raw != 0
                || length > CONSTANTS_REACH
                || first + bytes > length
            {
                return Err("outside fixed view");
            }
        }
    }
    // Only the known direct dispatch [0, groups_x). Never rely on raw heap
    // OOB behavior to reproduce the typed descriptor's tighter extent.
    let index = (v.slot_word >> 6) & 0x1ffff0;
    if index + v.groups_x > count {
        return Err("typed out of bounds");
    }
    let bias = u32::try_from(first - raw).map_err(|_| "bias")?;
    let last = u64::from(bias) + u64::from(index + v.groups_x - 1) * stride;
    if last + 4 > length || last + 4 > CONSTANTS_REACH {
        return Err("raw out of bounds");
    }
    Ok((bias, stride as u32))
}

fn example() -> Observation {
    Observation {
        epoch: 9,
        resource: 1,
        alias_resource: 1,
        heap: 2,
        alias_heap: 2,
        logical_slot: 3,
        raw_slot: 2049,
        free_first: 2051,
        free_end: 8192,
        leased_to_list: true,
        count: 1024,
        title_limit: 2048,
        heap_limit: 10000,
        format: 2,
        width: 65536,
        first: 4,
        typed_count: 64,
        raw_first: 0,
        raw_dwords: 16384,
        kind: Raw::Fed,
        slot_word: 1027,
        groups_x: 48,
        recognized_site: true,
        direct: true,
        actual_views_live: true,
        default_mapping: true,
        float_x_bit_exact: true,
        identical_snapshot: true,
        held_to_fence: true,
        no_possible_writer: true,
        epoch_complete: true,
        branch_taken: true,
    }
}

// Render-root constants for the predecoded route. A dispatch-specific fixed
// slot still needs its own root value for the first byte. A typed-only
// control splits the original packed word into slot and element instead.
fn split(word: u32) -> (u32, u32) {
    (word & 1023, (word >> 6) & 0x1ffff0)
}
fn fold(x: Observation, end: Observation) -> Option<(u32, u32)> {
    let (bias, stride) = screen(x, end).ok()?;
    let (_, origin) = split(x.slot_word);
    Some((x.raw_slot, bias.checked_add(origin.checked_mul(stride)?)?))
}
fn main() {
    for slot in 0..=1023 {
        for base in (0u32..=0x1ffff0).step_by(16) {
            assert_eq!(split(0xf8000000 | (base << 6) | slot), (slot, base));
        }
    }
    let v = example();
    let mut cases = 0;
    let mut eligible = 0;
    let mut checks = 0;
    let mut oob = 0;
    for (format, stride) in [(2, 16u64), (6, 12), (16, 8), (41, 4)] {
        for first in 0..16u64 {
            for typed_count in [1, 15, 16, 17, 31, 32, 63, 64, 65, 257] {
                for base in [0, 16, 32, 48, 64, 256, 2097136] {
                    for groups_x in [1, 2, 15, 16, 17, 47, 48, 49, 65, 255, 65535] {
                        for kind in [Raw::Exact, Raw::Fed] {
                            // Count supplied to host may include a clipped tail.
                            let width = first * stride + 64 * stride;
                            let end = first * stride + u64::from(typed_count.min(64u32)) * stride;
                            let (raw_slot, raw_byte, raw_end) = match kind {
                                Raw::Fed => (2049, 0, width),
                                Raw::Exact => (2051, first * stride, end),
                            };
                            let x = Observation {
                                format,
                                first,
                                width,
                                typed_count,
                                groups_x,
                                kind,
                                slot_word: 0xf8000003 | (base << 6),
                                raw_slot,
                                raw_first: raw_byte / 4,
                                raw_dwords: ((raw_end - raw_byte) / 4) as u32,
                                ..v
                            };
                            let result = screen(x, x);
                            let covered =
                                first * stride + u64::from(base + groups_x) * stride <= end;
                            let aligned = first * stride % 16 == 0;
                            assert_eq!(result.is_ok(), aligned && covered, "{x:?}");
                            cases += 1;
                            if aligned && !covered {
                                oob += 1;
                            }
                            if let Ok((bias, step)) = result {
                                eligible += 1;
                                let (slot, precomputed) = fold(x, x).unwrap();
                                let (old_slot, element) = split(x.slot_word);
                                assert_eq!(slot, x.raw_slot);
                                assert_eq!(old_slot, 3);
                                for gid in 0..groups_x {
                                    let idx = ((x.slot_word >> 6) & 0x1ffff0) + (gid & 0x1ffffff);
                                    let a = (first + u64::from(base + gid)) * stride;
                                    let b = x.raw_first * 4 + u64::from(bias + idx * step);
                                    assert_eq!(a, b);
                                    assert_eq!(a, (first + u64::from(element + gid)) * stride);
                                    assert_eq!(
                                        a,
                                        x.raw_first * 4 + u64::from(precomputed + gid * step)
                                    );
                                    assert!(b + 4 <= end && b >= first * stride);
                                    checks += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    println!(
        "{cases} interval cases, {eligible} accepted, {oob} aligned ranges rejected for typed bounds, {checks} matched dword addresses"
    );
    let mut rejected = 0;
    macro_rules! reject {
        ($($field:ident = $bad:expr),* $(,)?)=>{
            $(let changed=Observation{$field:$bad,..v};
              assert!(screen(changed,changed).is_err(),stringify!($field)); rejected+=1; )*
        };
    }
    reject!(
        epoch = 0,
        epoch = u64::MAX,
        heap = 0,
        resource = 0,
        alias_resource = 9,
        alias_heap = 9,
        logical_slot = 4,
        count = 3,
        count = 2049,
        title_limit = 10000,
        heap_limit = 2049,
        raw_slot = 3,
        raw_slot = 2050,
        slot_word = 1026,
        slot_word = 0xffffffff - 1020,
        raw_first = 4,
        raw_dwords = 255,
        typed_count = 0,
        typed_count = 63,
        first = u64::MAX,
        width = 1087,
        groups_x = 0,
        groups_x = 49,
        groups_x = 65536,
        recognized_site = false,
        direct = false,
        actual_views_live = false,
        default_mapping = false,
        float_x_bit_exact = false,
        identical_snapshot = false,
        held_to_fence = false,
        no_possible_writer = false,
        epoch_complete = false,
        branch_taken = false
    );
    for f in 0..=191 {
        if !matches!(f, 2 | 6 | 16 | 41) {
            reject!(format = f);
        }
    }
    for end in [
        Observation {
            epoch: v.epoch + 1,
            ..v
        },
        Observation { slot_word: 3, ..v },
        Observation { groups_x: 1, ..v },
        Observation { first: 0, ..v },
    ] {
        assert!(screen(v, end).is_err());
        assert!(screen(end, end).is_ok());
        rejected += 1;
    }
    let exact = Observation {
        kind: Raw::Exact,
        raw_slot: 2051,
        raw_first: 16,
        raw_dwords: 256,
        ..v
    };
    assert_eq!(screen(exact, exact), Ok((0, 16)));
    for changed in [
        Observation {
            leased_to_list: false,
            ..exact
        },
        Observation {
            free_first: 2052,
            ..exact
        },
        Observation {
            free_end: 2051,
            ..exact
        },
        Observation {
            free_end: u32::MAX,
            ..exact
        },
        Observation {
            free_first: 2049,
            ..exact
        },
        Observation {
            raw_slot: 2050,
            ..exact
        },
        Observation {
            raw_dwords: 255,
            ..exact
        },
        Observation {
            raw_dwords: 257,
            ..exact
        },
        Observation {
            raw_first: 20,
            ..exact
        },
        Observation {
            raw_first: 17,
            ..exact
        },
        Observation {
            raw_first: u64::MAX,
            ..exact
        },
    ] {
        assert!(screen(changed, changed).is_err());
        rejected += 1;
    }
    // A shifted raw start could validly use BUNT's bias mechanism, but this
    // narrower screen accepts only zero-shift aliases.
    assert_eq!(raw_window(0, 1, 64, 12), Some((0, 195, 12)));
    // Two descriptors may have identical physical addresses but need distinct
    // typed extents. A single fed heap raw view cannot enforce the smaller one.
    let clipped = Observation {
        typed_count: 63,
        ..v
    };
    let beyond = (clipped.first + 16 + 47) * 16;
    assert!(beyond + 4 <= u64::from(clipped.raw_dwords) * 4);
    assert_eq!(beyond, (clipped.first + 63) * 16);
    assert_eq!(screen(clipped, clipped), Err("typed out of bounds"));
    let over = Observation {
        first: (LIMIT / 16) - 63,
        raw_first: (LIMIT / 4) - 252,
        width: LIMIT + 16,
        ..exact
    };
    assert!(screen(over, over).is_err());
    let edge = Observation {
        first: over.first - 1,
        raw_first: over.raw_first - 4,
        ..over
    };
    assert_eq!(screen(edge, edge), Ok((0, 16)));
    println!(
        "{rejected} rejected mutations, plus explicit clipped, alignment and 4 GiB boundary controls"
    );
}
