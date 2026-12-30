//! Compiled host pipelines kept on disk, one cached blob each.
//!
//! Each host pipeline's own cache, `GetCachedBlob`, is kept in a file of
//! its own, named by a hash of all that its host description holds
//! ([`name`]: kind, root signature, the translated shaders' code, which
//! changes when a translation does, and the graphics state), and handed
//! back at creation as `D3D12_CACHED_PIPELINE_STATE`. A pipeline is
//! written once, when it is made, and nothing written is written again.
//!
//! The host's pipeline library, which this replaced, is written whole at
//! every save: 5.35 GB with the pipelines of earlier translations in it,
//! over 79 s under Proton, and a run that ended before a save did lost all
//! it had compiled (two runs compiled the same 2,500 one after
//! the other).
//!
//! - An entry is `blobs/<first two hex digits>/<the rest>` beside the
//!   library's file: a header of ours (a tag, the blob's length and a hash
//!   of it), then the host's blob. A file that is short, of another tag or
//!   whose hash does not match is counted as damaged and taken as absent.
//! - Entries are written once, by one writer thread below normal priority
//!   fed by a channel, to a temporary name and renamed when complete: a
//!   file under an entry's name is always whole. The one lock shared with
//!   creation is the map of blobs still queued, held for a lookup, an
//!   insert or a removal and never over a disk call. What the queue holds
//!   when the process is killed is lost and compiled again by the next run.
//! - The host refuses a blob of another adapter, driver or vkd3d-proton
//!   build (`D3D12_ERROR_ADAPTER_NOT_FOUND`, `D3D12_ERROR_DRIVER_VERSION_MISMATCH`,
//!   also for a blob it finds damaged) or of another description
//!   (`E_INVALIDARG`): vkd3d-proton's `d3d12_cached_pipeline_state_validate`.
//!   The pipeline is then created without it, the code counted, and the
//!   entry replaced.
//!   Under vkd3d-proton each such host has a folder of its own
//!   ([`vkd3d_host`]), so only a blob it finds damaged is refused there.
//! - Under vkd3d-proton a pipeline made without a library has a
//!   `VkPipelineCache` of its own, and its blob holds that cache's data and
//!   the pipeline's SPIR-V, while vkd3d-proton keeps no cache of its own
//!   ([`prepare_host`]); with its own cache a blob holds no driver data.
//! - The list of the title's creations (`created`) is appended to by the
//!   writer (at most every 20 s, from the sweep), and at the end.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

/// The cache's folder for pipelines: the entries in `blobs/` under it, the
/// lists of the title's creations (`super::created`) beside them.
static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Keeps compiled pipelines and the lists of the title's creations in
/// `dir` from now on.
pub fn use_pipeline_cache(dir: PathBuf) {
    let _ = DIR.set(dir);
}

/// The folder they are kept in, if any.
pub(crate) fn dir() -> Option<&'static PathBuf> {
    DIR.get()
}

/// The entries' folder: one of its own with the GPU capture library in
/// the process, which the host takes no other run's pipelines with
/// (`crate::pix`), and under vkd3d-proton one for each host the blobs are
/// made for ([`vkd3d_host`]).
fn entries() -> Option<PathBuf> {
    static ENTRIES: OnceLock<PathBuf> = OnceLock::new();
    let dir = DIR.get()?;
    if jaxe_shader::emit::legacy_gpu() {
        let mode = jaxe_shader::emit::compatibility();
        let barriers = if crate::barriers::legacy::enabled() { "legacy" } else { "enhanced" };
        return Some(dir.join(format!("blobs-compat-v1-{mode}-{barriers}")));
    }
    if jaxe_shader::emit::rdna1() {
        return Some(dir.join(format!("blobs-rdna1-v1-{}", jaxe_shader::emit::compatibility())));
    }
    if crate::barriers::legacy::enabled() {
        return Some(dir.join("blobs-polaris-v1"));
    }
    Some(
        ENTRIES
            .get_or_init(|| {
                if crate::pix::capturing() {
                    dir.join("blobs-pix")
                } else if let Some(host) = vkd3d_host() {
                    dir.join(format!("blobs-{host}"))
                } else {
                    dir.join("blobs")
                }
            })
            .clone(),
    )
}

/// Under vkd3d-proton, what it takes a cached blob by, as 16 hex digits:
/// a hash of the blob header's version, vendor and device, its build, its
/// shader interface key and the driver's cache UUID
/// (`struct vkd3d_pipeline_blob`, `d3d12_cached_pipeline_state_validate`:
/// a blob that differs in one of them is refused), read from the blob of
/// a pipeline of our own (`crate::indirect::own_pipeline`). `None` on
/// Windows, where a blob's layout is the driver's own, and if that
/// pipeline or its blob is not to be had.
///
/// The entries of each such host are in a folder of their own, so a run
/// of one neither is refused the other's nor writes its own over them:
/// the interface key differs by `VKD3D_CONFIG` (`fault`,
/// `descriptor_qa_checks`) and by the extensions left to vkd3d-proton
/// (`VKD3D_DISABLE_EXTENSIONS`), the UUID by driver version. In one folder,
/// 818 compute pipelines of one run were refused the blobs an earlier run
/// of another interface key had written under their names, and compiled
/// for 5 s each at the load.
fn vkd3d_host() -> Option<&'static str> {
    static HOST: OnceLock<Option<String>> = OnceLock::new();
    HOST.get_or_init(|| {
        if !jaxe_shader::emit::on_vkd3d() {
            return None;
        }
        let Some(pso) = crate::indirect::own_pipeline() else {
            tracing::warn!("pipeline blobs: no pipeline of ours to read the host from, the entries are in `blobs`");
            return None;
        };
        // SAFETY: a live pipeline; the header is copied out before the blob is let go.
        let header = unsafe { pso.GetCachedBlob() }.ok().and_then(|blob| {
            // SAFETY: the blob's own bytes, alive until it is released.
            let bytes =
                unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()) };
            // Version, vendor, device (12 bytes), a checksum of the
            // contents (4), then build, interface key and UUID (32).
            (bytes.len() >= 48).then(|| [&bytes[..12], &bytes[16..48]].concat())
        });
        let Some(header) = header else {
            tracing::warn!("pipeline blobs: no cached blob of our own pipeline to read the host from, the entries are in `blobs`");
            return None;
        };
        // FNV-1a, 64 bits.
        let hash = header.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        let word = |at: usize| u64::from_le_bytes(header[at..at + 8].try_into().unwrap_or_default());
        let host = format!("{hash:016x}");
        tracing::info!(
            folder = %format!("blobs-{host}"),
            build = %format!("{:x}", word(12)),
            interface_key = %format!("{:x}", word(20)),
            cache_uuid = %header[28..44].iter().map(|b| format!("{b:02x}")).collect::<String>(),
            "pipeline blobs: this host's entries (vkd3d-proton's build, its shader interface key and the driver's cache UUID)"
        );
        Some(host)
    })
    .as_deref()
}

/// Appends the title's creations the list on disk lacks
/// (`super::created::save`), and says so.
pub(crate) fn save_created() {
    super::wait_rank::save();
    super::opening::save_slow();
    match super::created::save() {
        Some(Ok((new, listed))) if new > 0 => {
            tracing::debug!(new, listed, "pipeline creations: listed for the next start")
        }
        Some(Err(e)) => {
            tracing::warn!(error = %e, "pipeline creations: the list for the next start is not saved")
        }
        _ => {}
    }
    super::warm::save_recent();
}

/// The option of vkd3d-proton's `VKD3D_CONFIG` that has it keep compiled
/// pipelines in the application's library.
const APP_CACHE: &str = "pipeline_library_app_cache";

