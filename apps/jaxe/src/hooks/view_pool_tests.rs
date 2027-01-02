//! The title's pool of view slots with both its functions as they are in the image, each
//! whole, behind the jump its callers go through (qfv `desc_freelist.rs`, Lewis Wood,
//! GPL-3.0-or-later).

use super::*;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc,
    VirtualFree,
};

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const FREE: (usize, [u8; 88]) = (
    0x4FB_0580,
    [
        0x48, 0x89, 0xC8, 0x48, 0x2B, 0x05, 0x5E, 0x6F, 0x63, 0x02, 0x4C, 0x8B, 0x05, 0x4F, 0x6F,
        0x63, 0x02, 0x31, 0xD2, 0x49, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x49,
        0xBA, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x49, 0xF7, 0x70, 0x30, 0x48, 0x8B,
        0x15, 0x3E, 0x6F, 0x63, 0x02, 0x41, 0x89, 0xC0, 0x49, 0x89, 0xD3, 0x89, 0x11, 0x48, 0x89,
        0xD0, 0x4D, 0x21, 0xCB, 0x4D, 0x09, 0xC3, 0x4D, 0x01, 0xD3, 0xF0, 0x4C, 0x0F, 0xB1, 0x1D,
        0x21, 0x6F, 0x63, 0x02, 0x48, 0x39, 0xC2, 0x48, 0x89, 0xC2, 0x75, 0xDE, 0xC3,
    ],
);
const ALLOC: (usize, [u8; 104]) = (
    0x55A_C240,
    [
        0x56, 0x57, 0x53, 0x48, 0x8B, 0x05, 0x96, 0xB2, 0x03, 0x02, 0x4C, 0x8B, 0x0D, 0x97, 0xB2,
        0x03, 0x02, 0x45, 0x31, 0xC0, 0x41, 0xBB, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0xBE, 0x00, 0x00,
        0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x4C, 0x8B, 0x50, 0x30, 0x48, 0x8B, 0x15, 0x81, 0xB2,
        0x03, 0x02, 0x89, 0xD7, 0x4C, 0x39, 0xDF, 0x74, 0x2B, 0x49, 0x0F, 0xAF, 0xFA, 0x48, 0x89,
        0xD3, 0x48, 0x21, 0xF3, 0x42, 0x8B, 0x04, 0x0F, 0x48, 0x09, 0xC3, 0x48, 0x89, 0xD0, 0xF0,
        0x48, 0x0F, 0xB1, 0x1D, 0x5D, 0xB2, 0x03, 0x02, 0x48, 0x39, 0xC2, 0x48, 0x89, 0xC2, 0x75,
        0xD4, 0x4C, 0x01, 0xCF, 0x49, 0x89, 0xF8, 0x4C, 0x89, 0x01, 0x5B, 0x5F, 0x5E, 0xC3,
    ],
);
/// The jump to [`ALLOC`] that the title and our own stand-ins call.
const THUNK: (usize, [u8; 5]) = (0x006_DE60, [0xE9, 0xDB, 0xE3, 0x53, 0x05]);
/// The pool (its slots' size at +0x30), the first slot's record, and the list: the index of
/// its first slot in the low half, all ones for none.
const WORDS: usize = 0x75E_74E0;
const SIZE: usize = 0x760_0000;

#[test]
fn the_titles_pool_of_view_slots_is_never_empty_while_some_wait() {
    const SLOTS: usize = 3;
    // The slots, each naming the next, the last none.
    let mut slots = [[0u32; 8]; SLOTS];
    for (i, slot) in slots.iter_mut().enumerate() {
        slot[0] = if i + 1 == SLOTS {
            u32::MAX
        } else {
            i as u32 + 1
        };
    }
    let slots: &'static mut [[u32; 8]; SLOTS] = Box::leak(Box::new(slots));
    let first = slots.as_mut_ptr() as u64;
    let pool: &'static [u64; 7] = Box::leak(Box::new([0, 0, 0, 0, 0, 0, 32]));
    // SAFETY: address space of the test's own; its pages are written before they are run.
    let base = unsafe { VirtualAlloc(std::ptr::null(), SIZE, MEM_RESERVE, PAGE_NOACCESS) } as usize;
    assert_ne!(base, 0);
    let words: Vec<u8> = [pool.as_ptr() as u64, first, 0]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    for (at, bytes) in [
        (FREE.0, &FREE.1[..]),
        (ALLOC.0, &ALLOC.1),
        (THUNK.0, &THUNK.1),
        (WORDS, &words),
    ] {
        // SAFETY: inside the reservation.
        unsafe {
            let to = (base + at) as *mut u8;
            assert!(
                !VirtualAlloc(to.cast(), bytes.len(), MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null()
            );
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
        }
    }
    // SAFETY: the title's functions above, as its code calls them.
    let (take, free): (
        extern "system" fn(*mut u64) -> u64,
        extern "system" fn(u64) -> u64,
    ) = unsafe {
        (
            std::mem::transmute(base + THUNK.0),
            std::mem::transmute(base + FREE.0),
        )
    };
    let get = || {
        let mut slot = 7;
        take(&mut slot);
        slot
    };

    view_pool_free(BUILD, base);
    assert!(
        [&VIEW_POOL_FREE, &VIEW_POOL_ALLOC]
            .iter()
            .all(|f| f.load(Ordering::Relaxed) != 0)
    );
    assert_eq!(
        [get(), get(), get()],
        [first, first + 32, first + 64],
        "as it was"
    );
    // Two go, and no frame passes: they wait. The title gets one all the same, the oldest first, and
    // never the 0 that it would write to.
    free(first + 64);
    free(first);
    assert_eq!([get(), get()], [first + 64, first]);
    free(first + 32);
    assert_eq!(get(), first + 32);
    // SAFETY: nothing of it is run any more; the detours' statics name our own pages.
    unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
}
