//! The title's barriers, copies and clears from its calls to the card's times by kind.

use super::*;
use crate::cardzones::{barriers_so_far, landed, marks_of, told_so_far};
use crate::descriptor::RtvRecord;
use crate::host::{stand_in, test_card};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

const COUNTED: (&str, &str) = ("BUNT_CARD_TIMES", "1");

/// A texture of the title's (`flags`: 1 a target, 2 depth) at an address of its own.
fn texture(format: DXGI_FORMAT, width: u64, height: u32, flags: u32) -> This {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x1_0000_0000);
    let at = NEXT.fetch_add(1 << 20, std::sync::atomic::Ordering::Relaxed);
    crate::resource::target_for_test(at, stand_in::picture(format, width, height), 1, flags, false).0
}

/// A view of the whole of `resource`, as its creation records it.
fn view(resource: This) -> RtvRecord {
    let mut slot = [0u64; 14];
    crate::descriptor::create_rtv(std::ptr::null(), resource, std::ptr::null(), slot.as_mut_ptr() as u64);
    crate::descriptor::rtv_record(slot.as_ptr() as u64).unwrap()
}

/// A barrier call of the title's: `kind` 2 a buffer's, 1 a texture's, its records of `words`.
fn barrier_of(list: This, kind: u32, words: &[u32]) {
    #[repr(C)]
    struct Group(u32, u32, *const u32);
    let group = Group(kind, 1, words.as_ptr());
    barrier_groups(list, 1, std::ptr::from_ref(&group).cast());
}

fn buffer(list: This, sync: [u32; 2], access: [u32; 2]) {
    #[repr(C, align(8))]
    struct Record([u32; 10]);
    let r = Record([sync[0], sync[1], access[0], access[1], 0, 0, 0, 0, 0, 0]);
    barrier_of(list, 2, &r.0);
}

fn moved(list: This, texture: This, sync: [u32; 2], access: [u32; 2], layout: [u32; 2]) {
    #[repr(C, align(8))]
    struct Record([u32; 16]);
    let at = texture as u64;
    let [low, high] = [at as u32, (at >> 32) as u32];
    let whole = u32::MAX;
    let r = [sync[0], sync[1], access[0], access[1], layout[0], layout[1], low, high, whole, 0, 0, 0, 0, 0, 0, 0];
    barrier_of(list, 1, &Record(r).0);
}

const COMPUTE: u32 = 0x80;
const PIXEL: u32 = 0x10;
const TARGET: u32 = 0x40;
const INDIRECT: u32 = 0x800;
const WRITE: u32 = 0x10;
const READ: u32 = 0x80;
const COLOUR: u32 = 0x8;
const ARGUMENT: u32 = 0x200;

/// The title's calls of every kind, into `list`.
fn record(list: This) {
    let [screen, other] = [0; 2].map(|_| texture(DXGI_FORMAT_R8G8B8A8_UNORM, 2560, 1440, 1));
    // Three in a row: two of one kind and one that empties the L2 for what was only read.
    buffer(list, [COMPUTE; 2], [WRITE, READ]);
    buffer(list, [COMPUTE; 2], [WRITE, READ]);
    buffer(list, [INDIRECT, COMPUTE], [ARGUMENT, WRITE]);
    clear_rtv_as(list, view(screen), &[0.0; 4], 0, std::ptr::null());
    moved(list, screen, [TARGET, PIXEL], [COLOUR, READ], [2, 6]);
    // SAFETY: plain numbers; of a subresource the first is its index.
    let part = |resource| CopyLocation { resource, kind: 0, footprint: unsafe { std::mem::zeroed() } };
    copy_texture_region(list, &part(other), 0, 0, 0, &part(screen), std::ptr::null());
    copy_texture_region(list, &part(other), 0, 0, 0, &part(screen), &[0, 0, 0, 64, 32, 1]);
    sync_wait(list, 0, 0, 0, 0);
}

