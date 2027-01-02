//! The title begins to unload before its models have no place left.
//!
//! Models of 192 bytes have a pool of 55,000 places. With none left the title
//! ends at `+0x5248F91`. Before it takes in a file of them it does look
//! whether that fits, but by the table in which each model of any kind has a
//! place, and that has 60,000. So the pool is full first: about 4,000 places
//! of the table go to other kinds. When a file does not fit, the title leaves
//! it for later and has its next frame unload the files that were used the
//! longest ago. That is what keeps the models within bounds, and here it
//! comes too late or not at all.
//!
//! The title's own look now has the answer for whichever is full first. It
//! asks how many places the table has at one call, and is told fewer there
//! when the pool has less room than the table. With no file kept that could
//! be unloaded the title takes in any file without a look. Then it is left
//! for later too, if the pool is all but full.
//!
//! Nothing is larger: a larger table, and the pool with it, puts the title's
//! own unloading off. WingVIn had that, and its models then filled pools of
//! other things in long sessions, one after another. At most 51,409 models
//! were seen in 13 players' games (Mandy). There the look says what it did,
//! unless more than 3,500 are asked for in one frame.
//!
//! That the look goes by the table, its code and the case without a look are
//! from WingVIn (`map_types.rs` and `pool_watch.rs`, d99fc845 and a4accd79),
//! the two sizes and the players' numbers from Mandy (`crowd_room.rs`,
//! aa9f1607), both GPL-3.0-or-later. WingVIn adds a look of its own for that
//! case and counts the models that are new. Written anew.

use super::super::Image;
use super::{MODELS, PLACES, TAKEN};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};

/// A number in place of an on or off word: as if the pool had so many places,
/// to see the title unload in ordinary play.
pub(in super::super) const SWITCH: &str = "JAXE_MODEL_ROOM";

/// `fn(files, file) -> bool`, whether a file of models fits. Whole.
const FITS: usize = 0x96_2D70;
const FITS_CODE: [u8; 117] = [
    0x56, 0x57, 0x48, 0x81, 0xEC, 0xC8, 0x00, 0x00, 0x00, 0x8B, 0x81, 0xDC, 0x00, 0x00, 0x00, 0x85,
    0xC0, 0x74, 0x5E, 0x48, 0x89, 0xCE, 0x8B, 0x49, 0x08, 0x48, 0x8D, 0x7C, 0x24, 0x2C, 0x41, 0x89,
    0xD0, 0x48, 0x89, 0xFA, 0xE8, 0x17, 0xC0, 0x43, 0x04, 0x8B, 0x17, 0x48, 0x8D, 0x7C, 0x24, 0x30,
    0x48, 0x89, 0xF9, 0xE8, 0x08, 0x3A, 0xAA, 0x04, 0x48, 0x8B, 0x47, 0x10, 0x0F, 0xB7, 0x78, 0x20,
    0xF0, 0x0F, 0xC1, 0xBE, 0xE0, 0x00, 0x00, 0x00, 0x03, 0x3D, 0xEA, 0x2E, 0xD7, 0x06, 0x03, 0xBE,
    0xD8, 0x00, 0x00, 0x00, 0xE8, 0x27, 0x00, 0x00, 0x00, 0x39, 0xC7, 0x0F, 0x92, 0xC0, 0x72, 0x07,
    0xC6, 0x86, 0xE4, 0x00, 0x00, 0x00, 0x01, 0x48, 0x81, 0xC4, 0xC8, 0x00, 0x00, 0x00, 0x5F, 0x5E,
    0xC3, 0xB0, 0x01, 0xEB, 0xF2,
];
/// Its instructions up to its first test.
const FITS_ENTRY: usize = 15;
/// Its one call of [`ROOM`], `fn() -> u32`, how many places the table has:
/// `mov rax, [the title's sizes]`, and on to the look into them.
const ASKS: usize = FITS + 84;
const ASKS_CODE: [u8; 5] = [0xE8, 0x27, 0x00, 0x00, 0x00];
const ROOM: usize = 0x96_2DF0;
const ROOM_CODE: [u8; 7] = [0x48, 0x8B, 0x05, 0xF9, 0xC0, 0x25, 0x0A];
const SITES: [(usize, &[u8]); 2] = [(FITS, &FITS_CODE), (ROOM, &ROOM_CODE)];
/// How many places of the table are taken, as the look reads it (`u32`).
const TABLE_TAKEN: usize = 0x76D_5CA8;