/// Called before the host device is made: under Wine (vkd3d-proton), with
/// pipelines kept on disk, asks vkd3d-proton to keep no cache of its own,
/// so that a pipeline's cached blob holds what it is made from.
///
/// vkd3d-proton keeps a shader cache of its own (`vkd3d-proton.cache` in
/// the working folder) and then gives the application a library of names
/// only: it enforces `global_pipeline_cache` (`device_workarounds.c`,
/// "shader_cache is used, global_pipeline_cache is enforced"), with which
/// `CreatePipelineLibrary` stores neither the SPIR-V nor the driver's
/// compiled pipeline (`d3d12_device_CreatePipelineLibrary`). Its own cache
/// on an NVIDIA card holds shader module identifiers only (2,407 entries of
/// 200 bytes in one), which answer only while the driver's cache
/// still has the pipeline; else the DXIL is converted and compiled again.
/// Measured offline under Proton on the RTX 5090 with the driver's cache
/// off, 11 compute pipelines, made by one process and loaded by the next:
/// as before, a library of 1,816 bytes and every load as slow as a compile
/// (1.7-2.6 s for the 300 KB programs); with this option, 4.2 MB and each
/// load 1-23 ms. A pipeline made without a library then has a
/// `VkPipelineCache` of its own, and its cached blob holds that cache's
/// data and the pipeline's SPIR-V (`vkd3d_serialize_pipeline_state`).
/// vkd3d-proton reads `VKD3D_CONFIG` once, when the first
/// device is made, from this process's environment.
pub(crate) fn prepare_host() {
    if DIR.get().is_none() || !jaxe_shader::emit::on_vkd3d() {
        return;
    }
    let config = std::env::var("VKD3D_CONFIG").unwrap_or_default();
    if config.split([',', ';']).any(|o| o.trim() == APP_CACHE) {
        return;
    }
    let config = if config.trim().is_empty() {
        APP_CACHE.to_owned()
    } else {
        format!("{config},{APP_CACHE}")
    };
    // SAFETY: on Windows the standard library sets the variable under its
    // own lock with SetEnvironmentVariableW, which is safe to call while
    // other threads run; nothing holds a pointer into the environment.
    unsafe { std::env::set_var("VKD3D_CONFIG", &config) };
    tracing::info!(
        config,
        "vkd3d-proton: keeps compiled pipelines in their cached blobs, not in a cache of its own"
    );
}

/// Host pipelines made, and created from their blobs, since the start.
pub(crate) static MADE: AtomicU64 = AtomicU64::new(0);
pub(crate) static LOADED: AtomicU64 = AtomicU64::new(0);

/// The pipeline creations running now: thread, what (load, make), the
/// pipeline, and since when (`crate::host::now_us`).
static CALLS: Mutex<Vec<(u32, &'static str, String, u64)>> = Mutex::new(Vec::new());

thread_local! {
    /// The pipeline this thread is making (its shaders), for [`CALLS`].
    static LABEL: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

#[repr(C)]
#[derive(Default)]
struct SehFault {
    code: u32,
    access_kind: u32,
    address: u64,
    access_address: u64,
}

unsafe extern "C" {
    fn jaxe_seh_call(
        f: unsafe extern "C" fn(*mut std::ffi::c_void),
        ctx: *mut std::ffi::c_void,
        fault: *mut SehFault,
    ) -> i32;
}

/// Whether the host's `Create*PipelineState` runs under an SEH guard
/// (`JAXE_COMPILER_GUARD`: on or off; on AMD cards by default): a fault of the
/// driver's shader compiler while a pipeline is made (seen as amdxc64 access
/// violations) skips that pipeline, logged, instead of ending the game.
fn compiler_guard() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        match std::env::var("JAXE_COMPILER_GUARD")
            .ok()
            .as_deref()
            .map(str::trim)
        {
            Some("1" | "on" | "true") => true,
            Some("0" | "off" | "false") => false,
            _ => crate::host::host().is_some_and(|h| h.is_amd()),
        }
    })
}

/// The module and offset of `address` (`amdxc64.dll+0x861b9f`).
fn module_offset(address: usize) -> String {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    // SAFETY: a query of the module holding `address`; no reference taken.
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        )
    };
    if found == 0 {
        return format!("{address:#x}");
    }
    let mut path = [0u16; 260];
    // SAFETY: a loaded module and the buffer's length.
    let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) };
    let path = String::from_utf16_lossy(&path[..len as usize]);
    format!(
        "{}+{:#x}",
        path.rsplit('\\').next().unwrap_or(&path),
        address.saturating_sub(module as usize)
    )
}

/// Return None for a native fault so a cached load cannot trigger an
/// immediate retry through the same driver. Ordinary cache misses can retry.
fn guarded<F>(mode: &str, create: F) -> Option<windows::core::Result<ID3D12PipelineState>>
where
    F: FnOnce() -> windows::core::Result<ID3D12PipelineState>,
{
    if !compiler_guard() {
        return Some(create());
    }
    struct Ctx<F> {
        func: Option<F>,
        result: Option<windows::core::Result<ID3D12PipelineState>>,
    }
    unsafe extern "C" fn trampoline<F: FnOnce() -> windows::core::Result<ID3D12PipelineState>>(
        raw: *mut std::ffi::c_void,
    ) {
        // SAFETY: `raw` is the `Ctx<F>` on `guarded`'s stack, live for the call.
        let ctx = unsafe { &mut *raw.cast::<Ctx<F>>() };
        if let Some(func) = ctx.func.take() {
            ctx.result = Some(func());
        }
    }
    let mut ctx = Ctx {
        func: Some(create),
        result: None,
    };
    let mut fault = SehFault::default();
    // SAFETY: the trampoline runs inside the guard's frame, with `ctx` alive.
    let ok = unsafe { jaxe_seh_call(trampoline::<F>, (&raw mut ctx).cast(), &raw mut fault) };
    if ok != 0 {
        return ctx.result;
    }
    tracing::error!(
        mode,
        shaders = %label_now(),
        exception = %format_args!("{:#010x}", fault.code),
        at = %module_offset(fault.address as usize),
        access = %format_args!("{:#x}", fault.access_address),
        "host pipeline: the driver's shader compiler faulted; the pipeline is skipped (JAXE_COMPILER_GUARD)"
    );
    None
}

// A driver exception is different from a rejected cache entry. Retrying
// the same pipeline immediately after a fault defeats the guard.
pub(super) static COMPILER_FAILURES: AtomicU64 = AtomicU64::new(0);

fn compiler_fault() -> windows::core::Error {
    COMPILER_FAILURES.fetch_add(1, Relaxed);
    windows::core::Error::from(windows::Win32::Foundation::E_ABORT)
}

pub(super) fn fatal_error(code: windows::core::HRESULT) -> bool {
    use windows::Win32::Foundation::{E_ABORT, E_OUTOFMEMORY};
    device_failure(code) || matches!(code, E_ABORT | E_OUTOFMEMORY)
}

#[test]
fn normal_cache_rejection_can_retry_but_device_loss_cannot() {
    use windows::Win32::{Foundation::*, Graphics::Dxgi::*};
    assert!(!fatal_error(E_INVALIDARG));
    assert!(fatal_error(E_ABORT));
    assert!(fatal_error(E_OUTOFMEMORY));
    assert!(fatal_error(DXGI_ERROR_DEVICE_REMOVED));
    assert!(fatal_error(DXGI_ERROR_DEVICE_HUNG));
    assert!(fatal_error(DXGI_ERROR_DEVICE_RESET));
}

fn device_failure(code: windows::core::HRESULT) -> bool {
    use windows::Win32::Graphics::Dxgi::{
        DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
        DXGI_ERROR_DRIVER_INTERNAL_ERROR,
    };
    matches!(code, DXGI_ERROR_DEVICE_HUNG | DXGI_ERROR_DEVICE_REMOVED
        | DXGI_ERROR_DEVICE_RESET | DXGI_ERROR_DRIVER_INTERNAL_ERROR)
}

/// Names the pipeline this thread makes next: its shaders.
pub(crate) fn label(text: String) {
    LABEL.with(|l| *l.borrow_mut() = text);
}

/// The pipeline this thread is making ([`label`]).
fn label_now() -> String {
    LABEL.with(|l| l.borrow().clone())
}

/// The processor time this thread has had, as Windows counts it (in steps of
/// some 16 ms).
fn thread_cpu() -> Option<Duration> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let mut times = [FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    }; 4];
    let [began, ended, kernel, user] = &mut times;
    // SAFETY: the calling thread and four structures of our own.
    if unsafe { GetThreadTimes(GetCurrentThread(), began, ended, kernel, user) } == 0 {
        return None;
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some(Duration::from_nanos((ticks(times[2]) + ticks(times[3])) * 100))
}

/// From a blob a creation takes a few milliseconds.
const SLOW_LOAD: Duration = Duration::from_millis(100);

