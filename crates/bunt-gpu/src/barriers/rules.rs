//! Whether D3D12's specification allows what goes to `ID3D12GraphicsCommandList7::Barrier`.
//!
//! A barrier that the runtime refuses says nothing where it is recorded. The list does not close, and the run ends with "a
//! host command list did not close", by then with no word about which of its barriers it was. So a debug build and a
//! diagnostics build look at every call as it is recorded ([`look`]) and write the first ones down that the specification
//! does not allow, by the entry and the rule.
//!
//! The rules are those of Microsoft's D3D12EnhancedBarriers.md ("Synchronization", "Access Bits Barrier Sync
//! Compatibility", "Layout Access Compatibility" and the DISCARD flag), and [`Global::global_takes`]. Only what an entry
//! shows by itself: what a texture was used for before is the debug layer's to know. And the runtime is stricter than that
//! text: with two entries' stages put together in one, which the text allows, a list did not close on an RX 9070 XT. Hence
//! [`of_the_titles`], which a debug build asserts of every call.

use super::*;

/// The stages each access goes with: at least one of them has to be named beside it. ALL goes with every one.
const STAGES: [(u32, u32); 14] = [
    (0x1, 0x2 | 0x8 | 0x1000),                          // VERTEX_BUFFER: DRAW, VERTEX_SHADING, ALL_SHADING
    (0x2, 0x2 | 0x8 | 0x10 | 0x80 | 0x1000),            // CONSTANT_BUFFER: these, PIXEL_ and COMPUTE_SHADING
    (0x4, 0x2 | 0x4),                                   // INDEX_BUFFER: DRAW, INDEX_INPUT
    (ACCESS_RENDER_TARGET, 0x2 | SYNC_RENDER_TARGET),
    // These five, RAYTRACING, EMIT_RAYTRACING_..._POSTBUILD_INFO and CLEAR_UNORDERED_ACCESS_VIEW.
    (ACCESS_UNORDERED_ACCESS, 0x2 | 0x8 | 0x10 | 0x80 | 0x1000 | 0x100 | 0x4000 | 0x8000),
    (ACCESS_DEPTH_STENCIL_WRITE, 0x2 | SYNC_DEPTH_STENCIL),
    (0x40, 0x2 | SYNC_DEPTH_STENCIL),                   // DEPTH_STENCIL_READ
    // The same five, RAYTRACING and BUILD_RAYTRACING_ACCELERATION_STRUCTURE.
    (ACCESS_SHADER_RESOURCE, 0x2 | 0x8 | 0x10 | 0x80 | 0x1000 | 0x100 | 0x80_0000),
    (ACCESS_INDIRECT_ARGUMENT, SYNC_EXECUTE_INDIRECT),
    (ACCESS_COPY_DEST, SYNC_COPY),
    (ACCESS_COPY_SOURCE, SYNC_COPY),
    (0x1000, 0x400),                                    // RESOLVE_DEST: RESOLVE
    (0x2000, 0x400),                                    // RESOLVE_SOURCE
    (0x1_0000, 0x10 | 0x1000),                          // SHADING_RATE_SOURCE: PIXEL_SHADING, ALL_SHADING
];

/// The accesses a texture may have in a layout ([`LAYOUTS`]); nothing for a layout the title has no name for.
fn allowed(layout: u32) -> Option<u32> {
    let [common, generic, target, depth, resolved] = LAYOUTS;
    Some(match layout {
        LAYOUT_COMMON => common,
        LAYOUT_GENERIC_READ | LAYOUT_DIRECT_GENERIC_READ => generic,
        LAYOUT_RENDER_TARGET => target,
        LAYOUT_UNORDERED_ACCESS | LAYOUT_DIRECT_UNORDERED_ACCESS => ACCESS_UNORDERED_ACCESS,
        LAYOUT_DEPTH_STENCIL_WRITE => depth,
        LAYOUT_DEPTH_STENCIL_READ => 0x40,
        LAYOUT_SHADER_RESOURCE | 21 => ACCESS_SHADER_RESOURCE,
        LAYOUT_COPY_SOURCE | 22 => ACCESS_COPY_SOURCE,
        LAYOUT_COPY_DEST | 23 => ACCESS_COPY_DEST,
        LAYOUT_RESOLVE_SOURCE => 0x2000,
        LAYOUT_RESOLVE_DEST => resolved,
        LAYOUT_SHADING_RATE_SOURCE => 0x1_0000,
        18 => common,
        _ => return None,
    })
}

