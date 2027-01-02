//! The title's pools, each made once with a fixed number of places.
//!
//! For most of them nobody asks whether a place is free: with none left the
//! title runs into an `int3` of its own. [`counts`] says how near each is to
//! that, [`models`] has the title begin to unload before its models have no
//! place left, and [`objects`] has an object of the world go without a record when there
//! is none.

pub(super) mod counts;
pub(super) mod models;
pub(super) mod objects;

/// In a pool: the bytes of a place, how many places it has, and how many of
/// them are taken (`u32` each).
const PLACE_BYTES: usize = 0x8;
const PLACES: usize = 0xC;
const TAKEN: usize = 0x10;

/// Where the title keeps the address of the pool of its models of 192 bytes,
/// and of the one with a record for each object of the world that is there in
/// full.
const MODELS: usize = 0x98F_14D0;
const OBJECTS: usize = 0x98F_1478;