/// In the title's files of models: how many are kept that could go, and that
/// its next frame is to unload some (`u32`, `u8`).
const KEPT: usize = 0xDC;
const UNLOADS: usize = 0xE4;

/// With so few places left nothing more comes in without a look. The models
/// of files that came in before may not be in the pool yet.
const ALL_BUT_FULL: u32 = 1_500;
/// The fewest places the switch can ask for.
const FEWEST: u32 = 10_000;

static BASE: AtomicUsize = AtomicUsize::new(0);
static FITS_AS_WAS: AtomicUsize = AtomicUsize::new(0);
/// The most places of the pool that may be taken.
static MOST: AtomicU32 = AtomicU32::new(u32::MAX);
static LEFT_FOR_LATER: AtomicU64 = AtomicU64::new(0);

/// How many places of the pool there are and how many are taken. None before
/// it is made.
fn pool() -> Option<[u32; 2]> {
    let base = BASE.load(Relaxed);
    // SAFETY: the title's place for the pool's address, and the pool, which
    // it makes once and keeps. Its threads write both counts.
    unsafe {
        let pool = ((base + MODELS) as *const usize).read_volatile();
        let count = |at: usize| ((pool + at) as *const u32).read_volatile();
        (pool != 0).then(|| [count(PLACES).min(MOST.load(Relaxed)), count(TAKEN)])
    }
}

/// How many places the look is told of. It compares that with how many are
/// taken in the table and were asked for in this frame.
extern "system" fn room() -> u32 {
    let base = BASE.load(Relaxed);
    // SAFETY: the function the title's call named; it takes nothing.
    let title: extern "system" fn() -> u32 = unsafe { std::mem::transmute(base + ROOM) };
    let places = title();
    let Some([most, taken]) = pool() else {
        return places;
    };
    // SAFETY: a number of the title's image, as the look itself reads it.
    let in_table = unsafe { ((base + TABLE_TAKEN) as *const u32).read_volatile() };
    places.min(in_table.saturating_add(most.saturating_sub(taken)))
}

extern "system" fn fits(files: usize, file: u32) -> u8 {
    // SAFETY: the function as it was, set before the first call can come here.
    let title: extern "system" fn(usize, u32) -> u8 =
        unsafe { std::mem::transmute(FITS_AS_WAS.load(Acquire)) };
    let mut fits = title(files, file);
    let pool = pool();
    // SAFETY: a field of the title's files of models, which it has just read.
    let kept = unsafe { ((files + KEPT) as *const u32).read_volatile() };
    if fits != 0
        && kept == 0
        && pool.is_some_and(|[most, taken]| taken.saturating_add(ALL_BUT_FULL) >= most)
    {
        // SAFETY: as above; the look writes the same where a file does not fit.
        unsafe { ((files + UNLOADS) as *mut u8).write_volatile(1) };
        fits = 0;
    }
    if fits == 0 {
        let times = LEFT_FOR_LATER.fetch_add(1, Relaxed) + 1;
        if times.is_power_of_two() {
            let [most, taken] = pool.unwrap_or_default();
            tracing::info!(
                times,
                taken,
                most,
                "guard: a file of models is left for later and the title unloads others ({SWITCH})"
            );
        }
    }
    fits
}

/// How many places the switch leaves the pool.
fn asked(word: Option<&str>) -> u32 {
    let number = word.and_then(|word| word.trim().parse::<u32>().ok());
    number
        .filter(|n| *n > 1)
        .map_or(u32::MAX, |n| n.max(FEWEST))
}