/// Says a creation from a blob that took as long as a compile, and on whom it
/// fell. Processor time near `took`: the driver compiled here, as its own cache
/// did not have what the blob refers to. Far less: this thread waited, for the
/// driver's lock or its cache file, for another driver thread or for a processor.
fn note_slow_load(kind: &str, blob: &[u8], packed: bool, took: Duration, cpu: Option<Duration>) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    const MOST: u64 = 64;
    if took < SLOW_LOAD || SAID.fetch_add(1, Relaxed) >= MOST {
        return;
    }
    let cpu = cpu.and_then(|before| Some(thread_cpu()?.saturating_sub(before)));
    let thread = std::thread::current();
    tracing::info!(
        ms = took.as_millis() as u64,
        cpu_ms = cpu.map(|cpu| cpu.as_millis() as u64),
        kind,
        blob_bytes = blob.len(),
        from_pack = packed,
        // Named by us, or a thread of the title.
        thread = thread.name().unwrap_or("title"),
        driver_calls_beside = CALLS.lock().unwrap_or_else(|e| e.into_inner()).len(),
        menu_held = super::make::holding_input(),
        frame = crate::frame::current(),
        in_world = crate::capture::first_world_frame().is_some(),
        shaders = %label_now(),
        "pipeline blobs: the blob was there and the driver took as long as for a compile (the first {MOST})"
    );
}

/// A creation of this thread, listed in [`CALLS`] until dropped.
struct Call(u32, u64, #[allow(dead_code)] jaxe_tracy::Zone);

fn call(what: &'static str, name: &str) -> Call {
    let (thread, since) = (crate::host::thread_id(), crate::host::now_us());
    let label = LABEL.with(|l| l.borrow().clone());
    let zone = jaxe_tracy::Zone::at(match what {
        "load" => jaxe_tracy::location!("pipeline: load"),
        _ => jaxe_tracy::location!("pipeline: create"),
    });
    zone.text(format_args!("{label}"));
    CALLS.lock().unwrap_or_else(|e| e.into_inner()).push((
        thread,
        what,
        format!("{name} {label}"),
        since,
    ));
    Call(thread, since, zone)
}

impl Drop for Call {
    fn drop(&mut self) {
        CALLS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|c| (c.0, c.3) != (self.0, self.1));
    }
}

/// How long the driver has had the creations that run now: the one that began first
/// and the one that began last.
pub(super) fn calls() -> Option<[Duration; 2]> {
    let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
    let since = |began: u64| Duration::from_micros(crate::host::now_us().saturating_sub(began));
    let (first, last) = (calls.iter().map(|c| c.3).min()?, calls.iter().map(|c| c.3).max()?);
    Some([since(first), since(last)])
}

#[test]
fn the_oldest_and_the_latest_driver_call_are_told_apart() {
    // (Other tests have some of their own beside these.)
    let first = call("make", "first");
    std::thread::sleep(Duration::from_millis(80));
    let second = std::thread::spawn(|| {
        let _call = call("make", "second");
        calls().unwrap()
    });
    let [oldest, latest] = second.join().unwrap();
    assert!(oldest >= Duration::from_millis(80) && latest < Duration::from_millis(80));
    assert!(CALLS.lock().unwrap().iter().any(|c| c.2.starts_with("first")));
    drop(first);
    assert!(!CALLS.lock().unwrap().iter().any(|c| c.2.starts_with("first")));
}

/// For the report when the host device is removed: the pipeline creations
/// running at that moment.
pub(crate) fn removal_note() -> String {
    use std::fmt::Write;
    let now = crate::host::now_us();
    let mut text = String::from("pipelines: ");
    let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
    if calls.is_empty() {
        text.push_str("no creation running");
    }
    for (i, (thread, what, name, since)) in calls.iter().enumerate() {
        let _ = write!(
            text,
            "{}{what} of {name} running for {:.1} ms on thread {thread}",
            if i == 0 { "" } else { ", " },
            now.saturating_sub(*since) as f64 / 1000.0
        );
    }
    text
}

/// A pipeline's name on disk: the hash of what its host
/// description holds.
pub(crate) fn name(kind: &str, root: &[u8], code: &[&[u8]], state: &str) -> String {
    let mut h = blake3::Hasher::new();
    for part in [kind.as_bytes(), root]
        .into_iter()
        .chain(code.iter().copied())
        .chain([state.as_bytes()])
    {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finalize().to_hex()[..32].to_owned()
}

/// The entry's file for the pipeline named `name` ([`name`], 32 hex
/// digits).
fn path_of(dir: &Path, name: &str) -> PathBuf {
    let split = name.len().min(2);
    dir.join(&name[..split]).join(&name[split..])
}

/// An entry's header: [`TAG`], the blob's length (u64, little-endian) and
/// the first 16 bytes of its blake3 hash; the blob follows.
const TAG: &[u8; 8] = b"VICBLOB1";
mod pack;
pub(super) mod repair;
const HEADER: usize = 8 + 8 + 16;

pub(super) fn header(blob: &[u8]) -> [u8; HEADER] {
    let mut header = [0u8; HEADER];
    header[..8].copy_from_slice(TAG);
    header[8..16].copy_from_slice(&(blob.len() as u64).to_le_bytes());
    header[16..].copy_from_slice(&blake3::hash(blob).as_bytes()[..16]);
    header
}

thread_local! {
    /// This thread makes a pipeline only for its blob ([`unless_on_disk`]),
    /// and whether [`pipeline`] passed one over because it had one.
    static WARMING: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
}

/// `make`'s result and whether it was passed over: with `warming`, a
/// graphics or mesh pipeline [`pipeline`] is asked for on this thread
/// meanwhile is not created if its entry is on disk or queued for the
/// writer ([`on_disk`]); `make` then sees the creation fail, and says
/// nothing of it ([`passed_over`]). For a pipeline made at the menu for
/// its blob alone (`super::make`): at a start after the first, every one.
pub(crate) fn unless_on_disk<T>(warming: bool, make: impl FnOnce() -> T) -> (T, bool) {
    WARMING.set((warming, false));
    let made = make();
    let (_, passed) = WARMING.replace((false, false));
    (made, passed)
}

/// Whether [`pipeline`] passed over the creation it was last asked for on
/// this thread ([`unless_on_disk`]): not a failure, and not to be tried
/// another way.
pub(crate) fn passed_over() -> bool {
    WARMING.get().1
}

/// Whether a pipeline that is made only for its entry `name` is passed over. Not
/// where the offline pass has the driver take what it did not keep
/// (`super::offline::check`).
fn passes_over(name: &str) -> bool {
    use super::offline::check::{Role, role};
    match role() {
        Role::Sample | Role::Refill { .. } => false,
        Role::Pass { again: Some(since), .. } => on_disk(name) && !written_since(name, since),
        Role::Plain | Role::Pass { .. } => on_disk(name),
    }
}

fn written_since(name: &str, since: std::time::SystemTime) -> bool {
    let file = entries().map(|dir| std::fs::metadata(path_of(&dir, name)));
    file.is_some_and(|file| file.and_then(|f| f.modified()).is_ok_and(|at| at >= since))
}

/// Whether the entry named `name` is queued for the writer or on disk at
/// its full header's length (a damaged one is found when it is read).
fn on_disk(name: &str) -> bool {
    if QUEUED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|q| q.contains_key(name))
    {
        return true;
    }
    let pack = packed(name);
    if pack.is_some_and(|(pack, name)| pack.has(&name)) {
        return true;
    }
    let there = entries().is_some_and(|dir| {
        std::fs::metadata(path_of(&dir, name)).is_ok_and(|m| m.len() > HEADER as u64)
    });
    if there && let Some((pack, name)) = pack {
        pack.missed(name);
    }
    there
}

/// How much memory the blobs kept in one file as well ([`pack`]) may take. `None`:
/// they are not.
fn pack_size() -> Option<pack::Size> {
    static SIZE: OnceLock<Option<pack::Size>> = OnceLock::new();
    DIR.get()?;
    *SIZE.get_or_init(|| pack::size(&std::env::var("JAXE_PIPELINE_PACK").ok()?))
}

/// The pack once it is read, or that there is none in this run.
static PACK: OnceLock<Option<pack::Store>> = OnceLock::new();
/// Asked for before the pack was read ([`packed`]).
static EARLY: Mutex<Vec<pack::Name>> = Mutex::new(Vec::new());

fn the_pack() -> Option<&'static pack::Store> {
    PACK.get()?.as_ref().filter(|pack| !pack.is_gone())
}

/// `available`: memory and what can still be reserved. The pack goes when the
/// engine also lets go of the heaps it keeps to spare (`crate::heaps::release_idle`).
fn pack_for(available: Option<(u64, u64)>) {
    let least = available.map(|(ram, commit)| ram.min(commit));
    if crate::host::ram_idle_ms(least, [0, 0, 1]) == 0 {
        return;
    }
    if let Some(pack) = the_pack() {
        // (Not in the line: that is not worked out when nobody listens.)
        let given_back = pack.let_go();
        tracing::info!(
            available_mb = least.map(|bytes| bytes >> 20),
            given_back_mb = given_back >> 20,
            "pipeline pack: memory is short, it is given back and the small files are used"
        );
    }
}

