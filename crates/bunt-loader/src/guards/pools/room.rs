//! Three of the title's pools with more places, if asked.
//!
//! The title asks its table of sizes for the number of places just before it
//! makes a pool. At two such calls it now gets more:
//!
//! - **Pieces of the lists of files that something waits for.** 104,000 with
//!   the Series X's settings and 70,000 with the Series S's. Five players'
//!   games ended at `+0x3E42D40`, one of them some seconds after the distance
//!   of detail and of textures was set to 4 (VODKA #931). With the title's own
//!   distance up to 36,715 were seen taken. Now 200,000. A piece is named in
//!   18 bits.
//! - **Records of the world's objects that are there in full**
//!   ([`super::objects`]). 1,500, now 3,000. Named in 17 bits. Whoever goes
//!   over the pool reads from it how many places it has. One list on a stack
//!   has 20 bytes for each, 60 KB then.
//!
//! The third has its number in the title's code, next to its bytes:
//!
//! - **Lists of what stands in the world and in its rooms.** 25,000 places.
//!   One game ended at `+0x43585C`. Up to 12,309 were seen taken. Now 50,000,
//!   as a list's own length has 16 bits.
//!
//! Their memory comes from a heap of the title's with a size for each console,
//! which its start leaves nearly full. It is made larger by more than they
//! take. Nothing of this is saved with a game.
//!
//! The pool of models stays as it is ([`super::models`] says why).
//!
//! Off: no long session has been played with them here. More places put the
//! end off if something leaks. They do not mend that.
//!
//! The pieces and the lists are from Mandy (1a83da88, `crowd_room.rs`, and
//! 5f5b1d0b, `list_room.rs`), the records from Darner (bc59b57d,
//! `object_room.rs`), the calls and the heap also from Coroq (c2de8955,
//! `hooks/asset_requests.rs`, which has run the title's own code with 262,128
//! pieces), and what goes by the number of records from LarpCity
//! (`object_room.rs`). All are GPL-3.0-or-later. Written anew.

use super::super::Image;
use super::{SIZES, SIZES_CODE};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(in super::super) const SWITCH: &str = "BUNT_POOL_ROOM";

/// `mov r8d, [the pool's name]`, and behind it the title's question.
const PIECES_NAMED: usize = 0x1D4_B87D;
const PIECES_NAME: [u8; 6] = [0x41, 0xB8, 0xFA, 0x2D, 0xE9, 0x77];
const PIECES_ASKED: usize = 0x1D4_B890;
const PIECES: u32 = 200_000;
const RECORDS_ASKED: usize = 0x5BB_10E0;
const RECORDS: u32 = 3_000;
/// The bytes of a place, and four beside it.
const PIECE_BYTES: u64 = 0x30 + 4;
const RECORD_BYTES: u64 = 0x730 + 4;
/// The fewest places the title gives each.
const PIECES_WERE: u32 = 70_000;
const RECORDS_WERE: u32 = 1_500;

/// `mov dword [rcx], places`; `mov rsi, rcx`; `mov edx, their bytes`
const LISTS: usize = 0x5AD_7A27;
const LISTS_WERE: u32 = 25_000;
const LIST_PLACES: u32 = 50_000;
const LIST_BYTES: u32 = 0x50;
const _: () = assert!(LIST_PLACES <= 0xFFFF && PIECES < (1 << 18) - 2 && RECORDS < (1 << 17) - 2);

/// The heap's size for the Series S and for the Series X (`u64`), in pages of
/// 2 MiB.
const HEAP: [(usize, u64); 2] = [(0x618_6280, 0x1020_0000), (0x618_62D0, 0x2540_0000)];
const PAGE: u64 = 2 << 20;

static TITLE_SIZES: AtomicUsize = AtomicUsize::new(0);

/// What the three take more, at the most.
const fn more_bytes() -> u64 {
    (PIECES - PIECES_WERE) as u64 * PIECE_BYTES
        + (RECORDS - RECORDS_WERE) as u64 * RECORD_BYTES
        + (LIST_PLACES - LISTS_WERE) as u64 * LIST_BYTES as u64
}

