//! Looks after what an AMD driver keeps of the offline pass
//! (`JAXE_PRECOMPILE_CHECK=1`, off by default).
//!
//! On AMD a pipeline's blob only refers to files of the driver's own, one for each
//! process of a program that runs at the same time
//! (`AMD\DxcCache\<program>.….<n>.parc` in the user's `AppData\Local`). The driver
//! can keep nothing of a process and says nothing of it: the blobs are written, and
//! the first start compiles everything again. It was seen for a process that began
//! while another of the same name had its file open.
//!
//! With the switch the process that was asked for the pass has no device, as it
//! would be such another one. It has others do the work, one after the other
//! ([`supervise`]):
//! - It waits until no other program of its name runs, for [`OTHERS`] at most.
//! - The pass looks whether the driver's files grow ([`Watch`]). If they do not, it
//!   ends early and begins once more, [`RESTARTS`] times at most.
//! - At the end another process creates a [`SAMPLE`] from the blobs and times it. If
//!   the driver is without them, one more pass has it take all of them.
//!
//! The files are the driver's. Only their names, sizes and times are asked for.
//!
//! What is known of the driver here is from macko-hustler-amd (commit 615e0c4,
//! `docs/PC_RENDER.md`), hustler-amd-steady (a5cd6e7) and larpcity
//! (`driver_store.rs`), all GPL-3.0-or-later. The code is ours.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Says to a process of ours what it is to do. Only [`supervise`] sets it.
const ROLE: &str = "JAXE_PRECOMPILE_ROLE";
const RESTARTS: u32 = 2;
const OTHERS: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// What a process of the pass does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::pipeline) enum Role {
    /// The pass as it is without the switch.
    Plain,
    /// The pass. `again`: blobs written since then are loaded and not passed over,
    /// as the driver kept nothing of the process that wrote them. `watched`: it ends
    /// with [`KEEPS_NOTHING`] if that is so of this one too.
    Pass {
        again: Option<SystemTime>,
        watched: bool,
    },
    /// Creates some from their blobs and says whether the driver has them.
    Sample,
    /// The pass with nothing passed over.
    Refill { watched: bool },
}

/// How such a process ends, besides as ever.
const KEEPS_NOTHING: i32 = 75;
const WITHOUT: i32 = 76;
const UNKNOWN: i32 = 77;

impl Role {
    fn text(self) -> String {
        let millis = |at: SystemTime| at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        match self {
            Role::Plain => String::new(),
            Role::Pass { again, watched } => {
                format!("pass {} {}", again.map_or(0, millis), u8::from(watched))
            }
            Role::Sample => "sample".into(),
            Role::Refill { watched } => format!("refill {}", u8::from(watched)),
        }
    }

    fn parse(text: &str) -> Role {
        let words: Vec<&str> = text.split_ascii_whitespace().collect();
        match words[..] {
            ["pass", again, watched] => Role::Pass {
                again: again
                    .parse()
                    .ok()
                    .filter(|&ms| ms != 0)
                    .map(|ms| UNIX_EPOCH + Duration::from_millis(ms)),
                watched: watched == "1",
            },
            ["sample"] => Role::Sample,
            ["refill", watched] => Role::Refill {
                watched: watched == "1",
            },
            _ => Role::Plain,
        }
    }
}

/// This process's.
pub(in crate::pipeline) fn role() -> Role {
    static ROLE_OF_THIS: OnceLock<Role> = OnceLock::new();
    *ROLE_OF_THIS.get_or_init(|| Role::parse(&std::env::var(ROLE).unwrap_or_default()))
}

// ---- The driver's files ------------------------------------------------------

/// What AMD's driver calls a program: the FNV-1a hash of its file name in UTF-16.
/// Its folder does not count, so every copy of the program has the same files.
fn program(name: &str) -> String {
    let hash = name
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .fold(0x811c_9dc5_u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
    format!("{hash:x}")
}

fn own_name() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.file_name()?.to_string_lossy().into_owned())
}

/// The files the driver has for a program of this name. What is in them is not read.
struct Files {
    folder: PathBuf,
    program: String,
}

impl Files {
    fn of(folder: &Path, name: &str) -> Files {
        Files {
            folder: folder.to_owned(),
            program: program(name),
        }
    }

