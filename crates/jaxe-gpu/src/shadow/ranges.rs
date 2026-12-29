//! Trim unchanged ends of staged, CPU-owned objects. A single copy preserves
//! queue ordering and bounds command count even for alternating dirty blocks.
//! Never compare against write-combined upload memory or a direct mapping.
//!
//! The object is read a step at a time into a block that stays in the
//! processor's first cache and compared there with what went up last. Only
//! what changed is written to that image. (It was read whole into a second
//! image first: per byte one more write to the PC's memory and the read that
//! comes before it, which cost more than sending all of the object.)
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const LIMIT: usize = 96 << 20;
const BLOCK: usize = 256;
/// What is read and compared at once.
const STEP: usize = 16 << 10;
static RESERVED: AtomicUsize = AtomicUsize::new(0);

pub(super) struct History {
    /// The object's bytes as they last went up.
    image: Vec<u8>,
    valid: bool,
}

impl History {
    pub(super) fn new(len: u64) -> Option<Self> {
        if !(4096..=2 << 20).contains(&len) {
            return None;
        }
        let bytes = len as usize;
        RESERVED
            .fetch_update(Relaxed, Relaxed, |n| {
                (n + bytes <= LIMIT).then_some(n + bytes)
            })
            .ok()?;
        let mut image = Vec::new();
        if image.try_reserve_exact(bytes).is_err() {
            RESERVED.fetch_sub(bytes, Relaxed);
            return None;
        }
        image.resize(bytes, 0);
        Some(Self {
            image,
            valid: false,
        })
    }

    pub(super) fn current(&self) -> &[u8] {
        &self.image
    }

    /// The object went up another way: the next compare sends all of it.
    pub(super) fn forget(&mut self) {
        self.valid = false;
    }

    /// Puts what changed since the last call into `upload`, at its offset,
    /// and answers with its range. `read` reads the object from an offset.
    pub(super) fn stage(
        &mut self,
        upload: &mut [u8],
        mut read: impl FnMut(usize, &mut [u8]) -> bool,
    ) -> Range<usize> {
        let n = upload.len();
        let range = if self.valid {
            self.changed(n, &mut read)
        } else {
            Some(0..n)
        };
        let range = range.filter(|r| r.is_empty() || read(r.start, &mut self.image[r.clone()]));
        self.valid = range.is_some();
        let range = range.unwrap_or_else(|| {
            self.image.fill(0);
            0..n
        });
        upload[range.clone()].copy_from_slice(&self.image[range.clone()]);
        range
    }

    /// The range from the first block that differs to the last, `None` if
    /// the object cannot be read. (The title may still write to it: what
    /// changes after its block was looked at goes up at the close that
    /// follows the write.)
    fn changed(
        &self,
        n: usize,
        read: &mut impl FnMut(usize, &mut [u8]) -> bool,
    ) -> Option<Range<usize>> {
        let mut now = [0u8; STEP];
        // The blocks that differ in the step at `at`: the first and the last.
        let mut look = |at: usize| {
            let was = &self.image[at..n.min(at + STEP)];
            let now = &mut now[..was.len()];
            if !read(at, now) {
                return None;
            }
            if was == now {
                return Some(None);
            }
            let mut other = was
                .chunks(BLOCK)
                .zip(now.chunks(BLOCK))
                .map(|(a, b)| a != b);
            let first = other.clone().position(|o| o)?;
            let last = other.rposition(|o| o)?;
            Some(Some((at + first * BLOCK, at + (last + 1) * BLOCK)))
        };
        let mut found = None;
        for at in (0..n).step_by(STEP) {
            if let Some((first, last)) = look(at)? {
                found = Some((at, first, last));
                break;
            }
        }
        let Some((step, first, mut last)) = found else {
            return Some(0..0);
        };
        for at in (step + STEP..n).step_by(STEP).rev() {
            if let Some((_, end)) = look(at)? {
                last = end;
                break;
            }
        }
        Some(first..n.min(last))
    }
}

impl Drop for History {
    fn drop(&mut self) {
        RESERVED.fetch_sub(self.image.len(), Relaxed);
    }
}

