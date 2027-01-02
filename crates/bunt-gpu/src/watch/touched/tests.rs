use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use windows_sys::Win32::System::Memory::*;

use super::*;

/// Committed memory of a test's own, zeroed.
struct Memory(usize);

impl Memory {
    fn new(len: usize) -> Memory {
        // SAFETY: new memory.
        let at = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                len,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_READWRITE,
            )
        };
        assert!(!at.is_null());
        Memory(at as usize)
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: the memory made above.
        unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
    }
}

/// Numbers that look like chance and are the same every time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn bytes(at: usize, len: usize) -> &'static [u8] {
    // SAFETY: a test's memory, which nothing writes just then.
    unsafe { std::slice::from_raw_parts(at as *const u8, len) }
}

fn fill(at: usize, value: u8, len: usize) {
    // SAFETY: a test's memory; what is closed opens.
    unsafe { std::ptr::write_bytes(at as *mut u8, value, len) };
}

/// What the card holds, copied as the title's bytes are.
struct Card(usize, Vec<u8>);

impl Card {
    fn new(at: usize, len: usize) -> Card {
        Card(at, vec![0xEE; len])
    }

    /// (They always reach it: true.)
    fn take(&mut self, at: usize, len: usize) -> bool {
        let to = at - self.0;
        self.1[to..to + len].copy_from_slice(bytes(at, len));
        true
    }

    fn same(&self) -> bool {
        self.1 == bytes(self.0, self.1.len())
    }
}

fn protection(at: usize) -> u32 {
    let mut info = MEMORY_BASIC_INFORMATION::default();
    let size = size_of_val(&info);
    // SAFETY: a query into `info`.
    assert_eq!(
        unsafe { VirtualQuery(at as *const _, &mut info, size) },
        size
    );
    info.Protect
}

/// `n` frames in which nothing is written.
fn quiet(pieces: &Pieces, card: &mut Card, n: u32) {
    (0..n).for_each(|_| pieces.changed(|a, n| card.take(a, n)));
}

#[test]
fn random_writes_are_on_the_card_after_the_next_copy_of_what_is_open() {
    const LEN: usize = 3 << 20;
    let memory = Memory::new(LEN + 2 * PAGE);
    // It begins and ends inside a page, as the title's may.
    let (at, len) = (memory.0 + 0x80, LEN + 0x123);
    let pieces = Pieces::new(at..at + len).unwrap();
    let mut card = Card::new(at, len);
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let (mut sent, mut ranges) = (0, 0);
    for frame in 0..4000 {
        for _ in 0..dice.below(6) {
            // Some places all the time, and now and then any.
            let off = if dice.below(50) != 0 {
                dice.below(12) * 200_000 + dice.below(900)
            } else {
                dice.below(len - 300)
            };
            fill(at + off, dice.below(256) as u8, 1 + dice.below(300));
        }
        let mut last = 0;
        pieces.changed(|a, n| {
            assert!(n > 0 && a >= last && a >= at && a + n <= at + len);
            last = a + n + 1;
            card.take(a, n);
            if frame >= 1000 {
                sent += n;
                ranges += 1;
            }
            true
        });
        assert!(card.same(), "frame {frame}");
    }
    let (each, whole) = (sent / 3000, len);
    println!(
        "{each} of {whole} bytes a frame in {:.1} ranges",
        ranges as f64 / 3000.0
    );
    assert!(each < whole / 4, "{each} of {whole}");
    let [faults, closed, ..] = pieces.take_counts();
    println!("4000 frames: {faults} pieces opened by a write, {closed} closed");
    // The waits grow for what is in use: far fewer faults than copies.
    assert!(faults > 0 && faults < 4000);
    remove(pieces.pages.start);
    assert_eq!(protection(at), PAGE_READWRITE);
}

