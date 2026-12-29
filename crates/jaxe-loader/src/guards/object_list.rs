//! A frame's list of the objects it sees stays within its room.
//!
//! The title collects what a frame may draw in an array of 47,500 records.
//! Two functions put records there: one adds a single record, the other what
//! a visibility job has found, up to 320. Both move the pointer to the next
//! record on and look at no limit. That pointer lies right behind the last
//! record, so the record after it takes the pointer's place: the next one
//! goes to an object's address, and the sort that follows runs through the
//! title's memory. The run ends later, somewhere else. The second function
//! also notes each of its calls in an array of 5,500, as unguarded.
//!
//! Two things are done about it. Before the title runs the array moves to
//! memory of ours with room for a million records ([`make_room`]). The pointer
//! stays where it is, and so do the job notes. Every instruction that reaches
//! the array gets its new address: 30 by its own address, which the loader
//! finds and counts, and 17 by the distance from the job notes in front of
//! it, which are named here with the value each has. With any other number or
//! value the array stays. A frame below 47,500 records is as before, at
//! another address. What the title makes from the list grows with it, as
//! Clancy's authors read it: the copy for shadows, the passes' lists and one
//! job for 64 or 128 records.
//! The title's note of the array's address and size (`title+0x8550A70`) gets
//! the new address and keeps the old size. They found no reader of it.
//!
//! And both functions are entered here first ([`install`]). A single record
//! that has no place is left out, and a job's records are cut to the places
//! left, so what is too much is not drawn in that frame. With the room above
//! that is only for a frame with more than 5,500 job notes. The last
//! [`SPARE`] places stay free. A single record is not counted while it is on
//! its way, which would cost each of them two locked instructions, and those
//! places are for the ones that other threads add between the look and the
//! record. Below that nothing changes. A single record left out also is not
//! marked as seen, which it is not. Neither of that function's two callers
//! uses what it returns.
//!
//! The fault was found by 0-afk620 (issue 2700 of Vodka) and the first guard
//! is by sanleesam (its pull request 3217) and grosterr (its pull request
//! 96). [`install`] follows the shape Darner (3a2e403d) and Suspect (b2b8b20,
//! `instance_list.rs`) gave it. LarpCity (`instance_room.rs`) has the same
//! places. The move is from Clancy (cb464ac, `scene_queue.rs`) and Palmline by
//! DismalWraps (in GIMZZY, d65f6af, `title_guards/scene_queue.rs`), which name
//! the same instructions and values. All are GPL-3.0-or-later.

use super::Image;
use crate::relocate::{Moved, move_data};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

pub(super) const SWITCH: &str = "JAXE_OBJECT_LIST_GUARD";
pub(super) const ROOM_SWITCH: &str = "JAXE_OBJECT_LIST_ROOM";

/// `fn(object)`, adds one record: `push rsi`; `push rdi`; `push rbx`;
/// `mov eax, 20h`
const ADD: usize = 0x25E_6310;
const ADD_CODE: [u8; 8] = [0x56, 0x57, 0x53, 0xB8, 0x20, 0x00, 0x00, 0x00];
/// `fn(job, found)`, adds what a job found: `push rsi`; `push rdi`;
/// `push rbx`; `sub rsp, 20h`
const ADD_FOUND: usize = 0x4F2_AAD0;
const ADD_FOUND_CODE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
const SITES: [(usize, &[u8]); 2] = [(ADD, &ADD_CODE), (ADD_FOUND, &ADD_FOUND_CODE)];

/// The records, and the pointer to the next one behind the last.
const RECORDS: usize = 0x940_BFF0;
const NEXT: usize = 0x957_F170;
const RECORD: usize = 0x20;
const MOST_RECORDS: usize = (NEXT - RECORDS) / RECORD;
/// The notes of what each job added, and how many there are (`u32`), behind
/// the last.
const JOBS: usize = 0x93F_6820;
const JOBS_USED: usize = 0x940_BFE0;
const MOST_JOBS: usize = (JOBS_USED - JOBS) / 0x10;
/// In the settings a job's first word names: where its list's pointer to the
/// next record is.
const JOB_NEXT: usize = 0x2_8578;
/// In what a job found: how many records (`u32`).
const FOUND: usize = 4;

