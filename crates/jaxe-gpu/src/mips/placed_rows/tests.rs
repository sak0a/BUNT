use super::super::*;
use super::{Mode, copied};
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

/// The start of a placement that is not kept whole.
fn rows_of(placed: &[u8], len: usize) -> super::Copied {
    copied(placed, len, &[0; 14], true, Mode::First).unwrap()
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

/// 8 x 8 texels of four bytes, one level, in the title's 4 KiB tiles. (R32_FLOAT: only its rows
/// are kept.)
pub(super) const SMALL: [u32; 14] = [3, 0, 0, 0, 8, 0, 8, 1 | (1 << 16), 41, 1, 0, 0, 0, 0];

/// Shows `handle` a texture of [`SMALL`] that is made, or not.
fn show(handle: u64, made: bool) {
    show_of(handle, &SMALL, made);
}

fn show_of(handle: u64, desc: &[u32; 14], made: bool) {
    if made {
        NOT_OF_A_DEVICE.lock().unwrap_or_else(|e| e.into_inner()).insert(handle);
    }
    let shape = crate::texevents::handle_shape(desc, 0).unwrap();
    let hosted = crate::texevents::test_loaded(&shape, made.then(stand_in));
    with_mips(|m| {
        let r = record(m, handle).unwrap();
        r.key = crate::resource::placed_desc_key(desc);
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
    imaged_of(&SMALL, tiled, rows, mode, sent)
}

/// The same of four bytes a texel in any size, as the hand-out leaves it.
fn imaged_of(desc: &[u32; 14], tiled: &[u8], rows: usize, mode: Mode, sent: bool) -> u64 {
    let handle = placed(tiled, 0);
    show_of(handle, desc, true);
    if !sent {
        // Read from upload memory, with no device.
        NOT_OF_A_DEVICE.lock().unwrap_or_else(|e| e.into_inner()).remove(&handle);
    }
    let (mips, slices) = (desc[7] >> 16, desc[7] & 0xFFFF);
    with_mips(|m| {
        let r = record(m, handle).unwrap();
        let (_, shape, _) = r.shown.clone().unwrap();
        let (mut parts, mut copies, mut total) = (Vec::new(), Vec::new(), 0);
        for slice in 0..slices {
            for mip in 0..mips {
                let (mut at, rows, _, _) = laid(desc, mip);
                at.Offset = total;
                total += u64::from(at.Footprint.RowPitch) * u64::from(rows);
                parts.push(crate::texture::Part { mip, slice, footprint: at, rows });
                copies.push((slice * mips + mip, at));
            }
        }
        let upload = vec![0u8; total as usize].leak();
        // The hand-out's own way ([`detile`]).
        assert!(crate::texevents::streamed_rows(shape.layout(), &parts, tiled, upload.as_mut_ptr(), total, slices == 1));
        let l = r.loaded.as_mut().unwrap();
        l.sent = sent;
        l.unsent = (!sent).then(|| Unsent {
            _buffer: stand_in(),
            base: upload.as_ptr(),
            copies,
        });
        if let Some(kept) = copied(tiled, rows, desc, true, mode) {
            m.rows.keep(handle, kept, true);
        }
    });
    for level in 0..mips {
        known_to_the_device(handle, desc, level);
    }
    handle
}

/// A level as the device lays it out for a copy.
fn laid(desc: &[u32; 14], level: u32) -> Footprint {
    let (width, height) = ((desc[4] >> level).max(1), (desc[6] >> level).max(1));
    let mut at = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    at.Footprint.Format.0 = desc[8] as i32;
    (at.Footprint.Width, at.Footprint.Height, at.Footprint.Depth) = (width, height, 1);
    at.Footprint.RowPitch = (4 * width).next_multiple_of(256);
    let bytes = at.Footprint.RowPitch * (height - 1) + 4 * width;
    (at, height, u64::from(4 * width), u64::from(bytes))
}

/// Has this thread know what the device would say of `level` for [`plan`]. (One place of the cache
/// can have another level's by now: said again ahead of each question.)
fn known_to_the_device(handle: u64, desc: &[u32; 14], level: u32) {
    let (_, _, hosted) = with_mips(|m| record(m, handle).unwrap().shown.clone().unwrap());
    let (mips, slices) = (desc[7] >> 16, desc[7] & 0xFFFF);
    let mut offset = 0u64;
    for slice in 0..slices {
        offset = offset.next_multiple_of(PLACEMENT);
        let (mut at, rows, row, bytes) = laid(desc, level);
        at.Offset = offset;
        let key = FootprintKey { desc: *hosted.desc(), sub: slice * mips + level, offset };
        cached_footprint(key, || Some((at, rows, row, bytes))).unwrap();
        offset += bytes;
    }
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
        (Some("All"), Mode::All),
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
    kept.keep(100, rows_of(&row, row.len()), false);
    for handle in 1..=4 {
        kept.keep(handle, rows_of(&row, row.len()), true);
    }
    assert_eq!(kept.held(), (5, [super::LIMIT, 0]));
    // Released, then one more: nothing has to go.
    kept.forget(2);
    kept.keep(5, rows_of(&row, row.len()), true);
    assert_eq!(kept.held(), (5, [super::LIMIT, 0]));
    kept.keep(6, rows_of(&row, row.len()), true);
    assert!(kept.get(1, 4).is_none(), "the oldest");
    for handle in [3, 4, 5, 6, 100] {
        assert!(kept.get(handle, row.len()).is_some(), "{handle}");
    }
    assert!(kept.get(100, 4).unwrap().unmade);
    // The same handle again takes no second share.
    kept.keep(6, rows_of(&row[..8], 8), true);
    assert_eq!(kept.held(), (5, [super::LIMIT / 4 * 3 + 8, 0]));
    for handle in [3, 4, 5, 6, 100, 100] {
        kept.forget(handle);
    }
    assert_eq!(kept.held(), (0, [0, 0]));
    assert!(kept.shelves.iter().all(|s| s.by_age.is_empty()));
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

/// Two slices of 64 x 48 texels with all their levels, of four bytes.
const TABLE: [u32; 14] = [3, 0, 0, 0, 64, 0, 48, 2 | (7 << 16), 28, 1, 0, 0, 0, 0];

fn table_tiled(desc: &[u32; 14], seed: u8) -> Vec<u8> {
    let shape = crate::texevents::handle_shape(desc, 0).unwrap();
    // (No two texels near each other are alike.)
    (0..shape.layout().size as usize).map(|i| (i.wrapping_mul(2_654_435_761) >> 11) as u8 ^ seed).collect()
}

/// `level` of `handle` as a reader of the title's gets it.
fn level_of(handle: u64, desc: &[u32; 14], level: u32, mode: Mode) -> Option<CpuImage> {
    known_to_the_device(handle, desc, level);
    image_of(handle, level, Reader::Ramp, mode)
}

/// Every level of every slice, unpacked from the bytes the title placed, is the image that was made
/// for the card, texel for texel.
#[test]
fn a_small_tables_levels_come_from_its_placed_bytes_as_from_the_card() {
    let of = |width: u32, height: u32, mips: u32, format: u32| [3, 0, 0, 0, width, 0, height, 1 | (mips << 16), format, 1, 0, 0, 0, 0];
    for (desc, seed) in [(TABLE, 10), (of(8, 8, 1, 28), 11), (of(256, 128, 9, 29), 12), (of(256, 4, 1, 27), 13)] {
        let tiled = table_tiled(&desc, seed);
        let handle = imaged_of(&desc, &tiled, 32, Mode::All, false);
        let mut seen = std::collections::HashSet::new();
        for level in 0..desc[7] >> 16 {
            let given = levels_given();
            let ours = level_of(handle, &desc, level, Mode::All).unwrap();
            assert!(levels_given() > given, "from the placed bytes");
            let cards = level_of(handle, &desc, level, Mode::Unmade).unwrap();
            assert_eq!(ours.bytes, cards.bytes, "{desc:?} level {level}");
            let of = |i: &CpuImage| (i.width, i.height, i.depth, i.row_bytes, i.rows);
            assert_eq!(of(&ours), of(&cards));
            let (width, height) = ((desc[4] >> level).max(1), (desc[6] >> level).max(1));
            assert_eq!(of(&ours), (width, height, desc[7] & 0xFFFF, 4 * width, height));
            // Not one level for another.
            assert!(seen.insert(ours.bytes));
        }
        field_names(handle, false);
    }
}

/// How many levels came from placed bytes so far, for all tests.
fn levels_given() -> u64 {
    super::COUNTED[super::Count::Levels as usize].load(std::sync::atomic::Ordering::Relaxed)
}

/// Its upload sent, and no card to answer: a read-back fails, the kept bytes do not. What the title's
/// lists may have written, and a handle that is gone, answer nobody.
#[test]
fn a_small_tables_levels_ask_nothing_of_the_card_until_an_object_is_made() {
    let tiled = table_tiled(&TABLE, 13);
    let off = imaged_of(&TABLE, &tiled, 32, Mode::Unmade, true);
    let on = imaged_of(&TABLE, &tiled, 32, Mode::All, true);
    for level in [0, 3, 6] {
        assert!(level_of(off, &TABLE, level, Mode::Unmade).is_none());
        assert!(level_of(on, &TABLE, level, Mode::All).is_some());
        // Nor does the check stop a reader where the card fails.
        assert!(level_of(on, &TABLE, level, Mode::Check).is_some());
        assert!(level_of(on, &TABLE, level, Mode::Unmade).is_none(), "as with no switch");
    }
    assert!(level_of(on, &TABLE, 7, Mode::All).is_none(), "a level it does not have");
    // Its rows come from the same bytes.
    assert_eq!(start_of(on, 1000, Mode::All).unwrap()[..1000], tiled[..1000]);
    assert!(matches!(object_asked(on, &TABLE, 0), AtHandle::Loaded(..)));
    assert!(level_of(on, &TABLE, 0, Mode::All).is_none());
    object_gone(on);
    // Read back again: the lists may have written it.
    assert!(level_of(on, &TABLE, 0, Mode::All).is_none());
    field_names(on, false);
    assert!(image_of(on, 0, Reader::Ramp, Mode::All).is_none());
    field_names(off, false);
}

/// By default a level is read back, also of a texture so small that its rows are all of it: only
/// `all` gives levels.
#[test]
fn levels_are_read_back_unless_all_is_asked_for() {
    let desc = [3, 0, 0, 0, 8, 0, 8, 1 | (1 << 16), 28, 1, 0, 0, 0, 0];
    let tiled = table_tiled(&desc, 19);
    let handle = imaged_of(&desc, &tiled, tiled.len(), Mode::First, true);
    assert!(with_mips(|m| m.rows.placement(handle)).is_some(), "all of it is kept");
    assert!(level_of(handle, &desc, 0, Mode::First).is_none(), "from a card that does not answer");
    assert!(level_of(handle, &desc, 0, Mode::All).is_some());
    for mode in [Mode::First, Mode::All] {
        assert_eq!(start_of(handle, 32, mode).unwrap()[..32], tiled[..32]);
    }
    field_names(handle, false);
}

/// The check gives what the upload has and counts where the placed bytes are others.
#[test]
fn the_check_compares_levels_too_and_gives_what_was_read() {
    let tiled = table_tiled(&TABLE, 14);
    let handle = imaged_of(&TABLE, &tiled, 32, Mode::Check, false);
    let count = |c: super::Count| super::COUNTED[c as usize].load(std::sync::atomic::Ordering::Relaxed);
    let read = level_of(handle, &TABLE, 0, Mode::Unmade).unwrap();
    let same = count(super::Count::Same);
    assert_eq!(level_of(handle, &TABLE, 0, Mode::Check).unwrap().bytes, read.bytes);
    assert!(count(super::Count::Same) > same);
    // Other bytes kept than the ones on their way to the card.
    let other = table_tiled(&TABLE, 15);
    with_mips(|m| m.rows.keep(handle, copied(&other, 32, &TABLE, true, Mode::Check).unwrap(), true));
    let different = count(super::Count::Different);
    assert_eq!(level_of(handle, &TABLE, 0, Mode::Check).unwrap().bytes, read.bytes);
    assert!(count(super::Count::Different) > different);
    field_names(handle, false);
}

/// The rows of a table kept whole: the check reads them back too, and does not compare what is kept
/// with itself. (One level, so that its texels stand at the start with nothing between.)
#[test]
fn the_check_reads_the_rows_of_a_table_back_as_well() {
    let desc = [3, 0, 0, 0, 8, 0, 8, 1 | (1 << 16), 28, 1, 0, 0, 0, 0];
    let (tiled, other) = (table_tiled(&desc, 17), table_tiled(&desc, 18));
    let handle = imaged_of(&desc, &tiled, 32, Mode::Check, false);
    with_mips(|m| m.rows.keep(handle, copied(&other, 32, &desc, true, Mode::Check).unwrap(), true));
    assert_eq!(start_of(handle, 256, Mode::Check).unwrap()[..], tiled[..256]);
    assert_eq!(start_of(handle, 256, Mode::All).unwrap()[..256], other[..256]);
    field_names(handle, false);
}

#[test]
fn only_small_tables_on_the_card_are_kept_whole() {
    let placed = bytes(16, 8192);
    let kept = |desc: &[u32; 14], image, mode| copied(&placed, 32, desc, image, mode).map(|c| (c.bytes.len(), c.whole, c.shelf));
    assert_eq!(kept(&TABLE, true, Mode::All), Some((8192, true, 1)));
    assert_eq!(kept(&TABLE, true, Mode::Check), Some((8192, true, 1)));
    assert_eq!(kept(&TABLE, true, Mode::Unmade), None);
    // By default its rows are, as of any other.
    assert_eq!(kept(&TABLE, true, Mode::First), Some((32, false, 0)));
    // Nothing could unpack it: its rows alone, which go only with the handle.
    assert_eq!(kept(&TABLE, false, Mode::All), Some((32, false, 0)));
    assert_eq!(kept(&TABLE, false, Mode::Unmade), Some((32, false, 0)));
    let with = |word: usize, value: u32| {
        let mut desc = TABLE;
        desc[word] = value;
        desc
    };
    for whole in [with(8, 27), with(8, 29)] {
        assert_eq!(kept(&whole, true, Mode::All), Some((8192, true, 1)));
    }
    // Blocks, other formats of four bytes, a volume, several samples.
    for rows in [with(8, 98), with(8, 87), with(8, 26), with(0, 4), with(9, 4)] {
        assert_eq!(kept(&rows, true, Mode::All), Some((32, false, 0)), "{rows:?}");
    }
    let large = vec![1u8; super::WHOLE + 1];
    assert!(!copied(&large, 32, &TABLE, true, Mode::All).unwrap().whole);
    assert!(copied(&large[1..], 32, &TABLE, true, Mode::All).unwrap().whole);
    assert!(copied(&[], 32, &TABLE, true, Mode::All).is_none());
}

/// Many tables let the oldest tables go and no rows, and many rows no table.
#[test]
fn tables_and_rows_have_room_of_their_own() {
    let mut kept = super::Kept::default();
    let table = vec![7u8; super::WHOLE];
    let whole = |placed: &[u8]| copied(placed, 32, &TABLE, true, Mode::All).unwrap();
    let fit = (super::WHOLE_LIMIT / super::WHOLE) as u64;
    kept.keep(1000, rows_of(&table, 8192), true);
    for handle in 1..=fit {
        kept.keep(handle, whole(&table), true);
    }
    assert_eq!(kept.held().1, [8192, super::WHOLE_LIMIT]);
    kept.keep(fit + 1, whole(&table), true);
    assert!(kept.placement(1).is_none() && kept.placement(2).is_some() && kept.placement(fit + 1).is_some());
    assert!(kept.get(1000, 8192).is_some() && kept.placement(1000).is_none(), "rows are no placement");
    let row = vec![7u8; super::LIMIT / 2];
    for handle in [2000, 2001, 2002] {
        kept.keep(handle, rows_of(&row, row.len()), true);
    }
    assert!(kept.get(1000, 8192).is_none() && kept.placement(2).is_some());
    assert_eq!(kept.held().1, [super::LIMIT, super::WHOLE_LIMIT]);
}
