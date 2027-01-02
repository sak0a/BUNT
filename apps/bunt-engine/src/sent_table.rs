//! `BUNT_TABLE_CHANGED`: a table the title sends to the card whole with every
//! frame gets there by what changed of it.
//!
//! The table has 24,000 entries of 64 bytes in ordinary memory. Two of the
//! title's functions write to it, one new entries where there is room, the
//! other over old ones; and each frame copies all 1.5 MB into that frame's
//! buffer, of which there are two in turn. In a crowded street hardly an
//! entry changes in a minute.
//!
//! So a row of bits is kept for each of those buffers, one for each entry,
//! set where the table was written since the buffer last got it, and the copy
//! is of those entries. The title's functions run as they are: a write is
//! noted once it is made. A copy that begins while a write is under way, so
//! while it may be made and not noted yet, is of the whole table, and what is
//! noted afterwards goes with the next one. What each buffer holds is known only as long as it is the
//! same buffer ([`bunt_gpu::BufferMark`]); any other gets all of the table.
//!
//! That no one else writes the table is what the title's code says, not what
//! is seen here. So each buffer is compared with the table every
//! [`LOOK_EVERY`] copies. If they differ it is sent whole, that is said, and
//! so is every copy from then on.
//!
//! The buffer is then written where the table changed only, and with
//! `BUNT_UPLOAD_USED=1` no more of it goes to the card at the close.
//!
//! Nothing of this is installed unless it is asked for with `1`, or goes by
//! turns (`BUNT_TURNS=table-changed`).
//!
//! The table, its two writers and the place of the copy were found by
//! kratos78230: hustler-amd-steady 01e8d94 `engine/entries.rs`
//! (GPL-3.0-or-later), which puts functions of its own in the writers' place.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use bunt_game::hooks::Function;
use bunt_gpu::BufferMark;

/// `(what) -> first`, or -1 with no room: new entries.
const ADDS: Function = Function {
    rva: 0x132_1280,
    entry: &[0x56, 0x48, 0x83, 0xEC, 0x30, 0x83, 0x79, 0x04, 0x00],
    rip_relative: &[],
};
/// `(first, what)`: other entries over old ones.
const CHANGES: Function = Function {
    rva: 0x1F9_0E60,
    entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x89, 0xCF],
    rip_relative: &[],
};
/// The call that copies the table: `(to, from, bytes)`.
const SENDS: (usize, [u8; 5]) = (0xB5_C84F, [0xE8, 0x0C, 0x3D, 0x3E, 0x05]);

const ENTRY: usize = 64;
/// Copies of a buffer between two looks at all of it.
const LOOK_EVERY: u32 = 64;
/// Buffers kept in mind: more than the title takes in turn.
const BUFFERS: usize = 4;
/// Copies between two lines.
const LINE: u64 = 3600;

fn asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("BUNT_TABLE_CHANGED").is_ok_and(|v| v.trim() == "1"))
}

/// Asked at each copy.
fn changed_only() -> bool {
    bunt_gpu::table_changed(asked()) && !REFUTED.load(Ordering::Relaxed)
}

/// A buffer was other than the table: someone else writes one of them.
static REFUTED: AtomicBool = AtomicBool::new(false);
static ORIGINALS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

/// What the two writers are given: how many entries (from their first
/// instructions: the count is compared with 0 there).
#[repr(C)]
struct What {
    _other: u32,
    entries: u32,
}

struct Buffer<M> {
    at: usize,
    mark: M,
    /// The entries written since it last got the table, a bit each.
    due: Vec<u64>,
    copies: u32,
}

/// What the buffers of a table hold. `M` tells one buffer from another at
/// the same address.
struct Table<M> {
    at: usize,
    bytes: usize,
    buffers: Vec<Buffer<M>>,
}

/// What a copy was.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Copied {
    bytes: usize,
    /// The look at all of the buffer found it other than the table.
    other: bool,
}

impl<M> Table<M> {
    const fn new() -> Table<M> {
        Table {
            at: 0,
            bytes: 0,
            buffers: Vec::new(),
        }
    }

    fn wrote(&mut self, first: usize, entries: usize) {
        for buffer in &mut self.buffers {
            for n in first..(first + entries).min(buffer.due.len() * 64) {
                buffer.due[n / 64] |= 1 << (n % 64);
            }
        }
    }