/// Places kept free: more than there are threads that add.
const SPARE: usize = 128;

/// The records there is room for once the array has moved: 32 MiB.
const MORE_RECORDS: usize = 1 << 20;
/// How far behind the job notes the array is.
const GAP: i32 = (RECORDS - JOBS) as i32;
/// How the title's code reaches the array.
pub(super) const ARRAY: Moved = Moved {
    rva: RECORDS as u32,
    len: (NEXT - RECORDS) as u32,
    room: (MORE_RECORDS * RECORD) as u32,
    sites: 30,
    extra: &[],
    // A record, its flags at +0Ch or its word at +18h, from the job notes.
    fields: &[
        (0x10E_0D36, GAP),
        (0x10E_0D3E, GAP),
        (0x25F_5512, GAP),
        (0x25F_551A, GAP),
        (0x3D7_5901, GAP),
        (0x3D7_7276, GAP),
        (0x547_C0BF, GAP),
        (0x220_117E, GAP + 0x18),
        (0x266_B929, GAP + 0x18),
        (0x547_BFF7, GAP + 0xC),
    ],
    // From a record back to its distance from the job notes.
    negated: &[
        (0x220_0F32, -GAP),
        (0x266_B8B4, -GAP),
        (0x3D7_58C0, -GAP),
        (0x3D7_58ED, -GAP),
        (0x3D7_71DB, -GAP),
        (0x546_C607, -GAP),
        (0x547_BF87, -GAP),
    ],
};

static BASE: AtomicUsize = AtomicUsize::new(0);
/// Where the array has moved to, 0 while it is the title's own.
static MOVED_TO: AtomicUsize = AtomicUsize::new(0);
/// The title's functions as they were.
static ADD_AS_WAS: AtomicUsize = AtomicUsize::new(0);
static ADD_FOUND_AS_WAS: AtomicUsize = AtomicUsize::new(0);
/// Places taken by jobs that are putting their records there.
static RECORDS_TAKEN: AtomicUsize = AtomicUsize::new(0);
static JOBS_TAKEN: AtomicUsize = AtomicUsize::new(0);
/// Records left out since the start.
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

/// Places of a list taken for one job, until its records are there.
///
/// A job adds its places to `taken` before it reads how full the list is. Of
/// two jobs the later one so counts the earlier: its records are in the list,
/// or its places are in `taken`, or both for a moment, which errs to the safe
/// side.
struct Places {
    taken: &'static AtomicUsize,
    count: usize,
}

impl Places {
    /// As many places as are free with room for `most`, up to `wanted`. None
    /// if there is not one.
    fn take(
        taken: &'static AtomicUsize,
        most: usize,
        wanted: usize,
        used: impl Fn() -> usize,
    ) -> Option<Self> {
        let mut count = wanted;
        while count != 0 {
            let others = taken.fetch_add(count, Ordering::SeqCst);
            let places = Self { taken, count };
            let free = most.saturating_sub(used().saturating_add(others));
            if free >= count {
                return Some(places);
            }
            drop(places);
            count = free;
        }
        None
    }
}

impl Drop for Places {
    fn drop(&mut self) {
        self.taken.fetch_sub(self.count, Ordering::SeqCst);
    }
}

/// The first record's address and how many there is room for, in the image
/// at `base`.
fn array(base: usize) -> (usize, usize) {
    match MOVED_TO.load(Ordering::Acquire) {
        0 => (base + RECORDS, MOST_RECORDS),
        moved_to => (moved_to, MORE_RECORDS),
    }
}

