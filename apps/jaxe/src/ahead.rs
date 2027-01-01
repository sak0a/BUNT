//! Finds the shaders for a preparation before the title's first start
//! (`jaxe_gpu::pipeline::search`) in the player's own copy of the title.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Context, Result};

use crate::shader::{MAX_FILE, sources};

/// The title's shaders, all but a few.
const ARCHIVE: &str = "shaders.rpf";

/// What can hold them in the title's folder: the archive, and the programs, which have a
/// few more.
fn files(game: &Path) -> Result<Vec<PathBuf>> {
    let mut files = vec![game.join(ARCHIVE)];
    let entries = std::fs::read_dir(game).with_context(|| format!("{}", game.display()))?;
    files.extend(entries.filter_map(|e| Some(e.ok()?.path())).filter(|path| {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    }));
    Ok(files)
}

/// Offers every container in the title's folder `game` until no more are wanted.
fn find(game: &Path, offer: impl Fn(&[u8]) -> bool + Sync) -> Result<()> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let wants = AtomicBool::new(true);
    for file in files(game)? {
        if !wants.load(Ordering::Relaxed) {
            break;
        }
        let data = match std::fs::metadata(&file) {
            Ok(meta) if meta.len() <= MAX_FILE => std::fs::read(&file),
            Ok(_) => continue,
            Err(e) => Err(e),
        };
        let data = match data {
            Ok(data) => data,
            Err(e) => {
                tracing::warn!(file = %file.display(), error = %e, "the title's shaders: not read");
                continue;
            }
        };
        let sources = sources(&data);
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..threads.min(sources.len()) {
                s.spawn(|| {
                    while wants.load(Ordering::Relaxed)
                        && let Some(source) = sources.get(next.fetch_add(1, Ordering::Relaxed))
                    {
                        if let Some(container) = source.bytes()
                            && !offer(&container)
                        {
                            wants.store(false, Ordering::Relaxed);
                        }
                    }
                });
            }
        });
    }
    Ok(())
}

/// Before a preparation: on a PC the title has not run on yet, what is to be prepared
/// (`JAXE_PREPARE_NEW`). Without the title's files it is what earlier runs listed.
pub(crate) fn look(game: Option<&Path>) {
    let Some(game) = game else { return };
    let Some(search) = jaxe_gpu::pipeline::search() else {
        return;
    };
    let began = std::time::Instant::now();
    println!("precompile: reading the game's shaders");
    if let Err(error) = find(game, |container| search.offer(container)) {
        tracing::warn!(
            error = format!("{error:#}"),
            "the title's shaders: none found"
        );
    }
    let (found, wanted) = search.done();
    tracing::info!(
        found,
        wanted,
        ms = began.elapsed().as_millis() as u64,
        "precompile: the title's shaders are found in its own files; what needs another one is \
         left to the title's first start (JAXE_PREPARE_NEW)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_archive_comes_first_then_the_programs() {
        let dir = std::env::temp_dir().join(format!("jaxe-ahead-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.txt", "Game.EXE", "data.rpf"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let found = files(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            found,
            ["shaders.rpf", "Game.EXE"].map(|name| dir.join(name))
        );
        assert!(files(&dir).is_err(), "no folder");
    }

    #[test]
    fn packed_and_plain_shaders_are_offered_until_none_is_wanted() {
        use std::collections::BTreeSet;
        use std::sync::Mutex;
        let container = |name: &str| {
            let mut bytes = [&b"DXBC"[..], &[0; 28], name.as_bytes()].concat();
            let len = bytes.len() as u32;
            bytes[24..28].copy_from_slice(&len.to_le_bytes());
            bytes
        };
        // As the archive has them: the name, then the record, as one stored deflate block.
        let packed = |name: &str| {
            let bytes = container(name);
            let size = bytes.len() as u16;
            let raw = [
                &[1][..],
                &size.to_le_bytes(),
                &(!size).to_le_bytes(),
                &bytes,
            ]
            .concat();
            let n = raw.len() as u32 + 12;
            let numbers = [n, 0x000d_dce7, n, bytes.len() as u32].map(u32::to_le_bytes);
            [&b"\x03PS\0\x32"[..], &numbers.concat(), &raw].concat()
        };
        let dir = std::env::temp_dir().join(format!("jaxe-ahead-find-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let archive = [&b"head SGD5"[..], &packed("one"), b"gap", &packed("two")].concat();
        std::fs::write(dir.join("shaders.rpf"), archive).unwrap();
        std::fs::write(
            dir.join("a.exe"),
            [&b"MZ"[..], &container("three")].concat(),
        )
        .unwrap();
        std::fs::write(dir.join("b.dll"), container("four")).unwrap();
        let look = |most: usize| {
            let seen = Mutex::new(BTreeSet::new());
            let done = find(&dir, |bytes| {
                let mut seen = seen.lock().unwrap();
                seen.insert(String::from_utf8_lossy(&bytes[32..]).into_owned());
                seen.len() < most
            });
            done.unwrap();
            seen.into_inner().unwrap().into_iter().collect::<Vec<_>>()
        };
        assert_eq!(look(9), ["one", "three", "two"]);
        assert_eq!(
            look(2),
            ["one", "two"],
            "the programs are not read for nothing"
        );
        // Without the archive what the programs have is found still.
        std::fs::remove_file(dir.join("shaders.rpf")).unwrap();
        assert_eq!(look(9), ["three"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