#[test]
fn writes_of_other_threads_before_a_copy_are_in_it() {
    const LEN: usize = 1 << 20;
    let memory = Memory::new(LEN);
    let at = memory.0;
    let pieces = Pieces::new(at..at + LEN).unwrap();
    let mut card = Card::new(at, LEN);
    let stop = AtomicBool::new(false);
    let done: Vec<AtomicU64> = (0..6).map(|_| AtomicU64::new(0)).collect();
    // Each counts up in words of its own, and moves on now and then.
    let place = |t: usize, k: u64| at + (t * 0x2_8000 + (k as usize / 500 % 9) * 0x4440) + 64 * t;
    std::thread::scope(|s| {
        for t in 0..done.len() {
            let (stop, done) = (&stop, &done);
            s.spawn(move || {
                for k in 1.. {
                    if stop.load(SeqCst) {
                        break;
                    }
                    // SAFETY: a word of this thread's; closed ones open.
                    unsafe { AtomicU64::from_ptr(place(t, k) as *mut u64).store(k, SeqCst) };
                    done[t].store(k, SeqCst);
                    if k % 16 == 0 {
                        std::thread::yield_now();
                    }
                }
            });
        }
        // Until enough of them ran into a closed piece.
        let faults = || pieces.counts[0].load(SeqCst);
        for frame in (0u32..).take_while(|f| *f < 800 || (faults() < 40 && *f < 3_000_000)) {
            let before: Vec<u64> = done.iter().map(|d| d.load(SeqCst)).collect();
            pieces.changed(|a, n| {
                for w in (a..a + n).step_by(8) {
                    // SAFETY: inside the memory, a word at a time.
                    let v = unsafe { AtomicU64::from_ptr(w as *mut u64).load(SeqCst) };
                    card.1[w - at..w - at + 8].copy_from_slice(&v.to_ne_bytes());
                }
                true
            });
            for (t, &k) in before.iter().enumerate().filter(|(_, k)| **k != 0) {
                let off = place(t, k) - at;
                let there = u64::from_ne_bytes(card.1[off..off + 8].try_into().unwrap());
                assert!(
                    there >= k,
                    "frame {frame}, thread {t}: {there}, written {k}"
                );
            }
        }
        stop.store(true, SeqCst);
    });
    quiet(&pieces, &mut card, 1);
    assert!(card.same());
    let [faults, ..] = pieces.take_counts();
    assert!(faults >= 40);
    remove(at);
}

/// The copy of the frame a piece is closed in is the only one that carries a
/// write of that frame. If it does not go, the next one does.
#[test]
fn a_copy_that_did_not_go_is_made_again() {
    const LEN: usize = 16 * PIECE;
    let memory = Memory::new(LEN);
    let at = memory.0;
    let (mut stale, mut missed) = (Vec::new(), 0);
    // Written until the frame `last`, whose copies are lost, and those of
    // `more` frames after it.
    for (last, more) in (55..75).flat_map(|last| [(last, 0), (last, 7)]) {
        let pieces = Pieces::new(at..at + LEN).unwrap();
        let mut card = Card::new(at, LEN);
        quiet(&pieces, &mut card, 1);
        for frame in 1..200 {
            if frame <= last {
                fill(at + 5 * PIECE + 9, frame as u8, 40);
            }
            let lost = (last..=last + more).contains(&frame);
            pieces.changed(|a, n| !lost && card.take(a, n));
        }
        if !card.same() {
            stale.push((last, more));
        }
        // Lost, all of them were opened. They are closed in their time.
        missed += pieces.take_counts()[3];
        quiet(&pieces, &mut card, ANNOUNCED);
        assert_eq!(pieces.closed_and_kept()[0], 16);
        remove(at);
    }
    assert!(
        stale.is_empty(),
        "never sent again, by last write and frames lost after: {stale:?}"
    );
    assert!(missed >= 40);
}

