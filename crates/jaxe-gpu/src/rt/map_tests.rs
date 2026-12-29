//! The record of structures ([`MAP`]) without a card: structures in buffers whose methods are
//! never called but to count references.

use super::*;

/// Buffer `n` of a few, told apart by address.
pub(super) fn buffer(n: usize) -> ID3D12Resource {
    unsafe extern "system" fn counted(_: *mut core::ffi::c_void) -> u32 {
        1
    }
    type Table = [unsafe extern "system" fn(*mut core::ffi::c_void) -> u32; 16];
    static TABLE: Table = [counted; 16];
    struct Object(#[allow(dead_code)] *const Table);
    // SAFETY: only read, by any thread.
    unsafe impl Sync for Object {}
    static OBJECTS: [Object; 32] = [const { Object(&raw const TABLE) }; 32];
    // SAFETY: an object that lives for ever, whose table answers AddRef and Release (entries 1
    // and 2), the only calls the tests make.
    unsafe { ID3D12Resource::from_raw((&raw const OBJECTS[n]).cast_mut().cast()) }
}

/// A structure of 4096 bytes in `buffer`, a build's.
pub(super) fn structure(top: bool, gpu: u64, buffer: ID3D12Resource) -> Structure {
    Structure {
        retained: None,
        resource: buffer,
        gpu,
        size: 4096,
        lease: None,
        span: None,
        top,
        layout: BuildLayout::default(),
        holds: None,
        range: None,
        ranges: None,
        compactable: true,
        compacted: None,
        updated: None,
    }
}

/// The compacted size `size` as the card wrote it.
fn written(size: u64) -> (Arc<PostBuild>, u32) {
    let data = Box::leak(Box::new(size));
    let post = PostBuild {
        resource: buffer(0),
        data: (&raw mut *data).cast(),
    };
    (Arc::new(post), 0)
}

#[test]
fn a_structure_copied_onto_itself_is_left_alone_in_every_mode() {
    const BOTTOM: u64 = 0x1_0000;
    const TOP: u64 = 0x2_0000;
    let mut bottom = structure(false, BOTTOM, buffer(1));
    bottom.compacted = Some(written(1024));
    let built = BTreeMap::from([
        (BOTTOM, bottom),
        (TOP, structure(true, TOP, buffer(1))),
    ]);
    for at in [BOTTOM, TOP] {
        for compacts in [false, true] {
            assert_eq!(
                copy_of(Some(&built), at, at, compacts),
                CopyOf::InPlace,
                "{at:#x} onto itself, compacting: {compacts}"
            );
        }
    }
    // To another place: a clone of the whole, or the compacted size.
    let made = |compact: Option<u64>, size| CopyOf::Made {
        compact,
        size,
        array: None,
    };
    let to = 0x3_0000;
    assert_eq!(copy_of(Some(&built), to, BOTTOM, false), made(None, 4096));
    assert_eq!(copy_of(Some(&built), to, BOTTOM, true), made(Some(1024), 1024));
    assert_eq!(copy_of(Some(&built), to, TOP, true), made(None, 4096));
    // Over one that stands.
    assert_eq!(copy_of(Some(&built), TOP, BOTTOM, false), made(None, 4096));
    // From where none stands, also onto itself: as before, there is nothing to copy.
    assert_eq!(copy_of(Some(&built), BOTTOM, to, false), CopyOf::Nothing);
    assert_eq!(copy_of(Some(&built), to, to, true), CopyOf::Nothing);
    assert_eq!(copy_of(None, TOP, TOP, false), CopyOf::Nothing);
}
