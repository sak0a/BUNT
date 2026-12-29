//! One pipeline key per newline. A short write can leave both committed
//! records and a fragment. A reader must never promote the fragment to a key.
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

// On Unix a child may inherit a locked descriptor until exec. Keep
// this module's test subprocess launches apart from try_lock calls.
#[cfg(all(test, not(windows)))]
pub(super) static TEST_SPAWN: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// The complete lines of `bytes`, and where they end. A line that is no text is
/// no key: it is passed over and stays in the file.
fn complete(mut bytes: Vec<u8>) -> (String, usize) {
    let end = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    bytes.truncate(end);
    let text = String::from_utf8(bytes).unwrap_or_else(|e| {
        e.as_bytes()
            .split_inclusive(|&b| b == b'\n')
            .filter_map(|line| std::str::from_utf8(line).ok())
            .collect()
    });
    (text, end)
}

pub(super) fn read(path: &Path) -> String {
    std::fs::read(path)
        .map(|bytes| complete(bytes).0)
        .unwrap_or_default()
}

#[derive(Default)]
pub(super) struct Usage {
    known: HashSet<String>,
    whole: Option<u64>,
}

impl Usage {
    /// Called only by the saver holding DISK. The first save with keys for
    /// this list indexes the file. As with the binary caches, assume a
    /// single owner for this run. A complete same-length replacement
    /// between successful saves needs a restart to refresh the index.
    pub(super) fn append(&mut self, path: &Path, pending: &mut Vec<String>) -> io::Result<()> {
        self.append_with(path, pending, |file, bytes| file.write_all(bytes))
    }

    fn append_with(
        &mut self,
        path: &Path,
        pending: &mut Vec<String>,
        write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if pending.is_empty() {
            return Ok(());
        }
        #[cfg(all(test, not(windows)))]
        let _guard = TEST_SPAWN.read().unwrap();
        let mut options = File::options();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Keep readers welcome, exclude writers and replacement until close.
            options.share_mode(1);
        }
        let mut file = options.open(path)?;
        #[cfg(not(windows))]
        file.try_lock()?;

        let len = file.metadata()?.len();
        // A short rewrite can end at the cached length. Never join a new
        // key to a fragment, even when the file size matches our index.
        let mut rescan = self.whole != Some(len);
        if !rescan && len != 0 {
            file.seek(SeekFrom::End(-1))?;
            let mut last = [0];
            file.read_exact(&mut last)?;
            if last[0] != b'\n' {
                file.rewind()?;
                rescan = true;
            }
        }
        if rescan {
            // Recover complete records even if the previous write returned
            // an error. Never truncate to an old offset or after a read error.
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            if bytes.len() as u64 != len {
                return Err(io::Error::other("pipeline usage file changed during read"));
            }
            let (text, whole) = complete(bytes);
            let whole = whole as u64;
            if whole < len {
                file.set_len(whole)?;
            }
            self.known = text
                .lines()
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .map(str::to_owned)
                .collect();
            self.whole = Some(whole);
        }
        pending.retain(|key| !self.known.contains(key));
        if pending.is_empty() {
            return Ok(());
        }
        let mut batch = String::new();
        for key in pending.iter() {
            batch.push_str(key);
            batch.push('\n');
        }
        let start = file.seek(SeekFrom::End(0))?;
        // Force a fresh index after any failed write. Pending keys stay
        // queued until this call succeeds or a complete record is seen.
        self.whole = None;
        write(&mut file, batch.as_bytes())?;
        self.whole = Some(start + batch.len() as u64);
        self.known.extend(pending.drain(..));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn short_write_keeps_complete_lines_and_retries_the_rest_in_order() {
        let path = std::env::temp_dir().join(format!("jaxe-short-usage-{}", std::process::id()));
        for restart in [false, true] {
            let batch = b"abc\ndef\n";
            for cut in 0..=batch.len() {
                fs::write(&path, "previous\r\n").unwrap();
                let mut disk = Usage::default();
                let mut keys = vec!["previous".into(), "abc".into(), "def".into()];
                let result = disk.append_with(&path, &mut keys, |file, bytes| {
                    assert_eq!(bytes, batch);
                    file.write_all(&bytes[..cut])?;
                    Err(io::Error::other("injected write failure"))
                });
                assert_eq!(result.unwrap_err().to_string(), "injected write failure");
                assert_eq!(keys, ["abc", "def"]);
                let mut expected = b"previous\r\n".to_vec();
                expected.extend_from_slice(&batch[..cut / 4 * 4]);
                assert_eq!(read(&path).as_bytes(), expected);
                if restart {
                    disk = Usage::default();
                }
                keys.push("later".into());
                disk.append(&path, &mut keys).unwrap();
                assert!(keys.is_empty());
                assert_eq!(fs::read(&path).unwrap(), b"previous\r\nabc\ndef\nlater\n");
            }
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_fragment_at_the_cached_length_never_joins_the_next_key() {
        let path = std::env::temp_dir().join(format!("jaxe-tail-usage-{}", std::process::id()));
        fs::write(&path, "first\n").unwrap();
        let mut disk = Usage::default();
        disk.append(&path, &mut vec!["abc".into()]).unwrap();
        fs::write(&path, "first\npart").unwrap();
        disk.append(&path, &mut vec!["abc".into(), "next".into()])
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first\nabc\nnext\n");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_changed_file_is_reindexed() {
        let path = std::env::temp_dir().join(format!("jaxe-rescan-usage-{}", std::process::id()));
        let mut disk = Usage::default();
        fs::write(&path, b"").unwrap();
        disk.append(&path, &mut vec!["abc".into()]).unwrap();
        fs::write(&path, b"abc\nnext\n\xff").unwrap();
        disk.append(&path, &mut vec!["next".into(), "last".into()])
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"abc\nnext\nlast\n");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_line_that_is_no_text_is_passed_over_and_the_list_still_grows() {
        let path = std::env::temp_dir().join(format!("jaxe-bad-line-usage-{}", std::process::id()));
        let mut disk = Usage::default();
        fs::write(&path, b"first\r\nbad\xff\nsecond\ntail").unwrap();
        // The next start reads the lines around it.
        assert_eq!(read(&path), "first\r\nsecond\n");
        let mut keys = vec!["second".into(), "fresh".into()];
        disk.append(&path, &mut keys).unwrap();
        assert!(keys.is_empty());
        // Nothing complete is taken out of the file, and nothing listed is repeated.
        assert_eq!(
            fs::read(&path).unwrap(),
            b"first\r\nbad\xff\nsecond\nfresh\n"
        );
        disk.append(&path, &mut vec!["later".into(), "first".into()])
            .unwrap();
        assert_eq!(read(&path), "first\r\nsecond\nfresh\nlater\n");
        fs::remove_file(path).unwrap();
    }
}