/// Our own and the kernel's writes do not fault: they are told of first.
#[test]
fn a_write_of_the_kernel_goes_through_and_is_copied() {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    const LEN: usize = 1 << 20;
    let memory = Memory::new(LEN);
    let at = memory.0;
    let pieces = Pieces::new(at..at + LEN).unwrap();
    let mut card = Card::new(at, LEN);
    quiet(&pieces, &mut card, 80);
    let from = at + 5 * PIECE + 100;
    assert_eq!(
        (protection(from), pieces.closed_and_kept()[0]),
        (PAGE_READONLY, 64)
    );
    let source = [0x5Au8; 3000];
    let kernel = || {
        // SAFETY: the kernel copies our bytes into the test's memory, or
        // refuses to.
        unsafe {
            ReadProcessMemory(
                GetCurrentProcess(),
                source.as_ptr().cast(),
                from as *mut _,
                source.len(),
                std::ptr::null_mut(),
            )
        }
    };
    // Unannounced it cannot write there, and says so: nothing is missed.
    assert_eq!(kernel(), 0);
    super::super::kernel_write_begins(from, source.len());
    // A frame passes between the word and the bytes.
    quiet(&pieces, &mut card, 1);
    assert_ne!(kernel(), 0);
    quiet(&pieces, &mut card, 1);
    assert!(card.same() && bytes(from, 1) == [0x5A]);
    remove(at);
}

/// Two addresses that show the same pages.
struct Twice([usize; 2]);

impl Twice {
    fn new(len: usize) -> Twice {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        // SAFETY: a section of the test's and two views of all of it.
        unsafe {
            let section = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                len as u32,
                std::ptr::null(),
            );
            let view = || MapViewOfFile(section, FILE_MAP_ALL_ACCESS, 0, 0, len).Value as usize;
            let views = Twice([view(), view()]);
            CloseHandle(section);
            assert!(views.0.iter().all(|v| *v != 0));
            views
        }
    }
}

impl Drop for Twice {
    fn drop(&mut self) {
        for v in self.0 {
            // SAFETY: the views made above.
            unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: v as *mut _ }) };
        }
    }
}

#[test]
fn a_write_through_another_view_of_the_same_pages_is_copied() {
    const LEN: usize = 1 << 19;
    const BLOCK: usize = super::super::PAGE;
    let views = Twice::new(LEN);
    let [at, other] = views.0;
    crate::titleviews::title_memory_view(at, LEN, at, 0);
    let pieces = Pieces::new(at..at + LEN).unwrap();
    let mut card = Card::new(at, LEN);
    quiet(&pieces, &mut card, 80);
    assert_eq!(pieces.closed_and_kept()[0], 32);
    // The runtime shows the second and third 64 KiB somewhere else as well.
    crate::titleviews::title_memory_view(other + BLOCK, 2 * BLOCK, at, BLOCK as u64);
    assert_eq!(pieces.closed_and_kept()[0], 32 - 8);
    // Not closed in their time either.
    for frame in 0..2 * ANNOUNCED {
        fill(other + BLOCK + 40_000, frame as u8, 7);
        fill(other + 2 * BLOCK + 9, frame as u8, 7);
        quiet(&pieces, &mut card, 1);
        assert!(card.same(), "frame {frame}");
    }
    assert_eq!(pieces.closed_and_kept()[0], 32 - 8);
    // Taken away again, they are closed in their time.
    crate::titleviews::views_gone(other + BLOCK, 2 * BLOCK);
    quiet(&pieces, &mut card, 2 * LONGEST);
    assert_eq!(pieces.closed_and_kept()[0], 32);
    // The guards hold them when a view is mapped: written for them as well.
    let guard = || super::super::guard_view(at, at + LEN);
    guard();
    crate::titleviews::title_memory_view(other + BLOCK, BLOCK, at, BLOCK as u64);
    assert_eq!(guard(), [at / BLOCK + 1]);
    // At either address, in a piece that was closed.
    for (value, view) in [at, other, at].into_iter().enumerate() {
        fill(view + BLOCK + 9, value as u8 + 3, 7);
        assert_eq!(guard(), [at / BLOCK + 1]);
        quiet(&pieces, &mut card, 1);
        assert!(card.same());
    }
    super::super::title_memory_remapped(at, LEN);
    remove(at);
    crate::titleviews::views_gone(at, LEN);
}

/// Sections of the test's shown one behind the other: a view for each length,
/// none where it is not `shown`.
struct Row(usize, Vec<(usize, bool)>);