/// What the heap gets more: that in whole pages, and a page for what the
/// heap keeps beside each block.
const fn more_heap() -> u64 {
    more_bytes().next_multiple_of(PAGE) + PAGE
}

const fn lists(places: u32) -> [u8; 14] {
    let [a, b, c, d] = places.to_le_bytes();
    let [e, f, g, h] = (places * LIST_BYTES).to_le_bytes();
    [0xC7, 0x01, a, b, c, d, 0x48, 0x89, 0xCE, 0xBA, e, f, g, h]
}

const fn asks(at: usize) -> [u8; 5] {
    let [a, b, c, d] = (SIZES.wrapping_sub(at + 5) as u32).to_le_bytes();
    [0xE8, a, b, c, d]
}

/// What the title's table says, but no fewer than `places`. Where the title
/// says nothing of a pool, that stays.
fn no_fewer(places: u32, table: usize, buckets: u32, name: u32, without: u32) -> u32 {
    // SAFETY: the function the title's call named, with that call's arguments.
    let title: extern "system" fn(usize, u32, u32, u32) -> u32 =
        unsafe { std::mem::transmute(TITLE_SIZES.load(Ordering::Acquire)) };
    let were = title(table, buckets, name, without);
    if were == without {
        return were;
    }
    let places = were.max(places);
    tracing::info!(
        were,
        places,
        "guard: a pool of the title's has more room ({SWITCH})"
    );
    places
}

extern "system" fn pieces(table: usize, buckets: u32, name: u32, without: u32) -> u32 {
    no_fewer(PIECES, table, buckets, name, without)
}

extern "system" fn records(table: usize, buckets: u32, name: u32, without: u32) -> u32 {
    no_fewer(RECORDS, table, buckets, name, without)
}