    fn ours() -> Option<Files> {
        let local = std::env::var_os("LOCALAPPDATA")?;
        let folder = Path::new(&local).join("AMD").join("DxcCache");
        Some(Files::of(&folder, &own_name()?))
    }

    /// How many there are, and their bytes.
    fn held(&self) -> (usize, u64) {
        let is_one = |name: &str| {
            let name = name.to_ascii_lowercase();
            name.strip_prefix(&self.program)
                .is_some_and(|rest| rest.starts_with('.') && rest.ends_with(".parc"))
        };
        let Ok(folder) = std::fs::read_dir(&self.folder) else {
            return (0, 0);
        };
        folder
            .flatten()
            .filter(|file| file.file_name().to_str().is_some_and(is_one))
            // Asked of the file: a listing can have the old length of an open one.
            .filter_map(|file| std::fs::metadata(file.path()).ok())
            .fold((0, 0), |(files, bytes), one| (files + 1, bytes + one.len()))
    }
}

/// A creation that took the driver this long was a compile, as in
/// `super::super::make::refill`.
const SLOW: Duration = Duration::from_millis(40);
static COMPILED: AtomicU32 = AtomicU32::new(0);
/// Created from a blob, and slow of those.
static LOADED: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

/// The driver took `took` for a creation, `from_blob` or without one.
pub(in crate::pipeline) fn note(from_blob: bool, took: Duration) {
    let slow = took >= SLOW;
    COMPILED.fetch_add(slow.into(), Relaxed);
    if from_blob {
        LOADED[0].fetch_add(1, Relaxed);
        LOADED[1].fetch_add(slow.into(), Relaxed);
    }
}

/// Looks whether the driver keeps what this process has it compile.
pub(in crate::pipeline) struct Watch {
    files: Files,
    before: u64,
    /// Since when it had [`ENOUGH`] to keep.
    since: Option<Instant>,
}

/// So many compiles leave a trace: a few hundred are 16 MB.
const ENOUGH: u32 = 200;
/// The driver writes on a thread of its own, some time after.
const AFTER: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 30_000 });
const TRACE: u64 = 1 << 20;

impl Watch {
    /// For a process that is to look. Called before it has a device.
    pub(in crate::pipeline) fn begin() -> Option<Watch> {
        match role() {
            Role::Pass { watched: true, .. } | Role::Refill { watched: true } => {
                Some(Watch::on(Files::ours()?))
            }
            _ => None,
        }
    }

    fn on(files: Files) -> Watch {
        let before = files.held().1;
        Watch {
            files,
            before,
            since: None,
        }
    }

    /// Whether it keeps nothing. `None`: it cannot be said yet.
    fn keeps_nothing(&mut self, compiled: u32, now: Instant) -> Option<bool> {
        if compiled < ENOUGH {
            return None;
        }
        let since = *self.since.get_or_insert(now);
        if now.saturating_duration_since(since) < AFTER {
            return None;
        }
        // Without a file of that name nothing is known of this driver.
        let (files, bytes) = self.files.held();
        Some(files > 0 && bytes < self.before + TRACE)
    }

    /// Looks once it can be said, and ends this process if the driver keeps
    /// nothing of it. What is compiled by then is written and compiled once more.
    pub(in crate::pipeline) fn look(watch: &mut Option<Watch>) {
        let compiled = COMPILED.load(Relaxed);
        let Some(nothing) = watch
            .as_mut()
            .and_then(|watch| watch.keeps_nothing(compiled, Instant::now()))
        else {
            return;
        };
        *watch = None;
        if nothing {
            println!("precompile: the driver keeps nothing of this process, starting it again");
            super::super::blobs::end();
            ended(KEEPS_NOTHING);
        }
    }
}

/// Ends this process behind what it said last (`super::super::logged`).
fn leave(code: i32) -> ! {
    jaxe_core::logging::flush();
    std::process::exit(code)
}

/// Ends this process at once: there is nothing of the driver's to lose, and calls
/// into it still run.
fn ended(code: i32) -> ! {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    jaxe_core::logging::flush();
    // SAFETY: our own process.
    unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
    std::process::abort()
}

// ---- The sample --------------------------------------------------------------

const SAMPLE: usize = 96;

