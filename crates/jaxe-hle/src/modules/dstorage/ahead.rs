//! On a hard disk the files of the game on the console are in Windows' file
//! cache before it begins (`JAXE_READ_AHEAD`, on).
//!
//! In the mission "Feng Shui", after "New Game" in the game on the console, a
//! script of the title lets go of an object that was never made, and the run
//! ends (`jaxe_loader`, `scripts.rs`). It was reported from hard disks, and two
//! players got past it with the files of [`PACKS`] on an SSD. The script does
//! not wait for them, and on a console it never has to.
//!
//! So they are read before, from the first to the last byte, and thrown away
//! again: Windows keeps them as long as nobody else needs the memory, and the
//! title's own reads then find them there. That takes a disk some ten seconds
//! in one go, and several times as long in the order the title asks.
//!
//! When: once the camera has been near the console in Jason's house for
//! [`STAYS`] looks, which is minutes before the mission comes to it, or as the
//! title begins to read one of the files after a pause, for a console that
//! stands somewhere else. Then again every [`AGAIN`] while the camera is there,
//! for the title may need the memory in between. What is still in the cache
//! costs a moment only.
//!
//! Only where it can help: the files lie on a drive with an arm, as Windows
//! says, or as the title's own reads took where Windows does not say. Only if
//! the PC has room for them and [`SPARE`] besides. Never while the title waits
//! for reads of its own, and never in a measured run. Nothing is written, and
//! nothing of the title changes. The reads have no lower priority with Windows
//! than others: it would put each off for half a second while any program
//! reads, and they would come too late.
//!
//! The other packs are no case for this. Of all the title has, these two are
//! the only ones that are for one thing and small enough. What the city needs
//! are some 200 GB, and it is asked for as it comes near.

