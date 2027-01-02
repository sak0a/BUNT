//! Takes the history of a player's pipelines over into a new cache folder.
//!
//! A new installation or a new cache folder starts without the lists that say
//! what the title drew before. Prepared or not, every pipeline is then let go
//! once its blob is on disk, and its first draw in play waits for it again. The
//! lists are the player's, and hold nothing of a build, card or driver: a key is
//! a hash of the title's shaders and of the state it asked for
//! (`make::key_of`). So they go on being right in another folder, with another
//! translator and with another driver.
//!
//! What is taken, from one folder's `pipelines` into another's:
//! - [`FILE`] with [`SHADERS_FILE`], what the title created and its shaders, only
//!   where the other folder has no list. Two are never mixed. Shaders without a
//!   list are what a copy or a save ended between the two leaves. No list names
//!   them, and they are replaced.
//! - The keys of [`QUADS_FILE`], [`USED_FILE`], [`DRAWN_FILE`], [`HOT_FILE`] and
//!   the opening's and slow compute pipelines (`super::super::opening`), behind
//!   those already there.
//!
//! It can be ended at any point, and is then done again as a whole: each file is
//! written whole or only added to, and [`DRAWN_FILE`] comes last. The launchers take
//! that one for the sign of a folder that was played with, and ask no more.
//!
//! Only a key counts that a creation in the new folder's own list has, by this
//! build's rule for keys. That keeps out a line that is damaged, another title's
//! lists, and those of a build with another rule, whichever the reason. Never
//! taken are blobs, translations and the driver's note, which belong to a card, a
//! driver or a build, and the orders of the start, which a run writes itself.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use super::*;

/// As the shader archive takes them (`super::super::archive`).
const MOST: u64 = 512 << 20;
const MOST_KEYS: u64 = 32 << 20;

/// What was taken, for the player.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Taken {
    /// The title's creations, where the new folder had no list of them.
    pub created: usize,
    pub quads: usize,
    pub used: usize,
    pub drawn: usize,
    pub hot: usize,
    /// Compute pipelines of the opening scene, and slow ones.
    pub opening: usize,
    pub slow: usize,
    /// Keys passed over, as nothing in the new folder's list has them.
    pub unknown: usize,
}

/// The `pipelines` folder of a cache, given either.
fn folder(cache: &Path) -> PathBuf {
    let inner = cache.join("pipelines");
    if inner.is_dir() {
        inner
    } else {
        cache.to_owned()
    }
}

/// The file's bytes, none if it is not there. Neither a link nor more than `most`.
fn plain(path: &Path, most: u64) -> Result<Vec<u8>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
        Ok(meta) => ensure!(
            meta.is_file() && meta.len() <= most,
            "{} is no list",
            path.display()
        ),
    }
    super::super::archive::local(path)?;
    Ok(fs::read(path)?)
}