/// Whether the creation `key` is one of the sample out of `len`. `run` differs
/// between runs.
pub(in crate::pipeline) fn in_sample(key: &str, len: usize, run: u64) -> bool {
    let step = (len / SAMPLE).max(1) as u64;
    let number = key.get(..12).and_then(|k| u64::from_str_radix(k, 16).ok());
    number.is_some_and(|n| n % step == run % step)
}

/// What the sample says: the process ends with it.
pub(in crate::pipeline) fn say_sample(created: u64) -> ! {
    let [timed, slow] = LOADED.each_ref().map(|n| n.load(Relaxed));
    tracing::info!(
        created,
        timed,
        slow,
        "precompile check: a sample created from its blobs"
    );
    leave(verdict(created as usize, timed, slow))
}

fn verdict(created: usize, timed: usize, slow: usize) -> i32 {
    match super::super::make::driver_is_without(created, timed, slow) {
        None => UNKNOWN,
        Some(true) => WITHOUT,
        Some(false) => 0,
    }
}

// ---- The process that has the others do it -----------------------------------

/// What came of it, for the log.
#[derive(Default, Debug, PartialEq, Eq)]
struct Seen {
    /// Others of our name that still ran when the pass began.
    others: usize,
    restarts: u32,
    /// The sample behind the pass, and the one behind the refill.
    kept: Option<bool>,
    refilled: bool,
    kept_then: Option<bool>,
}

/// Has the pass done and looked after. Its exit code: that of the last pass, so what
/// comes of the driver's files never makes a complete pass a failure.
fn supervise(
    mut others: impl FnMut() -> usize,
    mut run: impl FnMut(Role) -> io::Result<i32>,
) -> io::Result<(i32, Seen)> {
    let mut seen = Seen {
        others: others(),
        ..Seen::default()
    };
    let began = SystemTime::now();
    // Beside another one it would be the same each time.
    let mut left = if seen.others == 0 { RESTARTS } else { 0 };
    let mut code = run(Role::Pass {
        again: None,
        watched: left > 0,
    })?;
    while code == KEEPS_NOTHING && left > 0 {
        left -= 1;
        seen.restarts += 1;
        code = run(Role::Pass {
            again: Some(began),
            watched: left > 0,
        })?;
    }
    let sample = |code: io::Result<i32>| match code {
        Ok(0) => Some(true),
        Ok(WITHOUT) => Some(false),
        // Too few, or it failed: nothing is known.
        _ => None,
    };
    if code != 0 {
        return Ok((code, seen));
    }
    seen.kept = sample(run(Role::Sample));
    // One that never kept anything keeps no more of this.
    let gave_up = left == 0;
    if seen.kept == Some(false) && !gave_up && others() == 0 {
        seen.refilled = true;
        let mut refill = run(Role::Refill { watched: true });
        if matches!(refill, Ok(KEEPS_NOTHING)) {
            seen.restarts += 1;
            refill = run(Role::Refill { watched: false });
        }
        if matches!(refill, Ok(0)) {
            seen.kept_then = sample(run(Role::Sample));
        }
    }
    Ok((code, seen))
}

/// The other programs of our name that run.
fn others_of(name: &str, all: impl IntoIterator<Item = (u32, String)>, own: u32) -> Vec<u32> {
    all.into_iter()
        .filter(|(id, of)| *id != own && of.eq_ignore_ascii_case(name))
        .map(|(id, _)| id)
        .collect()
}

