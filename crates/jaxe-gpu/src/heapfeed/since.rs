//! What is filled in of a frame heap after the title's job wrote it back.
//!
//! Once a frame the title's write-back job tells each frame heap from its beginning to the cursor,
//! and the heaps' flip tells what was handed out after that. Both go by where memory was handed out,
//! not by when it was filled. What is handed out ahead of the job and filled in behind it went to the
//! card as it was before, and no other time: the card read there what an earlier frame had left. On
//! the console the card reads the title's own memory when it comes to it.
//!
//! So the bytes the job told are kept beside, and the flip, ahead of the frame's first list, holds the
//! title's memory against them. What differs goes up. Nothing of the frame has run on the card by then,
//! so nothing of the card's is written over, and where nothing was filled in late nothing is sent.
//!
//! Not seen here: what is written after the flip, and what is handed out from the top of a heap down,
//! which the title tells piece by piece.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use super::{Event, all_written, made, take};

/// The frame heaps the job writes back.
const HEAPS: usize = 3;
/// Compared at a time, and sent at least.
const BLOCK: usize = 4096;
const LINE: usize = 64;

/// What the job told of a heap last: from where, how much, and its bytes.
struct Told {
    from: usize,
    len: usize,
    bytes: Vec<u8>,
}

static TOLD: [Mutex<Told>; HEAPS] = [const { Mutex::new(Told { from: 0, len: 0, bytes: Vec::new() }) }; HEAPS];

/// Since the last line: flips that compared, their bytes and nanoseconds; those that found something,
/// its bytes and ranges. Then flips that found something since the start.
static COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

fn add(at: usize, n: u64) {
    COUNTS[at].fetch_add(n, Relaxed);
}

/// As [`super::written`], of what the job writes back of frame heap `heap`.
pub fn written_by_job(heap: usize, address: usize, len: usize) {
    if let Some(told) = TOLD.get(heap) {
        let mut told = told.lock().unwrap_or_else(PoisonError::into_inner);
        (told.from, told.len) = (address, 0);
        // (Before the card buffer is made nothing goes up, and its first fill has it all.)
        if made() {
            if told.bytes.len() < len {
                told.bytes.resize(len, 0);
            }
            // Ahead of the announcement: what is filled in between the two is sent twice, not missed.
            if take(address, told.bytes.as_mut_ptr(), len) {
                told.len = len;
            }
        }
    }
    all_written(address, len, Event::WriteBack);
}

/// The flip of frame heap `heap`, whose job told `[address, end)`: what was filled in there since goes up.
pub fn filled_in_since(heap: usize, address: usize, end: usize) {
    let Some(told) = TOLD.get(heap) else { return };
    if end <= address {
        return;
    }
    let began = Instant::now();
    let told = told.lock().unwrap_or_else(PoisonError::into_inner);
    // Of another range, or not kept: all of it again.
    if told.from != address || told.len < end - address {
        all_written(address, end - address, Event::Flip);
        return;
    }
    let (mut bytes, mut ranges) = (0, 0);
    differing(
        &told.bytes[..end - address],
        |at, now| take(address + at, now.as_mut_ptr(), now.len()),
        |from, to| {
            (bytes, ranges) = (bytes + to - from, ranges + 1);
            say(heap, from, &told.bytes[from..to]);
            all_written(address + from, to - from, Event::Flip);
        },
    );
    add(0, 1);
    add(1, (end - address) as u64);
    add(2, began.elapsed().as_nanos() as u64);
    if ranges != 0 {
        add(3, 1);
        add(4, bytes as u64);
        add(5, ranges);
        add(6, 1);
    }
}

/// Each run of lines in which memory is not as `told` any more, to `send` as offsets. `now` reads the
/// memory from an offset on; what cannot be read is as it was.
fn differing(told: &[u8], mut now: impl FnMut(usize, &mut [u8]) -> bool, mut send: impl FnMut(usize, usize)) {
    let mut block = [0u8; BLOCK];
    let mut run: Option<(usize, usize)> = None;
    for (n, told) in told.chunks(BLOCK).enumerate() {
        let block = &mut block[..told.len()];
        if !now(n * BLOCK, block) || block == told {
            continue;
        }
        for (i, (a, b)) in block.chunks(LINE).zip(told.chunks(LINE)).enumerate() {
            if a == b {
                continue;
            }
            let (from, to) = (n * BLOCK + i * LINE, n * BLOCK + i * LINE + a.len());
            match &mut run {
                Some((_, end)) if *end == from => *end = to,
                _ => {
                    if let Some((a, b)) = run.replace((from, to)) {
                        send(a, b);
                    }
                }
            }
        }
    }
    if let Some((a, b)) = run {
        send(a, b);
    }
}

/// The first ranges found, with what the card had there.
fn say(heap: usize, at: usize, had: &[u8]) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.load(Relaxed) < 16 && SAID.fetch_add(1, Relaxed) < 16 {
        let had: Vec<u32> = had.chunks_exact(4).take(5).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
        tracing::info!(
            frame = crate::frame::current(),
            ?had,
            "the title's frame heap {} was filled in at +{at:#x} after its job had told it: sent again (JAXE_FLIP_WHOLE)",
            heap + 1
        );
    }
}

