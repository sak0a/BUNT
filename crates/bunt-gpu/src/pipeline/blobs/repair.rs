//! Offline cache verification. Only canonical blob entries are candidates.
//! Keep invalid bytes alongside the entry so a rebuild can be undone.
use super::{HEADER, TAG};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Default, Debug)]
pub struct Repair {
    pub checked: usize,
    pub damaged: usize,
    pub isolated: usize,
    pub skipped: usize,
    /// Copies in one file (`super::pack`) that could not be deleted, and why. They
    /// count as skipped too.
    pub left: Vec<(PathBuf, io::Error)>,
}

fn regular(path: &Path, directory: bool) -> io::Result<bool> {
    let m = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Ok(false);
        }
    }
    Ok(if directory { m.is_dir() } else { m.is_file() })
}

fn hex(name: &str, len: usize) -> bool {
    name.len() == len && name.bytes().all(|c| c.is_ascii_hexdigit())
}

fn valid(file: &mut fs::File) -> io::Result<bool> {
    let size = file.metadata()?.len();
    if size < HEADER as u64 {
        return Ok(false);
    }
    let mut h = [0; HEADER];
    file.read_exact(&mut h)?;
    if h[..8] != TAG[..] || h[8..16] != (size - HEADER as u64).to_le_bytes() {
        return Ok(false);
    }
    let mut digest = blake3::Hasher::new();
    digest.update_reader(file)?;
    Ok(h[16..] == digest.finalize().as_bytes()[..16])
}

fn check(path: &Path, apply: bool, result: &mut Repair) -> io::Result<()> {
    if !regular(path, false)? {
        result.skipped += 1;
        return Ok(());
    }
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Allow other readers and the quarantine rename, never an in-place writer.
        options.share_mode(1 | 4);
    }
    let mut file = options.open(path)?;
    let good = valid(&mut file)?;
    result.checked += 1;
    if !good {
        result.damaged += 1;
        if apply {
            let backup = path.with_extension("damaged");
            if backup.symlink_metadata().is_ok() {
                result.skipped += 1;
                return Ok(());
            }
            fs::rename(path, backup)?;
            result.isolated += 1;
        }
    }
    Ok(())
}

/// With `apply` the copies in one file (`super::pack`) go as well: the next start
/// makes them again of what is good. One that is in use stays, and the small files
/// are checked all the same.
pub fn repair_pipelines(dir: &Path, apply: bool) -> io::Result<Repair> {
    let mut result = Repair::default();
    if !regular(dir, true)? {
        return Err(io::Error::other("expected a local pipeline directory"));
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name == "blobs"
            || name == "blobs-pix"
            || name.strip_prefix("blobs-").is_some_and(|s| hex(s, 16)))
        {
            continue;
        }
        if !regular(&entry.path(), true)? {
            result.skipped += 1;
            continue;
        }
        if apply {
            result.left.extend(super::pack::throw_away(&entry.path()));
        }
        for shard in fs::read_dir(entry.path())? {
            let shard = shard?;
            if !hex(&shard.file_name().to_string_lossy(), 2) {
                continue;
            }
            if !regular(&shard.path(), true)? {
                result.skipped += 1;
                continue;
            }
            for file in fs::read_dir(shard.path())? {
                let file = file?;
                if hex(&file.file_name().to_string_lossy(), 30)
                    && check(&file.path(), apply, &mut result).is_err()
                {
                    result.skipped += 1;
                }
            }
        }
    }
    result.skipped += result.left.len();
    Ok(result)
}

#[test]
fn quarantine_keeps_valid_neighbors_recipes_and_prior_backups() {
    let dir = std::env::temp_dir().join(format!("bunt-repair-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let shard = dir.join("blobs/01");
    fs::create_dir_all(&shard).unwrap();
    let recipe = dir.join("created-pipelines.bin");
    fs::write(&recipe, b"recipe").unwrap();
    let good = shard.join("a".repeat(30));
    let bad = shard.join("b".repeat(30));
    let torn = shard.join("c".repeat(30));
    let bytes = [super::header(b"ok").as_slice(), b"ok"].concat();
    fs::write(&good, &bytes).unwrap();
    fs::write(&bad, [super::header(b"no").as_slice(), b"ok"].concat()).unwrap();
    fs::write(&torn, b"").unwrap();
    fs::write(torn.with_extension("damaged"), b"keep").unwrap();
    // The copies in one file go with a repair, and not with a look.
    let packs = ["blobs.pack", "blobs.pack.new"].map(|name| dir.join(name));
    packs
        .iter()
        .for_each(|path| fs::write(path, "copies").unwrap());
    let preview = repair_pipelines(&dir, false).unwrap();
    assert!(packs.iter().all(|path| path.exists()));
    assert_eq!(
        (preview.checked, preview.damaged, preview.isolated),
        (3, 2, 0)
    );
    let result = repair_pipelines(&dir, true).unwrap();
    assert_eq!(
        (
            result.checked,
            result.damaged,
            result.isolated,
            result.skipped
        ),
        (3, 2, 1, 1)
    );
    assert!(packs.iter().all(|path| !path.exists()));
    assert!(!bad.exists() && bad.with_extension("damaged").is_file() && torn.is_file());
    assert_eq!(fs::read(torn.with_extension("damaged")).unwrap(), b"keep");
    assert_eq!(fs::read(good).unwrap(), bytes);
    assert_eq!(fs::read(recipe).unwrap(), b"recipe");
    fs::remove_dir_all(dir).unwrap();
}

/// A pack in use, or one that is no file, stays. The small files are checked.
#[test]
fn a_pack_that_cannot_be_deleted_does_not_end_the_repair() {
    let dir = std::env::temp_dir().join(format!("bunt-repair-pack-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let bad = dir.join("blobs/ab").join("1".repeat(30));
    fs::create_dir_all(bad.parent().unwrap()).unwrap();
    fs::write(&bad, "torn").unwrap();
    // (No permission is needed to make a folder stay.)
    fs::create_dir_all(dir.join("blobs.pack.new/mine")).unwrap();
    fs::write(dir.join("blobs.pack"), "copies").unwrap();
    let report = repair_pipelines(&dir, true).unwrap();
    assert_eq!((report.checked, report.isolated, report.skipped), (1, 1, 1));
    assert_eq!(report.left[0].0, dir.join("blobs.pack.new"));
    assert!(!bad.exists() && dir.join("blobs.pack.new/mine").is_dir());
    assert!(!dir.join("blobs.pack").exists(), "what can go is gone");
    // The next one has nothing left to do, once that is away.
    fs::remove_dir_all(dir.join("blobs.pack.new")).unwrap();
    assert_eq!(repair_pipelines(&dir, true).unwrap().skipped, 0);
    fs::remove_dir_all(dir).unwrap();
}