fn processes() -> Vec<(u32, String)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    let mut found = Vec::new();
    // SAFETY: the snapshot is closed once, and the entry has its size as the calls need.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &raw mut entry) != 0;
        while more {
            let name = &entry.szExeFile;
            let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            found.push((entry.th32ProcessID, String::from_utf16_lossy(&name[..len])));
            more = Process32NextW(snapshot, &raw mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    found
}

/// Waits until `count` is 0, for `limit` at most. What it is then.
fn wait_for(limit: Duration, mut count: impl FnMut() -> usize) -> usize {
    let began = Instant::now();
    let mut said = false;
    loop {
        let left = count();
        if left == 0 || began.elapsed() >= limit {
            return left;
        }
        if !std::mem::replace(&mut said, true) {
            println!("precompile: waiting for another program of this name to end");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The processes started here end with this one, however it ends: whoever cancels
/// the pass ends only the process it knows.
struct Family(windows_sys::Win32::Foundation::HANDLE);

impl Family {
    fn new() -> io::Result<Family> {
        use windows_sys::Win32::System::JobObjects::*;
        // SAFETY: a job of our own, never closed: Windows does that when we end, and
        // ends what is in it.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut limit: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limit.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limit).cast(),
                size_of_val(&limit) as u32,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(Family(job))
        }
    }

    /// Runs `command` to its end.
    fn run(&self, command: &mut Command) -> io::Result<i32> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        let mut child = command.spawn()?;
        // SAFETY: both handles are open.
        if unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle()) } == 0 {
            let error = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok(child.wait()?.code().unwrap_or(1))
    }
}

/// Whether the card that a device would be made on is AMD's. Without making one.
fn amd_card() -> bool {
    use windows::Win32::Graphics::Dxgi::*;
    // SAFETY: plain questions to a factory of our own.
    unsafe {
        let factory = CreateDXGIFactory2::<IDXGIFactory6>(DXGI_CREATE_FACTORY_FLAGS(0));
        let Ok(factory) = factory else { return false };
        (0..)
            .map_while(|i| {
                factory
                    .EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                        i,
                        DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                    )
                    .ok()
            })
            .filter_map(|adapter| adapter.GetDesc1().ok())
            .find(|card| card.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
            .is_some_and(|card| card.VendorId == 0x1002)
    }
}

fn asked() -> bool {
    std::env::var("JAXE_PRECOMPILE_CHECK").is_ok_and(|v| v.trim() == "1") && role() == Role::Plain
}

/// Before the pass makes a device. With the switch the pass is done by others from
/// here, and this process ends behind it. Returns if it is to be done here.
pub(in crate::pipeline) fn take_over() {
    if !asked() {
        return;
    }
    let fits = !crate::host::on_wine() && amd_card();
    #[cfg(test)]
    let fits = fits || std::env::var_os("JAXE_TEST_CHECK_CARD").is_some();
    if !fits {
        tracing::info!("precompile check: not for this card (JAXE_PRECOMPILE_CHECK)");
        return;
    }
    let (Some(files), Some(name), Ok(exe)) = (Files::ours(), own_name(), std::env::current_exe())
    else {
        return;
    };
    let family = match Family::new() {
        Ok(family) => family,
        Err(error) => {
            tracing::warn!(%error, "precompile check: left out, no job for its processes");
            return;
        }
    };
    let command = |role: Role| {
        let mut command = Command::new(&exe);
        command
            .args(std::env::args_os().skip(1))
            .env(ROLE, role.text());
        command
    };
    let others = || {
        wait_for(OTHERS, || {
            others_of(&name, processes(), std::process::id()).len()
        })
    };
    if let Some(code) = have_it_done(&files, others, |role| family.run(&mut command(role))) {
        leave(code);
    }
}

/// [`supervise`] and its line in the log. `None` if no process could be started.
fn have_it_done(
    files: &Files,
    others: impl FnMut() -> usize,
    run: impl FnMut(Role) -> io::Result<i32>,
) -> Option<i32> {
    let began = Instant::now();
    let (files_before, before) = files.held();
    let (code, seen) = match supervise(others, run) {
        Ok(done) => done,
        Err(error) => {
            tracing::warn!(%error, "precompile check: left out, its process does not start");
            return None;
        }
    };
    let (files_after, after) = files.held();
    let said = |kept: Option<bool>| match kept {
        Some(true) => "kept",
        Some(false) => "not kept",
        None => "not known",
    };
    tracing::info!(
        code,
        seconds = began.elapsed().as_secs(),
        others_beside = seen.others,
        restarts = seen.restarts,
        driver_files = %format_args!("{files_before} -> {files_after}"),
        driver_files_mb = %format_args!("{} -> {}", before >> 20, after >> 20),
        after_the_pass = said(seen.kept),
        refilled = seen.refilled,
        after_the_refill = if seen.refilled { said(seen.kept_then) } else { "none" },
        "precompile check: what the driver kept of the prepared pipelines (JAXE_PRECOMPILE_CHECK)"
    );
    Some(code)
}

#[cfg(test)]
mod tests;