/// The pack and the name as it has it. `None` while it is being read, which the
/// first call begins, without one, and for a name that is none.
fn packed(name: &str) -> Option<(&'static pack::Store, pack::Name)> {
    pack_size()?;
    let name = pack::name_of(name)?;
    static BEGUN: std::sync::Once = std::sync::Once::new();
    BEGUN.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("jaxe-pipeline-pack".into())
            .spawn(|| {
                let _ = PACK.set(read_pack());
                early();
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "pipeline pack: no thread to read it, the small files are used");
            let _ = PACK.set(None);
        }
    });
    if PACK.get().is_none() {
        EARLY.lock().unwrap_or_else(|e| e.into_inner()).push(name);
        return None;
    }
    Some((the_pack()?, name))
}

fn read_pack() -> Option<pack::Store> {
    let blobs = entries()?;
    let host = crate::host::host();
    if host.is_none() && !cfg!(test) {
        return None;
    }
    let budget = pack::budget(pack_size()?, super::make::system_total_ram());
    if budget == 0 {
        tracing::info!(
            "pipeline pack: not used with less than 24 GB of memory (JAXE_PIPELINE_PACK=128 allows it 128 MB all the same)"
        );
        return None;
    }
    // The card, its driver, and the folder, which says how the blobs were made.
    let mut identity = blake3::Hasher::new();
    identity.update(b"jaxe pipeline pack 1\0");
    identity.update(blobs.file_name().unwrap_or_default().as_encoded_bytes());
    let card = host.map(|h| (h.adapter_ids(), h.driver_version()));
    identity.update(format!("\0{card:?}").as_bytes());
    let began = Instant::now();
    let store = pack::Store::open(&blobs, *identity.finalize().as_bytes(), budget);
    tracing::info!(
        blobs = store.entries(),
        mb = format_args!("{:.1}", store.bytes() as f64 / 1e6),
        most_mb = budget >> 20,
        ms = began.elapsed().as_millis() as u64,
        "pipeline pack: read into memory, a late pipeline opens no file for its blob (JAXE_PIPELINE_PACK)"
    );
    Some(store)
}

/// Marks what was asked for before the pack was there.
fn early() {
    let names = std::mem::take(&mut *EARLY.lock().unwrap_or_else(|e| e.into_inner()));
    let Some(store) = the_pack() else { return };
    for name in names {
        if !store.has(&name) {
            store.missed(name);
        }
    }
}

/// Leaves out of the pack what no pipeline asked for, and copies the small files
/// that it lacks, until `stop`: `offline` with eight threads and into the room that
/// was made, else with this one, behind everything else. For when the listed
/// pipelines were asked for.
fn complete_pack(offline: bool, stop: impl Fn() -> bool + Sync) {
    let Some(store) = the_pack() else { return };
    early();
    let began = Instant::now();
    let missing = store.missing();
    let left_out = store.tidy(&stop);
    // (In play that would be twice the memory. The next start has the room.)
    let again = (offline && left_out.as_ref().is_ok_and(|&bytes| bytes > 0))
        .then(|| Some(store.again(&entries()?)))
        .flatten();
    let store = again.as_ref().unwrap_or(store);
    if !offline {
        // SAFETY: a plain call on our own thread, which ends in this mode.
        unsafe {
            use windows::Win32::System::Threading::*;
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
    }
    let taken = store.collect(
        if offline { 8 } else { 1 },
        |name| match read_file(&blake3::Hash::from_bytes(double(name)).to_hex()[..32]) {
            Found::Blob(blob) => Some(blob),
            Found::Absent | Found::Damaged => None,
        },
        stop,
    );
    tracing::info!(
        missing,
        taken,
        left_out_mb = ?left_out.as_ref().map(|bytes| bytes >> 20),
        blobs = store.entries(),
        mb = format_args!("{:.1}", store.bytes() as f64 / 1e6),
        no_room = store.counts.over.load(Relaxed),
        ms = began.elapsed().as_millis() as u64,
        "pipeline pack: small files copied into it"
    );
}

/// `name` in the first half of a hash, for its hex digits.
fn double(name: &pack::Name) -> [u8; 32] {
    let mut both = [0; 32];
    both[..16].copy_from_slice(name);
    both
}

/// Called while the title has its input and nothing is queued: completes the pack
/// once, on a thread of its own, unless and until the world is there.
pub(super) fn pack_idle() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if the_pack().is_none() {
        return;
    }
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("jaxe-pipeline-pack".into())
            .spawn(|| {
                complete_pack(false, || {
                    ENDING.load(Relaxed) || crate::capture::first_world_frame().is_some()
                });
            });
    });
}

/// What [`read`] found for a pipeline.
enum Found {
    /// The host's blob.
    Blob(Arc<[u8]>),
    /// No entry.
    Absent,
    /// An entry that is short, of another tag or whose hash does not match.
    Damaged,
}

/// The entry named `name`: still in the writer's queue, in the pack, or on disk;
/// and whether it is from the pack, which the host may have to be asked twice for.
fn read(name: &str) -> (Found, bool) {
    if let Some(blob) = QUEUED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|q| q.get(name))
    {
        return (Found::Blob(blob.clone()), false);
    }
    let pack = packed(name);
    if let Some((store, key)) = pack {
        let _check = at(Phase::Check);
        if let Some(blob) = store.get(&key) {
            return (Found::Blob(blob), true);
        }
    }
    let found = read_file(name);
    if let Found::Blob(blob) = &found
        && let Some((_, key)) = pack
        && pack::takes(blob)
    {
        send(Job::Pack(key, blob.clone()));
    }
    (found, false)
}

/// The entry named `name` on disk, its check looked at.
fn read_file(name: &str) -> Found {
    let Some(dir) = entries() else {
        return Found::Absent;
    };
    let _zone = jaxe_tracy::zone!("pipeline blob: read");
    let began = Instant::now();
    let bytes = {
        let _disk = at(Phase::Read);
        std::fs::read(path_of(&dir, name))
    };
    let checking = at(Phase::Check);
    let found = match bytes {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Found::Absent,
        Err(_) => Found::Damaged,
        Ok(bytes) => {
            let whole = bytes.len() >= HEADER
                && &bytes[..8] == TAG
                && u64::from_le_bytes(bytes[8..16].try_into().unwrap_or_default())
                    == (bytes.len() - HEADER) as u64
                && bytes[16..HEADER] == blake3::hash(&bytes[HEADER..]).as_bytes()[..16];
            if whole {
                Found::Blob(Arc::from(&bytes[HEADER..]))
            } else {
                Found::Damaged
            }
        }
    };
    drop(checking);
    COUNTS.read.add(began.elapsed());
    found
}

/// A time measured many times: how many, the total and the longest, in
/// microseconds.
struct Timed([AtomicU64; 3]);

impl Timed {
    const fn new() -> Timed {
        Timed([const { AtomicU64::new(0) }; 3])
    }

    fn add(&self, took: Duration) {
        let us = took.as_micros() as u64;
        self.0[0].fetch_add(1, Relaxed);
        self.0[1].fetch_add(us, Relaxed);
        self.0[2].fetch_max(us, Relaxed);
    }

    fn n(&self) -> u64 {
        self.0[0].load(Relaxed)
    }

    /// "<n> in <total> ms, longest <longest> ms".
    fn text(&self) -> String {
        let ms = |i: usize| self.0[i].load(Relaxed) as f64 / 1e3;
        format!("{} in {:.1} ms, longest {:.1} ms", self.n(), ms(1), ms(2))
    }
}

/// The kinds of pipeline [`pipeline`] is given.
const KINDS: [&str; 3] = ["compute", "graphics", "mesh"];

/// A blob does not necessarily contain the driver's compiled program: after a
/// driver-cache reset, loading it can take as long as compiling the pipeline.
static DRIVER_CACHE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static DRIVER_SAMPLES: Mutex<(usize, Duration)> = Mutex::new((0, Duration::ZERO));
const DRIVER_SAMPLES_JUDGED: usize = 256;
const DRIVER_COLD_FROM: Duration = Duration::from_millis(20);

pub(crate) fn driver_cache_maybe_cold() -> bool {
    DRIVER_CACHE.load(Relaxed) != 1
}

fn driver_cold_for(mean: Duration) -> bool {
    mean >= DRIVER_COLD_FROM
}

