//! The records of paint a ray's hit is looked up in, given a view that ends.
//!
//! An object that is drawn in a batch reads its paint by its number in the batch, 64 bytes each. Where the
//! batch has no paint of its own the title binds a view of one record, and every object but the first
//! reads past it. The console's range check gives zero there, which is the first row of the palette.
//!
//! The lists of table views name a buffer's bytes by their place in the view heap's one raw view
//! (`jaxe_shader::emit::BYTES_IN_HEAP`), which keeps the start of the title's view and not its end. Such
//! a read then gives whatever record follows in memory, and the object flashes another colour where a ray
//! sees it. An entry taken as a slot alone (`HostShader::slot_views`) gets a raw view with the title's
//! bounds, past which D3D12 gives zero: these entries are taken so too.
//!
//! Of the title's programs the ones that look hits up are known by two lists only they read together, the
//! scene's instances (116 bytes each) and its geometries (68 bytes each). The stage is not asked: no
//! program that draws is known to read both, and one that did would look hits up as well.
//!
//! Adapted from LarpCity 579e4a76 (`ended_entries`, GPL-3.0-or-later), an idea of ZakME (clubsandwich).
use jaxe_shader::{ResourceType, UsedResource};

/// The entries (root parameter, entry of its table) among `used`, a program's views read through tables, whose
/// reads need the end of the title's view.
pub(super) fn ended_entries(used: &[UsedResource]) -> Vec<(u8, u32)> {
    let records = |stride: u32| used.iter().filter(move |u| u.kind == ResourceType::Srv && u.stride == stride);
    if records(116).next().is_none() || records(68).next().is_none() {
        return Vec::new();
    }
    records(64).map(|u| (u.slot, u.table_offset_dwords / 8)).collect()
}

#[cfg(test)]
mod tests {
    use super::super::{Plan, slot_bits};
    use super::*;
    use jaxe_shader::RootType;

    fn view(kind: ResourceType, slot: u8, entry: u32, stride: u32) -> UsedResource {
        UsedResource {
            kind,
            root: RootType::Table,
            table_offset_dwords: entry * 8,
            lower_bound: entry,
            stride,
            dwords: 8,
            user_data: 0,
            slot,
        }
    }

    /// The entries of `tables` whose word the plan has as a slot alone, of a program that reads `used` and
    /// takes `own` as slots itself.
    fn slots(used: &[UsedResource], own: &[(u8, u32)]) -> Vec<(u8, u32)> {
        let views = Plan::slot_entries(own, used);
        [2, 3].into_iter().flat_map(|table| {
            let bits = slot_bits(table, &views);
            (0..bits.len() as u32 * 64)
                .filter(move |&k| bits[k as usize / 64] >> (k % 64) & 1 != 0)
                .map(move |k| (table, k))
                .collect::<Vec<_>>()
        }).collect()
    }

    #[test]
    fn a_program_that_looks_hits_up_gets_an_end_on_its_paint() {
        use ResourceType::{Srv, Uav};
        let lookup = [
            view(Srv, 2, 7, 64),
            view(Srv, 2, 13, 4),
            view(Srv, 2, 28, 116),
            view(Srv, 2, 29, 68),
            view(Srv, 2, 70, 64),
            view(Uav, 2, 31, 64),
            view(Srv, 3, 5, 64),
        ];
        assert_eq!(slots(&lookup, &[]), [(2, 7), (2, 70), (3, 5)]);
        // Beside what the program takes as slots itself.
        assert_eq!(slots(&lookup, &[(2, 13), (2, 7)]), [(2, 7), (2, 13), (2, 70), (3, 5)]);
        // A program without one of the two lists looks no hit up, and one that writes such a list makes it.
        for (at, kind) in [(2, None), (3, None), (2, Some(Uav)), (3, Some(Uav))] {
            let mut other = lookup.to_vec();
            match kind {
                None => drop(other.remove(at)),
                Some(kind) => other[at].kind = kind,
            }
            assert_eq!(slots(&other, &[]), []);
            assert_eq!(slots(&other, &[(2, 13)]), [(2, 13)]);
        }
    }
}
