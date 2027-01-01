//! The title's noise over 64 frames in place of 8 (`long-noise` of `JAXE_PICTURE_FIXES`).
//!
//! What the title thins out by dots goes by one noise of the pixel and a frame's number: the edges of leaves, strands
//! of hair, the change from one level of detail to the next, which part of a lamp a shadow is asked for. Most of the
//! programs take that number up to 63, but the title counts to 7 and begins again, as its own anti-aliasing has
//! eight places in a pixel.
//!
//! FSR asks for `8 * (output / render)^2` places. At the native size these are eight as well, so a place always
//! meets the same dots, and they stand in the picture however long the camera rests. At half the size there are 32,
//! four to each noise, which is no better: 32 is a multiple of 8.
//!
//! Here the number goes on. Its lowest three bits stay the title's, for some programs take every second or fourth
//! pixel by turns, and four more words say the same place. They keep the title's values. A program that takes the
//! number's three lowest bits alone draws what it drew.
//!
//! The number lies in a buffer of 2,048 bytes that the title fills once a frame, in two by turns. It is known by
//! what it holds and not by an address: five words that say one number in three ways. It is changed where the title
//! ends the write (`tex_unlock`), so the card has nothing more to do.
//!
//! Cause and way: LarpSandwich Native, by way of Tequila 8a685098, GPL-3.0-or-later.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

/// The buffer's bytes, and where the five words are in it.
pub const BLOCK: usize = 0x800;
const AT: usize = 0x5f0;
const TITLE: u32 = 8;
const OURS: u32 = 64;

/// The words: the number, its place among 4 x 2 (two), and among 3 x 3 (two).
type Words = [u32; 5];

const fn words(n: u32) -> Words {
    [n, n & 1 | n >> 1 & 2, n >> 1 & 1, n % 3, n / 3]
}

static ON: AtomicBool = AtomicBool::new(false);

/// Takes effect from the next frame on. Called before the title runs.
pub(crate) fn turn_on() {
    ON.store(true, Relaxed);
}

/// The buffers that the number was seen in. Zero says nothing, as a block of zeros reads so too.
#[derive(Default)]
struct Count {
    known: [usize; 8],
    last: u32,
    round: u32,
}

impl Count {
    fn next(&mut self, buffer: usize, held: Words) -> Option<u32> {
        let n = held[0];
        if n >= TITLE || held != words(n) {
            return None;
        }
        if !self.known.contains(&buffer) {
            let free = self.known.iter_mut().find(|k| **k == 0)?;
            if n == 0 {
                return None;
            }
            *free = buffer;
        }
        // The same number again is the same frame.
        if n < self.last {
            self.round = (self.round + 1) % (OURS / TITLE);
        }
        self.last = n;
        Some(n + TITLE * self.round)
    }
}

static COUNT: Mutex<Count> = Mutex::new(Count {
    known: [0; 8],
    last: 0,
    round: 0,
});

