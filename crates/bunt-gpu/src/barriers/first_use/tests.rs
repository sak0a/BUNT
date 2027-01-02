//! The title's own barrier calls, down to what the host's list is given and to the submission.

use super::super::{
    ACCESS_COMMON, GROUP_TEXTURE, Group, LAYOUT_COMMON, LAYOUT_DEPTH_STENCIL_WRITE, LAYOUT_RENDER_TARGET,
    LAYOUT_SHADER_RESOURCE, LAYOUT_UNORDERED_ACCESS, SYNC_ALL, TextureRecord, WHOLE, title_groups,
};
use super::*;
use crate::host::{stand_in, test_card};
use crate::object::This;
use crate::resource::HostTexture;
use std::sync::Arc;
use windows::core::Interface;

const APART: (&str, &str) = ("BUNT_CARD_TIMES", "0");

/// The title makes a texture at an address of its own for each call.
fn target(levels: u16, pooled: bool) -> (This, Arc<HostTexture>, usize) {
    texture(levels, 1, pooled)
}

/// The same with `flags`: 1 a target, 2 depth, 4 unordered access.
fn texture(levels: u16, flags: u32, pooled: bool) -> (This, Arc<HostTexture>, usize) {
    static NEXT: AtomicU64 = AtomicU64::new(0x1_0000_0000);
    let at = NEXT.fetch_add(1 << 20, Ordering::Relaxed);
    let texture = crate::heaps::stand_in::buffer();
    let name = texture.as_raw() as usize;
    let (object, host) = crate::resource::target_for_test(at, texture, levels, flags, pooled);
    (object, host, name)
}

fn level(mip: u32) -> [u32; 6] {
    [mip, 1, 0, 1, 0, 1]
}

/// The title's barrier call in `list`: `sub` of `object` from one layout to another.
fn barrier(list: &HostList, object: This, sub: [u32; 6], layout: [u32; 2], flags: u32) {
    barrier_after(SYNC_ALL, list, object, sub, layout, flags);
}

/// The same, waiting for `before`.
fn barrier_after(before: u32, list: &HostList, object: This, sub: [u32; 6], layout: [u32; 2], flags: u32) {
    let record = TextureRecord {
        sync: [before, SYNC_ALL],
        access: [ACCESS_COMMON; 2],
        layout,
        resource: object as usize,
        sub,
        flags,
        _pad: 0,
    };
    let group = Group {
        kind: GROUP_TEXTURE,
        count: 1,
        records: std::ptr::from_ref(&record).cast(),
    };
    title_groups(list, 1, std::ptr::from_ref(&group).cast());
}

/// Whether each texture barrier `list` was given discards, in its order.
fn discards(list: &HostList, of: usize) -> Vec<bool> {
    let given = stand_in::textures(list.list.as_raw() as usize);
    given.into_iter().filter(|t| t.0 == of).map(|t| t.2 & DISCARD != 0).collect()
}

fn new_list() -> HostList {
    stand_in::install_once().new_list().unwrap()
}

fn submit(lists: &[&HostList]) {
    for list in lists {
        list.close();
    }
    stand_in::install_once().execute(lists);
}

const INTO: [u32; 2] = [LAYOUT_UNDEFINED, LAYOUT_RENDER_TARGET];
const OUT: [u32; 2] = [LAYOUT_RENDER_TARGET, LAYOUT_UNDEFINED];

#[test]
fn a_texture_that_shares_memory_is_discarded_at_its_first_use_alone() {
    if test_card::apart_with(&[APART]) {
        return;
    }
    let (object, _, name) = target(1, true);
    // One with memory of its own comes ready.
    let (own, _, own_name) = target(1, false);
    let first = new_list();
    // The title puts it out of use with those it shares pages with, before it is ever used.
    barrier(&first, object, WHOLE, [LAYOUT_COMMON, LAYOUT_UNDEFINED], 0);
    for texture in [object, own] {
        barrier(&first, texture, WHOLE, INTO, 0);
        barrier(&first, texture, WHOLE, [LAYOUT_RENDER_TARGET, LAYOUT_SHADER_RESOURCE], 0);
        barrier(&first, texture, WHOLE, [LAYOUT_SHADER_RESOURCE, LAYOUT_UNDEFINED], 0);
        barrier(&first, texture, WHOLE, INTO, 0);
    }
    assert_eq!(discards(&first, name), [false, true, false, false, false], "at the first use, once");
    assert_eq!(discards(&first, own_name), [false; 4], "one with memory of its own");
    submit(&[&first]);
    let later = new_list();
    barrier(&later, object, WHOLE, OUT, 0);
    barrier(&later, object, WHOLE, INTO, 0);
    assert_eq!(discards(&later, name), [false, false], "it was used before");
}

