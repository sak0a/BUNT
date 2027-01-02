//! The pipelines the title creates, as a list that fits into the program.
//!
//! The title creates the same pipelines on every PC, and [`super::super::created`] can
//! say which only once it has run. [`PACKED`] has nearly all of them, so that they can be
//! made before its first start (`pipeline::ahead`). It is a list of descriptions like
//! `created-pipelines.bin`, with no shader: the first eight bytes of the hash of each
//! shader's container and the graphics state the title asks for. The containers come
//! from the player's own copy of the title.
//!
//! As records that is 59 MB. There are only 1,635 states and 19,139 shaders in them,
//! though, so each is named once and a pipeline is two or three small numbers. Sorted,
//! with the difference to the one before instead of each number, and deflated, it is
//! less than a quarter of a megabyte, most of it the hashes:
//!
//! - [`TAG`], the length of the rest unpacked (`u32`), then that, as a zlib stream
//! - the states: how many, and of each its length and the bytes that differ from the one
//!   before, each with its distance from the last that did
//! - the shaders' hashes: how many, and the eight bytes of each, in order
//! - the sheets: how many, and of each its groups. A group is the stages of its
//!   pipelines, how many they are, then their shaders, a column for each stage, and their
//!   states, 0 for none
//!
//! A number is seven bits to a byte, the low ones first. The sheets are in the order in
//! which the pipelines are to be made.
//!
//! It is made of the list of Mandy (GPL-3.0-or-later), `pipeline-recipes.bin` at its
//! commit 7e1d36f8c, by `tools/pipeline_recipes.py` and `bunt-engine.exe pack-pipelines`. That
//! one was merged of the lists of several PCs, by a tool that refuses whatever is not a
//! key, a hash or a number of a state; so does ours. `pack-pipelines` adds what another
//! PC's `created-pipelines.bin` has, for a version of the title with other shaders.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::pipeline::created::{self, Listed};

const PACKED: &[u8] = include_bytes!("../known-pipelines.bin");
const TAG: &[u8; 8] = b"VICPSAL1";
/// More than any list has: a damaged length is not taken for memory to ask for.
const MOST: usize = 64 << 20;

