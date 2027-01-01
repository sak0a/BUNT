//! A drive as slow as a hard disk, to test with.
//!
//! `JAXE_SLOW_DRIVE=<part of a path>:<milliseconds>` makes each read of a file
//! with that text in its path take so much longer, one after another, as on a
//! disk with one arm. What the title does when its files come late can then be
//! seen on a PC whose drive is fast. Unset, which is the default, reads are
//! not looked at.
//!
//! For one of the title's crashes: the game on the console in the mission
//! "Feng Shui" is known to end the run where `pack\shared_minigame000` lies on a
//! hard disk. `JAXE_SLOW_DRIVE=shared_minigame000:15` is about such a disk.

use std::collections::HashSet;
use std::os::windows::io::RawHandle;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;

const SWITCH: &str = "JAXE_SLOW_DRIVE";
/// A disk that is slower has stopped.
const MOST: u64 = 10_000;

struct Slow {
    /// In lower case, with `\`.
    part: String,
    longer: Duration,
    /// The reads so far, and the files they were of. Held while a read takes
    /// longer: the next one waits for it.
    arm: Mutex<(u64, HashSet<String>)>,
}

impl Slow {
    fn parse(value: &str) -> Option<Self> {
        let (part, ms) = value.trim().rsplit_once(':')?;
        let ms = ms
            .trim()
            .parse()
            .ok()
            .filter(|ms| (1..=MOST).contains(ms))?;
        let part = part.trim().to_lowercase().replace('/', "\\");
        (!part.is_empty()).then(|| Self {
            part,
            longer: Duration::from_millis(ms),
            arm: Mutex::new((0, HashSet::new())),
        })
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

    /// Returns when the disk would have come to the read.
    fn wait(&self, file: RawHandle) {
        let Some(name) = self.of(file) else {
            return;
        };
        let asked = Instant::now();
        let mut arm = self.arm.lock().unwrap_or_else(|e| e.into_inner());
        std::thread::sleep(self.longer);
        arm.0 += 1;
        let (reads, first) = (arm.0, arm.1.insert(name.clone()));
        drop(arm);
        if first || reads.is_power_of_two() {
            tracing::info!(
                reads,
                waited_ms = asked.elapsed().as_millis() as u64,
                "slow drive: a read of {name}"
            );
        }
    }
}

/// Before the title's read of `file`, or one for it.
pub(super) fn before_read(file: RawHandle) {
    static SLOW: OnceLock<Option<Slow>> = OnceLock::new();
    let slow = SLOW.get_or_init(|| {
        let value = std::env::var(SWITCH).ok().filter(|v| !v.trim().is_empty())?;
        let slow = Slow::parse(&value);
        match &slow {
            Some(slow) => tracing::warn!(
                "slow drive: each read of a file with {:?} in its path takes {} ms longer, to test with ({SWITCH})",
                slow.part,
                slow.longer.as_millis()
            ),
            None => tracing::warn!(
                "slow drive: {value:?} is no part of a path and 1 to {MOST} ms, as in shared_minigame000:15 ({SWITCH})"
            ),
        }
        slow
    });
    if let Some(slow) = slow {
        // SAFETY: this thread's last error, which the title may still read.
        let error = unsafe { GetLastError() };
        slow.wait(file);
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
        assert_eq!(slow.longer, Duration::from_millis(15));
        for other in ["", "15", ":15", "a:", "a:0", "a:b", "a:-1", "a:10001"] {
            assert!(Slow::parse(other).is_none(), "{other:?}");
        }
    }

    /// Two threads read two files of the pack, one reads another file.
    #[test]
    fn reads_of_that_pack_take_longer_one_after_another() {
        let root = std::env::temp_dir().join(format!("jaxe-slow-drive-{}", std::process::id()));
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
        let took = |file: &std::fs::File| {
            let start = Instant::now();
            slow.wait(file.as_raw_handle());
            start.elapsed()
        };
        assert!(slow.of(other.as_raw_handle()).is_none());
        let start = Instant::now();
        std::thread::scope(|threads| {
            for file in &pack {
                threads.spawn(move || (0..2).for_each(|_| _ = took(file)));
            }
        });
        assert!(start.elapsed() >= 4 * slow.longer, "one after another");
        {
            let arm = slow.arm.lock().unwrap();
            let names: Vec<_> = arm.1.iter().map(String::as_str).collect();
            assert_eq!((arm.0, names.len()), (4, 2));
            assert!(
                names
                    .iter()
                    .all(|name| name.starts_with(r"shared_minigame000\"))
            );
        }
        // Held up by nobody: the other file does not wait for the arm.
        let _held = slow.arm.lock().unwrap();
        took(&other);
        drop((pack, other));
        std::fs::remove_dir_all(root).unwrap();
    }
}
