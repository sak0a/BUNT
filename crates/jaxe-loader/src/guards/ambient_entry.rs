//! An entry of the pool of what stands around counts as there once it is made.
//!
//! The title keeps the people and things that stand around in a pool. To
//! make one (`title+0xe50f40`) it takes a free place and marks it as in use
//! right away. Only then it gives the place its memory, makes the entry in it
//! and stores the addresses the entry goes by. A clearing of the world, which
//! a teleport asks for, runs on another thread at the same time. It goes
//! through the pool by the marks, meets the entry in between and writes
//! through an address that is not there yet (`title+0x43b750`), or an old one.
//!
//! The mark is set by the last step instead, with an instruction that lets no
//! store before it come later for another thread. The place has left the list
//! of free ones by then, so nobody else gets it, and a clearing that comes in
//! between passes it, as it passes one made right after it.
//!
//! The fault was worked out by the PengVIn authors and OreoFR (Mandy). The
//! guard follows LarpCity (3d150012, `torn_down.rs`) and the first half of the
//! Linux port's (JaxeMaster, 67dc9c94, `world_clear_sync.rs`), all
//! GPL-3.0-or-later. That one also puts the clearing behind the making in the
//! title's order of jobs, which no second source has and is not done here.

use super::Image;

pub(super) const SWITCH: &str = "JAXE_AMBIENT_ENTRY_GUARD";

/// Where the title keeps the pool's address. In the pool: the address of a
/// word for each place 28h into it, and the mark for "in use" 30h into it.
const POOL: usize = 0xA04_EC10;
/// A place is taken from the free ones (`lock cmpxchg [rcx+20h], r11`; `jne`;
/// `lock inc [rcx+10h]`), then `mov eax, [rcx+30h]`, `mov r8, [rcx+28h]`,
/// [`MARK`], `mov rdi, [rcx]`, `test rdi, rdi`.
const TAKE_AT: usize = 0xE5_0F86;
const TAKE: [u8; 29] = [
    0xF0, 0x4C, 0x0F, 0xB1, 0x59, 0x20, 0x75, 0xD0, 0xF0, 0xFF, 0x41, 0x10, 0x8B, 0x41, 0x30, 0x4C,
    0x8B, 0x41, 0x28, 0x43, 0x09, 0x04, 0x88, 0x48, 0x8B, 0x39, 0x48, 0x85, 0xFF,
];
/// `or [r8+r9*4], eax`. Its flags are not used: the `test` sets its own.
const MARK_AT: usize = 0xE5_0F99;
const MARK: [u8; 4] = [0x43, 0x09, 0x04, 0x88];
/// The end of the function from `mov edx, eax` (the number of the place) on:
/// the last addresses, the [`LAST`] step, and the only way out.
const END_AT: usize = 0xE5_1011;
const END: [u8; 62] = [
    0x89, 0xC2, 0x48, 0x8B, 0x0D, 0xBE, 0x92, 0x30, 0x09, 0x48, 0x89, 0xD0, 0x48, 0xC1, 0xE0, 0x04,
    0x48, 0x01, 0xC1, 0x48, 0x89, 0x8F, 0x28, 0x0C, 0x00, 0x00, 0x48, 0x8D, 0x8F, 0x80, 0x0A, 0x00,
    0x00, 0x48, 0x03, 0x05, 0xAF, 0x92, 0x30, 0x09, 0x48, 0x89, 0x87, 0x30, 0x0C, 0x00, 0x00, 0xE8,
    0xBB, 0x2E, 0x05, 0x04, 0x48, 0x89, 0xF8, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3,
];
/// The last step: a call of [`STORES_AT`] with the place's number in `rdx`.
const LAST_AT: usize = 0xE5_1040;
const LAST: [u8; 5] = [0xE8, 0xBB, 0x2E, 0x05, 0x04];
/// `mov [rcx], rdx`; `ret`
const STORES_AT: usize = 0x4EA_3F00;
const STORES: [u8; 4] = [0x48, 0x89, 0x11, 0xC3];
const SITES: [(usize, &[u8]); 3] = [(TAKE_AT, &TAKE), (END_AT, &END), (STORES_AT, &STORES)];