use std::os::windows::fs::FileExt;
use std::os::windows::io::{AsRawHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::super::slow_drive;

const SWITCH: &str = "JAXE_READ_AHEAD";

/// The folders in the game's `pack`: 1,005 and 62 MB.
const PACKS: [&str; 2] = ["shared_minigame000", "shared_minigame000_bvh4"];

/// Where the console stands. The mission begins in the same house.
const CONSOLE: [f32; 2] = [-2351.5, -5526.7];
/// So many metres around it, and so many looks in a row.
const NEAR: f32 = 60.0;
const LOOK: Duration = Duration::from_secs(1);
const STAYS: u32 = 10;
const AGAIN: Duration = Duration::from_secs(120);
/// The title begins anew with a file that it has not read for so long.
const PAUSE: Duration = Duration::from_secs(60);

const PIECE: usize = 1 << 20;
/// A rest while the title has reads of its own.
const REST: Duration = Duration::from_millis(5);
/// Memory that must be free beside the files.
const SPARE: u64 = 2 << 30;

fn now_ms() -> u64 {
    static ZERO: OnceLock<Instant> = OnceLock::new();
    ZERO.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// When the title last read one of the files, and whether it began anew.
static TOUCHED: AtomicU64 = AtomicU64::new(0);
static BEGAN: AtomicBool = AtomicBool::new(false);

/// Whether the file the title opens as `path` is one of them.
pub(super) fn is_one(path: &str) -> bool {
    let path = path.to_lowercase().replace('/', "\\");
    PACKS
        .iter()
        .any(|pack| path.contains(&format!("pack\\{pack}\\")))
}

/// The title reads one of them.
pub(super) fn touched() {
    let now = now_ms();
    if now - TOUCHED.swap(now, Relaxed).min(now) >= PAUSE.as_millis() as u64 {
        BEGAN.store(true, Relaxed);
    }
}

/// How long the title's reads take, where Windows does not say what kind of
/// drive it is: how many were looked at, and how many a drive without an arm
/// would not have taken so long for.
static MEASURES: AtomicBool = AtomicBool::new(false);
static READS: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

pub(super) fn begun() -> Option<Instant> {
    MEASURES.load(Relaxed).then(Instant::now)
}

pub(super) fn ended(begun: Option<Instant>, len: usize) {
    if let Some(begun) = begun {
        READS[0].fetch_add(1, Relaxed);
        READS[1].fetch_add(u32::from(is_late(begun.elapsed(), len)), Relaxed);
    }
}

/// More than a fast drive takes that has others to serve too.
fn is_late(took: Duration, len: usize) -> bool {
    took > Duration::from_micros(4_000 + len as u64 / 40)
}

/// A tenth of the reads, for what is in the cache is never late.
fn has_an_arm(reads: u32, late: u32) -> bool {
    reads >= 200 && late >= reads / 10
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Why {
    Near,
    Began,
}

/// Looks for the moment.
#[derive(Default)]
struct Watch {
    near: u32,
    last: Option<Instant>,
}

impl Watch {
    fn look(&mut self, camera: Option<[f32; 3]>, began: bool, now: Instant) -> Option<Why> {
        let near = camera.is_some_and(|[x, y, _]| (x - CONSOLE[0]).hypot(y - CONSOLE[1]) <= NEAR);
        self.near = if near { self.near.saturating_add(1) } else { 0 };
        let why = match (self.near >= STAYS, began) {
            (_, true) => Why::Began,
            (true, _) => Why::Near,
            _ => return None,
        };
        let again = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= AGAIN);
        again.then(|| {
            self.last = Some(now);
            why
        })
    }
}

/// The files, with their sizes.
struct Files(Vec<(PathBuf, u64)>);

impl Files {
    fn of(game: &Path) -> Self {
        let mut files = Vec::new();
        let mut folders: Vec<_> = PACKS.iter().map(|p| game.join("pack").join(p)).collect();
        while let Some(folder) = folders.pop() {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.flatten() {
                // (Of what a link leads to.)
                match std::fs::metadata(entry.path()) {
                    Ok(of) if of.is_dir() => folders.push(entry.path()),
                    Ok(of) => files.push((entry.path(), of.len())),
                    Err(_) => {}
                }
            }
        }
        // The archives first, and the largest of them: they hold the objects.
        files.sort_by_key(|(path, len)| {
            let archive = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("rpf"));
            (!archive, std::cmp::Reverse(*len))
        });
        Self(files)
    }

    fn bytes(&self) -> u64 {
        self.0.iter().map(|(_, len)| len).sum()
    }

    /// Reads all of them once, a piece at a time, each only while the title
    /// has no read open. `before` is told of each piece.
    fn read(
        &self,
        busy: impl Fn() -> bool,
        before: impl Fn(RawHandle, u64, u64),
    ) -> std::io::Result<Took> {
        let start = Instant::now();
        let (mut bytes, mut stood) = (0, Duration::ZERO);
        let mut piece = vec![0; PIECE];
        for (path, len) in &self.0 {
            // No word to Windows that it is read in one go: it would take
            // that as leave to drop what is behind.
            let file = std::fs::File::open(path)?;
            let mut at = 0;
            while at < *len {
                let waits = Instant::now();
                while busy() {
                    std::thread::sleep(REST);
                }
                stood += waits.elapsed();
                let want = PIECE.min((*len - at) as usize);
                before(file.as_raw_handle(), at, want as u64);
                match file.seek_read(&mut piece[..want], at)? {
                    0 => break,
                    read => at += read as u64,
                }
            }
            bytes += at;
        }
        Ok(Took {
            bytes,
            all: start.elapsed(),
            stood,
        })
    }
}

#[derive(Debug)]
struct Took {
    bytes: u64,
    all: Duration,
    /// Of that, for the title's own reads.
    stood: Duration,
}

/// What speaks against it now.
fn against(arm: bool, free: Option<u64>, bytes: u64) -> Option<String> {
    let mb = |bytes: u64| bytes / 1_000_000;
    if !arm {
        return Some("the game's own reads are quick".into());
    }
    match free {
        Some(free) if free < bytes + SPARE => Some(format!(
            "{} MB of memory are free, and it takes {}",
            mb(free),
            mb(bytes + SPARE)
        )),
        _ => None,
    }
}

fn free_memory() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut memory = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the size is set, and the call fills the rest.
    let told = unsafe { GlobalMemoryStatusEx(&mut memory) } != 0;
    told.then_some(memory.ullAvailPhys)
}

/// Whether the benchmark of ours or VIrage's measures this run.
fn is_measured() -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let virage = windows_sys::core::w!("VIrage.asi");
    // SAFETY: a name that ends, and only asks.
    crate::benchfly::on() || !unsafe { GetModuleHandleW(virage) }.is_null()
}

fn is_off(value: Option<&str>) -> bool {
    let off = ["0", "off", "false", "no"];
    value.is_some_and(|v| off.iter().any(|off| v.trim().eq_ignore_ascii_case(off)))
}

/// Begins to look for the moment, for the game in `game`. `camera` is where
/// the title's camera stands, if it is known.
pub fn start(game: &Path, camera: impl Fn() -> Option<[f32; 3]> + Send + 'static) {
    if is_off(std::env::var(SWITCH).ok().as_deref()) {
        tracing::info!("read ahead: off ({SWITCH}=0)");
        return;
    }
    now_ms();
    let game = game.to_owned();
    let run = move || run(&Files::of(&game), camera);
    let thread = std::thread::Builder::new().name("read ahead".into());
    if let Err(why) = thread.spawn(run) {
        tracing::warn!("read ahead: no thread for it: {why}");
    }
}

