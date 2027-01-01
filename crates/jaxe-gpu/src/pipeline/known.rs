//! Pipelines the title is known to create only when play first needs them.
//!
//! The title creates nearly its whole set while it loads, and [`super::created`]
//! lists it for the next start. A few hundred it creates later: another
//! graphics state of a material it already has, created at the moment something
//! needs it and drawn with in the same frame. The first time that happens on a
//! PC nothing has listed the pipeline yet, so the title's own thread has the
//! driver compile it while the picture stands still.
//!
//! [`RECORDS`] names 626 of them, merged by others from the lists of many
//! installs. It is in the format of `created-pipelines.bin` and is read by the
//! same code: shader hashes and the graphics state the title described. It has
//! no shader. The containers come from this PC, from the store of earlier runs
//! or from what the title created in this one, and a record that names a shader
//! the PC has not got does nothing. A record the player's own list has is left
//! to that list.
//!
//! They are made after everything else, on workers with nothing to do, and hold
//! up neither the menu nor the loading screen (`make::extra`). Each is let go
//! once its blob is on disk, as every listed pipeline no draw asked for.
//!
//! The records are those of clancy-larp (GPL-3.0-or-later), commits c7840edd
//! and 9303c0bd.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

pub(crate) mod all;
pub(super) mod drawn;

use super::Shader;
use super::created::{self, Listed};

const RECORDS: &[u8] = include_bytes!("known-variants.bin");

/// `JAXE_KNOWN_VARIANTS`: on unless `0`, `off`, `false` or `no`.
fn asked(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        )
    })
}

/// Whether they are made while the world is on the screen, too (`JAXE_KNOWN_VARIANTS=play`). Not
/// unless asked: most of them have a mesh program, two workers take minutes for them on a new
/// install, and what that does to the frames of a first drive is not measured. Those left when the
/// world comes are made at the menu of the next start.
pub(super) fn in_play() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("JAXE_KNOWN_VARIANTS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("play"))
    })
}

/// Whether they are made ahead. Without a cache folder nothing would be left of
/// one that is let go.
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    super::blobs::dir().is_some()
        && *ON.get_or_init(|| asked(std::env::var("JAXE_KNOWN_VARIANTS").ok().as_deref()))
}

fn records() -> Vec<Listed> {
    created::parse(RECORDS).0
}

/// Their keys, whether they are made ahead or not: a run without them says how
/// many it would have had use for (`super::late`).
pub(super) fn keys() -> &'static HashSet<String> {
    static KEYS: OnceLock<HashSet<String>> = OnceLock::new();
    KEYS.get_or_init(|| records().iter().map(Listed::key).collect())
}

pub(super) type Found = (Vec<Arc<Shader>>, Listed);

/// `records` in two: those `shader` finds every shader of, and the others.
fn split(
    records: Vec<Listed>,
    mut shader: impl FnMut(&'static str, &str) -> Option<Arc<Shader>>,
) -> (Vec<Found>, Vec<Listed>) {
    let (mut found, mut left) = (Vec::new(), Vec::new());
    for record in records {
        let shaders: Option<Vec<_>> = record
            .shaders
            .iter()
            .map(|(stage, hash)| shader(stage, hash))
            .collect();
        match shaders {
            Some(shaders) => found.push((shaders, record)),
            None => left.push(record),
        }
    }
    (found, left)
}

/// What waits for its shaders.
struct Left {
    records: Vec<Listed>,
    /// The title's creations at the last look, and when that was.
    looked: Option<(u64, Instant)>,
    looks: u32,
}

static LEFT: Mutex<Left> = Mutex::new(Left {
    records: Vec::new(),
    looked: None,
    looks: 0,
});

/// Those not in the player's `own` list whose shaders `stored` has. The others
/// wait for the title to create them ([`created`]).
pub(super) fn listed(own: &[created::Prepared], stored: &mut created::ListedShaders) -> Vec<Found> {
    let own: HashSet<&str> = own.iter().map(|p| p.key.as_str()).collect();
    let mut records = records();
    let all = records.len();
    records.retain(|p| !own.contains(p.key().as_str()));
    let listed = all - records.len();
    let (found, left) = split(records, |stage, hash| stored.resolve(stage, hash));
    tracing::info!(
        known = all,
        listed_here_before = listed,
        to_make = found.len(),
        without_a_stored_shader = left.len(),
        "pipelines: ones the title is known to create only in play are made in the background \
         until the world is there (JAXE_KNOWN_VARIANTS=0: not, =play: in play too)"
    );
    let mut waiting = LEFT.lock().unwrap_or_else(|e| e.into_inner());
    waiting.records = left;
    found
}

/// Between two looks at the shaders the title created, and how many there are in
/// a run: with a version of the title that no longer has some of them the rest
/// waits for ever.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(5);
const LOOKS: u32 = 32;

/// A short container hash as the first bytes of the whole one.
fn bytes(hash: &str) -> Option<[u8; 8]> {
    u64::from_str_radix(hash, 16).ok().map(u64::to_be_bytes)
}

/// Those that waited and whose shaders the title has created meanwhile: on a new
/// install, with no store of an earlier run, all of them. `creations`: the
/// title's so far. A look walks the shader table once.
pub(super) fn created(creations: u64) -> Vec<Found> {
    let mut left = LEFT.lock().unwrap_or_else(|e| e.into_inner());
    if left.records.is_empty()
        || left.looks >= LOOKS
        || left
            .looked
            .is_some_and(|(n, at)| n == creations || at.elapsed() < LOOK_EVERY)
    {
        return Vec::new();
    }
    left.looked = Some((creations, Instant::now()));
    left.looks += 1;
    let mut wanted: HashMap<[u8; 8], Option<Arc<Shader>>> = left
        .records
        .iter()
        .flat_map(|p| p.shaders.iter().filter_map(|(_, hash)| bytes(hash)))
        .map(|hash| (hash, None))
        .collect();
    super::find_shaders(&mut wanted);
    let (found, rest) = split(std::mem::take(&mut left.records), |_, hash| {
        wanted.get(&bytes(hash)?)?.clone()
    });
    left.records = rest;
    if !found.is_empty() {
        tracing::info!(
            to_make = found.len(),
            without_a_shader = left.records.len(),
            "pipelines: known ones whose shaders the title has now created are made in the background"
        );
    }
    found
}

/// How many wait for their shaders.
#[cfg(test)]
pub(super) fn left() -> usize {
    LEFT.lock().unwrap_or_else(|e| e.into_inner()).records.len()
}

#[cfg(test)]
mod tests;