fn note_driver_load(kind: &str, driver: Duration) {
    if kind != "compute" || DRIVER_CACHE.load(Relaxed) != 0 {
        return;
    }
    let mut samples = DRIVER_SAMPLES.lock().unwrap_or_else(|e| e.into_inner());
    if DRIVER_CACHE.load(Relaxed) != 0 {
        return;
    }
    samples.0 += 1;
    samples.1 += driver;
    if samples.0 < DRIVER_SAMPLES_JUDGED {
        return;
    }
    let mean = samples.1 / samples.0 as u32;
    let cold = driver_cold_for(mean);
    DRIVER_CACHE.store(if cold { 2 } else { 1 }, Relaxed);
    tracing::info!(
        mean_ms = format_args!("{:.1}", mean.as_secs_f64() * 1e3),
        samples = samples.0,
        cold,
        "pipeline blobs: the driver's own pipeline cache judged from the first compute pipelines created from their blobs"
    );
    drop(samples);
    // What the runtime itself saw, beside that guess.
    crate::cardcaps::driver_cache("as it is judged");
}

struct Counts {
    /// Pipelines whose entry was not on disk, was damaged, or was refused
    /// by the host (and created without it).
    absent: AtomicU64,
    damaged: AtomicU64,
    /// Entries written, and their bytes (header included); writes that
    /// failed; `GetCachedBlob` calls that failed.
    written: AtomicU64,
    written_bytes: AtomicU64,
    write_failed: AtomicU64,
    blob_failed: AtomicU64,
    /// Entries in the writer's queue now, and the most at once.
    queue: AtomicU64,
    queue_peak: AtomicU64,
    write: Timed,
    get_blob: Timed,
    read: Timed,
    /// Creation by kind ([`KINDS`]): with a blob (accepted), and without.
    with_blob: [Timed; 3],
    without: [Timed; 3],
    /// The bytes of the blobs pipelines were created with, by kind: what a
    /// pipeline kept alive holds on the host's side is about its blob.
    blob_bytes: [AtomicU64; 3],
}

static COUNTS: Counts = Counts {
    absent: AtomicU64::new(0),
    damaged: AtomicU64::new(0),
    written: AtomicU64::new(0),
    written_bytes: AtomicU64::new(0),
    write_failed: AtomicU64::new(0),
    blob_failed: AtomicU64::new(0),
    queue: AtomicU64::new(0),
    queue_peak: AtomicU64::new(0),
    write: Timed::new(),
    get_blob: Timed::new(),
    read: Timed::new(),
    with_blob: [const { Timed::new() }; 3],
    without: [const { Timed::new() }; 3],
    blob_bytes: [const { AtomicU64::new(0) }; 3],
};

/// Blobs the host refused at creation, by result code.
static REFUSED: Mutex<BTreeMap<i32, u64>> = Mutex::new(BTreeMap::new());

/// Blobs of the pack that the host took.
static TAKEN_FROM_PACK: AtomicU64 = AtomicU64::new(0);

/// Pipelines not created because their entry was there ([`unless_on_disk`]).
pub(crate) static PASSED_OVER: AtomicU64 = AtomicU64::new(0);

/// Blobs handed to the writer and not on disk yet, by name: a second
/// pipeline of the same name meanwhile is given this one.
static QUEUED: Mutex<Option<HashMap<String, Arc<[u8]>>>> = Mutex::new(None);

/// How a pipeline came to be ([`take_built`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Built {
    /// Not said: nothing was created.
    Unknown,
    /// By the driver from its blob.
    Loaded,
    /// By the driver from its blob, which the pack had ([`pack`]).
    Packed,
    /// By the driver, as there was none for it or for a part of it.
    Compiled,
    /// By the driver, as its blob was damaged or the host refused it.
    Replaced,
}

thread_local! {
    /// What this thread created since the last [`take_built`], and since the last
    /// [`take_driver`] the driver's time for it.
    static BUILT: std::cell::Cell<Built> = const { std::cell::Cell::new(Built::Unknown) };
    static DRIVER: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

/// What the making of a pipeline is timed in ([`at`]). Not in there: root
/// signatures' own text, names and the bindings' plans, which are ours.
#[derive(Clone, Copy)]
pub(super) enum Phase {
    /// The shaders' translation, or their reading from the translation cache.
    Translation,
    /// Waiting for one of the driver's calls (`compile::driver`).
    Gate,
    /// The driver's root signature.
    Root,
    /// The blob from the disk, then the check of its hash.
    Read,
    Check,
    /// The driver's pipeline.
    Driver,
}
/// Microseconds by [`Phase`].
pub(super) type Phases = [u32; 6];
pub(super) const PHASES: [&str; 6] = ["translation", "gate", "root", "read", "check", "driver"];

thread_local! {
    static SPENT: std::cell::Cell<Phases> = const { std::cell::Cell::new([0; 6]) };
}

/// This thread is at `phase` until the answer is dropped, whatever comes of it.
pub(super) fn at(phase: Phase) -> impl Drop {
    struct At(Phase, Instant);
    impl Drop for At {
        fn drop(&mut self) {
            let us = u32::try_from(self.1.elapsed().as_micros()).unwrap_or(u32::MAX);
            let mut all = SPENT.get();
            all[self.0 as usize] = all[self.0 as usize].saturating_add(us);
            SPENT.set(all);
        }
    }
    At(phase, Instant::now())
}

/// This thread's phases since the last call.
pub(super) fn take_spent() -> Phases {
    SPENT.replace([0; 6])
}

/// A turn at the driver, and the wait for it timed.
pub(super) fn turn() -> super::compile::Permit<'static> {
    let _waiting = at(Phase::Gate);
    super::compile::driver()
}

pub(super) fn take_built() -> Built {
    BUILT.replace(Built::Unknown)
}

pub(super) fn take_driver() -> Duration {
    DRIVER.replace(Duration::ZERO)
}

