//! A drive as slow as a hard disk, to test with.
//!
//! `BUNT_SLOW_DRIVE=<part of a path>:<milliseconds>` has the files with that
//! text in their path read as from a hard disk: one read after another, each
//! after so long a way of the arm unless it goes on where the last one ended,
//! and [`RATE`] bytes a second from there. What was read once comes from
//! Windows' file cache the next time, and waits for nothing. What the title
//! does when its files come late can then be seen on a PC whose drive is fast.
//! Unset, which is the default, reads are not looked at. That the cache has an
//! end is not made up here.
//!
//! For one of the title's crashes: the game on the console in the mission
//! "Feng Shui" is known to end the run where `pack\shared_minigame000` lies on a
//! hard disk. `BUNT_SLOW_DRIVE=shared_minigame000:15` is about such a disk.

use std::collections::HashMap;
use std::os::windows::io::RawHandle;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;

const SWITCH: &str = "BUNT_SLOW_DRIVE";
/// A disk whose arm takes longer has stopped.
const MOST: u64 = 10_000;
/// Bytes a second where the arm stands, as on an ordinary disk.
const RATE: u64 = 120 << 20;
/// What the file cache has or has not, in bytes.
const BLOCK: u64 = 64 << 10;

pub(super) struct Slow {
    /// In lower case, with `\`.
    part: String,
    way: Duration,
    /// Held while the arm is on its way: the next read waits for it.
    arm: Mutex<Option<(String, u64)>>,
    known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
    /// Reads that were not in the cache.
    reads: u64,
    /// The blocks of each file that are, one bit each.
    cached: HashMap<String, Vec<u64>>,
}

impl Known {
    /// The bytes of a read at `at` that are not in the cache.
    fn missing(&self, file: &str, at: u64, len: u64) -> u64 {
        let cached = self.cached.get(file);
        let has = |block: u64| {
            let bits = cached.and_then(|bits| bits.get((block / 64) as usize));
            bits.is_some_and(|bits| bits >> (block % 64) & 1 != 0)
        };
        let blocks = at / BLOCK..(at + len).div_ceil(BLOCK);
        blocks.filter(|&block| !has(block)).count() as u64 * BLOCK
    }