/// What one side of an entry breaks, by its stages, accesses and, for a texture, its layout.
fn side_broken(sync: u32, access: u32, layout: Option<u32>) -> Option<&'static str> {
    let stages = sync & !SYNC_SPLIT;
    let wrong = if stages & SYNC_ALL != 0 && stages != SYNC_ALL {
        "ALL beside another stage"
    } else if access & ACCESS_NO_ACCESS != 0 && access != ACCESS_NO_ACCESS {
        "NO_ACCESS beside another access"
    } else if sync == SYNC_NONE && access != ACCESS_NO_ACCESS {
        "an access with no stage"
    } else if access == ACCESS_NO_ACCESS {
        return (layout.is_some_and(|l| l != LAYOUT_UNDEFINED && allowed(l).is_none())).then_some("no such layout");
    } else if STAGES.iter().any(|&(a, with)| access & a != 0 && stages & (with | SYNC_ALL) == 0) {
        "an access without a stage it goes with"
    } else if layout == Some(LAYOUT_UNDEFINED) {
        "an access in no layout"
    } else if let Some(layout) = layout {
        let Some(may) = allowed(layout) else { return Some("no such layout") };
        if access & !may == 0 {
            return None;
        }
        "an access the layout does not allow"
    } else {
        return None;
    };
    Some(wrong)
}

/// What the call of `globals` and `textures` breaks, an entry a line; nothing where D3D12 takes it.
pub(crate) fn broken(globals: &[Global], textures: &[Texture]) -> Vec<String> {
    let mut all = Vec::new();
    for g in globals {
        let sides = (0..2).find_map(|k| side_broken(g.sync[k], g.access[k], None));
        let pair = (!g.global_takes()).then_some("accesses no global barrier takes");
        if let Some(why) = sides.or(pair) {
            all.push(format!("global sync {:#x}>{:#x} access {:#x}>{:#x}: {why}", g.sync[0], g.sync[1], g.access[0], g.access[1]));
        }
    }
    for t in textures {
        // (In no layout before and after it is a barrier of the accesses alone.)
        let in_one = t.layout != [LAYOUT_UNDEFINED; 2];
        let sides = (0..2).find_map(|k| side_broken(t.sync[k], t.access[k], in_one.then_some(t.layout[k])));
        let discard = (t.flags & 1 != 0 && t.layout[0] != LAYOUT_UNDEFINED).then_some("a discard of what has a layout");
        if let Some(why) = sides.or(discard) {
            all.push(format!(
                "texture {:?} part {:x?} layout {:#x}>{:#x} sync {:#x}>{:#x} access {:#x}>{:#x} flags {:#x}: {why}",
                t.resource, &t.sub[..4], t.layout[0], t.layout[1], t.sync[0], t.sync[1], t.access[0], t.access[1], t.flags
            ));
        }
    }
    all
}

/// The call about to be recorded, in a debug or diagnostics build.
#[cfg(any(debug_assertions, feature = "diagnostics"))]
pub(super) fn look(globals: &[Global], textures: &[Texture]) {
    static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let wrong = broken(globals, textures);
    if !wrong.is_empty() && SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 16 {
        tracing::error!(?wrong, "barriers: D3D12's specification does not allow these, the list they are in may not close");
    }
}