fn run(files: &Files, camera: impl Fn() -> Option<[f32; 3]>) {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
    };
    let Some((first, _)) = files.0.first() else {
        return;
    };
    let to_test = slow_drive::asked().is_some_and(|slow| slow.has(first));
    let arm = match to_test {
        true => Some(true),
        false => jaxe_gpu::overlay::has_an_arm(first),
    };
    if arm == Some(false) {
        tracing::info!("read ahead: not needed, the game is on a drive without an arm");
        return;
    }
    MEASURES.store(arm.is_none(), Relaxed);
    // SAFETY: this thread's own.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
    let (mut watch, mut done, mut said) = (Watch::default(), false, String::new());
    loop {
        std::thread::sleep(LOOK);
        let began = BEGAN.swap(false, Relaxed);
        let Some(why) = watch.look(camera(), began, Instant::now()) else {
            continue;
        };
        let arm = arm.unwrap_or_else(|| has_an_arm(READS[0].load(Relaxed), READS[1].load(Relaxed)));
        let against = match is_measured() {
            true => Some("this run is measured".into()),
            false => against(arm, free_memory(), files.bytes()),
        };
        let why = match why {
            Why::Near => "the console in Jason's house is near",
            Why::Began => "the game has begun with them",
        };
        if let Some(against) = against {
            if said != against {
                tracing::info!("read ahead: {why}, but {against} ({SWITCH})");
                said = against;
            }
            continue;
        }
        match files.read(super::is_busy, |file, at, len| {
            slow_drive::before_read(file, || at, len);
        }) {
            // A later time only if Windows had let go of them.
            Ok(took) if !done || took.all - took.stood > Duration::from_secs(1) => {
                done = true;
                tracing::info!(
                    mb = took.bytes / 1_000_000,
                    seconds = format_args!("{:.1}", took.all.as_secs_f32()),
                    waited_for_the_game = format_args!("{:.1}", took.stood.as_secs_f32()),
                    "read ahead: the files of the game on the console are in Windows' file cache, for a script there does not wait for a hard disk: {why} ({SWITCH})"
                );
            }
            Ok(_) => {}
            Err(why) => tracing::warn!("read ahead: a file cannot be read: {why} ({SWITCH})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::slow_drive::Slow;
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// A game's folder with a pack of `mb` MiB and one file beside it.
    struct Game(PathBuf);

    impl Game {
        fn new(name: &str, mb: usize) -> Self {
            let game =
                Self(std::env::temp_dir().join(format!("jaxe-{name}-{}", std::process::id())));
            let write = |path: &str, bytes: &[u8]| {
                let path = game.0.join("pack").join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, bytes).unwrap();
            };
            write(
                "shared_minigame000/data/ttdb/maps/ttdb_maps.ttpf",
                &vec![1; 3 << 20],
            );
            write(
                "shared_minigame000/shared_minigame000.rpf",
                &vec![2; mb << 20],
            );
            write(
                "shared_minigame000_bvh4/shared_minigame000_bvh4.rpf",
                &[3; 5000],
            );
            write("story000/story000.rpf", b"the city");
            game
        }
    }

    impl Drop for Game {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_files_are_those_of_the_two_folders_archives_first() {
        let game = Game::new("files", 2);
        let files = Files::of(&game.0);
        let names: Vec<_> = files
            .0
            .iter()
            .map(|(path, len)| (path.file_name().unwrap().to_str().unwrap().to_owned(), *len))
            .collect();
        assert_eq!(
            names,
            [
                ("shared_minigame000.rpf".into(), 2 << 20),
                ("shared_minigame000_bvh4.rpf".into(), 5000),
                ("ttdb_maps.ttpf".into(), 3 << 20),
            ]
        );
        assert_eq!(files.bytes(), (5 << 20) + 5000);
        assert!(Files::of(&game.0.join("pack")).0.is_empty(), "no game");
        assert!(is_one(
            "G:\\pack\\Shared_Minigame000\\shared_minigame000.rpf"
        ));
        assert!(is_one(
            "G:/pack/shared_minigame000_bvh4/shared_minigame000_bvh4.rpf"
        ));
        assert!(!is_one("G:\\pack\\story000\\story000.rpf"));
    }

    /// What the title does, on a disk as slow as in the reports: a loader
    /// reads what the object is made of, scattered over the pack, and the
    /// script comes to the object after a while and does not look.
    #[test]
    fn a_script_that_does_not_wait_finds_what_was_read_ahead() {
        let game = Game::new("story", 24);
        let files = Files::of(&game.0);
        let pack = std::fs::File::open(&files.0[0].0).unwrap();
        const READS: u64 = 48;
        // (The script's patience, and a disk that needs four times as long.)
        const PATIENCE: Duration = Duration::from_millis(300);
        let new_game = |slow: &Slow| {
            let made = AtomicBool::new(false);
            std::thread::scope(|threads| {
                threads.spawn(|| {
                    let mut bytes = [0; 4096];
                    for n in 0..READS {
                        // 17 is no divisor: no read goes on where one ended.
                        let at = (n * 17 % READS) << 19;
                        slow.wait(pack.as_raw_handle(), at, 4096);
                        pack.seek_read(&mut bytes, at).unwrap();
                    }
                    made.store(true, Relaxed);
                });
                std::thread::sleep(PATIENCE);
                made.load(Relaxed)
            })
        };
        let disk = || Slow::parse("shared_minigame000:25").unwrap();
        assert!(
            !new_game(&disk()),
            "the title as it is: the object is not there"
        );
        let slow = disk();
        let took = files
            .read(|| false, |file, at, len| slow.wait(file, at, len))
            .unwrap();
        assert_eq!(took.bytes, files.bytes());
        assert!(new_game(&slow), "the object is there");
    }

    #[test]
    fn the_title_s_own_reads_go_first() {
        let game = Game::new("busy", 2);
        let files = Files::of(&game.0);
        // The title reads at every third look, and for ten looks at first.
        let (looks, pieces) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let reads = |look: usize| look < 10 || look.is_multiple_of(3);
        let took = files
            .read(
                || reads(looks.fetch_add(1, Relaxed)),
                |_, _, _| {
                    assert!(!reads(looks.load(Relaxed) - 1), "while the title reads");
                    pieces.fetch_add(1, Relaxed);
                },
            )
            .unwrap();
        assert_eq!(pieces.load(Relaxed), 2 + 1 + 3);
        assert!(
            took.stood >= 10 * REST && took.stood <= took.all,
            "{took:?}"
        );
    }

    #[test]
    fn the_moment_is_a_stay_in_the_house_or_a_new_beginning() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let there = Some([-2360.0, -5500.0, 9.0]);
        let away = Some([-9893.0, -2892.0, 1.2]);
        let mut watch = Watch::default();
        // Somebody drives past, and comes back to stay.
        assert!((0..9).all(|s| watch.look(there, false, at(s)).is_none()));
        assert_eq!(watch.look(away, false, at(9)), None);
        assert!((10..19).all(|s| watch.look(there, false, at(s)).is_none()));
        assert_eq!(watch.look(there, false, at(19)), Some(Why::Near));
        // Not again at once, but while he stays, and not once he is gone.
        assert!((20..139).all(|s| watch.look(there, false, at(s)).is_none()));
        assert_eq!(watch.look(there, false, at(139)), Some(Why::Near));
        assert!((140..400).all(|s| watch.look(away, false, at(s)).is_none()));
        // A console somewhere else, and a build whose camera is not known.
        assert_eq!(watch.look(away, true, at(400)), Some(Why::Began));
        assert_eq!(Watch::default().look(None, true, at(0)), Some(Why::Began));
        assert_eq!(Watch::default().look(None, false, at(0)), None);
    }

    #[test]
    fn a_fast_drive_or_little_memory_speaks_against_it() {
        const BYTES: u64 = 1_067_000_000;
        assert_eq!(against(true, Some(BYTES + SPARE), BYTES), None);
        assert_eq!(against(true, None, BYTES), None);
        let said = against(true, Some(3_000_000_000), BYTES).unwrap();
        assert_eq!(said, "3000 MB of memory are free, and it takes 3214");
        assert!(against(false, Some(u64::MAX), BYTES).is_some());
        // By the title's own reads: few say nothing, and most are cached.
        assert!(!has_an_arm(199, 199) && !has_an_arm(1000, 99));
        assert!(has_an_arm(200, 20) && has_an_arm(1000, 100));
        assert!(!is_late(Duration::from_millis(3), 4096));
        assert!(is_late(Duration::from_millis(9), 64 << 10));
        assert!(!is_late(Duration::from_millis(9), 1 << 20), "a large one");
    }

    #[test]
    fn it_is_on_unless_turned_off() {
        assert!(
            [None, Some(""), Some("1"), Some("on")]
                .iter()
                .all(|v| !is_off(*v))
        );
        assert!(
            ["0", " off ", "FALSE", "no"]
                .iter()
                .all(|v| is_off(Some(v)))
        );
    }
}