    /// Copies the table `[from, from + bytes)` to the buffer at `to`: the
    /// entries it does not have yet if it is `known` as the one it was, else
    /// all of them. `None` for `mark`: a buffer nothing is known of.
    ///
    /// # Safety
    /// Both are mapped for `bytes`, apart, and nothing writes to either.
    unsafe fn send(
        &mut self,
        to: *mut u8,
        from: *const u8,
        bytes: usize,
        part: bool,
        mark: impl FnOnce() -> Option<M>,
        known: impl FnOnce(&M) -> bool,
    ) -> Copied {
        if (self.at, self.bytes) != (from as usize, bytes) {
            *self = Table {
                at: from as usize,
                bytes,
                buffers: Vec::new(),
            };
        }
        let found = self.buffers.iter().position(|b| b.at == to as usize);
        if let Some(i) = found
            && part
            && known(&self.buffers[i].mark)
        {
            let buffer = &mut self.buffers[i];
            // SAFETY: the caller's.
            let mut done = unsafe { buffer.copy_due(to, from, bytes) };
            buffer.copies += 1;
            let mut other = false;
            if buffer.copies.is_multiple_of(LOOK_EVERY) {
                // SAFETY: the caller's.
                let (there, here) = unsafe {
                    (
                        std::slice::from_raw_parts(to, bytes),
                        std::slice::from_raw_parts(from, bytes),
                    )
                };
                other = there != here;
                if other {
                    // SAFETY: the caller's.
                    unsafe { std::ptr::copy_nonoverlapping(from, to, bytes) };
                    done = bytes;
                }
            }
            return Copied { bytes: done, other };
        }
        // SAFETY: the caller's.
        unsafe { std::ptr::copy_nonoverlapping(from, to, bytes) };
        if let Some(i) = found {
            self.buffers.remove(i);
        }
        if let Some(mark) = mark() {
            if self.buffers.len() == BUFFERS {
                self.buffers.remove(0);
            }
            let due = vec![0; bytes.div_ceil(ENTRY).div_ceil(64)];
            self.buffers.push(Buffer {
                at: to as usize,
                mark,
                due,
                copies: 0,
            });
        }
        Copied {
            bytes,
            other: false,
        }
    }
}

impl<M> Buffer<M> {
    /// # Safety
    /// As [`Table::send`].
    unsafe fn copy_due(&mut self, to: *mut u8, from: *const u8, bytes: usize) -> usize {
        let mut done = 0;
        for (word, due) in self.due.iter_mut().enumerate() {
            while *due != 0 {
                let first = due.trailing_zeros();
                let run = (*due >> first).trailing_ones();
                *due &= !((u64::MAX >> (64 - run)) << first);
                let at = (word * 64 + first as usize) * ENTRY;
                let len = (run as usize * ENTRY).min(bytes.saturating_sub(at));
                // SAFETY: inside both.
                unsafe { std::ptr::copy_nonoverlapping(from.add(at), to.add(at), len) };
                done += len;
            }
        }
        done
    }
}

/// A [`Table`], and the calls of its two writers under way.
struct Kept<M> {
    writing: AtomicU32,
    table: Mutex<Table<M>>,
}

static TABLE: Kept<BufferMark> = Kept::new();

impl<M> Kept<M> {
    const fn new() -> Kept<M> {
        Kept {
            writing: AtomicU32::new(0),
            table: Mutex::new(Table::new()),
        }
    }

    fn table(&self) -> MutexGuard<'_, Table<M>> {
        self.table.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs a writer: `write` answers with the entries it wrote, the first
    /// and how many. From before it writes until that is noted, a copy is of
    /// all of the table.
    fn writes<R>(&self, write: impl FnOnce() -> (R, usize, usize)) -> R {
        self.writing.fetch_add(1, Ordering::SeqCst);
        let (result, first, entries) = write();
        self.table().wrote(first, entries);
        self.writing.fetch_sub(1, Ordering::SeqCst);
        result
    }

    /// Whether every write made so far is noted, for the holder of the
    /// title's lock.
    fn all_noted(&self) -> bool {
        self.writing.load(Ordering::SeqCst) == 0
    }
}

unsafe extern "system" fn adds(what: *const What) -> i32 {
    // SAFETY: what the detour stored before this could be reached.
    let original: unsafe extern "system" fn(*const What) -> i32 =
        unsafe { std::mem::transmute(ORIGINALS[0].load(Ordering::Acquire)) };
    // SAFETY: the title's own call.
    TABLE.writes(|| unsafe {
        let entries = (*what).entries as usize;
        let first = original(what);
        (
            first,
            first.max(0) as usize,
            if first < 0 { 0 } else { entries },
        )
    })
}

