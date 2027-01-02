//! What an RX 9000 runs without being asked: the eleven programs of `by-hand` and `tight` that were measured together on an
//! RX 9070 XT (`docs/measured-shaders.md`). Every other card keeps what it had until somebody measures them there.
//!
//! The folder is read before the card is known. So what only waits for the card lies beside the files in use, under a stage
//! name of its own ([`STAGE`], as [`super::nvidia_tiles`] does it), and [`super::file`] takes it once [`here`] says so.
//! A word in the switch of either folder (`BUNT_BY_HAND_SHADERS`, `BUNT_TIGHT_COMPUTE_SHADERS`) goes before all of this.
use super::*;
use std::sync::atomic::AtomicBool;

/// The stage name of a file that waits for an RX 9000.
pub(super) const STAGE: &str = "rx9000-compute";

/// Of the folder `by-hand`. Not 5a51983c7d66607b, which was not measured with these.
pub(super) const BY_HAND: [&str; 7] = [
    "8cb27ccf2d50c606", // filter of the light probes
    "5cf00dc39042edaf", // shadows of the lamps
    "71883e40620a567a", // reflections over time
    "a53a7977fe762268", // light of what the probes' rays hit
    "2fe078146e7045ff", // the same for the large tiles
    "3d002bca51069e01", // blur behind see-through surfaces, along x
    "f753697c1c03772b", // along y
];

/// Of the folder `tight`.
pub(super) const TIGHT: [&str; 4] = [
    "191ecaed66eea3b1", // the sun's shadow
    "f0c91b4d2578f5bf", // masks of the materials
    "2dc364df5d3278b8", // final gather of the light probes
    "940c2635dc1312f4", // the same for skin and leaves
];

static HERE: AtomicBool = AtomicBool::new(false);

/// Navi 48 and Navi 44 with AMD's own driver. Another driver compiles these programs otherwise, and nobody has measured it.
pub(super) fn is(vendor: u32, device: u32, wine: bool) -> bool {
    !wine && vendor == 0x1002 && matches!(device, 0x7550 | 0x7590)
}

/// Which card the engine draws with. Before that nothing waiting is used, and an offline translation never uses it.
pub(super) fn set(vendor: u32, device: u32, wine: bool) {
    HERE.store(is(vendor, device, wine), Relaxed);
}

pub(super) fn here() -> bool {
    HERE.load(Relaxed)
}

/// What the switch `name` asks for. None without a word, which leaves the choice to the card.
pub(super) fn asked(name: &str) -> Option<FastComputeMode> {
    word(std::env::var(name).ok().as_deref())
}

fn word(value: Option<&str>) -> Option<FastComputeMode> {
    value
        .filter(|v| !matches!(v.trim(), "" | "auto"))
        .map(|v| parse_fast_compute_mode(Some(v)))
}

/// What waits for an RX 9000 in place of the file in use for `hash`.
pub(super) fn file<'a>(files: &'a Files, hash: &str, stage: &str) -> Option<&'a File> {
    (stage == "compute" && here()).then(|| files.get(&(hash.to_owned(), STAGE))).flatten()
}

#[cfg(test)]
#[path = "on_rx9000_tests.rs"]
mod tests;