/// # Safety
/// [`super::super::install_guards`]'s contract.
pub(in super::super) unsafe fn install(image: Image) -> Result<(), String> {
    let calls = [
        (PIECES_ASKED, pieces as *const () as usize),
        (RECORDS_ASKED, records as *const () as usize),
    ];
    image.holds(&[
        (SIZES, &SIZES_CODE),
        (PIECES_NAMED, &PIECES_NAME),
        (PIECES_ASKED, &asks(PIECES_ASKED)),
        (RECORDS_ASKED, &asks(RECORDS_ASKED)),
        (LISTS, &lists(LISTS_WERE)),
        (HEAP[0].0, &HEAP[0].1.to_le_bytes()),
        (HEAP[1].0, &HEAP[1].1.to_le_bytes()),
    ])?;
    TITLE_SIZES.store(image.base + SIZES, Ordering::Release);
    let why = |at: usize| move |why: crate::detour::DetourError| format!("title+{at:#x}: {why}");
    // The heap first: larger alone it only has more to spare.
    for (at, size) in HEAP {
        let more = (size + more_heap()).to_le_bytes();
        // SAFETY: a number of the title's, compared above; no thread reads it yet.
        unsafe { crate::patch(image.base + at, &size.to_le_bytes(), &more) }.map_err(why(at))?;
    }
    for (at, hook) in calls {
        // SAFETY: a whole call, compared above; the hook takes and gives what
        // the function does; no thread runs the title yet.
        unsafe { crate::call_site(image.base + at, &asks(at), hook) }.map_err(why(at))?;
    }
    // SAFETY: three whole instructions, compared above, with two other numbers.
    unsafe { crate::patch(image.base + LISTS, &lists(LISTS_WERE), &lists(LIST_PLACES)) }
        .map_err(why(LISTS))
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::super::selected;
    use super::super::super::testing::Title;
    use super::*;

    const PIECES_ID: u32 = 0x77E9_2DFA;

    /// The title's look into its sizes, and the two calls of it as functions
    /// with the look's arguments.
    fn stand_in() -> Title {
        let asked = [PIECES_ASKED, RECORDS_ASKED];
        let mut ranges = asked.map(|at| (at - 4, 0x10)).to_vec();
        ranges.extend([
            (SIZES, 0x40),
            (PIECES_NAMED, 6),
            (LISTS, 0x20),
            (HEAP[0].0, 0x60),
        ]);
        let title = Title::new(HEAP[1].0 + 0x1000, &ranges);
        title.write(SIZES, &SIZES_CODE);
        // (je) mov eax, r9d; ret | mov eax, [rcx]; test eax, eax; je; ret
        title.write(SIZES + 7, &[0x8B, 0x01, 0xC3]);
        title.write(SIZES + 0x2E, &[0x44, 0x89, 0xC8, 0xC3]);
        title.write(PIECES_NAMED, &PIECES_NAME);
        for at in asked {
            title.write(at - 4, &[0x48, 0x83, 0xEC, 0x28]);
            title.write(at, &asks(at));
            title.write(at + 5, &[0x48, 0x83, 0xC4, 0x28, 0xC3]);
        }
        title.write(LISTS, &lists(LISTS_WERE));
        for (at, size) in HEAP {
            title.write(at, &size.to_le_bytes());
        }
        title
    }

    /// What a call of the title's is answered, where its table says `says`;
    /// with no buckets the table says nothing.
    fn answered(title: Title, at: usize, buckets: u32, says: u32) -> u32 {
        // SAFETY: a function written by `stand_in`, which reads one number.
        let asks: extern "system" fn(*const u32, u32, u32, u32) -> u32 =
            unsafe { std::mem::transmute(title.base + at - 4) };
        asks(&says, buckets, PIECES_ID, 1)
    }

    #[test]
    fn three_pools_have_more_places_and_their_heap_more_than_they_take() {
        let title = stand_in();
        assert!(
            selected(|_| None).all(|g| g.switch != SWITCH),
            "only if asked"
        );
        let word = |name: &str| (name == SWITCH).then(|| "1".to_owned());
        let guard = selected(word).find(|g| g.switch == SWITCH).unwrap();
        assert_eq!(answered(title, PIECES_ASKED, 1, 70_000), 70_000);
        // SAFETY: the stand-in, which no thread runs.
        unsafe { (guard.install)(title.image()) }.unwrap();
        let pieces = [70_000, 104_000, 262_128].map(|n| answered(title, PIECES_ASKED, 1, n));
        assert_eq!(pieces, [200_000, 200_000, 262_128]);
        assert_eq!(answered(title, RECORDS_ASKED, 1, 1_500), 3_000);
        assert_eq!(
            answered(title, PIECES_ASKED, 0, 70_000),
            1,
            "the table says nothing"
        );
        let number = |at: usize| u32::from_le_bytes(title.read(at));
        assert_eq!([number(LISTS + 2), number(LISTS + 10)], [50_000, 4_000_000]);
        for (at, size) in HEAP {
            assert_eq!(u64::from_le_bytes(title.read(at)), size + (14 << 20));
        }
        const { assert!(more_bytes() < more_heap() && more_heap().is_multiple_of(PAGE)) };
        // Each has its own table of free places behind it.
        assert_eq!(more_bytes(), 130_000 * 52 + 1_500 * 1_844 + 25_000 * 80);
    }

    #[test]
    fn with_other_code_or_sizes_all_three_stay() {
        let sites: [usize; 7] = [
            SIZES,
            PIECES_NAMED + 2,
            PIECES_ASKED,
            RECORDS_ASKED,
            LISTS + 2,
            HEAP[0].0 + 3,
            HEAP[1].0 + 3,
        ];
        for at in sites {
            let title = stand_in();
            let [byte] = title.read::<1>(at);
            title.write(at, &[byte ^ 0x40]);
            // SAFETY: the stand-in, which no thread runs.
            assert!(unsafe { install(title.image()) }.is_err(), "title+{at:#x}");
            title.write(at, &[byte]);
            assert_eq!(title.read::<14>(LISTS), lists(LISTS_WERE));
            assert_eq!(answered(title, PIECES_ASKED, 1, 70_000), 70_000);
            for (at, size) in HEAP {
                assert_eq!(u64::from_le_bytes(title.read(at)), size);
            }
        }
    }
}