unsafe extern "system" fn changes(first: i32, what: *const What) -> u64 {
    // SAFETY: as above. (Whatever it leaves in the return register stays.)
    let original: unsafe extern "system" fn(i32, *const What) -> u64 =
        unsafe { std::mem::transmute(ORIGINALS[1].load(Ordering::Acquire)) };
    // SAFETY: the title's own call.
    TABLE.writes(|| unsafe {
        let entries = (*what).entries as usize;
        let result = original(first, what);
        (result, first.max(0) as usize, entries)
    })
}

/// In place of the title's copy of the table, under the lock it holds for it
/// and for its writes.
unsafe extern "system" fn sends(to: *mut u8, from: *const u8, bytes: usize) -> *mut u8 {
    let mut table = TABLE.table();
    let part = changed_only() && TABLE.all_noted();
    let mark = || bunt_gpu::buffer_mark(to as usize);
    // SAFETY: the title's own call.
    let copied = unsafe { table.send(to, from, bytes, part, mark, |m| m.is_at(to as usize)) };
    drop(table);
    if copied.other && !REFUTED.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            "the title's table for the card was other than its buffer: sent whole from now on (BUNT_TABLE_CHANGED)"
        );
    }
    note(bytes, copied);
    to
}

/// Copies, their tables' bytes and the bytes copied since the last line.
fn note(whole: usize, copied: Copied) {
    static N: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
    N[1].fetch_add(whole as u64, Ordering::Relaxed);
    N[2].fetch_add(copied.bytes as u64, Ordering::Relaxed);
    if N[0].fetch_add(1, Ordering::Relaxed) + 1 == LINE {
        let [_, whole, sent] = [0, 1, 2].map(|i| N[i].swap(0, Ordering::Relaxed));
        tracing::info!(
            on = changed_only(),
            "the title's table for the card, a copy: {:.1} of {:.1} KiB",
            sent as f64 / LINE as f64 / 1024.0,
            whole as f64 / LINE as f64 / 1024.0,
        );
    }
}

/// Puts the hooks in if asked for, in the image at `base`, if it is a build
/// they are for. Call before the title runs.
pub fn sent_table(blake3_hex: &str, base: usize) {
    if !asked() && !bunt_gpu::table_by_turns() {
        return;
    }
    if bunt_game::hooks::hooks(blake3_hex).is_none() {
        tracing::warn!("hook: none for this build (the title's table for the card)");
        return;
    }
    // SAFETY: the image of a build the table is for is mapped at `base` and
    // no title code runs yet.
    match unsafe { install(base) } {
        Ok(()) => tracing::info!(
            "hook: the title's table for the card is sent by what changed (BUNT_TABLE_CHANGED)"
        ),
        Err(e) => tracing::warn!("hook: the title's table for the card is sent whole: {e}"),
    }
}