/// The pipeline named `name`, of `kind`: by `create` with its cached blob
/// if there is one, else (or if the host refuses it) by `create(None)`,
/// its blob then queued for the writer. Returned at once in every case.
pub(crate) fn pipeline(
    name: &str,
    kind: &str,
    create: impl Fn(Option<&[u8]>) -> windows::core::Result<ID3D12PipelineState>,
) -> windows::core::Result<ID3D12PipelineState> {
    // (`super::make` warms a compute pipeline only when the lazy preload left it out.)
    if WARMING.get().0 && passes_over(name) {
        WARMING.set((true, true));
        PASSED_OVER.fetch_add(1, Relaxed);
        return Err(windows::core::Error::from(
            windows::Win32::Foundation::E_ABORT,
        ));
    }
    let kind_name = kind;
    let kind = KINDS
        .iter()
        .position(|&k| k == kind)
        .unwrap_or(KINDS.len() - 1);
    let began = Instant::now();
    let mut source = read(name);
    let (found, replace) = loop {
        let (blob, from_pack) = match source {
            (Found::Blob(blob), from_pack) => (blob, from_pack),
            (Found::Absent, _) => {
                COUNTS.absent.fetch_add(1, Relaxed);
                break ("no blob".to_owned(), false);
            }
            (Found::Damaged, _) => {
                COUNTS.damaged.fetch_add(1, Relaxed);
                break ("its blob damaged".to_owned(), true);
            }
        };
        let permit = turn();
        let cpu = thread_cpu();
        let created = Instant::now();
        let made = {
            let _call = call("load", name);
            let _driver = at(Phase::Driver);
            guarded("load", || create(Some(&blob))).ok_or_else(compiler_fault)?
        };
        drop(permit);
        note_slow_load(kind_name, &blob, from_pack, created.elapsed(), cpu);
        match made {
            Ok(pso) => {
                let driver = created.elapsed();
                COUNTS.with_blob[kind].add(driver);
                note_driver_load(kind_name, driver);
                super::offline::check::note(true, driver);
                COUNTS.blob_bytes[kind].fetch_add(blob.len() as u64, Relaxed);
                LOADED.fetch_add(1, Relaxed);
                if from_pack {
                    TAKEN_FROM_PACK.fetch_add(1, Relaxed);
                }
                if BUILT.get() == Built::Unknown {
                    BUILT.set(if from_pack { Built::Packed } else { Built::Loaded });
                }
                DRIVER.set(DRIVER.get() + driver);
                crate::host::trail(|| {
                    format!(
                        "pipeline blobs: created {} from its blob in {:.1} ms",
                        label_now(),
                        began.elapsed().as_secs_f64() * 1e3
                    )
                });
                return Ok(pso);
            }
            Err(e) if fatal_error(e.code()) => {
                crate::oom::note(e.code());
                COMPILER_FAILURES.fetch_add(1, Relaxed);
                return Err(e);
            }
            Err(e) => {
                if from_pack && let Some((pack, key)) = packed(name) {
                    // The small file can be newer than the copy.
                    pack.refuse(&key);
                    pack.judge(TAKEN_FROM_PACK.load(Relaxed));
                    let file = read_file(name);
                    if matches!(&file, Found::Blob(own) if **own != *blob) {
                        source = (file, false);
                        continue;
                    }
                }
                let first = {
                    let mut refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
                    let first = refused.is_empty();
                    *refused.entry(e.code().0).or_default() += 1;
                    first
                };
                if first {
                    tracing::debug!(
                        error = %e,
                        "pipeline blobs: the host refused a cached blob (another driver, adapter or vkd3d-proton \
                         build, or a damaged blob), the pipeline is made without it and its entry replaced; the \
                         counts line has them by code"
                    );
                }
                break (format!("its blob refused: {e}"), true);
            }
        }
    };
    let permit = turn();
    let created = Instant::now();
    let pso = {
        let _call = call("make", name);
        let _driver = at(Phase::Driver);
        guarded("make", || create(None)).ok_or_else(compiler_fault)?.inspect_err(|e| {
            crate::oom::note(e.code());
            if fatal_error(e.code()) {
                COMPILER_FAILURES.fetch_add(1, Relaxed);
            }
        })?
    };
    drop(permit);
    let driver = created.elapsed();
    COUNTS.without[kind].add(driver);
    super::offline::check::note(false, driver);
    DRIVER.set(DRIVER.get() + driver);
    MADE.fetch_add(1, Relaxed);
    BUILT.set(if replace { Built::Replaced } else { Built::Compiled });
    crate::host::trail(|| {
        format!(
            "pipeline blobs: made {} in {:.1} ms ({found})",
            label_now(),
            began.elapsed().as_secs_f64() * 1e3
        )
    });
    if DIR.get().is_none() {
        return Ok(pso);
    }
    let asked = Instant::now();
    let getting = jaxe_tracy::zone!("pipeline blob: get from the host");
    // SAFETY: a live pipeline; the blob is copied out before it is let go.
    let blob = unsafe { pso.GetCachedBlob() }.map(|blob| {
        // SAFETY: the blob's own bytes, alive until it is released.
        let bytes = unsafe {
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
        };
        Arc::<[u8]>::from(bytes)
    });
    drop(getting);
    COUNTS.get_blob.add(asked.elapsed());
    match blob {
        Ok(blob) if !blob.is_empty() => queue(name, blob, replace),
        Ok(_) => {
            COUNTS.blob_failed.fetch_add(1, Relaxed);
        }
        Err(e) => {
            if COUNTS.blob_failed.fetch_add(1, Relaxed) == 0 {
                tracing::warn!(error = %e, "pipeline blobs: the host gave none for a pipeline, it is compiled again by the next run");
            }
        }
    }
    Ok(pso)
}

static TRIM_PENDING: AtomicBool = AtomicBool::new(false);

/// What the writer is given.
enum Job {
    /// An entry: written unless one is there already, or over it
    /// (`replace`: the one there was refused or damaged).
    Entry {
        name: String,
        blob: Arc<[u8]>,
        replace: bool,
    },
    /// The list of the title's creations, and the counts' line after it.
    Created,
    /// Only the small priority lists, without rebuilding the creation cache.
    Waits,
    /// Release empty spare D3D12 buffer heaps that exceeded their idle timeout.
    TrimIdleHeaps,
    /// A small file's blob, read because the pack has it not.
    Pack(pack::Name, Arc<[u8]>),
}

static WAITS_PENDING: AtomicBool = AtomicBool::new(false);

/// A prolonged wait must not pile up jobs behind a busy cache writer.
pub(super) fn save_waits_soon() {
    if dir().is_some()
        && !ENDING.load(Relaxed)
        && !WAITS_PENDING.swap(true, Relaxed)
        && !send(Job::Waits)
    {
        WAITS_PENDING.store(false, Relaxed);
    }
}

/// Hands `blob` to the writer.
fn queue(name: &str, blob: Arc<[u8]>, replace: bool) {
    QUEUED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(name.to_owned(), blob.clone());
    COUNTS
        .queue_peak
        .fetch_max(COUNTS.queue.fetch_add(1, Relaxed) + 1, Relaxed);
    if !send(Job::Entry {
        name: name.to_owned(),
        blob,
        replace,
    }) {
        if !ENDING.load(Relaxed) {
            COUNTS.write_failed.fetch_add(1, Relaxed);
        }
        forget(name);
    }
}

/// The entry named `name` is no longer in the queue.
fn forget(name: &str) {
    if let Some(queued) = QUEUED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        queued.remove(name);
    }
    COUNTS.queue.fetch_sub(1, std::sync::atomic::Ordering::Release);
}

/// Sends `job` to the writer, started on first use; whether it went.
fn send(job: Job) -> bool {
    // Ending: no new entries ([`end`]); their pipelines are made again by the next run.
    if ENDING.load(Relaxed) && matches!(job, Job::Entry { .. } | Job::Pack(..)) {
        return false;
    }
    static WRITER: OnceLock<Option<Mutex<Sender<Job>>>> = OnceLock::new();
    let writer = WRITER.get_or_init(|| {
        let (sender, jobs) = channel::<Job>();
        let spawned = std::thread::Builder::new().name("jaxe-pipeline-blobs".into()).spawn(move || {
            // At normal priority: at below normal it starved while every core compiled, its queue grew to
            // thousands, and a crash lost them all. A write is cheap next to a compile.
            let mut raised = false;
            for job in jobs {
                // At the end ([`end`]) the writer runs at normal priority: what it still holds is otherwise lost.
                if !raised && ENDING.load(Relaxed) {
                    raised = true;
                    // SAFETY: a plain call on our own thread.
                    unsafe {
                        use windows::Win32::System::Threading::*;
                        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
                    }
                }
                match job {
                    Job::Entry { name, blob, replace } => {
                        // The pack is a copy, so the small file is first. Only then
                        // is the entry no longer in the queue.
                        if write(&name, &blob, replace)
                            && let Some((pack, name)) = packed(&name)
                        {
                            pack.add(&name, &blob);
                        }
                        forget(&name);
                    }
                    Job::Pack(name, blob) => {
                        if let Some(pack) = the_pack() {
                            pack.add(&name, &blob);
                        }
                    }
                    Job::Created => {
                        save_created();
                        say("a save of the list");
                        super::late::say(false);
                    }
                    Job::Waits => {
                        super::wait_rank::save();
                        super::opening::save_slow();
                        WAITS_PENDING.store(false, Relaxed);
                    }
                    Job::TrimIdleHeaps => {
                        let now = crate::host::now_ms();
                        let available = crate::host::memory_headroom();
                        crate::heaps::release_idle(now, available);
                        pack_for(available);
                        TRIM_PENDING.store(false, Relaxed);
                    }
                }
            }
        });
        match spawned {
            Ok(_) => Some(Mutex::new(sender)),
            Err(e) => {
                tracing::warn!(error = %e, "pipeline blobs: no thread to write them, pipelines are not kept");
                None
            }
        }
    });
    writer.as_ref().is_some_and(|sender| {
        sender
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(job)
            .is_ok()
    })
}

/// Writes the entry named `name` (the writer's thread): to a temporary
/// name beside it, renamed over it when whole. Whether it is there then.
fn write(name: &str, blob: &[u8], replace: bool) -> bool {
    let Some(dir) = entries() else { return false };
    let _zone = jaxe_tracy::zone!("pipeline blob: write");
    let path = path_of(&dir, name);
    if !replace && path.is_file() {
        return true;
    }
    let began = Instant::now();
    let tmp = path.with_extension("tmp");
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            use std::io::Write;
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(&header(blob))?;
            file.write_all(blob)
        })
        .and_then(|()| std::fs::rename(&tmp, &path));
    COUNTS.write.add(began.elapsed());
    match written {
        Ok(()) => {
            COUNTS.written.fetch_add(1, Relaxed);
            COUNTS
                .written_bytes
                .fetch_add((HEADER + blob.len()) as u64, Relaxed);
            true
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            if COUNTS.write_failed.fetch_add(1, Relaxed) == 0 {
                tracing::warn!(error = %e, path = %path.display(), "pipeline blobs: an entry was not written");
            }
            false
        }
    }
}