impl Row {
    fn new(views: &[(usize, bool)]) -> Row {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let len: usize = views.iter().map(|v| v.0).sum();
        // SAFETY: a placeholder of the test's, cut in as many parts.
        unsafe {
            let at = VirtualAlloc2(
                GetCurrentProcess(),
                std::ptr::null(),
                len,
                MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                PAGE_NOACCESS,
                std::ptr::null_mut(),
                0,
            );
            assert!(!at.is_null());
            let mut from = 0;
            for (i, &(n, shown)) in views.iter().enumerate() {
                let part = at.byte_add(from);
                if i + 1 != views.len() {
                    assert_ne!(
                        VirtualFree(part, n, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER),
                        0
                    );
                }
                from += n;
                if !shown {
                    continue;
                }
                let section = CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    std::ptr::null(),
                    PAGE_READWRITE,
                    0,
                    n as u32,
                    std::ptr::null(),
                );
                let view = MapViewOfFile3(
                    section,
                    GetCurrentProcess(),
                    part,
                    0,
                    n,
                    MEM_REPLACE_PLACEHOLDER,
                    PAGE_READWRITE,
                    std::ptr::null_mut(),
                    0,
                );
                CloseHandle(section);
                assert_eq!(view.Value, part);
            }
            Row(at as usize, views.to_vec())
        }
    }
}

impl Drop for Row {
    fn drop(&mut self) {
        let mut at = self.0;
        for &(n, shown) in &self.1 {
            // SAFETY: the views and the placeholders made above.
            unsafe {
                if shown {
                    UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                        Value: at as *mut _,
                    });
                } else {
                    VirtualFree(at as *mut _, 0, MEM_RELEASE);
                }
            }
            at += n;
        }
    }
}

/// No protection change goes across the end of a view.
#[test]
fn pieces_are_closed_wherever_the_views_of_the_region_end() {
    const BLOCK: usize = super::super::PAGE;
    let views = [
        (5 * BLOCK, true),
        (BLOCK, true),
        (3 * BLOCK, true),
        (7 * BLOCK, true),
    ];
    let row = Row::new(&views);
    let len = 16 * BLOCK;
    let pieces = Pieces::new(row.0..row.0 + len).unwrap();
    let mut card = Card::new(row.0, len);
    for frame in 0..80u32 {
        fill(row.0 + 6 * BLOCK - 3, frame as u8, 9);
        quiet(&pieces, &mut card, 1);
        assert!(card.same(), "frame {frame}");
    }
    // All but the two that are written.
    assert_eq!(pieces.closed_and_kept()[0], 62);
    fill(row.0, 5, len);
    quiet(&pieces, &mut card, 1);
    assert!(card.same());
    remove(row.0);
}

/// What cannot be closed stays open by itself, and is not tried again with
/// every frame.
#[test]
fn a_piece_that_cannot_be_closed_keeps_no_other_open() {
    const BLOCK: usize = super::super::PAGE;
    // Four pieces with nothing behind them.
    let row = Row::new(&[(4 * BLOCK, true), (BLOCK, false), (3 * BLOCK, true)]);
    let pieces = Pieces::new(row.0..row.0 + 8 * BLOCK).unwrap();
    for _ in 0..200 {
        pieces.changed(|_, _| true);
    }
    let t = locked(&pieces.state);
    let open: Vec<usize> = (0..32).filter(|&i| pieces.is_open(i)).collect();
    assert_eq!(open, [16, 17, 18, 19]);
    assert!(
        open.iter()
            .all(|&i| t.at[i].wrapping_sub(t.frame) > LONGEST / 2)
    );
    drop(t);
    remove(row.0);

    // Four whose bytes show at another address.
    const LEN: usize = 8 * BLOCK;
    let views = Twice::new(LEN);
    let [at, other] = views.0;
    crate::titleviews::title_memory_view(at, LEN, at, 0);
    crate::titleviews::title_memory_view(other + 4 * BLOCK, BLOCK, at, 4 * BLOCK as u64);
    let pieces = Pieces::new(at..at + LEN).unwrap();
    let mut card = Card::new(at, LEN);
    quiet(&pieces, &mut card, 200);
    let open: Vec<usize> = (0..32).filter(|&i| pieces.is_open(i)).collect();
    assert_eq!(open, [16, 17, 18, 19]);
    fill(other + 4 * BLOCK + 77, 3, 9);
    quiet(&pieces, &mut card, 1);
    assert!(card.same());
    remove(at);
    crate::titleviews::views_gone(other + 4 * BLOCK, BLOCK);
    crate::titleviews::views_gone(at, LEN);
}