/// # Safety
/// [`super::super::install_guards`]'s contract.
pub(in super::super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    for at in [MODELS, TABLE_TAKEN] {
        image
            .at(at, 8)
            .ok_or("the models' pool is outside the image")?;
    }
    MOST.store(asked(std::env::var(SWITCH).ok().as_deref()), Relaxed);
    BASE.store(image.base, Relaxed);
    let (at, hook) = (image.base + ASKS, room as *const () as usize);
    // SAFETY: a whole call, compared above; the hook takes and gives what the
    // function does; no thread runs the title yet.
    unsafe { crate::call_site(at, &ASKS_CODE, hook) }.map_err(|why| why.to_string())?;
    let (at, hook) = (image.base + FITS, fits as *const () as usize);
    // SAFETY: the function's first instructions, compared above, whole and
    // with no address in them; the rest as above.
    unsafe { crate::detour(at, &FITS_CODE[..FITS_ENTRY], &[], hook, &FITS_AS_WAS) }
        .map_err(|why| why.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::super::selected;
    use super::super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;

    /// The pool's address and its counts are one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    /// What the look calls: the file's number in all, and what is in it.
    const NUMBER: usize = 0x4D9_EDB0;
    const FILE: usize = 0x540_67B0;
    /// In the files: how many models this frame has asked for.
    const ASKED: usize = 0xE0;

    /// The title's own look, over functions that answer as the title's would.
    fn stand_in() -> Title {
        let ranges = [
            (FITS, 0x100),
            (NUMBER, 0x20),
            (FILE, 0x20),
            (TABLE_TAKEN, 8),
            (MODELS, 8),
        ];
        let title = Title::new(MODELS + 0x1000, &ranges);
        title.write(FITS, &FITS_CODE);
        // The size of the table: mov rax, [rip+...], which is not run here.
        title.write(ROOM, &ROOM_CODE);
        // mov [rdx], r8d; mov rax, rdx; ret
        title.write(NUMBER, &[0x44, 0x89, 0x02, 0x48, 0x89, 0xD0, 0xC3]);
        // What is in the file is where its number says: mov [rcx+10h], [its address]; ret
        title.write(
            FILE,
            &[
                0x48, 0x8B, 0x05, 0x11, 0, 0, 0, 0x48, 0x89, 0x41, 0x10, 0xC3,
            ],
        );
        title
    }

    /// The title's files, and the file it asks about, which has 120 models.
    struct Files {
        files: [u32; 0x40],
        /// Its count stands at +20h (`u16`).
        file: [u32; 16],
        pool: [u32; 8],
    }

    impl Files {
        fn new(title: Title, kept: u32, places: u32) -> Box<Self> {
            let mut all = Box::new(Self {
                files: [0; 0x40],
                file: [0; 16],
                pool: [0; 8],
            });
            all.files[KEPT / 4] = kept;
            all.file[8] = 120;
            all.pool[PLACES / 4] = places;
            title.write(FILE + 0x18, &(all.file.as_ptr() as usize).to_le_bytes());
            title.long(MODELS).store(all.pool.as_ptr() as u64, Relaxed);
            all
        }

        /// Whether the file fits with so many models of the pool's and others,
        /// and whether the title unloads in its next frame.
        fn fits(&mut self, title: Title, taken: u32, others: u32) -> (bool, bool) {
            self.pool[TAKEN / 4] = taken;
            self.files[ASKED / 4] = 0;
            self.files[UNLOADS / 4] = 0;
            title.word(TABLE_TAKEN).store(taken + others, Relaxed);
            // SAFETY: the title's look in the stand-in, on files of the test's.
            let look: extern "system" fn(*mut u32, u32) -> u8 =
                unsafe { std::mem::transmute(title.base + FITS) };
            let fits = look(self.files.as_mut_ptr(), 9) != 0;
            (fits, self.files[UNLOADS / 4] & 0xFF != 0)
        }
    }

    /// `mov eax, 60000; ret`, for the function that gives the table's places.
    /// (Its first instruction is compared, so it goes in behind the guard.)
    fn with_the_tables_places(title: Title) {
        title.write(ROOM, &[0xB8, 0x60, 0xEA, 0, 0, 0xC3]);
    }

    /// The numbers of the one report there is: the pool was full with 55,000,
    /// and about 4,000 models of other kinds were there.
    #[test]
    fn a_file_waits_when_the_pool_is_full_though_the_table_is_not() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        with_the_tables_places(title);
        for kept in [30, 0] {
            let mut files = Files::new(title, kept, 55_000);
            assert_eq!(
                files.fits(title, 55_000, 3_941),
                (true, false),
                "the title's own fault"
            );
        }

        let title = stand_in();
        let guard = selected(|_| None).find(|g| g.switch == SWITCH).unwrap();
        // SAFETY: the stand-in, which no thread runs.
        unsafe { (guard.install)(title.image()) }.unwrap();
        with_the_tables_places(title);
        let mut files = Files::new(title, 30, 55_000);
        assert_eq!(files.fits(title, 55_000, 3_941), (false, true));
        assert_eq!(
            files.fits(title, 51_409, 3_927),
            (true, false),
            "as full as it was seen"
        );
        assert_eq!(
            files.fits(title, 50_000, 10_000),
            (false, true),
            "the table full, as before"
        );
        // With no file to unload the title does not look.
        let mut files = Files::new(title, 0, 55_000);
        assert_eq!(files.fits(title, 54_000, 3_941), (false, true));
        assert_eq!(files.fits(title, 51_409, 3_927), (true, false));
        // More were asked for in this frame than the pool has room for.
        let mut files = Files::new(title, 30, 55_000);
        files.files[ASKED / 4] = 0;
        assert_eq!(
            files.fits(title, 54_999, 0),
            (true, false),
            "its own 120 count from the next on"
        );
        assert_eq!(files.files[ASKED / 4], 120);
        // Before the title has made the pool.
        title.long(MODELS).store(0, Relaxed);
        assert_eq!(files.fits(title, 0, 0), (true, false));
        MOST.store(u32::MAX, Relaxed);
    }

    #[test]
    fn a_number_has_the_title_unload_sooner() {
        for word in [None, Some("1"), Some("on"), Some("0x10"), Some("")] {
            assert_eq!(asked(word), u32::MAX, "{word:?}");
        }
        assert_eq!([asked(Some(" 40000 ")), asked(Some("5"))], [40_000, FEWEST]);
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        // SAFETY: the stand-in, which no thread runs.
        unsafe { install(title.image()) }.unwrap();
        with_the_tables_places(title);
        MOST.store(40_000, Relaxed);
        let mut files = Files::new(title, 30, 55_000);
        assert_eq!(files.fits(title, 40_000, 3_941), (false, true));
        assert_eq!(files.fits(title, 39_000, 3_941), (true, false));
        MOST.store(u32::MAX, Relaxed);
    }

    #[test]
    fn the_look_calls_what_gives_the_tables_places_and_reads_how_many_are_taken() {
        let to = |at: usize, code: &[u8]| {
            let by = i32::from_le_bytes(code[code.len() - 4..].try_into().unwrap());
            (at + code.len()).wrapping_add_signed(by as isize)
        };
        assert_eq!(FITS_CODE[84..89], ASKS_CODE);
        assert_eq!(to(ASKS, &ASKS_CODE), ROOM);
        assert_eq!(to(FITS + 72, &FITS_CODE[72..78]), TABLE_TAKEN);
        assert_eq!(to(FITS + 36, &FITS_CODE[36..41]), NUMBER);
        assert_eq!(to(FITS + 51, &FITS_CODE[51..56]), FILE);
    }

    #[test]
    fn another_look_is_left_to_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        refuses_every_changed_byte(stand_in(), &SITES, install);
    }
}