/// The writers first, whose hooks alone change nothing; the copy last, so
/// that it never goes by notes one of them does not take.
///
/// # Safety
/// The title's code, or some of it with these bytes, is mapped at `base` and
/// nothing runs it yet.
unsafe fn install(base: usize) -> Result<(), bunt_loader::DetourError> {
    let writers = [
        (ADDS, adds as *const () as usize),
        (CHANGES, changes as *const () as usize),
    ];
    for ((f, hook), original) in writers.into_iter().zip(&ORIGINALS) {
        // SAFETY: the caller's; the bytes are compared.
        unsafe { bunt_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) }?;
    }
    // SAFETY: as above.
    unsafe { bunt_loader::call_site(base + SENDS.0, &SENDS.1, sends as *const () as usize) }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }
    }

    const N: usize = 24_000;

    /// Sends `table` to `buffer`, whose mark is `made`.
    fn send(t: &mut Table<u32>, buffer: &mut [u8], table: &[u8], part: bool, made: u32) -> Copied {
        // SAFETY: the test's own memory.
        unsafe {
            t.send(
                buffer.as_mut_ptr(),
                table.as_ptr(),
                table.len(),
                part,
                || Some(made),
                |m| *m == made,
            )
        }
    }

    #[test]
    fn each_buffer_gets_every_change() {
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
        let mut table = vec![0u8; N * ENTRY];
        let mut buffers = vec![vec![1u8; N * ENTRY]; 3];
        let (mut t, mut sent) = (Table::new(), 0);
        for round in 0..3000 {
            for _ in 0..dice.below(4) {
                let first = dice.below(N);
                let many = [1, 2, 64, 200][dice.below(4)].min(N - first);
                table[first * ENTRY..(first + many) * ENTRY].fill(dice.below(256) as u8);
                t.wrote(first, many);
            }
            // Now and then a third one, or all of it while this is off.
            let i = if round % 50 < 40 {
                round % 2
            } else {
                round % 3
            };
            let done = send(&mut t, &mut buffers[i], &table, round % 700 < 690, 0);
            sent += done.bytes;
            assert!(buffers[i] == table && !done.other, "round {round}");
        }
        assert!(sent < 3000 * N * ENTRY / 20, "{sent}");
    }

    #[test]
    fn another_buffer_or_table_gets_all_of_it() {
        let all = N * ENTRY;
        let mut table = vec![7u8; all];
        let mut buffer = vec![0u8; all];
        let mut t = Table::new();
        assert_eq!(send(&mut t, &mut buffer, &table, true, 1).bytes, all);
        table[(N - 1) * ENTRY..].fill(8);
        t.wrote(N - 1, 5);
        assert_eq!(send(&mut t, &mut buffer, &table, true, 1).bytes, ENTRY);
        assert_eq!(send(&mut t, &mut buffer, &table, true, 1).bytes, 0);
        // Made anew at the same address.
        buffer.fill(0);
        assert_eq!(send(&mut t, &mut buffer, &table, true, 2).bytes, all);
        // The table lies elsewhere now.
        let other = vec![9u8; all];
        assert_eq!(send(&mut t, &mut buffer, &other, true, 2).bytes, all);
        assert!(buffer == other && t.buffers.len() == 1);
        // More buffers than are kept in mind: the oldest gets all again.
        let mut more = vec![vec![0u8; all]; BUFFERS];
        for b in &mut more {
            send(&mut t, b, &other, true, 3);
        }
        assert_eq!(send(&mut t, &mut buffer, &other, true, 2).bytes, all);
    }

    #[test]
    fn a_write_nobody_noted_is_found_by_the_look_at_all_of_it() {
        let mut table = vec![7u8; N * ENTRY];
        let mut buffer = vec![0u8; N * ENTRY];
        let mut t = Table::new();
        send(&mut t, &mut buffer, &table, true, 0);
        table[12_345 * ENTRY + 3] = 1;
        let looks: Vec<bool> = (0..LOOK_EVERY)
            .map(|_| send(&mut t, &mut buffer, &table, true, 0).other)
            .collect();
        assert_eq!(looks.iter().position(|o| *o), Some(LOOK_EVERY as usize - 1));
        assert!(buffer == table);
    }

    /// The hooks in code that begins as the title's does: its writers still
    /// run, with what they were given, and answer what they answered.
    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn the_titles_writers_run_under_the_hooks_and_the_copy_is_the_table() {
        use windows_sys::Win32::System::Memory::*;
        static WROTE: Mutex<Vec<(i32, u32)>> = Mutex::new(Vec::new());
        static mut IN_THE_TABLE: [[u8; ENTRY]; 8] = [[0; ENTRY]; 8];
        #[repr(C)]
        struct Given {
            what: What,
            at: *const u8,
        }
        extern "system" fn title_changes(first: i32, given: *const Given) {
            // SAFETY: the test's own call.
            unsafe {
                let n = (*given).what.entries;
                let to = (&raw mut IN_THE_TABLE)
                    .cast::<u8>()
                    .add(first as usize * ENTRY);
                std::ptr::copy_nonoverlapping((*given).at, to, n as usize * ENTRY);
                WROTE.lock().unwrap().push((first, n));
            }
        }
        extern "system" fn title_adds(given: *const Given) -> i32 {
            // SAFETY: the test's own call.
            if unsafe { (*given).what.entries } > 3 {
                return -1;
            }
            title_changes(5, given);
            5
        }
        // SAFETY: memory of the test's, kept for the run: a page of code for
        // each of the three places.
        let base = unsafe {
            let base = VirtualAlloc(std::ptr::null(), 0x200_0000, MEM_RESERVE, PAGE_NOACCESS);
            for rva in [ADDS.rva, CHANGES.rva, SENDS.0] {
                let page = base.byte_add(rva & !0xFFF);
                assert!(!VirtualAlloc(page, 0x1000, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
            }
            base as usize
        };
        let code = |rva: usize, parts: &[&[u8]]| {
            let bytes = parts.concat();
            // SAFETY: inside one of the pages above.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), (base + rva) as *mut u8, bytes.len())
            };
        };
        let call = |to: usize| [&[0x48, 0xB8][..], &to.to_le_bytes(), &[0xFF, 0xD0]].concat();
        // (What the first instructions saved comes back at the end.)
        let adds_end = [0x48, 0x83, 0xC4, 0x30, 0x5E, 0xC3];
        let changes_end = [0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3];
        let (a, c) = (
            call(title_adds as *const () as usize),
            call(title_changes as *const () as usize),
        );
        code(ADDS.rva, &[ADDS.entry, &a, &adds_end]);
        code(CHANGES.rva, &[CHANGES.entry, &c, &changes_end]);
        let copies = SENDS.0 - 4;
        code(
            copies,
            &[
                &[0x48, 0x83, 0xEC, 0x28],
                &SENDS.1,
                &[0x48, 0x83, 0xC4, 0x28, 0xC3],
            ],
        );
        // SAFETY: the code above.
        unsafe { install(base).unwrap() };
        // SAFETY: that code, with the title's signatures.
        let (adds, changes, copies) = unsafe {
            (
                std::mem::transmute::<usize, extern "system" fn(*const Given) -> i32>(
                    base + ADDS.rva,
                ),
                std::mem::transmute::<usize, extern "system" fn(i32, *const Given)>(
                    base + CHANGES.rva,
                ),
                std::mem::transmute::<
                    usize,
                    extern "system" fn(*mut u8, *const u8, usize) -> *mut u8,
                >(base + copies),
            )
        };
        let bytes: Vec<u8> = (0..4 * ENTRY).map(|i| i as u8 | 1).collect();
        let given = |entries| Given {
            what: What { _other: 9, entries },
            at: bytes.as_ptr(),
        };
        let mut buffer = [0u8; 8 * ENTRY];
        let table = (&raw const IN_THE_TABLE).cast::<u8>();
        // SAFETY: the test's table.
        let now = || unsafe { std::slice::from_raw_parts(table, 8 * ENTRY) };
        assert_eq!((adds(&given(2)), adds(&given(4))), (5, -1));
        changes(1, &given(3));
        assert_eq!(
            std::mem::take(&mut *WROTE.lock().unwrap()),
            [(5, 2), (1, 3)]
        );
        buffer.fill(0);
        let to = buffer.as_mut_ptr();
        assert_eq!(copies(to, table, 8 * ENTRY), to);
        assert!(buffer == now() && buffer[5 * ENTRY] == 1 && TABLE.all_noted());
        // Other code is left as it is.
        // SAFETY: pages of the test's; the call there is another now.
        assert!(unsafe { install(base) }.is_err());
    }

    /// The title's lock is free again and the write is not noted yet: a copy
    /// that begins there finds no bit for it.
    #[test]
    fn a_copy_between_a_write_and_its_note_is_of_all_of_it() {
        use std::sync::mpsc::channel;
        const LEN: usize = 640 * ENTRY;
        let words = || (0..LEN / 8).map(|_| AtomicU64::new(0)).collect::<Vec<_>>();
        let (kept, table, buffer) = (Kept::<u32>::new(), words(), words());
        let at = |v: &[AtomicU64]| v.as_ptr().cast::<u8>().cast_mut();
        let copy = || {
            // SAFETY: the test's memory, which nothing writes during a copy.
            unsafe {
                kept.table().send(
                    at(&buffer),
                    at(&table),
                    LEN,
                    kept.all_noted(),
                    || Some(0),
                    |_| true,
                )
            }
        };
        let there = || buffer[5 * ENTRY / 8].load(Ordering::Relaxed);
        assert_eq!((copy().bytes, copy().bytes), (LEN, 0));
        std::thread::scope(|s| {
            let ((wrote, written), (go, gone)) = (channel(), channel::<()>());
            let (kept, table) = (&kept, &table);
            s.spawn(move || {
                kept.writes(|| {
                    table[5 * ENTRY / 8].store(77, Ordering::Relaxed);
                    wrote.send(()).unwrap();
                    gone.recv().unwrap();
                    ((), 5, 1)
                });
            });
            written.recv().unwrap();
            assert_eq!((copy().bytes, there()), (LEN, 77));
            go.send(()).unwrap();
        });
        // The note comes after: the entry goes once more, and then nothing.
        assert_eq!((copy().bytes, copy().bytes, there()), (ENTRY, 0, 77));
    }
}