/// A piece that is not closed leaves its page to the guards, who hold it.
#[test]
fn a_piece_that_stays_open_leaves_the_guards_their_page() {
    const LEN: usize = 1 << 19;
    const BLOCK: usize = super::super::PAGE;
    let views = Twice::new(LEN);
    let [at, other] = views.0;
    crate::titleviews::title_memory_view(at, LEN, at, 0);
    crate::titleviews::title_memory_view(other + BLOCK, BLOCK, at, BLOCK as u64);
    let pieces = Pieces::new(at..at + LEN).unwrap();
    let mut card = Card::new(at, LEN);
    let guard = || super::super::guard_view(at, at + LEN);
    guard();
    // Its time comes, and its bytes show elsewhere.
    quiet(&pieces, &mut card, 80);
    for write in 0..3 {
        fill(at + BLOCK + 9, write + 3, 7);
        assert_eq!(guard(), [at / BLOCK + 1], "write {write}");
        quiet(&pieces, &mut card, 1);
        assert!(card.same());
    }
    super::super::title_memory_remapped(at, LEN);
    assert!(protect(at, at + LEN, true));
    remove(at);
    crate::titleviews::views_gone(other + BLOCK, BLOCK);
    crate::titleviews::views_gone(at, LEN);
}

/// The guards are asked about the block a write faulted in. No piece lies in
/// two, wherever the region begins.
#[test]
fn a_piece_lies_in_one_block_of_the_guards() {
    const LEN: usize = 1 << 19;
    const BLOCK: usize = super::super::PAGE;
    let views = Twice::new(LEN);
    let at = views.0[0];
    crate::titleviews::title_memory_view(at, LEN, at, 0);
    for begins in [PAGE, 3 * PAGE + 0x80, 5 * PAGE] {
        let from = at + begins;
        let pieces = Pieces::new(from..at + LEN).unwrap();
        let spans: Vec<_> = (0..pieces.count()).map(|i| pieces.span(i, i + 1)).collect();
        assert_eq!(
            (spans[0].start, spans.last().unwrap().end),
            (pieces.pages.start, at + LEN)
        );
        assert!(
            spans
                .windows(2)
                .all(|s| s[0].end == s[1].start && !s[0].is_empty())
        );
        assert!(spans.iter().all(|s| pieces.met(s.start, s.end).len() == 1));
        let guard = || super::super::guard_view(at, at + LEN);
        guard();
        let mut card = Card::new(from, LEN - begins);
        quiet(&pieces, &mut card, 80);
        for (value, off) in [(3, BLOCK - 100), (4, BLOCK + 100), (5, BLOCK - 1)] {
            guard();
            fill(at + off, value, 1);
            assert_eq!(
                guard(),
                [(at + off) / BLOCK],
                "begins at {begins:#x}, write {off:#x}"
            );
            quiet(&pieces, &mut card, 1);
            assert!(card.same());
        }
        super::super::title_memory_remapped(at, LEN);
        assert!(protect(at, at + LEN, true));
        remove(pieces.pages.start);
        crate::titleviews::title_memory_view(at, LEN, at, 0);
    }
    crate::titleviews::views_gone(at, LEN);
}