#[test]
fn each_kind_of_the_titles_work_is_marked_and_counted_by_itself() {
    if test_card::apart_with(&[COUNTED]) {
        return;
    }
    let list = a_list_of_stand_ins();
    record(list);
    let host = host_list(list).unwrap();
    let marks: Vec<_> = marks_of(host).into_iter().filter(|m| m.1.is_some()).collect();
    let said: Vec<_> = marks.iter().map(|(name, kind, calls, parts)| format!("{name} | {} | {calls} {parts}", kind.unwrap().text())).collect();
    assert_eq!(said, [
        "title: barriers | shader writes > reads, front waits | 2 2",
        "title: barriers | arguments or indices > shader writes, L2 emptied, after reads alone, front waits | 1 1",
        "title: clears | RGBA8 2560x1440, not bound | 1 1",
        "title: barriers | targets > reads, layout, targets flushed, front waits, for a copy alone | 1 1",
        "title: copies of texture parts | between textures, above 1024x1024 RGBA8 | 1 3686400",
        "title: copies of texture parts | between textures, up to 64x64 RGBA8 | 1 2048",
        "title: pipeline syncs | anything > anything, targets flushed, L2 emptied, front waits | 1 1",
    ]);

    // And when the card has run it: a thousand ticks from each timestamp to the next.
    host.close();
    landed(0, host, Default::default());
    let lines = told_so_far(0);
    let has = |i: usize, parts: &[&str]| parts.iter().for_each(|p| assert!(lines[i].contains(p), "{p}\nin {}", lines[i]));
    has(0, &[
        "4000.000 ms in 5.0 calls of 5.0 barriers",
        "shader writes > reads, front waits 1000.000 (2.0, 2.0, 1.0, 1000.000)",
        "the card's front waits for a copy beside a texture's read alone 1000.000 (1.0)",
    ]);
    has(1, &["2000.000 ms in 2.0 copies of 3.688 million texels"]);
    has(2, &["RGBA8 2560x1440, not bound [then read 1.0] 1000.000 (1.0, 1000.000)"]);
    // Where they stand, and what they move: read by pixels, which the layer lets copies do too.
    let barriers = barriers_so_far(0);
    let moved = "the list's start > the list's end [targets > reads, layout, targets flushed, front waits, for a copy alone] \
                 [stages 0x40>0x210, RGBA8 2560x1440 2>1] 1000.000 (1.0, longest 1000.000)";
    assert!(barriers.contains(moved), "{barriers}");
    assert!(barriers.contains("[stages 0x800>0x80]"), "{barriers}");
}

#[test]
fn nothing_is_told_apart_or_timed_without_the_switch() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "0")]) {
        return;
    }
    let list = a_list_of_stand_ins();
    record(list);
    let host = host_list(list).unwrap();
    assert!(marks_of(host).is_empty());
    host.close();
    assert_eq!(stand_in::stamps(host.list.as_raw() as usize), 0);
    assert!(!host.zones.cleared.any());
    // Its work is there all the same.
    assert_eq!(stand_in::globals(host.list.as_raw() as usize).len(), 4);
}

#[test]
fn the_sampled_times_tell_no_kinds() {
    if test_card::apart_with(&[("BUNT_CARD_TIMES", "sample")]) {
        return;
    }
    let list = a_list_of_stand_ins();
    record(list);
    let host = host_list(list).unwrap();
    assert!(marks_of(host).iter().all(|m| m.1.is_none()));
    assert!(!host.zones.cleared.any());
}

#[test]
fn a_view_says_its_level_and_slices() {
    let shows = |desc: [u32; 6], depth| {
        let mut slot = [0u64; 14];
        crate::descriptor::create_rtv(std::ptr::null(), std::ptr::null(), &desc, slot.as_mut_ptr() as u64);
        crate::descriptor::rtv_record(slot.as_ptr() as u64).unwrap().shows(depth)
    };
    // A texture's level, an array's slices, a volume's; the same of depth views, behind their flags.
    assert_eq!(shows([26, 4, 2, 0, 0, 0], false), (26, 2, 1));
    assert_eq!(shows([26, 5, 1, 4, 6, 0], false), (26, 1, 6));
    assert_eq!(shows([26, 7, 4, 6, 0, 0], false), (26, 0, 6));
    assert_eq!(shows([26, 8, 3, 0, 16, 0], false), (26, 3, 16));
    assert_eq!(shows([40, 3, 1, 2, 0, 0], true), (40, 2, 1));
    assert_eq!(shows([40, 4, 0, 0, 1, 4], true), (40, 0, 4));
}