/// The last step (`rcx`: where the number goes, `rdx`: the number), then the
/// mark. Only `rax` and `r8` change, which the call it stands for may change.
fn stub(pool: usize) -> Vec<u8> {
    // mov [rcx], rdx; mov rax, pool
    let mut stub = vec![0x48, 0x89, 0x11, 0x48, 0xB8];
    stub.extend(pool.to_le_bytes());
    // mov rax, [rax]; mov r8d, [rax+30h]; mov rax, [rax+28h]
    stub.extend([
        0x48, 0x8B, 0x00, 0x44, 0x8B, 0x40, 0x30, 0x48, 0x8B, 0x40, 0x28,
    ]);
    // lock or [rax+rdx*4], r8d; ret
    stub.extend([0xF0, 0x44, 0x09, 0x04, 0x90, 0xC3]);
    stub
}

/// Moves the mark of `image` to the last step.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    let Some(pool) = image.at(POOL, size_of::<usize>()) else {
        return Err("the pool is not in the image".into());
    };
    let last = image.base + LAST_AT;
    // SAFETY: one whole call, compared. The stub does what the function it
    // calls does, and the mark. No thread runs it yet.
    unsafe { crate::call_stub(last, &LAST, &stub(pool)) }
        .map_err(|e| format!("title+{LAST_AT:#x}: {e}"))?;
    // SAFETY: one whole instruction, compared, that no branch enters.
    let unmarked = unsafe { crate::patch(image.base + MARK_AT, &MARK, &[0x90; MARK.len()]) };
    unmarked.map_err(|e| {
        // A place marked at both ends could be given back in between.
        // SAFETY: the call written above, whose own bytes go back.
        let back = unsafe {
            let now = (last as *const [u8; LAST.len()]).read();
            crate::patch(last, &now, &LAST)
        };
        format!(
            "title+{MARK_AT:#x}: {e}; the last step put back: {}",
            back.is_ok()
        )
    })
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering};

    /// What the end of the function reads beside the pool's address.
    const BESIDE: usize = 0xA15_A2D8;
    const FUNCTION: usize = TAKE_AT - 20;
    const PLACES: usize = 8;
    /// In an entry: the address a clearing writes through.
    const GOES_BY: usize = 0xC38;
    type Entry = [AtomicU64; 0xCB0 / 8];

    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    /// The running test's pool, and how many entries its clearings met that
    /// were made, and that were not.
    static WORLD: AtomicPtr<World> = AtomicPtr::new(std::ptr::null_mut());
    static MADE: AtomicUsize = AtomicUsize::new(0);
    static NOT_MADE: AtomicUsize = AtomicUsize::new(0);

    /// The pool as the title lays it out. Its first word is where the entry
    /// of the place that is taken next lies.
    #[repr(C)]
    struct World {
        entry: AtomicUsize,
        _8: u64,
        taken: AtomicU64,
        _18: u64,
        free: AtomicU64,
        marks_at: usize,
        mark: u64,
        marks: [AtomicU32; PLACES],
        entries: [Entry; PLACES],
    }

    /// The title's clearing: every entry that is marked is written to
    /// through the address it goes by.
    fn clear() {
        // SAFETY: the running test's, alive until its last clearing.
        let world = unsafe { &*WORLD.load(Ordering::Acquire) };
        for (mark, entry) in world.marks.iter().zip(&world.entries) {
            if mark.load(Ordering::Acquire) != 0 {
                let met = match entry[GOES_BY / 8].load(Ordering::Acquire) {
                    0 => &NOT_MADE,
                    _ => &MADE,
                };
                met.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// The title's making of an entry, with a clearing on another thread
    /// before it is done.
    extern "system" fn make(entry: &Entry) {
        std::thread::scope(|threads| threads.spawn(clear).join().unwrap());
        entry[GOES_BY / 8].store(1, Ordering::Release);
    }

    /// The title's bytes at [`SITES`] as `fn(pool, place) -> entry`: the
    /// place is taken, `make` makes the entry, and the end finishes it.
    fn stand_in() -> Title {
        let title = Title::new(
            0xA15_B000,
            &[(FUNCTION, 0x100), (STORES_AT, 4), (POOL, 8), (BESIDE, 0x18)],
        );
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        // push rsi; push rdi; sub rsp, 28h; mov r9, rdx; mov rsi, rdx;
        // mov rax, [rcx+20h]; lea r11, [rax+1]
        let enter = [
            0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x49, 0x89, 0xD1, 0x48, 0x89, 0xD6, 0x48, 0x8B,
            0x41, 0x20, 0x4C, 0x8D, 0x58, 0x01,
        ];
        title.write(FUNCTION, &enter);
        // mov rcx, rdi; mov rax, make; call rax; mov eax, esi; jmp END_AT
        let between = TAKE_AT + TAKE.len();
        title.write(between, &[0x48, 0x89, 0xF9, 0x48, 0xB8]);
        title.write(between + 5, &(make as *const () as usize).to_le_bytes());
        let over = u8::try_from(END_AT - (between + 19)).unwrap();
        title.write(between + 13, &[0xFF, 0xD0, 0x89, 0xF0, 0xEB, over]);
        title.write(BESIDE, &0x5000u64.to_le_bytes());
        title.write(BESIDE + 0x10, &0x9000u64.to_le_bytes());
        title
    }

    /// Makes an entry in each place but the last: how many of them a clearing
    /// met before they were made.
    fn met_unmade(title: Title) -> usize {
        let world = Box::new(World {
            entry: AtomicUsize::new(0),
            _8: 0,
            taken: AtomicU64::new(0),
            _18: 0,
            free: AtomicU64::new(1),
            marks_at: 0,
            mark: 0x1_FFFF,
            marks: Default::default(),
            entries: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU64::new(0))),
        });
        let world = Box::leak(world);
        world.marks_at = world.marks.as_ptr() as usize;
        WORLD.store(world, Ordering::Release);
        // SAFETY: as in `clear`; read and written through atomics from here on.
        let world: &World = unsafe { &*WORLD.load(Ordering::Acquire) };
        title.write(POOL, &(world as *const World as usize).to_le_bytes());
        NOT_MADE.store(0, Ordering::Relaxed);
        // SAFETY: the function written by `stand_in`.
        let allocate: extern "system" fn(&World, usize) -> usize =
            unsafe { std::mem::transmute(title.base + FUNCTION) };
        for place in 0..PLACES - 1 {
            let entry = &world.entries[place];
            let at = entry.as_ptr() as usize;
            world.entry.store(at, Ordering::Relaxed);
            assert_eq!(allocate(world, place), at);
            assert_eq!(world.taken.load(Ordering::Relaxed), place as u64 + 1);
            let marks = world.marks.each_ref().map(|m| m.load(Ordering::Relaxed));
            let want = std::array::from_fn(|at| if at <= place { 0x1_FFFF } else { 0 });
            assert_eq!(marks, want, "each place that is made, and no other");
            let at = |offset: usize| entry[offset / 8].load(Ordering::Relaxed);
            assert_eq!(at(0xA80), place as u64, "the last step");
            assert_eq!(at(0xC28), 0x5000 + 16 * place as u64);
            assert_eq!(at(0xC30), 0x9000 + 16 * place as u64);
            // From now on a clearing finds it.
            MADE.store(0, Ordering::Relaxed);
            clear();
            assert_eq!(MADE.load(Ordering::Relaxed), place + 1);
        }
        NOT_MADE.load(Ordering::Relaxed)
    }

    #[test]
    fn a_clearing_never_meets_an_entry_that_is_not_made_yet() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        assert_eq!(met_unmade(title), PLACES - 1, "the title as it is");
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        assert_eq!(met_unmade(title), 0);
        assert_eq!(title.read(MARK_AT), [0x90; MARK.len()]);
    }

    #[test]
    fn the_last_step_goes_to_the_store_and_the_mark_lies_in_the_taking() {
        let to = i32::from_le_bytes(LAST[1..].try_into().unwrap());
        assert_eq!((LAST_AT + 5).wrapping_add_signed(to as isize), STORES_AT);
        assert_eq!(END[LAST_AT - END_AT..][..LAST.len()], LAST);
        assert_eq!(TAKE[MARK_AT - TAKE_AT..][..MARK.len()], MARK);
        assert_eq!(stub(0).len(), 30);
        // The end reads what `stand_in` puts beside the pool.
        let at = |from: usize| {
            let by = i32::from_le_bytes(END[from..from + 4].try_into().unwrap());
            (END_AT + from + 4).wrapping_add_signed(by as isize)
        };
        assert_eq!((at(5), at(36)), (BESIDE, BESIDE + 0x10));
    }

    #[test]
    fn one_changed_byte_leaves_the_mark_where_it_is() {
        refuses_every_changed_byte(stand_in(), &SITES, install);
    }
}