/// The guards make the same pages read-only and writable for their copies.
#[test]
fn a_page_the_guards_hold_too_is_told_to_both() {
    const LEN: usize = 1 << 20;
    const BLOCK: usize = super::super::PAGE;
    let views = Twice::new(LEN);
    let at = views.0[0];
    crate::titleviews::title_memory_view(at, LEN, at, 0);
    let pieces = Pieces::new(at..at + LEN).unwrap();
    let mut card = Card::new(at, LEN);
    let guard = || super::super::guard_view(at, at + LEN);
    guard();
    quiet(&pieces, &mut card, 80);
    assert_eq!((guard().len(), pieces.closed_and_kept()[0]), (0, 64));
    for frame in 0..1200u32 {
        // One write: the guards' copy and this one both take it. In the
        // upper half it is announced, in the lower it faults.
        let off = (frame as usize * 37) % 16 * BLOCK + 20_000;
        if off >= LEN / 2 {
            super::super::opening([(at + off, 9usize)].into_iter());
        }
        fill(at + off, (frame + 1) as u8, 5);
        // The guards opened all of the block for it: no fault here.
        fill(at + off - PIECE, (frame + 1) as u8, 5);
        assert_eq!(guard(), [(at + off) / BLOCK], "frame {frame}");
        quiet(&pieces, &mut card, 1);
        assert!(card.same(), "frame {frame}");
        if frame % 100 == 99 {
            // Opened here for another reason: still theirs to hear of.
            quiet(&pieces, &mut card, 70);
            pieces.keep_open(at + 40_000, at + 40_001);
            super::super::title_memory_view_again(at + 3 * BLOCK, BLOCK);
            assert!(protect(at + 3 * BLOCK, at + 4 * BLOCK, true));
            crate::titleviews::title_memory_view(at, LEN, at, 0);
            let told = guard();
            assert!(told.contains(&(at / BLOCK + 3)), "{told:?}");
            fill(at + 40_002, frame as u8, 5);
            fill(at + 3 * BLOCK + 7, frame as u8, 5);
            assert_eq!(guard(), [at / BLOCK, at / BLOCK + 3], "frame {frame}");
            quiet(&pieces, &mut card, 1);
            assert!(card.same());
        }
    }
    super::super::title_memory_remapped(at, LEN);
    assert!(protect(at, at + LEN, true));
    fill(at + 3, 9, LEN - 3);
    quiet(&pieces, &mut card, 1);
    assert!(card.same());
    remove(at);
    crate::titleviews::views_gone(at, LEN);
}

#[test]
fn what_the_card_writes_is_always_sent() {
    const LEN: usize = 1 << 20;
    let memory = Memory::new(LEN);
    let at = memory.0;
    let pieces = Pieces::new(at..at + LEN).unwrap();
    let mut card = Card::new(at, LEN);
    quiet(&pieces, &mut card, 80);
    pieces.keep_open(at + PIECE + 5, at + PIECE + 9);
    for frame in 0..2 * ANNOUNCED {
        // A program of the card's writes its copy there.
        card.1[PIECE + 5] ^= 0xFF;
        quiet(&pieces, &mut card, 1);
        assert!(card.same(), "frame {frame}");
    }
    assert_eq!(pieces.closed_and_kept(), [63, 1]);
    remove(at);
}

#[test]
fn no_byte_of_a_refilled_buffer_is_missing_on_the_card() {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let lens = [1_900_545, 300_000, Refilled::LEAST + 33, 2 << 20];
    // One allocation after the other, as in the title's heap.
    let memory = Memory::new(lens.iter().sum::<usize>() + 4 * PAGE);
    let mut from = memory.0 + 0x40;
    let mut buffers: Vec<_> = lens
        .iter()
        .map(|&len| {
            let at = from;
            from += len;
            (
                at,
                len,
                Refilled::new(at..at + len).unwrap(),
                Card::new(at, len),
            )
        })
        .collect();
    let mut sent = 0;
    for round in 0..24_000usize {
        let (at, len, buffer, card) = &mut buffers[round % lens.len()];
        // The part in use grows and shrinks slowly; for some of the time
        // something is written far behind it now and then.
        let part = (*len / 10) * (1 + (round / 3000) % 4);
        for _ in 0..dice.below(6) {
            let far = round % 12_000 < 2000 && dice.below(400) == 0;
            let off = dice.below(if far { *len } else { part });
            fill(
                *at + off,
                dice.below(256) as u8,
                dice.below(200).min(*len - off),
            );
        }
        if dice.below(50) == 0 {
            // On its last page, which it shares and which never closes.
            fill(*at + *len - 1, dice.below(256) as u8, 1);
        }
        let ranges = buffer.written();
        assert!(ranges[0].end <= ranges[1].start || ranges[1].is_empty());
        for r in ranges.into_iter().filter(|r| !r.is_empty()) {
            sent += r.len();
            card.take(*at + r.start, r.len());
        }
        assert!(card.same(), "round {round}");
    }
    let whole = lens.iter().sum::<usize>() * 24_000 / lens.len();
    println!(
        "{:.1} % of the bytes sent",
        100.0 * sent as f64 / whole as f64
    );
    assert!(sent < whole * 8 / 10, "{sent} of {whole}");
    drop(buffers);
    assert_eq!(protection(memory.0), PAGE_READWRITE);
    fill(memory.0, 1, lens.iter().sum());
}