fn number(out: &mut Vec<u8>, mut value: usize) {
    while value > 0x7f {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// The difference of `value` to the `last` in its column, small either way.
fn step(out: &mut Vec<u8>, value: usize, last: &mut usize) {
    let by = value as i64 - *last as i64;
    number(out, ((by << 1) ^ (by >> 63)) as usize);
    *last = value;
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self) -> Option<usize> {
        let mut value = 0;
        for shift in (0..35).step_by(7) {
            let byte = self.bytes(1)?[0];
            value |= usize::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    /// One of things that take a byte each at least.
    fn count(&mut self) -> Option<usize> {
        self.number().filter(|&n| n <= self.0.len())
    }

    fn step(&mut self, last: &mut usize) -> Option<usize> {
        let by = self.number()? as i64;
        *last = usize::try_from(*last as i64 + ((by >> 1) ^ -(by & 1))).ok()?;
        Some(*last)
    }
}

/// A column of `count` numbers below `end`.
fn column(at: &mut Reader, count: usize, end: usize) -> Option<Vec<usize>> {
    let mut last = 0;
    (0..count)
        .map(|_| at.step(&mut last).filter(|&n| n < end))
        .collect()
}

/// The records of a packed list, in its order. None of one that is damaged.
fn unpack(packed: &[u8]) -> Option<Vec<Listed>> {
    let (size, stream) = packed.strip_prefix(TAG)?.split_first_chunk::<4>()?;
    let mut raw = vec![0; Some(u32::from_le_bytes(*size) as usize).filter(|&n| n <= MOST)?];
    let (got, code) =
        zlib_rs::decompress_slice(&mut raw, stream, zlib_rs::InflateConfig::default());
    if code != zlib_rs::ReturnCode::Ok || got.len() != u32::from_le_bytes(*size) as usize {
        return None;
    }
    let mut at = Reader(got);
    let mut states = Vec::new();
    let mut state = Vec::new();
    for _ in 0..at.count()? {
        state.resize(at.number().filter(|&n| n <= MOST)?, 0);
        let mut place = 0;
        for _ in 0..at.count()? {
            place += at.number()?;
            *state.get_mut(place)? = at.bytes(1)?[0];
        }
        states.push(created::subobjects(&state)?);
    }
    let hashes = at.count()?;
    let hashes: Vec<String> = at
        .bytes(hashes.checked_mul(8)?)?
        .chunks_exact(8)
        .map(|hash| hash.iter().map(|b| format!("{b:02x}")).collect())
        .collect();
    let mut all = Vec::new();
    for _ in 0..at.count()? {
        for _ in 0..at.count()? {
            let stages = at.count()?;
            let stages: Option<Vec<_>> = at
                .bytes(stages)?
                .iter()
                .map(|&n| created::STAGES.get(usize::from(n)).copied())
                .collect();
            let count = at.count()?;
            let mut shaders = Vec::new();
            for stage in stages? {
                shaders.push((stage, column(&mut at, count, hashes.len())?));
            }
            for (i, state) in column(&mut at, count, states.len() + 1)?
                .into_iter()
                .enumerate()
            {
                all.push(Listed {
                    shaders: shaders
                        .iter()
                        .map(|(stage, of)| (*stage, hashes[of[i]].clone()))
                        .collect(),
                    state: state.checked_sub(1).map(|i| states[i].clone()),
                });
            }
        }
    }
    at.0.is_empty().then_some(all)
}

/// `sheets` as [`unpack`] reads them. Of two with the same key the first counts.
pub(in crate::pipeline) fn pack(sheets: Vec<Vec<Listed>>) -> Vec<u8> {
    let mut seen = HashSet::new();
    let sheets: Vec<Vec<(Listed, Vec<u8>)>> = sheets
        .into_iter()
        .map(|sheet| {
            sheet
                .into_iter()
                .filter(|l| seen.insert(l.key()))
                .map(|l| {
                    let state = l.state.as_deref().map(created::plain_state);
                    (l, state.unwrap_or_default())
                })
                .collect::<Vec<_>>()
        })
        .filter(|sheet| !sheet.is_empty())
        .collect();
    let records = || sheets.iter().flatten();
    let mut states: Vec<&[u8]> = records().map(|(_, s)| &s[..]).collect();
    states.push(&[]);
    states.sort_unstable();
    states.dedup();
    let mut hashes: Vec<&str> = records()
        .flat_map(|(l, _)| l.shaders.iter().map(|(_, hash)| &hash[..]))
        .collect();
    hashes.sort_unstable();
    hashes.dedup();
    let mut raw = Vec::new();
    // (The empty one stands for none and is not written.)
    number(&mut raw, states.len() - 1);
    let mut last: &[u8] = &[];
    for &state in &states[1..] {
        let differ: Vec<usize> = (0..state.len())
            .filter(|&i| *last.get(i).unwrap_or(&0) != state[i])
            .collect();
        number(&mut raw, state.len());
        number(&mut raw, differ.len());
        let mut place = 0;
        for i in differ {
            number(&mut raw, i - place);
            raw.push(state[i]);
            place = i;
        }
        last = state;
    }
    number(&mut raw, hashes.len());
    for hash in &hashes {
        raw.extend(
            u64::from_str_radix(hash, 16)
                .unwrap_or_default()
                .to_be_bytes(),
        );
    }
    let hashes: HashMap<&str, usize> = hashes.iter().enumerate().map(|(i, h)| (*h, i)).collect();
    let states: HashMap<&[u8], usize> = states.iter().enumerate().map(|(i, s)| (*s, i)).collect();
    number(&mut raw, sheets.len());
    for sheet in &sheets {
        // By stages, then the shaders and the state of each, sorted.
        let mut groups: BTreeMap<Vec<u8>, Vec<Vec<usize>>> = BTreeMap::new();
        for (listed, state) in sheet {
            let stage = |name| created::STAGES.iter().position(|s| *s == name);
            let stages = listed.shaders.iter().filter_map(|(s, _)| stage(*s));
            let mut row: Vec<usize> = listed.shaders.iter().map(|(_, h)| hashes[&h[..]]).collect();
            row.push(states[&state[..]]);
            groups
                .entry(stages.map(|n| n as u8).collect())
                .or_default()
                .push(row);
        }
        number(&mut raw, groups.len());
        for (stages, mut rows) in groups {
            rows.sort_unstable();
            number(&mut raw, stages.len());
            raw.extend(&stages);
            number(&mut raw, rows.len());
            for of in 0..=stages.len() {
                let mut last = 0;
                for row in &rows {
                    step(&mut raw, row[of], &mut last);
                }
            }
        }
    }
    let mut stream = vec![0; zlib_rs::compress_bound(raw.len())];
    let config = zlib_rs::DeflateConfig::new(9);
    let (stream, _) = zlib_rs::compress_slice(&mut stream, &raw, config);
    [&TAG[..], &(raw.len() as u32).to_le_bytes(), stream].concat()
}

#[cfg(test)]
pub(in crate::pipeline) static IN_PLACE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();

fn packed() -> &'static [u8] {
    #[cfg(test)]
    if let Some(list) = IN_PLACE.get() {
        return list;
    }
    PACKED
}

/// All of them, none of a damaged list.
pub(crate) fn records() -> Vec<Listed> {
    unpack(packed()).unwrap_or_default()
}

/// A new list for the program: what the title created on the PCs that `lists` are of
/// (`created-pipelines.bin`), a sheet each, and then what the one in here has besides. How
/// many of each.
pub fn pack_lists(lists: &[Vec<u8>]) -> anyhow::Result<(Vec<u8>, Vec<usize>)> {
    let mut sheets = Vec::new();
    for (i, bytes) in lists.iter().enumerate() {
        let (records, whole) = created::parse(bytes);
        anyhow::ensure!(
            !records.is_empty() && whole == bytes.len() as u64,
            "list {} is none of created pipelines, or not whole",
            i + 1
        );
        sheets.push(records);
    }
    sheets.push(records());
    let counts = sheets.iter().map(Vec::len).collect();
    Ok((pack(sheets), counts))
}

#[cfg(test)]
mod tests;