#[test]
fn partial_copies_reconstruct_each_write_and_recover_after_a_failed_read() {
    let n = 8201;
    let mut h = History::new(n).unwrap();
    let mut gpu = vec![44; n as usize];
    let mut data = vec![7; gpu.len()];
    for (i, expected) in [
        0..8201,
        0..0,
        512..768,
        8192..8201,
        0..8201,
        0..8201,
        0..8201,
    ]
    .into_iter()
    .enumerate()
    {
        match i {
            2 => data[521] += 1,
            3 => data[8200] += 1,
            4 => {
                data[0] += 1;
                data[8192] += 1;
            }
            _ => {}
        }
        let mut upload = vec![255; gpu.len()];
        let range = h.stage(&mut upload, |at, dst| {
            dst.copy_from_slice(&data[at..at + dst.len()]);
            i != 5
        });
        assert_eq!(range, expected);
        gpu[range.clone()].copy_from_slice(&upload[range]);
        if i == 5 {
            assert!(gpu.iter().all(|&b| b == 0));
        } else {
            assert_eq!(gpu, data);
        }
    }
    assert!(History::new(4095).is_none());
    assert!(History::new(u64::MAX).is_none());
}

/// The compare as it was, which read the object whole into a second image.
#[cfg(test)]
fn by_a_second_image(old: &mut [u8], next: &[u8]) -> Range<usize> {
    let mut chunks = old.chunks(BLOCK).zip(next.chunks(BLOCK)).enumerate();
    let Some((first, _)) = chunks.find(|(_, (a, b))| a != b) else {
        return 0..0;
    };
    let last = chunks.rfind(|(_, (a, b))| a != b).map_or(first, |(i, _)| i);
    let range = first * BLOCK..old.len().min((last + 1) * BLOCK);
    old[range.clone()].copy_from_slice(&next[range.clone()]);
    range
}

#[test]
fn the_ranges_are_those_a_second_image_gave() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut dice = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for len in [4096, STEP - 1, STEP, STEP + 1, 3 * STEP + 77, 300_000] {
        let mut h = History::new(len as u64).unwrap();
        let (mut data, mut old) = (vec![3u8; len], vec![3u8; len]);
        let mut upload = vec![0x77; len];
        assert_eq!(
            h.stage(&mut upload, |_, dst| {
                dst.fill(3);
                true
            }),
            0..len
        );
        for round in 0..400 {
            for _ in 0..dice(4) {
                let at = dice(len);
                let n = (1 + dice(700)).min(len - at);
                data[at..at + n].fill(dice(256) as u8);
            }
            let expected = by_a_second_image(&mut old, &data);
            upload.fill(0x77);
            let range = h.stage(&mut upload, |at, dst| {
                dst.copy_from_slice(&data[at..at + dst.len()]);
                true
            });
            assert_eq!(range, expected, "{len} bytes, round {round}");
            assert!(upload[range.clone()] == data[range.clone()] && h.current() == data);
            // Nothing outside the range was put into the upload memory.
            assert!(
                upload[..range.start]
                    .iter()
                    .chain(&upload[range.end..])
                    .all(|&b| b == 0x77)
            );
        }
    }
}

/// A write that lands while the object is looked at: in this copy or in the
/// next, and what went up is what the image says.
#[test]
fn a_write_during_the_compare_goes_up_now_or_at_the_next_close() {
    let len = 5 * STEP;
    let mut h = History::new(len as u64).unwrap();
    let mut data = vec![1u8; len];
    let mut card = vec![0u8; len];
    let mut upload = vec![0u8; len];
    for reads in 0..12 {
        for close in 0..3 {
            data[2 * STEP + 5] ^= u8::from(close == 1);
            let mut n = 0;
            let range = h.stage(&mut upload, |at, dst| {
                if close == 1 && n == reads {
                    // Before, at and behind what is being read.
                    [STEP + 1, 2 * STEP + 5, 4 * STEP]
                        .iter()
                        .for_each(|&a| data[a] += 1);
                }
                n += 1;
                dst.copy_from_slice(&data[at..at + dst.len()]);
                true
            });
            card[range.clone()].copy_from_slice(&upload[range]);
            assert!(h.current() == card);
        }
        assert!(card == data, "written at read {reads}");
    }
}