#[test]
fn what_a_buffer_does_not_use_is_left_out_soon_and_found_again() {
    let len = 2 << 20;
    let memory = Memory::new(len);
    let at = memory.0;
    let buffer = Refilled::new(at..at + len).unwrap();
    let writes = |n: usize, times: usize| {
        let mut last = 0;
        for _ in 0..times {
            fill(at, 1, n);
            last = buffer.written().iter().map(|r| r.len()).sum();
        }
        last
    };
    // The first times all of it: anyone may have written anywhere.
    assert_eq!(writes(300_000, 2), len);
    let used = writes(300_000, 400);
    assert!((300_000..=350_000).contains(&used), "{used}");
    // Less is used from now on, and then all of it again.
    let used = writes(20_000, 20_000);
    assert!(used <= 40_960, "{used}");
    assert_eq!(writes(len, 1), len);
    let [faults, tries] = buffer.take_counts();
    println!("20,403 closes: {faults} faults, {tries} tries");
    assert!(faults < 200);
    // Given back while part of it is closed: open for whoever is next.
    writes(20_000, 400);
    buffer.end();
    assert_eq!(
        (protection(at + len - 1), here().contains_key(&(at + FIRST))),
        (PAGE_READWRITE, false)
    );
}

/// What a copy costs, in this process and memory: no measure of the game.
#[test]
#[ignore = "microbenchmark"]
fn benchmark_changed_pieces_against_a_whole_copy_and_a_compare() {
    const LEN: usize = 12_042_624;
    let memory = Memory::new(LEN + 65_536);
    let at = memory.0;
    let mut dice = Dice(77);
    // 80 pages in use, in 40 places, and memory of others' between frames.
    let places: Vec<usize> = (0..40).map(|_| dice.below(LEN / PAGE - 2) * PAGE).collect();
    let mut others = vec![1u8; 48 << 20];
    let mut card = Card::new(at, LEN);
    let mut old = vec![0u8; LEN];
    let mut run = |name: &str, frames: u32, copy: &mut dyn FnMut(&mut Card)| {
        let mut ns = Vec::new();
        for f in 0..frames {
            places.iter().for_each(|p| fill(at + p + 60, f as u8, PAGE));
            others
                .iter_mut()
                .step_by(64)
                .for_each(|b| *b = b.wrapping_add(1));
            let t = std::time::Instant::now();
            copy(&mut card);
            ns.push(t.elapsed().as_nanos() as u64);
        }
        assert!(card.same());
        ns.sort_unstable();
        println!("{name}: median {} us a frame", ns[ns.len() / 2] / 1000);
    };
    run("whole", 300, &mut |c| _ = c.take(at, LEN));
    run("compared by 4 KiB", 300, &mut |c| {
        for (i, was) in old.chunks_mut(PAGE).enumerate() {
            let now = bytes(at + i * PAGE, was.len());
            if now != was {
                was.copy_from_slice(now);
                c.take(at + i * PAGE, now.len());
            }
        }
    });
    let pieces = Pieces::new(at..at + LEN).unwrap();
    (0..200).for_each(|_| {
        places.iter().for_each(|p| fill(at + p + 60, 3, PAGE));
        pieces.changed(|_, _| true);
    });
    run("changed pieces", 300, &mut |c| {
        pieces.changed(|a, n| c.take(a, n))
    });
    println!("faults, closed, told: {:?}", pieces.take_counts());
    remove(at);
}