/// Called once a second by the host's sweep: at most
/// every 20 s, when the title created pipelines the list lacks or
/// entries were written since the last time, the writer appends to the
/// list and says the counts.
pub(crate) fn save_soon() {
    static LAST: AtomicU64 = AtomicU64::new(0);
    static WRITTEN: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    // Host sweeps once per second; coalesce so at most one trim job is queued.
    if (crate::heaps::may_have_spare() || the_pack().is_some())
        && !TRIM_PENDING.swap(true, Relaxed)
        && !send(Job::TrimIdleHeaps)
    {
        TRIM_PENDING.store(false, Relaxed);
    }
    if now < LAST.load(Relaxed) + 20_000 {
        return;
    }
    let written = COUNTS.written.load(Relaxed);
    if !super::created::waiting()
        && !super::warm::recent_waiting()
        && !super::wait_rank::waiting()
        && !super::opening::slow_waiting()
        && WRITTEN.load(Relaxed) == written
    {
        return;
    }
    LAST.store(now, Relaxed);
    WRITTEN.store(written, Relaxed);
    send(Job::Created);
}

/// Set at the end: the writer goes to normal priority.
static ENDING: AtomicBool = AtomicBool::new(false);

/// Keep the existing 15 s shutdown limit and 3 s inactivity timeout in play.
pub(crate) fn end() {
    crate::indirect::asked::say_at_the_end();
    drain_writer(false);
    super::late::say(true);
}

/// Offline, allow a busy writer to finish. A large rebuild can still have
/// thousands of pending writes when the last pipeline job completes.
pub(super) fn finish_precompile() -> Result<(), String> {
    let left = drain_writer(true);
    let failed = COUNTS.write_failed.load(Relaxed);
    if left != 0 || failed != 0 {
        return Err(format!("pipeline cache incomplete ({left} pending, {failed} failed writes)"));
    }
    pack_offline();
    Ok(())
}

/// Completes the pack at the end of an offline preparation. The small files are
/// complete by then, so nothing here makes the preparation a failure.
fn pack_offline() {
    if the_pack().is_none() {
        return;
    }
    std::thread::scope(|scope| {
        let work = scope.spawn(|| complete_pack(true, || false));
        let mut said = Instant::now();
        while !work.is_finished() {
            std::thread::sleep(Duration::from_millis(20));
            if said.elapsed() >= Duration::from_secs(1) {
                said = Instant::now();
                println!("precompile: packing the pipeline cache");
            }
        }
    });
}

fn drain_writer(offline: bool) -> u64 {
    use std::sync::atomic::Ordering::Acquire;
    ENDING.store(true, Relaxed);
    let began = Instant::now();
    let at_start = COUNTS.queue.load(Acquire);
    let mut left = at_start;
    let mut last_move = began;
    let mut report = began;
    let stall = Duration::from_secs(if offline { 60 } else { 3 });
    while left > 0 && (offline || began.elapsed() < Duration::from_secs(15)) {
        if offline && Instant::now() >= report {
            println!("precompile: saving pipeline cache ({left} entries remaining)");
            report = Instant::now() + Duration::from_secs(1);
        }
        std::thread::sleep(Duration::from_millis(20));
        let previous = left;
        left = COUNTS.queue.load(Acquire);
        if left < previous {
            last_move = Instant::now();
        } else if last_move.elapsed() > stall {
            break;
        }
    }
    tracing::info!(
        queued_at_the_end = at_start,
        left,
        ms = began.elapsed().as_millis() as u64,
        "pipeline blobs: finished waiting for the writer"
    );
    say("the end");
    crate::cardcaps::driver_cache("the end");
    left
}

/// The counts' line, said `at` a save of the list, the end, or the
/// diagnostics report.
pub(crate) fn say(at: &str) {
    let refused = {
        let refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
        let n: u64 = refused.values().sum();
        let codes: Vec<String> = refused
            .iter()
            .map(|(code, n)| format!("{n} with {:#x}", *code as u32))
            .collect();
        if codes.is_empty() {
            "0".to_owned()
        } else {
            format!("{n} ({})", codes.join(", "))
        }
    };
    let by_kind = |timed: &[Timed; 3]| {
        KINDS
            .iter()
            .zip(timed)
            .map(|(kind, t)| format!("{kind} {}", t.text()))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let blob_mb = KINDS
        .iter()
        .zip(&COUNTS.blob_bytes)
        .map(|(kind, b)| format!("{kind} {:.0}", b.load(Relaxed) as f64 / 1e6))
        .collect::<Vec<_>>()
        .join("; ");
    let loaded: u64 = COUNTS.with_blob.iter().map(Timed::n).sum();
    let made: u64 = COUNTS.without.iter().map(Timed::n).sum();
    // At info level: the run's log has info lines, and this is the one line
    // that says what the driver's own compile of a pipeline costs (the count,
    // the total and the longest, by kind), which is the number that says
    // whether the queue or the driver is the bottleneck.
    if let Some(Some(pack)) = PACK.get() {
        let count = |n: &AtomicU64| n.load(Relaxed);
        tracing::info!(
            at,
            given = count(&pack.counts.given),
            damaged = count(&pack.counts.damaged),
            refused = count(&pack.counts.refused),
            added = count(&pack.counts.added),
            no_room = count(&pack.counts.over),
            blobs = pack.entries(),
            mb = format_args!("{:.1}", pack.bytes() as f64 / 1e6),
            given_back = pack.is_gone(),
            "pipeline pack since the start: blobs it gave in place of a small file, and what became of it"
        );
    }
    tracing::info!(
        at,
        loaded_with_blob = loaded,
        made_without = made,
        no_entry = COUNTS.absent.load(Relaxed),
        damaged = COUNTS.damaged.load(Relaxed),
        refused = %refused,
        written = COUNTS.written.load(Relaxed),
        written_mb = format_args!("{:.1}", COUNTS.written_bytes.load(Relaxed) as f64 / 1e6),
        write_failed = COUNTS.write_failed.load(Relaxed),
        no_blob_from_host = COUNTS.blob_failed.load(Relaxed),
        queue_now = COUNTS.queue.load(Relaxed),
        queue_peak = COUNTS.queue_peak.load(Relaxed),
        writes = %COUNTS.write.text(),
        get_cached_blob = %COUNTS.get_blob.text(),
        reads = %COUNTS.read.text(),
        create_with_blob = %by_kind(&COUNTS.with_blob),
        create_without = %by_kind(&COUNTS.without),
        blob_mb = %blob_mb,
        "pipeline blobs since the start: pipelines created with their blob and made without one (no entry \
         on disk, a damaged entry, or a blob the host refused, by result code), entries written by the writer \
         thread and their MB, its queue now and at most, and the times: writes, GetCachedBlob, reads, creation \
         with a blob and without by kind, and the MB of the blobs created with by kind"
    );
}

/// The diagnostics report's line (`copystat`).
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    say("the diagnostics report");
}

/// The parts of a load each in their place, for the line on what play waited for,
/// with a driver that is slow and has no memory. The cache folder lives for the
/// process, so this runs in one of its own.
#[test]
fn a_load_is_timed_by_its_parts_and_tells_whether_its_blob_was_there() {
    const CHILD: &str = "JAXE_TEST_LOAD_PARTS";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "pipeline::blobs::a_load_is_timed_by_its_parts_and_tells_whether_its_blob_was_there",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && log.contains("1 passed"), "{log}");
        return;
    }
    let dir = std::env::temp_dir().join(format!("jaxe-load-parts-{}", std::process::id()));
    use_pipeline_cache(dir.clone());
    let (there, blob) = ("ab".repeat(16), b"the driver's own".as_slice());
    let path = path_of(&entries().unwrap(), &there);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, [header(blob).as_slice(), blob].concat()).unwrap();
    const SLOW: Duration = Duration::from_millis(60);
    let make = |name: &str| {
        let given = std::cell::RefCell::new(Vec::new());
        take_spent();
        let made = pipeline(name, "mesh", |blob| {
            given.borrow_mut().push(blob.map(<[u8]>::to_vec));
            std::thread::sleep(SLOW);
            Err(windows::Win32::Foundation::E_OUTOFMEMORY.into())
        });
        assert!(made.is_err());
        (given.into_inner(), take_spent())
    };
    let of = |phases: &Phases, phase: Phase| Duration::from_micros(phases[phase as usize].into());
    let (given, phases) = make(&there);
    assert_eq!(given, [Some(blob.to_vec())], "asked once, with the blob");
    assert!(of(&phases, Phase::Driver) >= SLOW);
    assert!(phases[Phase::Read as usize] > 0, "{phases:?}");
    assert!(of(&phases, Phase::Read) < SLOW && of(&phases, Phase::Check) < SLOW, "{phases:?}");
    let (given, phases) = make(&"cd".repeat(16));
    assert_eq!(given, [None], "nothing was there");
    assert!(of(&phases, Phase::Driver) >= SLOW);
    assert_eq!(take_spent(), [0; 6], "taken once");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn processor_time_tells_a_compile_here_from_a_wait() {
    let start = thread_cpu().unwrap();
    let (began, step) = (Instant::now(), Duration::from_millis(60));
    let mut x = 0u64;
    while thread_cpu().unwrap() - start < step {
        x = std::hint::black_box(x.wrapping_add(1));
        assert!(began.elapsed() < Duration::from_secs(30));
    }
    let worked = thread_cpu().unwrap();
    std::thread::sleep(3 * step);
    assert!(thread_cpu().unwrap() - worked < step);
}