/// What the copy `shadow` holds on the card once its uploads are done.
#[cfg(test)]
fn on_the_card(shadow: &super::Shadow) -> Vec<u8> {
    let host = super::host().unwrap();
    let list = host.new_list().unwrap();
    let output = host
        .read_back_buffer(crate::hostmem::Pool::Copies, shadow.len)
        .unwrap();
    list.note_gpu_work();
    // SAFETY: equal-sized live buffers held until the synchronous execute returns.
    unsafe {
        list.list
            .CopyBufferRegion(&output, 0, &shadow.buffer, 0, shadow.len);
    }
    list.close();
    host.execute(&[&list]);
    let mut ptr = std::ptr::null_mut();
    // SAFETY: the CPU reads the completed readback only while mapped.
    unsafe {
        output.Map(0, None, Some(&mut ptr)).unwrap();
        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), shadow.len as usize).to_vec();
        output.Unmap(0, None);
        bytes
    }
}

#[test]
#[ignore = "isolated D3D12 staged uploads"]
fn queued_writes_copy_the_changed_offset_and_keep_the_rest_on_the_card() {
    use super::*;
    let mut data = vec![3u8; 8192];
    let object = crate::bufobj::Object::new(
        data.as_ptr() as usize,
        data.len(),
        0,
        0,
        crate::bufobj::Heap::Coherent,
        false,
        false,
    );
    // SAFETY: this test has its process to itself.
    unsafe { std::env::set_var("JAXE_UPLOAD_RANGES", "1") };
    let shadow = Shadow::uploaded_copy(object).unwrap();
    assert!(shadow.object_direct.is_none() && shadow.history.is_some());
    let shadow = Arc::new(shadow);
    owned_upload(&shadow, Upload::First);
    data[3100] = 77;
    owned_upload(&shadow, Upload::Written);
    owned_upload(&shadow, Upload::Written);
    {
        let q = OWNED_SENDS.lock().unwrap();
        assert_eq!(q.sends.len(), 2);
        assert_eq!((q.sends[1].at, q.sends[1].len), (3072, 256));
    }
    assert!(on_the_card(&shadow) == data);
}

/// The part in use and the last page go up as two copies out of one piece of
/// upload memory, which its arena gets back once. With `JAXE_OBJECT_DIRECT=1`
/// they are written in place, but where an upload is still under way.
#[test]
#[ignore = "isolated D3D12 staged uploads"]
fn the_part_in_use_reaches_the_card_and_what_lies_behind_it_stays() {
    use super::*;
    use windows_sys::Win32::System::Memory::*;
    const LEN: usize = 300_001;
    // SAFETY: memory of the test's, kept for the run as a heap of the title's.
    let heap = unsafe {
        VirtualAlloc(
            std::ptr::null(),
            LEN + 64,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_READWRITE,
        )
    } as usize;
    crate::regions::reserved(heap, LEN + 64, 0x3000, 0x183, 0x2_2004, false);
    let heap_of = crate::bufobj::Heap::Coherent;
    let object = crate::bufobj::Object::new(heap + 64, LEN, 0, 0, heap_of, false, false);
    // SAFETY: this test has its process to itself.
    unsafe { std::env::set_var("JAXE_UPLOAD_USED", "1") };
    let shadow = Arc::new(Shadow::uploaded_copy(object).unwrap());
    let fill = |at: usize, value: u8, n: usize| {
        // SAFETY: inside the test's memory; what is closed opens.
        unsafe { std::ptr::write_bytes((heap + 64 + at) as *mut u8, value, n) };
    };
    let mut two = 0;
    for close in 0..400u32 {
        fill(0, close as u8, 20_000);
        if close % 150 == 149 {
            fill(LEN - 60_000, close as u8, 100);
        }
        fill(LEN - 1, close as u8, 1);
        let why = if close == 0 {
            Upload::First
        } else {
            Upload::Written
        };
        let waiting = || OWNED_SENDS.lock().unwrap().sends.len();
        let before = waiting();
        owned_upload(&shadow, why);
        two += usize::from(waiting() - before == 2);
        if close % 10 != 9 {
            continue;
        }
        // SAFETY: the test's memory, which nothing writes just now.
        let title = unsafe { std::slice::from_raw_parts((heap + 64) as *const u8, LEN) };
        assert!(on_the_card(&shadow) == title, "close {close}");
    }
    assert!(two > 0 || shadow.object_direct.is_some());
}