/// The title ends its write of `len` bytes at `from` into `buffer`, which holds as many, and says it wrote `range`
/// (nothing in it: all).
///
/// # Safety
/// `from` is the memory of an open lock to write, of `len` bytes, or null.
pub unsafe fn written(buffer: usize, from: usize, len: usize, range: [u64; 2]) {
    if len != BLOCK || from == 0 || !ON.load(Relaxed) {
        return;
    }
    let [begin, end] = range;
    if begin < end && (begin != 0 || end != len as u64) {
        return;
    }
    let at = (from + AT) as *mut u32;
    // SAFETY: inside the lock's bytes, all of them written just now by this thread.
    let held = unsafe { at.cast::<Words>().read_unaligned() };
    let next = COUNT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .next(buffer, held);
    if let Some(n) = next {
        // SAFETY: as above.
        unsafe { at.write_unaligned(n) };
        static SAID: AtomicBool = AtomicBool::new(false);
        if n >= TITLE && !SAID.swap(true, Relaxed) {
            tracing::info!("picture: the noise goes on to {OURS} frames");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_is_known_by_its_five_words() {
        // As five frames of the title had them (Tequila 8a685098).
        for (held, n) in [
            ([5, 3, 0, 2, 1], 5),
            ([2, 0, 1, 2, 0], 2),
            ([4, 2, 0, 1, 1], 4),
            ([7, 3, 1, 1, 2], 7),
        ] {
            assert_eq!(held, words(n));
            assert_eq!(Count::default().next(1, held), Some(n));
        }
        // A number too high, one place wrong, other data.
        for held in [
            words(8),
            [5, 3, 0, 2, 2],
            [0x3f80_0000, 0, 0, 0, 0],
            [1, 0, 0, 0, 0],
        ] {
            assert_eq!(Count::default().next(1, held), None, "{held:?}");
        }
    }

    #[test]
    fn it_goes_on_to_64_and_keeps_the_lowest_bits() {
        let mut count = Count::default();
        // Zeros are nobody's until the buffer has said more.
        assert_eq!(count.next(1, words(0)), None);
        let all: Vec<u32> = (1..200)
            .filter_map(|i| count.next(1 + i % 2, words(i as u32 % 8)))
            .collect();
        let from = all.iter().position(|&n| n == 0).unwrap();
        assert!(
            all[from..].iter().zip(0..).all(|(&n, i)| n == i % OURS),
            "{all:?}"
        );
        // The same frame's buffer written once more.
        let (last, round) = (count.last, count.round);
        assert_eq!(count.next(1, words(last)), Some(last + 8 * round));
        assert_eq!(count.round, round);
    }

    #[test]
    fn only_the_number_of_a_whole_write_changes() {
        let mut blocks = [[0xaau8; BLOCK]; 2];
        let mut seen = Vec::new();
        let put = |block: &mut [u8; BLOCK], n: u32| {
            for (i, w) in words(n % 8).into_iter().enumerate() {
                block[AT + 4 * i..][..4].copy_from_slice(&w.to_le_bytes());
            }
        };
        for frame in 1..=136u32 {
            let block = &mut blocks[frame as usize % 2];
            put(block, frame);
            let (before, from, name) = (
                *block,
                block.as_mut_ptr() as usize,
                0x1000 + frame as usize % 2,
            );
            let all = [0, if frame % 2 == 0 { 0 } else { BLOCK as u64 }];
            // SAFETY: the test's own bytes, as many as are said.
            unsafe {
                if frame == 1 {
                    written(name, from, BLOCK, all);
                    assert_eq!(*block, before, "off until asked for");
                    turn_on();
                }
                written(name, from, 0x400, all);
                written(name, from, BLOCK, [16, 32]);
                written(name, 0, BLOCK, all);
                assert_eq!(*block, before);
                written(name, from, BLOCK, all);
            }
            assert!(block[..AT] == before[..AT] && block[AT + 4..] == before[AT + 4..]);
            seen.push(u32::from_le_bytes(block[AT..AT + 4].try_into().unwrap()));
        }
        assert!(
            seen.iter().zip(1..).all(|(n, frame)| n % 8 == frame % 8),
            "{seen:?}"
        );
        let mut last = seen[72..].to_vec();
        last.sort_unstable();
        assert_eq!(last, (0..64).collect::<Vec<_>>());
    }

    /// FSR's places (`halton`, as `jaxe_gpu::dlss` gives them), from the pixel's middle.
    fn place(i: u32, base: u32) -> f64 {
        let (mut i, mut part, mut sum) = (i + 1, 1.0, 0.0);
        while i > 0 {
            part /= f64::from(base);
            sum += part * f64::from(i % base);
            i /= base;
        }
        sum - 0.5
    }

    /// The title's noise, as `shaders/replace/fast-cs/f0c91b4d2578f5bf` has it, with the number's six lowest bits.
    fn noise(x: f64, y: f64, n: u32) -> f64 {
        let p = 5.588_237_76 * f64::from(n & 63);
        (52.982_918 * (0.067_110_56 * (x + 0.5 + p) + 0.005_837_15 * (y + 0.5 + p)).fract()).fract()
    }

    /// An even surface thinned out by the noise, still, after 64 frames: how uneven it stands there. `places` in a
    /// pixel, drawn `scale` times smaller than shown. This is a mean by nearness and not FSR, whose network is not open.
    fn uneven(count: u32, places: u32, scale: f64, covered: f64) -> f64 {
        let shown: Vec<f64> = (0..24 * 24)
            .map(|i| {
                let at = [f64::from(8 + i % 24) + 0.5, f64::from(8 + i / 24) + 0.5];
                let (mut sum, mut all) = (0.0, 0.0);
                for frame in 0..64 {
                    let moved = [place(frame % places, 2), place(frame % places, 3)];
                    for d in 0..9 {
                        let p = [0, 1]
                            .map(|k| (at[k] / scale).floor() + f64::from([d % 3, d / 3][k]) - 1.0);
                        let far: f64 = [0, 1]
                            .map(|k| ((p[k] + 0.5 + moved[k]) * scale - at[k]).powi(2))
                            .iter()
                            .sum();
                        let weight = (-far / (2.0 * 0.47 * 0.47)).exp();
                        sum += weight
                            * f64::from(u8::from(noise(p[0], p[1], frame % count) <= covered));
                        all += weight;
                    }
                }
                sum / all
            })
            .collect();
        let mean = shown.iter().sum::<f64>() / shown.len() as f64;
        (shown.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / shown.len() as f64).sqrt()
    }

    #[test]
    fn a_still_picture_keeps_fewer_dots() {
        for (name, places, scale) in [
            ("native", 8, 1.0),
            ("quality", 18, 1.5),
            ("performance", 32, 2.0),
        ] {
            for covered in [0.15, 0.3, 0.5, 0.7] {
                let (title, ours) = (
                    uneven(TITLE, places, scale, covered),
                    uneven(OURS, places, scale, covered),
                );
                println!("{name} {covered}: {title:.3} with eight, {ours:.3} with 64");
                assert!(ours < title, "{name} {covered}: {title} {ours}");
            }
        }
    }
}