/// Whether every side of `after` is, whole, a side of `before`'s: all that joining the entries of a call may give. A side put
/// together from two names stages that its accesses have no part in.
#[cfg(any(debug_assertions, test))]
pub(super) fn of_the_titles(before: &[Texture], after: &[Texture]) -> bool {
    let side = |t: &Texture, k: usize| (t.resource, t.sub, t.sync[k], t.access[k], t.layout[k]);
    after.iter().all(|a| (0..2).all(|k| before.iter().any(|b| side(b, k) == side(a, k))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIXEL: u32 = 0x10;
    const RESOLVE: u32 = 0x400;
    /// What the title uses a texture for: the stages, the access, the layout.
    const USES: [(u32, u32, u32); 12] = [
        (SYNC_ALL, ACCESS_COMMON, LAYOUT_COMMON),
        (SYNC_RENDER_TARGET, ACCESS_RENDER_TARGET, LAYOUT_RENDER_TARGET),
        (SYNC_COMPUTE_SHADING, ACCESS_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS),
        (SYNC_ALL_SHADING, ACCESS_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS),
        (SYNC_DEPTH_STENCIL, ACCESS_DEPTH_STENCIL_WRITE, LAYOUT_DEPTH_STENCIL_WRITE),
        (SYNC_DEPTH_STENCIL, 0x40, LAYOUT_DEPTH_STENCIL_READ),
        // (As `side` has a shader's read.)
        (PIXEL | SYNC_COPY, ACCESS_SHADER_RESOURCE | ACCESS_COPY_SOURCE, LAYOUT_GENERIC_READ),
        (SYNC_COMPUTE_SHADING | SYNC_COPY, ACCESS_SHADER_RESOURCE | ACCESS_COPY_SOURCE, LAYOUT_GENERIC_READ),
        (SYNC_COPY, ACCESS_COPY_SOURCE, LAYOUT_COPY_SOURCE),
        (SYNC_COPY, ACCESS_COPY_DEST, LAYOUT_COPY_DEST),
        (RESOLVE, 0x1000, LAYOUT_RESOLVE_DEST),
        // Out of use: no access, and the stages the title says or, for none of them, ALL.
        (SYNC_ALL, ACCESS_NO_ACCESS, LAYOUT_UNDEFINED),
    ];
    const MIP: [u32; 6] = [0, 1, 0, 1, 0, 1];

    fn entry(sub: [u32; 6], from: (u32, u32, u32), to: (u32, u32, u32)) -> Texture {
        Texture::for_test([from.0, to.0], [from.1, to.1], [from.2, to.2], sub)
    }

    /// The entries of a call as they go to the card.
    fn recorded(entries: &[Texture]) -> Vec<Texture> {
        let mut r = Read { textures: entries.to_vec(), ..Read::default() };
        r.says = entries.iter().map(|t| (0, t.sub, t.layout[1], written_layout(t.layout[1]))).collect();
        r.has_twin = vec![false; entries.len()];
        r.coalesce_textures();
        r.textures
    }

    /// For each of two mips: the layout it is left in, if every entry finds the one it names, and the stages waited for and
    /// held back.
    fn effect(entries: &[Texture]) -> Option<[[u32; 3]; 2]> {
        let mut all = [[0; 3]; 2];
        for (mip, left) in all.iter_mut().enumerate() {
            let on: Vec<_> = entries.iter().filter(|t| subresource_in_range([2, 1, 1], t.sub, mip as u32)).collect();
            if on.windows(2).any(|w| w[0].layout[1] != w[1].layout[0]) {
                return None;
            }
            let stages = |k: usize| {
                let all = on.iter().fold(0, |all, t| all | t.sync[k]);
                if all & SYNC_ALL != 0 { SYNC_ALL } else { all }
            };
            *left = [on.last().map_or(u32::MAX - 1, |t| t.layout[1]), stages(0), stages(1)];
        }
        Some(all)
    }

    /// Every call of two and of three entries on a texture of two mips, each entry going on from what the one before left.
    #[test]
    fn what_goes_to_the_card_is_the_titles_own_and_does_all_it_asked() {
        let (mut joined, mut apart) = (0, 0);
        let mut check = |call: &[Texture]| {
            let Some(asked) = effect(call) else { return };
            assert_eq!(broken(&[], call), [""; 0]);
            let given = recorded(call);
            assert_eq!(broken(&[], &given), [""; 0], "{call:x?}");
            assert!(of_the_titles(call, &given), "{call:x?}\ngave {given:x?}");
            assert_eq!(effect(&given), Some(asked), "{call:x?}\ngave {given:x?}");
            if given.len() < call.len() { joined += 1 } else { apart += 1 }
        };
        for a in USES {
            for b in USES {
                for c in USES {
                    let first = entry(WHOLE, a, b);
                    check(&[first, entry(WHOLE, b, c)]);
                    for d in USES {
                        for sub in [WHOLE, MIP] {
                            check(&[first, entry(sub, b, c), entry(WHOLE, c, d)]);
                            check(&[first, entry(sub, b, c), entry(MIP, c, d)]);
                        }
                        // The title says for its second entry what suits it, not what the first one said.
                        if b.2 == c.2 {
                            check(&[first, entry(WHOLE, c, d)]);
                        }
                    }
                }
            }
        }
        assert!(joined > 1_000 && apart > 10_000, "{joined} joined, {apart} as they are");
    }

    /// One call of the title's in `list`: each entry a whole texture `object`, with its sides' stages, accesses and layouts.
    fn call(list: &HostList, object: crate::object::This, entries: &[[(u32, u32, u32); 2]]) {
        let records: Vec<_> = entries
            .iter()
            .map(|&[a, b]| TextureRecord {
                sync: [a.0, b.0],
                access: [a.1, b.1],
                layout: [a.2, b.2],
                resource: object as usize,
                sub: WHOLE,
                flags: 0,
                _pad: 0,
            })
            .collect();
        let group = Group { kind: GROUP_TEXTURE, count: records.len() as u32, records: records.as_ptr().cast() };
        title_groups(list, 1, std::ptr::from_ref(&group).cast());
    }

    /// From the title's call to what the host's list is given.
    #[test]
    fn a_target_cleared_by_a_copy_and_drawn_goes_as_the_titles_two_entries() {
        use crate::host::{stand_in, test_card};
        if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
            return;
        }
        let texture = crate::heaps::stand_in::buffer();
        let (object, _host) = crate::resource::target_for_test(0x1_0000_0000, texture, 1, 1, false);
        let list = stand_in::install_once().new_list().unwrap();
        let [common, target, .., copy, _, _] = USES;
        call(&list, object, &[[copy, target], [target, (PIXEL, ACCESS_SHADER_RESOURCE, LAYOUT_SHADER_RESOURCE)]]);
        let given = |list: &HostList| stand_in::textures(list.list.as_raw() as usize);
        let layouts = [[LAYOUT_COPY_DEST, LAYOUT_RENDER_TARGET], [LAYOUT_RENDER_TARGET, LAYOUT_GENERIC_READ]];
        let of = given(&list).iter().map(|t| (t.1, t.3)).collect::<Vec<_>>();
        assert_eq!(of, [(layouts[0], SYNC_COPY), (layouts[1], SYNC_RENDER_TARGET)]);
        // Where the one waits for all the other waits for, they are one.
        let list = stand_in::install_once().new_list().unwrap();
        call(&list, object, &[[common, target], [target, common], [common, (SYNC_ALL, ACCESS_COPY_DEST, LAYOUT_COPY_DEST)]]);
        let of = given(&list).iter().map(|t| (t.1, t.3)).collect::<Vec<_>>();
        assert_eq!(of, [([LAYOUT_COMMON, LAYOUT_COPY_DEST], SYNC_ALL)]);
    }

    /// A texture taken from the common layout and back in one call stays where it is, and what it waits for becomes a
    /// global barrier. D3D12 takes none that names any access before and one after: the list would not close.
    #[test]
    fn a_barrier_left_of_a_texture_that_goes_nowhere_is_one_d3d12_takes() {
        use crate::host::{stand_in, test_card};
        if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
            return;
        }
        let texture = crate::heaps::stand_in::buffer();
        let (object, _host) = crate::resource::target_for_test(0x1_0000_0000, texture, 1, 1, false);
        let list = stand_in::install_once().new_list().unwrap();
        let at = list.list.as_raw() as usize;
        let [common, target, ..] = USES;
        call(&list, object, &[[target, common]]);
        call(&list, object, &[[common, target], [target, (SYNC_ALL, ACCESS_SHADER_RESOURCE, LAYOUT_COMMON)]]);
        assert_eq!(stand_in::textures(at).len(), 1, "the second call moves nothing");
        let left = stand_in::globals(at);
        assert_eq!(left, [FULL]);
        assert_eq!(broken(&left, &[]), [""; 0]);
    }

    #[test]
    fn a_join_that_puts_two_sides_together_is_found() {
        let [_, target, .., read, _, copy, _, _] = USES;
        let call = [entry(WHOLE, copy, target), entry(WHOLE, target, read)];
        // As it was: each side with the stages of both entries.
        let one = Texture { sync: [SYNC_COPY | SYNC_RENDER_TARGET, SYNC_RENDER_TARGET | read.0], ..entry(WHOLE, copy, read) };
        assert!(!of_the_titles(&call, &[one]));
        assert_eq!(broken(&[], &[one]), [""; 0], "the specification's text allows it");
        assert!(of_the_titles(&call, &call));
    }

    #[test]
    fn what_the_specification_does_not_allow_is_named() {
        let why = |t: Texture| broken(&[], &[t]).pop().and_then(|s| s.rsplit_once(": ").map(|s| s.1.to_owned()));
        let [common, target, ..] = USES;
        let sound = entry(WHOLE, common, target);
        assert_eq!(why(sound), None);
        for (t, rule) in [
            (Texture { sync: [SYNC_ALL | SYNC_COPY, sound.sync[1]], ..sound }, "ALL beside another stage"),
            (Texture { sync: [SYNC_ALL, SYNC_NONE], ..sound }, "an access with no stage"),
            (Texture { sync: [SYNC_ALL, SYNC_COPY], ..sound }, "an access without a stage it goes with"),
            (Texture { access: [ACCESS_COMMON, ACCESS_NO_ACCESS | ACCESS_RENDER_TARGET], ..sound }, "NO_ACCESS beside another access"),
            (Texture { layout: [LAYOUT_UNDEFINED, LAYOUT_RENDER_TARGET], ..sound }, "an access in no layout"),
            (Texture { layout: [LAYOUT_COMMON, LAYOUT_COPY_DEST], ..sound }, "an access the layout does not allow"),
            (Texture { layout: [LAYOUT_COMMON, LAYOUT_DISPLAYED], ..sound }, "no such layout"),
            (Texture { flags: 1, ..sound }, "a discard of what has a layout"),
        ] {
            assert_eq!(why(t).as_deref(), Some(rule));
        }
        // Out of no layout, with no stage and no access; and the discard that goes with it.
        let first = Texture { sync: [SYNC_NONE, sound.sync[1]], access: [ACCESS_NO_ACCESS, ACCESS_RENDER_TARGET], layout: [LAYOUT_UNDEFINED, LAYOUT_RENDER_TARGET], flags: 1, ..sound };
        assert_eq!(why(first), None);
        let g = Global { sync: [SYNC_ALL; 2], access: [ACCESS_COMMON, ACCESS_SHADER_RESOURCE] };
        assert!(broken(&[g], &[])[0].ends_with("accesses no global barrier takes"));
        assert_eq!(broken(&[FULL], &[]), [""; 0]);
    }
}