    fn has_now(&mut self, file: &str, at: u64, len: u64) {
        let cached = self.cached.entry(file.to_owned()).or_default();
        for block in at / BLOCK..(at + len).div_ceil(BLOCK) {
            let word = (block / 64) as usize;
            if cached.len() <= word {
                cached.resize(word + 1, 0);
            }
            cached[word] |= 1 << (block % 64);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Slow {
    pub(super) fn parse(value: &str) -> Option<Self> {
        let (part, ms) = value.trim().rsplit_once(':')?;
        let ms = ms.trim().parse().ok()?;
        let part = part.trim().to_lowercase().replace('/', "\\");
        (!part.is_empty() && (1..=MOST).contains(&ms)).then(|| Self {
            part,
            way: Duration::from_millis(ms),
            arm: Mutex::default(),
            known: Mutex::default(),
        })
    }

    /// Whether files at `path` are read as from the slow drive.
    pub(super) fn has(&self, path: &std::path::Path) -> bool {
        let path = path.to_string_lossy().to_lowercase().replace('/', "\\");
        path.contains(&self.part)
    }

    /// From the text on, the path of a file that has it.
    fn of(&self, file: RawHandle) -> Option<String> {
        let mut path = [0u16; 1024];
        // SAFETY: the buffer and its length; the system looks at the handle.
        let len = unsafe {
            GetFinalPathNameByHandleW(file, path.as_mut_ptr(), path.len() as u32, 0) as usize
        };
        let path = String::from_utf16_lossy(path.get(..len)?).to_lowercase();
        path.find(&self.part).map(|at| path[at..].to_owned())
    }

    /// Returns when the disk would have read `len` bytes at `at`.
    pub(super) fn wait(&self, file: RawHandle, at: u64, len: u64) {
        let Some(name) = self.of(file) else {
            return;
        };
        if len == 0 || lock(&self.known).missing(&name, at, len) == 0 {
            return;
        }
        let asked = Instant::now();
        let mut arm = lock(&self.arm);
        // Another read may have brought it meanwhile.
        let missing = lock(&self.known).missing(&name, at, len);
        if missing == 0 {
            return;
        }
        let goes_on = *arm == Some((name.clone(), at));
        let way = if goes_on { Duration::ZERO } else { self.way };
        std::thread::sleep(way + Duration::from_micros(missing * 1_000_000 / RATE));
        *arm = Some((name.clone(), at + len));
        let mut known = lock(&self.known);
        let first = !known.cached.contains_key(&name);
        known.has_now(&name, at, len);
        known.reads += 1;
        let reads = known.reads;
        drop((known, arm));
        if first || reads.is_power_of_two() {
            tracing::info!(
                reads,
                waited_ms = asked.elapsed().as_millis() as u64,
                "slow drive: a read of {name}"
            );
        }
    }
}

/// What the switch asks for.
pub(super) fn asked() -> Option<&'static Slow> {
    static SLOW: OnceLock<Option<Slow>> = OnceLock::new();
    let slow = SLOW.get_or_init(|| {
        let value = std::env::var(SWITCH).ok().filter(|v| !v.trim().is_empty())?;
        let slow = Slow::parse(&value);
        match &slow {
            Some(slow) => tracing::warn!(
                "slow drive: files with {:?} in their path are read as from a hard disk with a way of {} ms, to test with ({SWITCH})",
                slow.part,
                slow.way.as_millis()
            ),
            None => tracing::warn!(
                "slow drive: {value:?} is no part of a path and 1 to {MOST} ms, as in shared_minigame000:15 ({SWITCH})"
            ),
        }
        slow
    });
    slow.as_ref()
}

/// Before `len` bytes of `file` are read at the place `at` gives, for the
/// title or by it.
pub(super) fn before_read(file: RawHandle, at: impl FnOnce() -> u64, len: u64) {
    if let Some(slow) = asked() {
        // SAFETY: this thread's last error, which the title may still read.
        let error = unsafe { GetLastError() };
        slow.wait(file, at(), len);
        // SAFETY: as above.
        unsafe { SetLastError(error) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;

    #[test]
    fn a_part_of_a_path_and_a_time_are_asked_for() {
        let slow = Slow::parse(" Pack/Shared_Minigame000:15 ").unwrap();
        assert_eq!(slow.part, r"pack\shared_minigame000");
        assert_eq!(slow.way, Duration::from_millis(15));
        assert!(slow.has(std::path::Path::new(
            "D:/Game/PACK/shared_minigame000/a.rpf"
        )));
        assert!(!slow.has(std::path::Path::new("D:/Game/pack/story000/a.rpf")));
        for other in ["", "15", ":15", "a:", "a:0", "a:b", "a:-1", "a:10001"] {
            assert!(Slow::parse(other).is_none(), "{other:?}");
        }
    }

    /// Two threads read two files of the pack, one reads another file.
    #[test]
    fn a_disk_reads_one_thing_after_another_and_windows_keeps_it() {
        let root = std::env::temp_dir().join(format!("bunt-slow-drive-{}", std::process::id()));
        let file = |name: &str| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"file").unwrap();
            std::fs::File::open(path).unwrap()
        };
        let pack = [
            file("Shared_Minigame000/a.rpf"),
            file("Shared_Minigame000/b.rpf"),
        ];
        let other = file("shared_minigame001/a.rpf");
        let slow = Slow::parse("shared_minigame000:40").unwrap();
        let took = |run: &dyn Fn()| {
            let start = Instant::now();
            run();
            start.elapsed()
        };
        // Two places far from each other in each file: four ways.
        let scattered = || {
            std::thread::scope(|threads| {
                for file in &pack {
                    let slow = &slow;
                    threads.spawn(move || {
                        for at in [0, 8 << 20] {
                            slow.wait(file.as_raw_handle(), at, 4096);
                        }
                    });
                }
            });
        };
        assert!(took(&scattered) >= 4 * slow.way, "one after another");
        assert_eq!(lock(&slow.known).reads, 4);
        // All of it is in the cache now, and so is its neighbourhood.
        scattered();
        slow.wait(pack[0].as_raw_handle(), BLOCK - 1, 1);
        assert_eq!(lock(&slow.known).reads, 4);
        // On from there the arm has no way: 6 MiB take 50 ms and no more.
        let on = |at: u64| slow.wait(pack[0].as_raw_handle(), at, 1 << 20);
        on(16 << 20);
        let going_on = took(&|| (17..23).for_each(|n| on(n << 20)));
        assert_eq!(lock(&slow.known).reads, 11);
        assert!(going_on >= Duration::from_millis(50), "{going_on:?}");
        // Held up by nobody: another file does not wait for the arm.
        let _held = lock(&slow.arm);
        slow.wait(other.as_raw_handle(), 0, 4096);
        assert_eq!(lock(&slow.known).cached.len(), 2);
        drop((pack, other));
        std::fs::remove_dir_all(root).unwrap();
    }
}