#[cfg(test)]
thread_local! {
    /// How many writes a test lets happen before the copy ends as with a kill.
    static WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

/// Before each file that is written.
fn next_write() -> Result<()> {
    #[cfg(test)]
    WRITES.set(WRITES.get().checked_sub(1).context("ended here")?);
    Ok(())
}

/// Removes what an ended copy was writing ([`place`]).
fn clear(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let ours = name
            .to_str()
            .and_then(|name| name.strip_suffix(".tmp"))
            .is_some_and(|name| {
                name.rsplit_once('.').is_some_and(|(stem, id)| {
                    id.parse::<u32>().is_ok()
                        && [FILE, SHADERS_FILE, DRAWN_FILE]
                            .iter()
                            .any(|file| Path::new(file).file_stem().is_some_and(|own| own == stem))
                })
            });
        if ours {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Writes `bytes` as `to`, whole or not at all.
fn place(bytes: &[u8], to: &Path) -> Result<()> {
    next_write()?;
    let temp = to.with_extension(format!("{}.tmp", std::process::id()));
    let written = fs::write(&temp, bytes).and_then(|()| fs::rename(&temp, to));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written.with_context(|| format!("{} is not written", to.display()))
}

/// Takes the lists in `from` over into `to`, both a cache folder or its
/// `pipelines`. The lists already in `to` keep every key, and a second time adds
/// nothing, or what a first one that was ended had not. Not while the title runs
/// with either.
pub fn take_lists(from: &Path, to: &Path) -> Result<Taken> {
    let from = folder(from);
    ensure!(from.is_dir(), "{} is no folder", from.display());
    let to = if to.file_name().is_some_and(|n| n == "pipelines") {
        to.to_owned()
    } else {
        to.join("pipelines")
    };
    fs::create_dir_all(&to)?;
    for dir in [&from, &to] {
        super::super::archive::local(dir)?;
    }
    ensure!(
        fs::canonicalize(&from)? != fs::canonicalize(&to)?,
        "both are the same folder"
    );
    let mut taken = Taken::default();
    let [list, shaders] = [FILE, SHADERS_FILE].map(|name| to.join(name));
    clear(&to)?;
    if !list.try_exists()? {
        let bytes = plain(&from.join(FILE), MOST)?;
        let (records, whole) = parse(&bytes);
        if !records.is_empty() {
            let containers = plain(&from.join(SHADERS_FILE), MOST)?;
            let kept = visit_shaders(&containers, |_, _| {}) as usize;
            // (A record cut short at the end of either is left there.)
            ensure!(
                super::valid_catalog(&containers[..kept], true),
                "the shaders in {} are damaged",
                from.display()
            );
            // The shaders first, as a save has them.
            place(&containers[..kept], &shaders)?;
            place(&bytes[..whole as usize], &list)?;
            taken.created = records.len();
        }
    }
    let creations: HashSet<String> = parse(&plain(&list, MOST)?)
        .0
        .iter()
        .map(Listed::key)
        .collect();
    ensure!(
        !creations.is_empty(),
        "neither folder has a list of what the title created"
    );
    // What a draw is written down with: a creation's key, or its quad mask variant's.
    let mut drawable = creations.clone();
    drawable.extend(
        creations
            .iter()
            .map(|key| super::super::make::quad_key(key)),
    );
    let unknown = &mut taken.unknown;
    let mut keys = |file: &str, known: &HashSet<String>| -> Result<Vec<String>> {
        plain(&from.join(file), MOST_KEYS)?;
        let mut seen = HashSet::new();
        let (found, other): (Vec<_>, Vec<_>) = usage::read(&from.join(file))
            .lines()
            .map(str::trim)
            .filter(|key| !key.is_empty() && seen.insert(*key))
            .map(str::to_owned)
            .partition(|key| known.contains(key));
        *unknown += other.len();
        Ok(found)
    };
    for (file, known, count) in [
        (QUADS_FILE, &creations, &mut taken.quads),
        (USED_FILE, &drawable, &mut taken.used),
        (HOT_FILE, &drawable, &mut taken.hot),
        (
            super::super::opening::SLOW_FILE,
            &creations,
            &mut taken.slow,
        ),
    ] {
        let mut found = keys(file, known)?;
        let own = usage::read(&to.join(file));
        let own: HashSet<&str> = own.lines().map(str::trim).collect();
        found.retain(|key| !own.contains(key.as_str()));
        *count = found.len();
        next_write()?;
        usage::Usage::default().append(&to.join(file), &mut found)?;
    }
    next_write()?;
    taken.opening = super::super::opening::take_over(&from, &to, &creations)?;
    // The mark of a folder with a history, so the last, and whole when it is new.
    let mut drawn = keys(DRAWN_FILE, &drawable)?;
    let to = to.join(DRAWN_FILE);
    let own = usage::read(&to);
    let own: HashSet<&str> = own.lines().map(str::trim).collect();
    drawn.retain(|key| !own.contains(key.as_str()));
    taken.drawn = drawn.len();
    if to.try_exists()? {
        next_write()?;
        usage::Usage::default().append(&to, &mut drawn)?;
    } else if !drawn.is_empty() {
        place((drawn.join("\n") + "\n").as_bytes(), &to)?;
    }
    Ok(taken)
}

#[cfg(test)]
mod tests;
