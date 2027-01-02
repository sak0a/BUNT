//! `BUNT_BY_HAND_SHADERS`: programs of the title written anew by others, compute only, from the
//! folder `by-hand` beside the replacements. `1` for all of them, or their hashes with commas
//! between, as `BUNT_FAST_COMPUTE_SHADERS` takes them, `0` for none. Without a word an RX 9000 takes
//! the measured ones ([`super::on_rx9000`]) and no other card any.
//!
//! They differ from the others in how they are built: with `-Gis` (`apps/bunt-engine/build.rs`), so that
//! every sum and product is worked out as written, which is how the title's own are translated.
//! On a Radeon the marks this leaves on the instructions are taken off ([`super::precise`]).
use super::*;

pub(super) const FOLDER: &str = "by-hand";

/// Adds the asked files of `dir`'s folder to `files`, or those that wait for an RX 9000. How many were refused.
pub(super) fn overlay(dir: &Path, files: &mut Files) -> u64 {
    match on_rx9000::asked("BUNT_BY_HAND_SHADERS") {
        Some(mode) => overlay_as(&mode, dir, files),
        None => wait(dir, files),
    }
}

fn overlay_as(mode: &FastComputeMode, dir: &Path, files: &mut Files) -> u64 {
    if !mode.is_on() {
        return 0;
    }
    let (loaded, refused) = match read(mode, dir) {
        Ok(read) => read,
        Err(e) => {
            tracing::warn!(folder = %dir.join(FOLDER).display(), error = %e, "BUNT_BY_HAND_SHADERS: no such shaders here, the usual ones run");
            return 0;
        }
    };
    let (overridden, added) = apply_fast_compute_overlay(files, mode, loaded);
    tracing::info!(folder = %dir.join(FOLDER).display(), overridden, added, refused, "BUNT_BY_HAND_SHADERS: shaders written by hand");
    refused
}

/// Lays the measured ones aside for an RX 9000. A program for which the folder has another file keeps that one.
fn wait(dir: &Path, files: &mut Files) -> u64 {
    let measured = on_rx9000::BY_HAND.map(str::to_owned).to_vec();
    // A pack from before has no such folder.
    let Ok((loaded, refused)) = read(&FastComputeMode::Only(measured), dir) else {
        return 0;
    };
    let mut waiting = 0;
    for ((hash, stage), file) in loaded {
        if files.contains_key(&(hash.clone(), stage)) {
            tracing::info!(hash, "shader written by hand: this folder has its own file for the program, which runs");
        } else {
            files.insert((hash, on_rx9000::STAGE), file);
            waiting += 1;
        }
    }
    tracing::info!(waiting, refused, "shaders written by hand: an RX 9000 takes these, no other card (BUNT_BY_HAND_SHADERS)");
    refused
}

/// The files of `dir`'s folder that `mode` names, and how many of those are of no use.
fn read(mode: &FastComputeMode, dir: &Path) -> std::io::Result<(Vec<((String, &'static str), File)>, u64)> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir.join(FOLDER))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    paths.sort();
    let (mut loaded, mut refused) = (Vec::new(), 0);
    for path in paths {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !key(name, ".dxil").is_some_and(|(hash, stage, _)| mode.matches(&hash, stage)) {
            continue;
        }
        match load(&path) {
            Ok(entry) => loaded.push(entry),
            Err(why) => {
                refused += 1;
                tracing::warn!(file = %path.display(), "shader written by hand refused: {why}; the usual one runs");
            }
        }
    }
    Ok((loaded, refused))
}

/// Whether `path` is one of these files.
pub(super) fn made(path: &Path) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .is_some_and(|p| p == FOLDER)
}

/// Whether the translation of program `hash` hands over what its file here was written against, the
/// view heap is laid out as it says, and the card has the lanes it asks for. What the file binds
/// is checked by [`super::apply`]; this is what the numbers in it stand for.
pub(super) fn fits(hash: &str, host: &HostShader) -> bool {
    let table = RootType::Table;
    let base = RootType::Other(USER_GROUP_BASE);
    let constant = RootType::Constants;
    type Words = [(u32, u8, RootType, u32)];
    let (words, samplers, lanes): (&Words, usize, u32) = match hash {
        "8cb27ccf2d50c606" => (
            &[(4, 0, table, 0), (5, 1, table, 0), (6, 0, base, 0)],
            1,
            64,
        ),
        "5cf00dc39042edaf" => (&[(4, 0, table, 0), (5, 1, table, 0)], 4, 32),
        "71883e40620a567a" => (
            &[(4, 0, table, 0), (5, 1, table, 0), (10, 0, base, 0)],
            0,
            64,
        ),
        "a53a7977fe762268" => (
            &[(4, 0, table, 0), (5, 1, table, 0), (8, 0, base, 0)],
            7,
            32,
        ),
        "5a51983c7d66607b" | "2fe078146e7045ff" => (
            &[(4, 0, table, 0), (5, 1, table, 0), (7, 0, base, 0)],
            7,
            32,
        ),
        "3d002bca51069e01" | "f753697c1c03772b" => (
            &[(4, 0, table, 0), (5, 1, table, 0), (6, 2, constant, 0)],
            0,
            32,
        ),
        _ => return false,
    };
    let mut have: Vec<_> = host
        .user_data
        .iter()
        .map(|u| (u.index, u.slot, u.root, u.dword))
        .collect();
    have.sort_unstable_by_key(|word| word.0);
    host.stage == HwStage::Cs
        && have == words
        && host.static_samplers.len() == samplers
        && bunt_shader::emit::view_heap_limit() == 999_999
        && bunt_shader::emit::view_title_limit() == 606_782
        && (lanes == 32 || !bunt_shader::emit::host_uses_wave32())
}

/// The code a card gets: as built, or without the marks on a Radeon.
pub(super) fn code(file: &File) -> Vec<u8> {
    if !(made(&file.path) && bunt_shader::emit::host_is_amd_vendor()) {
        return file.bytes.clone();
    }
    match precise::without_marks(&file.bytes) {
        Some((bytes, marks)) => {
            tracing::info!(file = %file.path.display(), marks, "shader written by hand: marks of strict rounding taken off");
            bytes
        }
        None => {
            tracing::warn!(file = %file.path.display(), "shader written by hand: runs with its marks of strict rounding");
            file.bytes.clone()
        }
    }
}

#[cfg(test)]
#[path = "by_hand_tests.rs"]
pub(super) mod tests;
