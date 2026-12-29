use super::super::*;
use windows::core::Interface;

/// A texture the layout library knows nothing about: the hand-out has no
/// image for it on any machine, with or without a device.
fn placed(bytes: &[u8], rows: usize) -> u64 {
    let handle = hand_out_loaded(&Loaded {
        texture: 0x1000,
        desc: [0; 14],
        memory: bytes.as_ptr() as usize,
        size: bytes.len() as u64,
        rows,
    });
    field_names(handle, true);
    handle
}

fn bytes(seed: u8, n: usize) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(31) ^ seed).collect()
}

#[test]
fn a_texture_with_no_image_still_answers_the_row_reader() {
    // One row of eight dwords: a texture of width field 13.
    let mut memory = bytes(1, 4096);
    let expected = memory[..32].to_vec();
    let handle = placed(&memory, 32);
    // The place gives the title's pages back once it ends.
    memory.fill(0);
    drop(memory);
    assert!(
        rebuild_start(handle, 32).is_none(),
        "nothing to rebuild from"
    );
    assert_eq!(memory_start(handle, 32).as_deref(), Some(&expected[..]));
    assert_eq!(memory_start(handle, 32).as_deref(), Some(&expected[..]));
    field_names(handle, false);
}

#[test]
fn a_reader_gets_all_it_asked_for_or_all_the_title_placed() {
    let long = bytes(2, 100);
    let part = placed(&long, 32);
    assert_eq!(memory_start(part, 8).unwrap().len(), 32);
    assert!(
        memory_start(part, 33).is_none(),
        "the placement has more than was kept"
    );
    let short = placed(&long[..20], 32);
    assert_eq!(memory_start(short, 32).as_deref(), Some(&long[..20]));
    let none = placed(&long, 0);
    assert!(memory_start(none, 1).is_none());
    for h in [part, short, none] {
        field_names(h, false);
    }
}

#[test]
fn a_released_handle_answers_nothing_and_the_next_one_its_own_bytes() {
    let (a, b) = (bytes(3, 64), bytes(4, 64));
    let first = placed(&a, 64);
    field_names(first, false);
    assert!(memory_start(first, 64).is_none());
    let second = placed(&b, 64);
    assert_ne!(first, second);
    assert!(memory_start(first, 64).is_none());
    assert_eq!(memory_start(second, 64).as_deref(), Some(&b[..]));
    field_names(second, false);
}

/// A resource whose methods are never called but to count its references.
pub(super) fn stand_in() -> ID3D12Resource {
    unsafe extern "system" fn counted(_: *mut core::ffi::c_void) -> u32 {
        1
    }
    static TABLE: [unsafe extern "system" fn(*mut core::ffi::c_void) -> u32; 16] = [counted; 16];
    struct Object(
        #[allow(dead_code)] *const [unsafe extern "system" fn(*mut core::ffi::c_void) -> u32; 16],
    );
    // SAFETY: only read, by any thread.
    unsafe impl Sync for Object {}
    static OBJECT: Object = Object(&raw const TABLE);
    // SAFETY: an object that lives for ever, whose table answers AddRef and
    // Release (entries 1 and 2), the only calls the tests make.
    unsafe { ID3D12Resource::from_raw((&raw const OBJECT).cast_mut().cast()) }
}

/// 8 x 8 texels of four bytes, one level, in the title's 4 KiB tiles.
pub(super) const SMALL: [u32; 14] = [3, 0, 0, 0, 8, 0, 8, 1 | (1 << 16), 28, 1, 0, 0, 0, 0];

/// Shows `handle` a texture of [`SMALL`] that is made, or not.
fn show(handle: u64, made: bool) {
    let shape = crate::texevents::handle_shape(&SMALL, 0).unwrap();
    let hosted = crate::texevents::test_loaded(&shape, made.then(stand_in));
    with_mips(|m| {
        let r = record(m, handle).unwrap();
        r.key = crate::resource::placed_desc_key(&SMALL);
        r.shown = Some((0, shape, hosted));
    });
}

#[test]
fn a_made_object_ends_the_rows_and_a_refused_one_does_not() {
    let memory = bytes(5, 256);
    for made in [false, true] {
        let handle = placed(&memory, 32);
        show(handle, made);
        assert!(memory_start(handle, 32).is_some());
        let answer = object_asked(handle, &SMALL, 0);
        assert_eq!(matches!(answer, AtHandle::Loaded(..)), made);
        // Its lists may have written it: also once the object is gone.
        assert_eq!(memory_start(handle, 32).is_none(), made);
        if made {
            object_gone(handle);
            assert!(memory_start(handle, 32).is_none());
        }
        field_names(handle, false);
    }
}