/// How many records are in front of `next` in an array of `most` from
/// `first` on. A pointer to none of its places counts as a full one.
fn records_before(first: usize, most: usize, next: usize) -> usize {
    match next.checked_sub(first) {
        Some(bytes) if bytes.is_multiple_of(RECORD) => bytes / RECORD,
        _ => most,
    }
}

/// The records in the list, and how many it has room for.
fn records(base: usize) -> (usize, usize) {
    let (first, most) = array(base);
    // SAFETY: the title's pointer in its mapped image, aligned, which it
    // changes with locked instructions.
    let next = unsafe { AtomicUsize::from_ptr((base + NEXT) as *mut usize) };
    (
        records_before(first, most, next.load(Ordering::SeqCst)),
        most,
    )
}

fn jobs_used(base: usize) -> usize {
    // SAFETY: as in `records`.
    let used = unsafe { AtomicU32::from_ptr((base + JOBS_USED) as *mut u32) };
    used.load(Ordering::SeqCst) as usize
}

#[cold]
fn left_out(records: usize) {
    let before = LEFT_OUT.fetch_add(records as u64, Ordering::Relaxed);
    let all = before + records as u64;
    // Each time the number has doubled.
    if before == 0 || before.ilog2() != all.ilog2() {
        tracing::warn!(
            left_out = all,
            "guard: a frame saw more objects than the title's list holds; the rest is not drawn in it ({SWITCH})"
        );
    }
}

/// In place of the function that adds one record.
extern "system" fn add(object: usize, b: usize, c: usize, d: usize) -> usize {
    // First the places taken: a job gives them back when its records count.
    let taken = RECORDS_TAKEN.load(Ordering::SeqCst);
    let (used, most) = records(BASE.load(Ordering::Relaxed));
    if used + taken >= most - SPARE {
        left_out(1);
        return 0;
    }
    // SAFETY: the title's function, kept before this could be reached, with
    // its own arguments.
    let as_was: extern "system" fn(usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(ADD_AS_WAS.load(Ordering::Acquire)) };
    as_was(object, b, c, d)
}

/// In place of the function that adds what one job found.
extern "system" fn add_found(job: *const usize, found: *mut u8, c: usize, d: usize) -> usize {
    // SAFETY: as in `add`.
    let as_was: extern "system" fn(*const usize, *mut u8, usize, usize) -> usize =
        unsafe { std::mem::transmute(ADD_FOUND_AS_WAS.load(Ordering::Acquire)) };
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the job and what it found, for this call; the function reads
    // the same two places.
    let (next, count) = unsafe {
        let count = found.add(FOUND).cast::<u32>();
        (*((*job + JOB_NEXT) as *const usize), count)
    };
    // SAFETY: as above.
    let wanted = unsafe { *count };
    if next != base + NEXT || wanted == 0 {
        return as_was(job, found, c, d);
    }
    // Both are held until the records are in the list.
    let job_place = Places::take(&JOBS_TAKEN, MOST_JOBS, 1, || jobs_used(base));
    let places = job_place.as_ref().and_then(|_| {
        let most = array(base).1 - SPARE;
        Places::take(&RECORDS_TAKEN, most, wanted as usize, || records(base).0)
    });
    let kept = places.as_ref().map_or(0, |places| places.count as u32);
    if kept < wanted {
        left_out((wanted - kept) as usize);
        // SAFETY: as above, and only this job has it. The function adds as
        // many as it says, and with none does nothing.
        unsafe { *count = kept };
    }
    as_was(job, found, c, d)
}

/// Moves the array of `image` to memory with room for more, and gives how
/// many records there is room for.
///
/// # Safety
/// [`super::make_room`]'s contract.
pub(super) unsafe fn make_room(image: Image) -> Result<usize, String> {
    image
        .at(NEXT, size_of::<usize>())
        .ok_or("the list is outside the image")?;
    // SAFETY: the build [`ARRAY`] was written for, by contract, which has
    // not run and has no hook in it.
    let homes = unsafe { move_data(image.base, &[ARRAY]) }.map_err(|why| why.to_string())?;
    MOVED_TO.store(homes[0], Ordering::Release);
    Ok(MORE_RECORDS)
}

