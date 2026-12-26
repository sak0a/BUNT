// Append to reject_mask from mesh_emu.rs. Compare the reject decision as
// well as the emitted triangle, since a valid [0, 0, 0] also has zero area.
type Triangle = (bool, [u32; 3]);

// lower.rs::emit_indices for a fixed number of written vertices.
fn original(word: u32, limit: u32, field: u32) -> Triangle {
    let indices = [word & field, (word >> 10) & field, (word >> 20) & field];
    let culled = (word as i32) < 0 || indices.iter().any(|&index| index >= limit);
    (culled, indices.map(|index| if culled { 0 } else { index }))
}

// fast.rs selects once, before any of the three extractions.
fn packed(word: u32, mask: u32, field: u32, shifts: [u32; 3]) -> Triangle {
    let culled = word & mask != 0;
    let safe = if culled { 0 } else { word };
    (culled, shifts.map(|shift| (safe >> shift) & field))
}

fn main() {
    let mut single = 0;
    let mut joint = 0;
    let mut fallback = 0;
    let mut negatives = 0;
    let shifts = [0, 10, 20];
    for field in [0x1ff, 0x3ff] {
        // The native path uses min(max_vertices, lanes), up to 256.
        for limit in 0u32..=256 {
            if !limit.is_power_of_two() {
                assert_eq!(reject_mask(limit, field), None, "limit={limit}");
                fallback += 1;
                continue;
            }
            let mask = reject_mask(limit, field).unwrap();
            let check = |word| {
                assert_eq!(
                    packed(word, mask, field, shifts),
                    original(word, limit, field),
                    "word={word:#010x} limit={limit} field={field:#x}"
                );
            };
            for flags in [0, 1 << 30, 1 << 31, 3 << 30] {
                for shift in shifts {
                    for index in 0..1024 {
                        check(flags | (index << shift));
                        single += 1;
                    }
                }
                // Most arbitrary triples reject. Also exercise live triples
                // and combinations of edge flags on otherwise valid indices.
                let low = limit - 1;
                let allowed = low | (low << 10) | (low << 20);
                let mut seed = 0x8243_61adu32;
                for _ in 0..4096 {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    for bits in [0x3fff_ffff, allowed, allowed | 0x2008_0200] {
                        check(flags | (seed & bits));
                        joint += 1;
                    }
                }
            }
            // Mutation controls. A missing range bit admits an illegal
            // triangle. The shift error changes an otherwise valid triangle.
            let invalid = limit << 10;
            assert_ne!(
                packed(invalid, mask & !invalid, field, shifts),
                original(invalid, limit, field)
            );
            negatives += 1;
            if limit > 1 {
                let valid = 1 << 20;
                assert_ne!(
                    packed(valid, mask, field, [0, 10, 19]),
                    original(valid, limit, field)
                );
                negatives += 1;
            }
        }
    }
    println!(
        "checked {} triangles (single={single} joint={joint}), fallback={fallback}, mutations detected={negatives}",
        single + joint
    );
}
