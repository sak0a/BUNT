//! Takes the marks of strict rounding off a replacement built with `-Gis`, for a Radeon.
//!
//! dxc hangs `!dx.precise` on every float function of such a program. The title's own programs,
//! translated, have none, and by Coroq (e1a3c223, GPL-3.0-or-later) AMD's compiler works sums out
//! otherwise where it finds the mark: the picture was a step of rounding off the title's. The
//! instructions stay as they are, no sum or product is joined.
//!
//! In the bitcode a mark is a record of the function's attachments: instruction, kind, node. Each is
//! turned, in its place and at its length, into the mark of the function's first instruction, the call
//! that opens the first view, where it says nothing. So nothing moves, and Microsoft's validator still takes the module.
//! A container that does not read as dxc writes it is left alone: with the marks it gives the same
//! picture but for the last bit.

use bunt_shader::{Container, FourCC};

/// The bits of a bitcode stream, the lowest of each byte first.
struct Bits<'a> {
    bytes: &'a mut [u8],
}

impl Bits<'_> {
    fn len(&self) -> usize {
        self.bytes.len() * 8
    }

    /// `n` bits (up to 32) at `at`, and where the next begin.
    fn read(&self, at: usize, n: usize) -> Option<(u32, usize)> {
        if at + n > self.len() {
            return None;
        }
        let word = (0..5).fold(0u64, |w, k| {
            w | u64::from(self.bytes.get(at / 8 + k).copied().unwrap_or(0)) << (8 * k)
        });
        Some(((word >> (at % 8)) as u32 & (u32::MAX >> (32 - n)), at + n))
    }

    /// A number in groups of `n` bits, the highest of each saying that another follows.
    fn vbr(&self, mut at: usize, n: usize) -> Option<(u32, usize)> {
        let (mut value, more) = (0u32, 1 << (n - 1));
        for k in 0.. {
            let (group, next) = self.read(at, n)?;
            value |= (group & (more - 1))
                .checked_shl(k * (n as u32 - 1))
                .filter(|_| k < 7)?;
            at = next;
            if group & more == 0 {
                break;
            }
        }
        Some((value, at))
    }

    fn write(&mut self, at: usize, n: usize, value: u32) {
        for k in 0..n {
            let bit = 1 << ((at + k) % 8);
            let byte = &mut self.bytes[(at + k) / 8];
            *byte = if value >> k & 1 != 0 {
                *byte | bit
            } else {
                *byte & !bit
            };
        }
    }
}

const END_BLOCK: u32 = 0;
const SUBBLOCK: u32 = 1;
/// A record written out, each number in groups of six bits.
const UNABBREVIATED: u32 = 3;
const RECORD: usize = 6;
/// The block of a function's attachments and its record. Beside the marks dxc hangs others on reads
/// and writes of group memory, on branches and on views, all of the first few kinds.
const ATTACHMENTS: u32 = 16;
const ATTACHMENT: u32 = 11;
const KINDS: u32 = 32;

/// Where `name` stands among the names of kinds, and its number: the one before its letters.
fn kind(bits: &Bits, name: &[u8]) -> Option<u32> {
    // A letter is above 31, so it takes two groups.
    let groups: Vec<u32> = name
        .iter()
        .flat_map(|&c| [u32::from(c) & 31 | 32, u32::from(c) >> 5])
        .collect();
    let here = |at: usize| {
        (0..groups.len()).all(|k| {
            bits.read(at + k * RECORD, RECORD)
                .is_some_and(|(group, _)| group == groups[k])
        })
    };
    let mut found = (RECORD..bits.len()).filter(|&at| here(at));
    let at = found.next()?;
    if found.next().is_some() {
        return None;
    }
    let (number, _) = bits.read(at - RECORD, RECORD)?;
    (number < KINDS).then_some(number)
}

/// The places of the instruction numbers of `kind`'s records in the block of attachments that is
/// entered at `at`, if there is one and it is whole: from its first bit to its end.
fn marks(bits: &Bits, at: usize, kind: u32) -> Option<Vec<usize>> {
    // (A function's blocks are entered by four bits, the records of this one begin with three.)
    let (enter, at) = bits.read(at, 4)?;
    if enter != SUBBLOCK {
        return None;
    }
    let (block, at) = bits.vbr(at, 8)?;
    let (width, at) = bits.vbr(at, 4)?;
    if (block, width) != (ATTACHMENTS, 3) {
        return None;
    }
    let (words, mut at) = bits.read(at.next_multiple_of(32), 32)?;
    let end = at + words as usize * 32;
    let mut marks = Vec::new();
    loop {
        let (id, next) = bits.read(at, 3)?;
        if id == END_BLOCK {
            return (next.next_multiple_of(32) == end).then_some(marks);
        }
        if id != UNABBREVIATED {
            return None;
        }
        let (code, next) = bits.vbr(next, RECORD)?;
        let (count, next) = bits.vbr(next, RECORD)?;
        // The instruction, then a kind and its node for each thing that hangs on it. (An even
        // count is of the function itself.)
        if code != ATTACHMENT || count < 3 || count % 2 == 0 {
            return None;
        }
        (_, at) = bits.vbr(next, RECORD)?;
        for _ in 0..count / 2 {
            let (this, node) = bits.vbr(at, RECORD)?;
            (_, at) = bits.vbr(node, RECORD)?;
            if this >= KINDS || this == kind && count > 3 {
                return None;
            }
            if this == kind {
                marks.push(next);
            }
        }
    }
}

/// `container` with the marks off, and how many there were. `None` where it has none, or is not
/// written as dxc writes it.
pub(super) fn without_marks(container: &[u8]) -> Option<(Vec<u8>, usize)> {
    let parsed = Container::parse(container).ok()?;
    let part = parsed.part(FourCC::DXIL)?;
    let code = part.data.windows(4).position(|w| w == b"BC\xc0\xde")?;
    let from = part.data.as_ptr() as usize - container.as_ptr() as usize + code;
    let to = from + part.data.len() - code;
    let mut made = container.to_vec();
    let mut bits = Bits {
        bytes: &mut made[from..to],
    };
    let kind = kind(&bits, b"dx.precise")?;
    let mut blocks = (32..bits.len())
        .filter_map(|at| marks(&bits, at, kind))
        .filter(|marks| !marks.is_empty());
    let marks = blocks.next()?;
    if blocks.next().is_some() {
        return None;
    }
    for &at in &marks {
        // Zero in as many groups as the number took.
        let mut at = at;
        loop {
            let (group, next) = bits.read(at, RECORD)?;
            bits.write(at, RECORD, group & 32);
            at = next;
            if group & 32 == 0 {
                break;
            }
        }
    }
    let digest = bunt_shader::emit::container_digest(&made);
    made[4..20].copy_from_slice(&digest);
    Some((made, marks.len()))
}

#[cfg(test)]
#[path = "precise_tests.rs"]
pub(super) mod tests;