/// Where the array has moved to, and how many records it has room for.
pub(super) fn moved() -> Option<(usize, usize)> {
    let moved_to = MOVED_TO.load(Ordering::Acquire);
    (moved_to != 0).then_some((moved_to, MORE_RECORDS))
}

/// Enters both functions of `image` here first.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    image
        .at(NEXT, size_of::<usize>())
        .ok_or("the list is outside the image")?;
    BASE.store(image.base, Ordering::Relaxed);
    let hooks = [
        (ADD, &ADD_CODE[..], add as *const () as usize, &ADD_AS_WAS),
        (
            ADD_FOUND,
            &ADD_FOUND_CODE[..],
            add_found as *const () as usize,
            &ADD_FOUND_AS_WAS,
        ),
    ];
    for (rva, code, hook, as_was) in hooks {
        // SAFETY: the function's first instructions, compared above, whole
        // and with no address in them; the hook takes and gives what the
        // function does; no thread runs the title yet.
        unsafe { crate::detour(image.base + rva, code, &[], hook, as_was) }
            .map_err(|why| format!("title+{rva:#x}: {why}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_and_the_notes_have_the_room_the_title_gives_them() {
        assert_eq!((MOST_RECORDS, MOST_JOBS), (47_500, 5_500));
        assert_eq!((NEXT - RECORDS) % RECORD, 0);
        assert_eq!((JOBS_USED - JOBS) % 0x10, 0);
    }

    #[test]
    fn a_pointer_to_no_place_of_the_list_counts_as_full() {
        const FIRST: usize = 0x7FFD_27FA_BFF0;
        let before = |next| records_before(FIRST, 100, next);
        assert_eq!(before(FIRST), 0);
        assert_eq!(before(FIRST + 3 * RECORD), 3);
        assert_eq!(before(FIRST + 100 * RECORD), 100);
        // Such as an object's address, which the record too many leaves.
        for next in [0, 0x2_6728_2200, FIRST - RECORD, FIRST + 1, usize::MAX] {
            assert!(before(next) >= 100, "{next:#x}");
        }
    }

    #[test]
    fn no_place_that_reaches_the_array_is_named_twice() {
        let named = ARRAY.fields.iter().chain(ARRAY.negated);
        let mut named: Vec<u32> = named.map(|&(at, _)| at).collect();
        named.sort_unstable();
        // Fields of four bytes that do not overlap.
        assert!(named.windows(2).all(|pair| pair[0] + 4 <= pair[1]));
        assert_eq!(named.len(), 17);
    }

    #[test]
    fn a_job_takes_the_places_left_and_gives_them_back() {
        static TAKEN: AtomicUsize = AtomicUsize::new(0);
        let take = |wanted, used| Places::take(&TAKEN, 100, wanted, move || used);
        let count = |wanted, used| take(wanted, used).map(|places| places.count);
        assert_eq!(count(20, 80), Some(20));
        assert_eq!(count(20, 81), Some(19));
        assert_eq!(count(20, 100), None);
        // Another job's places count before its records are in the list.
        let (first, second) = (take(20, 70).unwrap(), take(20, 70).unwrap());
        assert_eq!((first.count, second.count), (20, 10));
        assert!(take(1, 70).is_none());
        drop((first, second));
        assert_eq!(TAKEN.load(Ordering::Relaxed), 0);
    }
}

#[cfg(all(test, windows))]
mod title_tests {
    use super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    /// [`BASE`] and the functions as they were are one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    /// What is put in the list: like an object's address, none of its places.
    const OBJECT: usize = 0x2_6728_2200;
    /// Memory behind the pointer, for the records that are too much.
    const BEHIND: usize = 0x7FF0;
    /// `fn()`, starts a frame's list: `lea rax, [RECORDS]`;
    /// `mov [NEXT], rax`; `ret`.
    const START: usize = 0x25E_6400;

    /// Writes a record for [`OBJECT`] to `at`, if the list or the memory
    /// behind it is there. The title does not ask.
    fn write(at: usize) {
        let (first, most) = array(BASE.load(Ordering::Relaxed));
        let behind = if moved().is_none() { BEHIND } else { 0 };
        if (first..first + most * RECORD + behind).contains(&at) {
            // SAFETY: committed by `Lists::new`.
            unsafe { (at as *mut usize).write_unaligned(OBJECT) };
        }
    }

    /// In place of the rest of `add`: a record at the next place, whichever
    /// that is, as the title does.
    extern "system" fn adds(_object: usize) -> usize {
        let next = BASE.load(Ordering::Relaxed) + NEXT;
        // SAFETY: the stand-in's pointer.
        let next = unsafe { AtomicUsize::from_ptr(next as *mut usize) };
        let at = next.fetch_add(RECORD, Ordering::SeqCst);
        write(at);
        at
    }

    /// In place of the rest of `add_found`, likewise. Gives how many it added.
    extern "system" fn adds_found(job: *const usize, found: *const u8) -> usize {
        // SAFETY: a test's job and what it found, and the lists they name.
        unsafe {
            let count = *found.add(FOUND).cast::<u32>() as usize;
            if count != 0 {
                let next = *((*job + JOB_NEXT) as *const usize);
                let next = AtomicUsize::from_ptr(next as *mut usize);
                let at = next.fetch_add(count * RECORD, Ordering::SeqCst);
                (0..count).for_each(|n| write(at + n * RECORD));
                let base = BASE.load(Ordering::Relaxed);
                AtomicU32::from_ptr((base + JOBS_USED) as *mut u32).fetch_add(1, Ordering::SeqCst);
            }
            count
        }
    }

    type Add = extern "system" fn(usize) -> usize;
    type AddFound = extern "system" fn(*const usize, *mut u32) -> usize;

    /// A stand-in with both functions, whose entries are the title's.
    struct Lists {
        title: Title,
        add: Add,
        add_found: AddFound,
        _alone: MutexGuard<'static, ()>,
    }

    const PAGE: usize = 0x1000;

    impl Lists {
        /// The pages of the stand-in's code.
        fn pages() -> impl Iterator<Item = usize> {
            let named = ARRAY.fields.iter().chain(ARRAY.negated);
            let mut pages: Vec<_> = named.map(|&(at, _)| at as usize).collect();
            pages.extend([ADD, ADD_FOUND]);
            pages.iter_mut().for_each(|at| *at &= !(PAGE - 1));
            pages.sort_unstable();
            pages.dedup();
            pages.into_iter()
        }

        /// The headers of an image with each of those pages as a section, and
        /// what reaches the array in them: 30 instructions and 17 fields.
        fn write_image(title: Title) {
            title.write(0, b"MZ");
            title.write(0x3C, &0x80u32.to_le_bytes());
            title.write(0x80, b"PE\0\0");
            title.write(0x86, &(Self::pages().count() as u16).to_le_bytes());
            title.write(0x94, &240u16.to_le_bytes());
            title.write(0x98, &0x20Bu16.to_le_bytes());
            for (n, page) in Self::pages().enumerate() {
                let section = 0x188 + 40 * n;
                title.write(section + 8, &(PAGE as u32).to_le_bytes());
                title.write(section + 12, &(page as u32).to_le_bytes());
                title.write(section + 36, &0x2000_0000u32.to_le_bytes());
                title.write(page, &[0xCC; PAGE]);
            }
            for &(at, value) in ARRAY.fields.iter().chain(ARRAY.negated) {
                title.write(at as usize, &value.to_le_bytes());
            }
            // Each gives the array's address; the first also starts a list.
            for n in 0..ARRAY.sites as usize {
                let at = START + 0x10 * n;
                title.write(at, &[0x48, 0x8D, 0x05]);
                title.write(at + 3, &((RECORDS - at - 7) as u32).to_le_bytes());
                title.write(at + 7, &[0xC3]);
            }
            title.write(START + 7, &[0x48, 0x89, 0x05]);
            title.write(START + 10, &((NEXT - START - 14) as u32).to_le_bytes());
            title.write(START + 14, &[0xC3]);
        }

        fn new() -> Self {
            let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
            let mut used: Vec<_> = Self::pages().map(|page| (page, PAGE)).collect();
            used.extend([(0, PAGE), (JOBS, NEXT + BEHIND - JOBS)]);
            let title = Title::new(NEXT + 0x1_0000, &used);
            BASE.store(title.base, Ordering::Relaxed);
            MOVED_TO.store(0, Ordering::Relaxed);
            Self::write_image(title);
            // What the entry did is undone: `add rsp, 20h` for the second;
            // `pop rbx`; `pop rdi`; `pop rsi`.
            const POPS: [u8; 3] = [0x5B, 0x5F, 0x5E];
            title.write(ADD, &ADD_CODE);
            title.write(ADD + ADD_CODE.len(), &POPS);
            title.jump_to(
                ADD + ADD_CODE.len() + POPS.len(),
                adds as *const () as usize,
            );
            title.write(ADD_FOUND, &ADD_FOUND_CODE);
            let behind = ADD_FOUND + ADD_FOUND_CODE.len();
            title.write(behind, &[0x48, 0x83, 0xC4, 0x20]);
            title.write(behind + 4, &POPS);
            title.jump_to(behind + 4 + POPS.len(), adds_found as *const () as usize);
            // SAFETY: the two functions above, with their signatures.
            let (add, add_found) = unsafe {
                (
                    std::mem::transmute::<usize, Add>(title.base + ADD),
                    std::mem::transmute::<usize, AddFound>(title.base + ADD_FOUND),
                )
            };
            Self {
                title,
                add,
                add_found,
                _alone,
            }
        }

        fn guarded() -> Self {
            let lists = Self::new();
            // SAFETY: the stand-in, which nothing runs yet.
            unsafe { install(lists.title.image()) }.unwrap();
            lists
        }

        fn with_room() -> Self {
            let lists = Self::new();
            // SAFETY: as above.
            unsafe {
                assert_eq!(make_room(lists.title.image()), Ok(MORE_RECORDS));
                install(lists.title.image()).unwrap();
            }
            lists
        }

        /// The title's code that starts a frame's list.
        fn start(&self) {
            // SAFETY: the stand-in's, which takes nothing.
            let start: extern "system" fn() =
                unsafe { std::mem::transmute(self.title.base + START) };
            start();
            self.title.word(JOBS_USED).store(0, Ordering::SeqCst);
        }

        /// The list holds `records`, the notes `jobs`.
        fn fill(&self, records: usize, jobs: u32) {
            let next = array(self.title.base).0 + records * RECORD;
            self.title.long(NEXT).store(next as u64, Ordering::SeqCst);
            self.title.word(JOBS_USED).store(jobs, Ordering::SeqCst);
        }

        fn records(&self) -> usize {
            let next = self.title.long(NEXT).load(Ordering::SeqCst) as usize;
            next.wrapping_sub(array(self.title.base).0) / RECORD
        }

        fn jobs(&self) -> u32 {
            self.title.word(JOBS_USED).load(Ordering::SeqCst)
        }

        /// A job that found `count`: how many the title's function added.
        fn found(&self, scan: &Scan, count: u32) -> usize {
            (self.add_found)(&scan.address(), [320, count].as_mut_ptr())
        }
    }

    /// The settings of a scan that puts what it finds in a list.
    struct Scan(Vec<usize>);

    impl Scan {
        fn into(next: usize) -> Self {
            let mut settings = vec![0; JOB_NEXT / 8 + 1];
            settings[JOB_NEXT / 8] = next;
            Self(settings)
        }

        fn address(&self) -> usize {
            self.0.as_ptr() as usize
        }
    }

    #[test]
    fn an_image_with_other_code_stays_as_it_is() {
        let lists = Lists::new();
        refuses_every_changed_byte(lists.title, &SITES, install);
    }

    /// A frame with 50,000 objects: each is in the list, and what lies behind
    /// the array in the image is as it was.
    #[test]
    fn a_frame_with_more_objects_than_the_title_has_room_for_keeps_them_all() {
        let lists = Lists::with_room();
        let left_out = LEFT_OUT.load(Ordering::Relaxed);
        lists.start();
        let scan = Scan::into(lists.title.base + NEXT);
        (0..150).for_each(|_| _ = lists.found(&scan, 320));
        (0..2_000).for_each(|_| _ = (lists.add)(OBJECT));
        assert_eq!((lists.records(), lists.jobs()), (50_000, 150));
        assert_eq!(LEFT_OUT.load(Ordering::Relaxed), left_out);
        let (first, _) = array(lists.title.base);
        // SAFETY: the list's records.
        let object = |n: usize| unsafe { *((first + n * RECORD) as *const usize) };
        assert!((0..50_000).all(|n| object(n) == OBJECT));
        assert_eq!(object(50_000), 0);
        assert_eq!(lists.title.read(NEXT + 8), [0u8; BEHIND - 8]);
        // The next frame starts in the same place.
        lists.start();
        assert_eq!(lists.records(), 0);
    }

    /// By the time the array moves, nothing else near the image may be free.
    #[test]
    fn the_array_moves_into_the_room_held_near_the_image() {
        let lists = Lists::new();
        let title = lists.title;
        crate::tls::with_reserve(title.base, title.size, |held| {
            // The first pages go to what is placed before.
            let page = crate::tls::near(title.base, title.size).unwrap() as usize;
            // SAFETY: the stand-in, which nothing runs yet.
            let room = unsafe { make_room(title.image()) };
            assert_eq!(room, Ok(MORE_RECORDS));
            let (first, most) = moved().unwrap();
            let array = first..first + most * RECORD;
            assert!(held.contains(&page) && !array.contains(&page));
            assert!(
                held.start <= array.start && array.end <= held.end,
                "{array:x?} in {held:x?}"
            );
        });
    }

    #[test]
    fn every_way_to_the_array_leads_to_its_new_place() {
        let lists = Lists::with_room();
        let base = lists.title.base;
        let (first, _) = moved().unwrap();
        for n in 1..ARRAY.sites as usize {
            // SAFETY: the stand-in's `lea rax, [RECORDS]`; `ret`.
            let array: extern "system" fn() -> usize =
                unsafe { std::mem::transmute(base + START + 0x10 * n) };
            assert_eq!(array(), first);
        }
        let by = first.wrapping_sub(base + RECORDS) as i32;
        let field = |at: u32| i32::from_le_bytes(lists.title.read(at as usize));
        assert!(ARRAY.fields.iter().all(|&(at, old)| field(at) == old + by));
        assert!(ARRAY.negated.iter().all(|&(at, old)| field(at) == old - by));
    }

    /// One field or instruction that is not as it was read: the array stays,
    /// and the title's own room is what counts.
    #[test]
    fn the_array_stays_in_an_image_with_other_code() {
        let lists = Lists::new();
        let image = lists.title.image();
        let fields = ARRAY.fields.iter().chain(ARRAY.negated);
        let places: Vec<_> = fields.map(|&(at, _)| at as usize).collect();
        for at in places {
            let [was]: [u8; 1] = lists.title.read(at);
            lists.title.write(at, &[was ^ 0x40]);
            // SAFETY: the stand-in, which nothing runs yet.
            assert!(unsafe { make_room(image) }.is_err(), "title+{at:#x}");
            lists.title.write(at, &[was]);
        }
        // An instruction less.
        lists.title.write(START + 0x10, &[0xC3; 8]);
        // SAFETY: as above.
        assert!(unsafe { make_room(image) }.is_err());
        assert_eq!(array(image.base), (image.base + RECORDS, MOST_RECORDS));
        lists.start();
        assert_eq!(lists.records(), 0);
    }

    #[test]
    fn one_object_too_many_does_not_take_the_pointers_place() {
        let lists = Lists::guarded();
        // Below the last places the title's function runs as before.
        lists.fill(7, 0);
        assert_eq!((lists.add)(OBJECT), lists.title.base + RECORDS + 7 * RECORD);
        assert_eq!(lists.records(), 8);
        lists.fill(MOST_RECORDS - SPARE - 1, 0);
        for _ in 0..2 * SPARE {
            (lists.add)(OBJECT);
        }
        assert_eq!(lists.records(), MOST_RECORDS - SPARE);
        // And with the list full to the last place, as other threads that
        // looked at the same time may leave it.
        lists.fill(MOST_RECORDS, 0);
        for _ in 0..3 {
            (lists.add)(OBJECT);
        }
        assert_eq!(lists.records(), MOST_RECORDS);
    }

    #[test]
    fn what_a_job_found_is_cut_to_the_places_left() {
        let lists = Lists::guarded();
        let scan = Scan::into(lists.title.base + NEXT);
        let most = MOST_RECORDS - SPARE;
        lists.fill(most - 320, 0);
        assert_eq!(lists.found(&scan, 320), 320);
        assert_eq!((lists.records(), lists.jobs()), (most, 1));
        lists.fill(most - 300, 0);
        assert_eq!(lists.found(&scan, 320), 300);
        assert_eq!((lists.records(), lists.jobs()), (most, 1));
        // With no place at all the job leaves no note.
        assert_eq!(lists.found(&scan, 320), 0);
        assert_eq!((lists.records(), lists.jobs()), (most, 1));
    }

    #[test]
    fn a_job_too_many_for_the_notes_adds_nothing() {
        let lists = Lists::guarded();
        let scan = Scan::into(lists.title.base + NEXT);
        lists.fill(0, MOST_JOBS as u32 - 1);
        assert_eq!(lists.found(&scan, 320), 320);
        assert_eq!(lists.found(&scan, 320), 0);
        assert_eq!(lists.found(&scan, 0), 0);
        assert_eq!((lists.records(), lists.jobs()), (320, MOST_JOBS as u32));
    }

    #[test]
    fn another_scans_list_is_left_to_the_title() {
        let lists = Lists::guarded();
        lists.fill(MOST_RECORDS, 0);
        let first = lists.title.base + NEXT + 0x1000;
        let other = AtomicUsize::new(first);
        let scan = Scan::into(other.as_ptr() as usize);
        assert_eq!(lists.found(&scan, 320), 320);
        assert_eq!(other.into_inner(), first + 320 * RECORD);
        assert_eq!(lists.records(), MOST_RECORDS);
    }

    /// Eight threads with three times what fits, some of it one by one.
    #[test]
    fn threads_that_fill_the_list_together_stay_inside() {
        let lists = Lists::guarded();
        for _ in 0..10 {
            lists.fill(0, 0);
            std::thread::scope(|threads| {
                for thread in 0..8 {
                    let lists = &lists;
                    threads.spawn(move || {
                        let scan = Scan::into(lists.title.base + NEXT);
                        for n in 0..110 {
                            lists.found(&scan, 1 + (n * 37 + thread) % 320);
                            (0..5).for_each(|_| _ = (lists.add)(OBJECT));
                        }
                    });
                }
            });
            let full = MOST_RECORDS - SPARE..=MOST_RECORDS;
            assert!(full.contains(&lists.records()), "{}", lists.records());
            assert_eq!(RECORDS_TAKEN.load(Ordering::SeqCst), 0);
            assert_eq!(JOBS_TAKEN.load(Ordering::SeqCst), 0);
        }
    }
}
