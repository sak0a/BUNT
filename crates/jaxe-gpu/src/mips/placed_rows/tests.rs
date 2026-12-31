use super::super::*;
use super::Mode;
use std::collections::BTreeSet;

thread_local! {
    /// The rebuilds this test's thread asked for.
    pub(super) static REBUILDS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The handles whose texture is a [`stand_in`]: a PC with a card would hand it to D3D12, which
/// takes it for a resource of its own. A handle's value is never used twice.
static NOT_OF_A_DEVICE: Mutex<BTreeSet<u64>> = Mutex::new(BTreeSet::new());

pub(super) fn no_device_made(handle: u64) -> bool {
    NOT_OF_A_DEVICE.lock().unwrap_or_else(|e| e.into_inner()).contains(&handle)
}

/// A texture the layout library knows nothing about: the hand-out has no
/// image for it on any machine, with or without a device.
fn placed(bytes: &[u8], rows: usize) -> u64 {
    placed_with(bytes, rows, Mode::Unmade)
}

fn placed_with(bytes: &[u8], rows: usize, mode: Mode) -> u64 {
    let handle = hand_out_placed(
        &Loaded {
            texture: 0x1000,
            desc: [0; 14],
            memory: bytes.as_ptr() as usize,
            size: bytes.len() as u64,
            rows,
        },
        mode,
    );
    field_names(handle, true);
    handle
}

/// [`memory_start`] as with no switch set.
fn memory_start(handle: u64, len: usize) -> Option<Arc<[u8]>> {
    start_of(handle, len, Mode::Unmade)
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
    unsafe { crate::host::test_card::stand_in((&raw const OBJECT).cast_mut().cast()) }
}

/// 8 x 8 texels of four bytes, one level, in the title's 4 KiB tiles.
pub(super) const SMALL: [u32; 14] = [3, 0, 0, 0, 8, 0, 8, 1 | (1 << 16), 28, 1, 0, 0, 0, 0];

/// Shows `handle` a texture of [`SMALL`] that is made, or not.
fn show(handle: u64, made: bool) {
    if made {
        NOT_OF_A_DEVICE.lock().unwrap_or_else(|e| e.into_inner()).insert(handle);
    }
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

/// A texture of [`SMALL`], placed as `tiled` in title memory, that the
/// hand-out put on the card whole: its upload, detiled, still in upload
/// memory, or `sent` (no device made it, so no card is asked for it).
fn imaged(tiled: &[u8], rows: usize, mode: Mode, sent: bool) -> u64 {
    let handle = placed(tiled, 0);
    show(handle, true);
    if !sent {
        // Read from upload memory, with no device.
        NOT_OF_A_DEVICE.lock().unwrap_or_else(|e| e.into_inner()).remove(&handle);
    }
    with_mips(|m| {
        let r = record(m, handle).unwrap();
        let (_, shape, hosted) = r.shown.clone().unwrap();
        // One level of 8 rows, as the device lays it out for a copy.
        let mut at = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        at.Footprint.Format = hosted.desc().Format;
        (at.Footprint.Width, at.Footprint.Height, at.Footprint.Depth) = (8, 8, 1);
        at.Footprint.RowPitch = 256;
        let key = FootprintKey {
            desc: *hosted.desc(),
            sub: 0,
            offset: 0,
        };
        cached_footprint(key, || Some((at, 8, 32, 7 * 256 + 32))).unwrap();
        let upload = vec![0u8; 8 * 256].leak();
        shape
            .layout()
            .detile(tiled, 0, 0, upload, 256, 8 * 256)
            .unwrap();
        let l = r.loaded.as_mut().unwrap();
        l.sent = sent;
        l.unsent = (!sent).then(|| Unsent {
            _buffer: stand_in(),
            base: upload.as_ptr(),
            copies: vec![(0, at)],
        });
        // As the hand-out does for a texture that is whole.
        if mode != Mode::Unmade {
            m.rows.keep(handle, tiled, rows, true);
        }
    });
    handle
}

fn small_tiled(seed: u8) -> Vec<u8> {
    let shape = crate::texevents::handle_shape(&SMALL, 0).unwrap();
    let size = shape.layout().size as usize;
    assert!(size >= 256);
    // (The texels are its first 256 bytes; what follows is padding.)
    let mut tiled = bytes(seed, 256);
    tiled.resize(size, 0);
    tiled
}

#[test]
fn the_rows_are_given_first_unless_that_is_turned_off() {
    for (asked, mode) in [
        (None, Mode::First),
        (Some(""), Mode::First),
        (Some("yes"), Mode::First),
        (Some("1"), Mode::First),
        (Some(" ON "), Mode::First),
        (Some("0"), Mode::Unmade),
        (Some(" Off "), Mode::Unmade),
        (Some("check"), Mode::Check),
    ] {
        assert_eq!(super::parse(asked), mode, "{asked:?}");
    }
}

#[test]
fn rows_given_first_are_the_bytes_a_rebuild_gives() {
    let tiled = small_tiled(6);
    let handle = imaged(&tiled, 256, Mode::First, false);
    for len in [4, 32, 100, 256] {
        let first = start_of(handle, len, Mode::First).unwrap();
        let rebuilt = rebuild_start(handle, len).unwrap();
        assert_eq!(rebuilt[..], tiled[..len]);
        assert_eq!(first[..len], rebuilt[..]);
        // With no switch, and with the check, what was read is what is given.
        for mode in [Mode::Unmade, Mode::Check] {
            assert_eq!(start_of(handle, len, mode).unwrap()[..], rebuilt[..]);
        }
    }
    // More than was kept: rebuilt, not cut short.
    assert_eq!(
        start_of(handle, 300, Mode::First).unwrap()[..],
        tiled[..300]
    );
    field_names(handle, false);
}

#[test]
fn rows_given_first_ask_nothing_of_the_card() {
    let tiled = small_tiled(7);
    let row = Some(&tiled[..32]);
    let before = REBUILDS.get();
    let rebuilds = || REBUILDS.get() - before;
    // Sent, and no card to answer: any read-back fails.
    let off = imaged(&tiled, 32, Mode::Unmade, true);
    assert!(start_of(off, 32, Mode::Unmade).is_none());
    assert_eq!(rebuilds(), 1);
    let on = imaged(&tiled, 32, Mode::First, true);
    assert_eq!(start_of(on, 32, Mode::First).as_deref(), row);
    assert_eq!(rebuilds(), 1, "no rebuild was tried");
    // The check reads back first. A card that fails it does not stop the
    // title while its rows are kept.
    assert_eq!(start_of(on, 32, Mode::Check).as_deref(), row);
    assert_eq!(rebuilds(), 2);
    for handle in [off, on] {
        field_names(handle, false);
    }
}

#[test]
fn rows_go_before_the_titles_lists_can_write_the_texture() {
    let tiled = small_tiled(8);
    let handle = imaged(&tiled, 32, Mode::First, true);
    assert!(start_of(handle, 32, Mode::First).is_some());
    assert!(matches!(
        object_asked(handle, &SMALL, 0),
        AtHandle::Loaded(..)
    ));
    assert!(start_of(handle, 32, Mode::First).is_none());
    object_gone(handle);
    assert!(start_of(handle, 32, Mode::First).is_none());
    field_names(handle, false);
}

#[test]
fn a_difference_is_counted_only_where_the_bytes_differ() {
    assert!(super::compared(1, &[1, 2, 3], &[1, 2, 3]));
    assert!(super::compared(1, &[1, 2, 3], &[1, 2]));
    assert!(!super::compared(1, &[1, 2, 3], &[1, 9, 3]));
}

#[test]
fn the_limit_lets_the_oldest_rebuildable_rows_go_and_no_others() {
    let mut kept = super::Kept::default();
    let row = vec![7u8; super::LIMIT / 4];
    kept.keep(100, &row, row.len(), false);
    for handle in 1..=4 {
        kept.keep(handle, &row, row.len(), true);
    }
    assert_eq!(kept.held(), (5, super::LIMIT));
    // Released, then one more: nothing has to go.
    kept.forget(2);
    kept.keep(5, &row, row.len(), true);
    assert_eq!(kept.held(), (5, super::LIMIT));
    kept.keep(6, &row, row.len(), true);
    assert!(kept.get(1, 4).is_none(), "the oldest");
    for handle in [3, 4, 5, 6, 100] {
        assert!(kept.get(handle, row.len()).is_some(), "{handle}");
    }
    assert!(kept.get(100, 4).unwrap().unmade);
    // The same handle again takes no second share.
    kept.keep(6, &row[..8], 8, true);
    assert_eq!(kept.held(), (5, super::LIMIT / 4 * 3 + 8));
    for handle in [3, 4, 5, 6, 100, 100] {
        kept.forget(handle);
    }
    assert_eq!(kept.held(), (0, 0));
    assert!(kept.by_age.is_empty());
}

#[test]
fn a_read_is_settled_once_the_card_has_passed_what_was_sent() {
    // (No other test's submission has these numbers.)
    let of = |n: u64| {
        let behind = super::BEHIND.lock().unwrap_or_else(|e| e.into_inner());
        behind.iter().filter(|b| b.0 == n).count()
    };
    let (a, b) = (u64::MAX - 2, u64::MAX - 1);
    super::behind(a);
    super::behind(b);
    super::settle_at(a - 1);
    assert_eq!((of(a), of(b)), (1, 1));
    super::settle_at(a);
    assert_eq!((of(a), of(b)), (0, 1));
    super::settle_at(b);
    assert_eq!((of(a), of(b)), (0, 0));
}

#[test]
fn readers_beside_a_release_get_its_exact_bytes_or_none() {
    let tiled = small_tiled(9);
    for _ in 0..50 {
        let handle = imaged(&tiled, 32, Mode::First, true);
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    start.wait();
                    for _ in 0..20 {
                        if let Some(b) = start_of(handle, 32, Mode::First) {
                            assert_eq!(b[..], tiled[..32]);
                        }
                    }
                });
            }
            start.wait();
            field_names(handle, false);
        });
        assert!(start_of(handle, 32, Mode::First).is_none());
    }
}