#[test]
fn every_list_recorded_before_the_first_is_submitted_discards() {
    if test_card::apart_with(&[APART]) {
        return;
    }
    let (object, _, name) = target(1, true);
    let lists = [new_list(), new_list()];
    for list in &lists {
        barrier(list, object, WHOLE, INTO, 0);
        assert_eq!(discards(list, name), [true]);
        barrier(list, object, WHOLE, OUT, 0);
    }
    // One that only puts it out of use, submitted ahead, takes nothing into use.
    let ahead = new_list();
    barrier(&ahead, object, WHOLE, [LAYOUT_COMMON, LAYOUT_UNDEFINED], 0);
    submit(&[&ahead]);
    let third = new_list();
    barrier(&third, object, WHOLE, INTO, 0);
    assert_eq!(discards(&third, name), [true]);
    // The card runs the second first.
    submit(&[&lists[1], &lists[0]]);
    let after = new_list();
    barrier(&after, object, WHOLE, INTO, 0);
    assert_eq!(discards(&after, name), [false]);
}

#[test]
fn levels_taken_into_use_apart_are_discarded_apart() {
    if test_card::apart_with(&[APART]) {
        return;
    }
    let (object, _, name) = target(3, true);
    let list = new_list();
    let into = [LAYOUT_UNDEFINED, LAYOUT_UNORDERED_ACCESS];
    barrier(&list, object, level(0), into, 0);
    // The title's own discard is its first use of that level.
    barrier(&list, object, level(1), into, DISCARD);
    barrier(&list, object, level(1), into, 0);
    barrier(&list, object, level(0), into, 0);
    assert_eq!(discards(&list, name), [true, true, false, false]);
    submit(&[&list]);
    let next = new_list();
    barrier(&next, object, level(1), into, 0);
    barrier(&next, object, level(2), into, 0);
    assert_eq!(discards(&next, name), [false, true]);
    submit(&[&next]);
    let last = new_list();
    (0..3).for_each(|mip| barrier(&last, object, level(mip), into, 0));
    assert_eq!(discards(&last, name), [false; 3]);
}

#[test]
fn what_the_titles_events_filled_is_kept() {
    if test_card::apart_with(&[APART]) {
        return;
    }
    let (object, host, name) = target(1, true);
    host.feed();
    let list = new_list();
    barrier(&list, object, WHOLE, [LAYOUT_UNDEFINED, LAYOUT_SHADER_RESOURCE], 0);
    assert_eq!(discards(&list, name), [false]);
}

#[test]
fn the_switch_leaves_the_titles_barriers_as_they_are() {
    if test_card::apart_with(&[APART, ("BUNT_ALIAS_INIT", " 0 ")]) {
        return;
    }
    let (object, _, name) = target(1, true);
    let list = new_list();
    barrier(&list, object, WHOLE, INTO, 0);
    barrier(&list, object, WHOLE, INTO, DISCARD);
    assert_eq!(discards(&list, name), [false, true]);
}

#[test]
fn the_discard_given_waits_for_who_had_the_memory_before() {
    if test_card::apart_with(&[APART]) {
        return;
    }
    // A target, a depth texture, and one with depth and unordered access.
    for (flags, into) in [(1, LAYOUT_RENDER_TARGET), (2, LAYOUT_DEPTH_STENCIL_WRITE), (6, LAYOUT_DEPTH_STENCIL_WRITE)] {
        let (object, _, name) = texture(1, flags, true);
        let list = new_list();
        barrier_after(SYNC_NONE, &list, object, WHOLE, [LAYOUT_UNDEFINED, into], 0);
        let given = stand_in::textures(list.list.as_raw() as usize);
        let mine: Vec<_> = given.iter().filter(|t| t.0 == name).map(|t| (t.2 & DISCARD, t.3)).collect();
        assert_eq!(mine, [(DISCARD, SYNC_ALL)], "flags {flags}");
    }
}