/// Called once a second: says every five what the flips found and what the look for it took.
pub(super) fn line(frames: f64) {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    static FRAMES: AtomicU64 = AtomicU64::new(0);
    let frames = frames as u64 + FRAMES.fetch_add(frames as u64, Relaxed);
    if !crate::work::fifth(&CALLS) {
        return;
    }
    FRAMES.store(0, Relaxed);
    let n: [u64; 6] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
    if n[0] == 0 {
        return;
    }
    let each = |at: usize| n[at] as f64 / frames.max(1) as f64;
    tracing::info!(
        "the title's frame heaps at their flip (JAXE_FLIP_WHOLE), per frame: {:.2} MB held against what their job told in \
         {:.3} ms; filled in since: {:.0} bytes in {:.1} ranges, in {} of {} heaps' flips, {} since the start",
        each(1) / 1e6,
        each(2) / 1e6,
        each(4),
        each(5),
        n[3],
        n[0],
        COUNTS[6].load(Relaxed)
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heapfeed::{DIRECT, fed_without_a_card, hooked, on};

    fn runs(told: &[u8], now: &[u8]) -> Vec<(usize, usize)> {
        let mut sent = Vec::new();
        let read = |at: usize, into: &mut [u8]| {
            into.copy_from_slice(&now[at..at + into.len()]);
            true
        };
        differing(told, read, |a, b| sent.push((a, b)));
        sent
    }

    #[test]
    fn what_differs_is_found_by_lines() {
        let told = vec![7u8; 3 * BLOCK + 100];
        let with = |at: &[usize]| {
            let mut now = told.clone();
            at.iter().for_each(|&at| now[at] = 9);
            runs(&told, &now)
        };
        assert!(with(&[]).is_empty() && runs(&[], &[]).is_empty());
        assert_eq!(with(&[0]), [(0, 64)]);
        assert_eq!(with(&[63, 64, 200]), [(0, 128), (192, 256)]);
        assert_eq!(with(&[BLOCK - 1, BLOCK]), [(BLOCK - 64, BLOCK + 64)], "one run across two blocks");
        let end = 3 * BLOCK + 100;
        assert_eq!(with(&[2 * BLOCK, end - 1]), [(2 * BLOCK, 2 * BLOCK + 64), (end - 36, end)], "up to the last byte");
        let mut asked = 0;
        differing(&told, |_, _| { asked += 1; false }, |_, _| panic!("what cannot be read is left"));
        assert_eq!(asked, 4);
    }

    /// The title's memory and the card's, the heap written in place, in a process of its own. A frame heap
    /// whose record is filled in after the job: without the look at the flip the card keeps what an earlier
    /// frame had left there.
    #[test]
    fn a_record_filled_in_after_the_job_is_on_the_card_when_the_heaps_have_flipped() {
        if crate::host::test_card::apart() {
            return;
        }
        const SIZE: usize = 1 << 16;
        let old = [0xbf88_c693u32, 0x3cda_fd11, 7, 8, 9];
        let record = [30u32, 0, 0, 0, 0];
        let title = vec![0u32; SIZE / 4].leak().as_mut_ptr();
        let card = vec![0u32; SIZE / 4].leak().as_mut_ptr();
        let base = title as usize;
        fed_without_a_card(base, SIZE);
        DIRECT.store(card as usize, std::sync::atomic::Ordering::Release);
        hooked();
        assert!(made() && on());
        let put = |to: *mut u32, at: usize, words: [u32; 5]| {
            // SAFETY: inside either memory, which are this test's alone and never let go.
            unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), to.add(at / 4), 5) }
        };
        // SAFETY: as above.
        let on_card = |at: usize| -> [u32; 5] { unsafe { card.add(at / 4).cast::<[u32; 5]>().read() } };
        let (early, late, mark) = (0x40, 0x1240, 0x2000);
        // A frame: the record at `early` is there when the job runs, that at `late` after it.
        let frame = |looks: bool| {
            put(title, late, old);
            put(title, early, record);
            written_by_job(1, base, mark);
            put(title, late, record);
            // The card has counted into a record that was told, which is none of the flip's.
            put(card, early, [30, 500, 0, 0, 0]);
            if looks {
                filled_in_since(1, base, base + mark);
            }
            [on_card(early), on_card(late)]
        };
        let counted = [30, 500, 0, 0, 0];
        assert_eq!(frame(false), [counted, old], "the gap: the card has what an earlier frame left");
        assert_eq!(frame(true), [counted, record], "sent at the flip, and nothing beside it");
        let n = || COUNTS.each_ref().map(|n| n.load(Relaxed));
        let [flips, compared, _, found, bytes, ranges, ever] = n();
        assert_eq!([flips, compared, found, bytes, ranges, ever], [1, mark as u64, 1, 64, 1, 1]);
        // A frame in which nothing was late, its job's bytes those of this frame.
        written_by_job(1, base, mark);
        put(card, early, counted);
        filled_in_since(1, base, base + mark);
        assert_eq!((on_card(early), n()[3]), (counted, 1), "nothing is sent");
        // The job told another buffer of the heap, or less: all of the range goes.
        for (from, len) in [(base + 0x4000, 0x100), (base, 0x80)] {
            written_by_job(1, from, len);
            put(title, late, [1, 2, 3, 4, 5]);
            put(card, late, old);
            filled_in_since(1, base, base + mark);
            assert_eq!(on_card(late), [1, 2, 3, 4, 5]);
        }
        filled_in_since(1, base, base);
        filled_in_since(HEAPS, base, base + mark);
    }

    /// How long the look takes for each MB: `cargo test -- --ignored --nocapture what_the_look_takes`.
    #[test]
    #[ignore = "a measurement"]
    fn what_the_look_takes() {
        const LEN: usize = 8 << 20;
        let (title, told) = (vec![3u8; LEN], vec![3u8; LEN]);
        let mut times: Vec<f64> = (0..50)
            .map(|_| {
                let began = Instant::now();
                differing(&told, |at, now| take(title.as_ptr() as usize + at, now.as_mut_ptr(), now.len()), |_, _| panic!());
                began.elapsed().as_secs_f64() * 1e3 / 8.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("{:.4} ms a MB, the quickest {:.4}", times[25], times[0]);
    }
}