/// With `JAXE_PIPELINE_PACK=1` a blob comes from memory, whatever became of its
/// small file since, and without it nothing is different. Each step is a run of
/// its own, as the cache folder and the pack live for the process.
#[test]
fn a_blob_comes_from_the_pack_and_from_its_file_when_that_is_no_good() {
    const CHILD: &str = "JAXE_TEST_PACK_RUN";
    const TEST: &str = "pipeline::blobs::a_blob_comes_from_the_pack_and_from_its_file_when_that_is_no_good";
    let dir_of = |id: u32| std::env::temp_dir().join(format!("jaxe-pack-run-{id}"));
    let Ok(step) = std::env::var(CHILD) else {
        let dir = dir_of(std::process::id());
        let _ = std::fs::remove_dir_all(&dir);
        for (step, on) in [("off", ""), ("build", "64"), ("late", "64"), ("short of memory", "64"), ("newer file", "64"), ("off again", "0")] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", TEST])
                .env(CHILD, step)
                .env("JAXE_TEST_PACK_DIR", std::process::id().to_string())
                .env_remove("JAXE_PIPELINE_PACK");
            if !on.is_empty() {
                child.env("JAXE_PIPELINE_PACK", on);
            }
            let out = child.output().unwrap();
            let log = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && log.contains("1 passed"), "{step}: {log}");
        }
        std::fs::remove_dir_all(dir).unwrap();
        return;
    };
    let dir = dir_of(std::env::var("JAXE_TEST_PACK_DIR").unwrap().parse().unwrap());
    use_pipeline_cache(dir.clone());
    let [one, two] = ["ab".repeat(16), "cd".repeat(16)];
    let put = |name: &str, blob: &[u8]| {
        let path = path_of(&entries().unwrap(), name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, [header(blob).as_slice(), blob].concat()).unwrap();
    };
    // What the driver was given, by a driver that has no device to make one with.
    let ask = |name: &str, answer: windows::core::HRESULT| {
        let given = std::cell::RefCell::new(Vec::new());
        let made = pipeline(name, "mesh", |blob| {
            given.borrow_mut().push(blob.map(<[u8]>::to_vec));
            Err(answer.into())
        });
        assert!(made.is_err());
        given.into_inner()
    };
    let memory = windows::Win32::Foundation::E_OUTOFMEMORY;
    let refused = windows::Win32::Foundation::E_INVALIDARG;
    let until = |ready: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let pack_file = pack::path_of(&entries().unwrap());
    let gives = |name: &str| packed(name).is_some_and(|(pack, name)| pack.get(&name).is_some());
    match step.as_str() {
        "off" => {
            put(&one, b"first");
            put(&two, b"second");
            assert_eq!(ask(&one, memory), [Some(b"first".to_vec())]);
            assert!(on_disk(&one) && pack_size().is_none());
        }
        "build" => {
            assert!(!pack_file.exists(), "off, nothing is written");
            // The first ask of a run does not wait for the pack.
            assert_eq!(ask(&one, memory), [Some(b"first".to_vec())]);
            // It is known then that this one was asked for, and is not in there.
            until(&|| the_pack().is_some_and(|pack| pack.missing() == 1));
            // Read for a pipeline, then passed over at the start: both are taken.
            assert_eq!(ask(&one, memory), [Some(b"first".to_vec())]);
            until(&|| gives(&one));
            assert!(!gives(&two) && on_disk(&two));
            complete_pack(true, || false);
            assert!(gives(&two));
        }
        "late" => {
            until(&|| gives(&one));
            // The small files are not opened: there are none any more.
            for name in [&one, &two] {
                std::fs::remove_file(path_of(&entries().unwrap(), name)).unwrap();
                assert!(on_disk(name));
            }
            assert_eq!(ask(&one, memory), [Some(b"first".to_vec())]);
            assert_eq!(ask(&two, memory), [Some(b"second".to_vec())]);
            put(&one, b"of a newer driver");
        }
        "short of memory" => {
            until(&|| gives(&one));
            let gib = 1u64 << 30;
            pack_for(None);
            pack_for(Some((8 * gib, 3 * gib)));
            assert!(gives(&one), "enough of both");
            pack_for(Some((8 * gib, gib)));
            assert!(packed(&one).is_none() && the_pack().is_none());
            assert_eq!(PACK.get().unwrap().as_ref().unwrap().bytes(), 0);
            // From the file, which is newer than the copy, and nothing is written.
            let whole = std::fs::read(&pack_file).unwrap();
            assert_eq!(ask(&one, memory), [Some(b"of a newer driver".to_vec())]);
            assert!(on_disk(&one) && EARLY.lock().unwrap().is_empty());
            complete_pack(true, || false);
            assert_eq!(std::fs::read(&pack_file).unwrap(), whole);
        }
        "newer file" => {
            until(&|| gives(&one));
            // The copy is refused, the file is newer: it is asked with, and only
            // when that is refused too the driver compiles.
            assert_eq!(
                ask(&one, refused),
                [Some(b"first".to_vec()), Some(b"of a newer driver".to_vec()), None]
            );
            assert!(!gives(&one), "and it is not given again");
            // The control: the same in both is asked with once.
            put(&two, b"second");
            assert_eq!(ask(&two, refused), [Some(b"second".to_vec()), None]);
        }
        _ => {
            assert!(pack_file.exists());
            assert_eq!(ask(&one, memory), [Some(b"of a newer driver".to_vec())]);
            assert!(packed(&one).is_none() && PACK.get().is_none());
            assert!(EARLY.lock().unwrap().is_empty());
        }
    }
}

/// What the driver kept nothing of is loaded once more: the entries written since the
/// pass began, or all of them. Without the check, and before that time, one that is
/// there is passed over.
#[test]
fn the_offline_check_passes_over_no_entry_the_driver_can_lack() {
    const TEST: &str = "pipeline::blobs::the_offline_check_passes_over_no_entry_the_driver_can_lack";
    const CHILD: &str = "JAXE_TEST_CHECK_DIR";
    let [old, new] = ["ab".repeat(16), "cd".repeat(16)];
    let Some(dir) = std::env::var_os(CHILD).map(PathBuf::from) else {
        let dir = std::env::temp_dir().join(format!("jaxe-check-blobs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let began = std::time::SystemTime::now();
        for (name, at) in [(&old, began - Duration::from_secs(5)), (&new, began + Duration::from_secs(5))] {
            let path = path_of(&dir.join("blobs"), name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let blob = b"a blob";
            std::fs::write(&path, [header(blob).as_slice(), blob].concat()).unwrap();
            std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
        }
        let since = began.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
        for (role, passed) in [
            (String::new(), "true true"),
            ("pass 0 1".into(), "true true"),
            (format!("pass {since} 1"), "true false"),
            ("sample".into(), "false false"),
            ("refill 1".into(), "false false"),
        ] {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST, "--nocapture"])
                .env(CHILD, &dir)
                .env("JAXE_PRECOMPILE_ROLE", &role)
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&out.stdout);
            assert!(log.contains(&format!("passed over: {passed}.")), "{role}: {log}");
        }
        std::fs::remove_dir_all(dir).unwrap();
        return;
    };
    use_pipeline_cache(dir);
    let passed = [&old, &new].map(|name| {
        let given = std::cell::Cell::new(false);
        let (made, passed) = unless_on_disk(true, || {
            pipeline(name, "graphics", |blob| {
                given.set(blob == Some(b"a blob"));
                Err(windows::Win32::Foundation::E_OUTOFMEMORY.into())
            })
        });
        assert!(made.is_err());
        assert_eq!(given.get(), !passed, "from its blob, or not at all");
        passed
    });
    println!("passed over: {} {}.", passed[0], passed[1]);
}
