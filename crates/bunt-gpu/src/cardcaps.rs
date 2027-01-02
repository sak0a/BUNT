//! What the card's driver answers to a few questions of Direct3D 12 that this
//! layer has a use for and does not use yet, said once at the start.
//!
//! One line, `card answers`: a run's log then tells what may be built for that
//! driver, without a build made for asking. The questions are Microsoft's
//! (`d3d12.h` of the Agility SDK 1.621, `D3D12_FEATURE`), each a call that
//! reads what the driver said when the device was made. One that the runtime or
//! the driver is too old for is refused, which is told from a no.
//!
//! [`driver_cache`] is the runtime's own count of the pipelines it found in no
//! cache (`ID3D12DeviceStatistics`), beside [`crate::pipeline`]'s guess from
//! how long the driver takes.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{D3D12_FEATURE, ID3D12Device};
use windows::core::{GUID, HRESULT, IUnknown, Interface};

const FENCE_BARRIERS: D3D12_FEATURE = D3D12_FEATURE(59);
const ASYNC_COMMANDS: D3D12_FEATURE = D3D12_FEATURE(63);
const OPTIONS22: D3D12_FEATURE = D3D12_FEATURE(65);
const DUMP_FILE: D3D12_FEATURE = D3D12_FEATURE(71);
const EXPLICIT_PSDBS: D3D12_FEATURE = D3D12_FEATURE(79);
const UAV_OF_DEPTH_STENCIL: D3D12_FEATURE = D3D12_FEATURE(81);

/// The groups in one dimension that every device runs
/// (`D3D12_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION`).
const EVERY_DEVICE: u32 = 65_535;

/// The answers, each as its structure's words. `None`: refused.
#[derive(Debug, Default, PartialEq, Eq)]
struct Answers {
    /// ShaderExecutionReorderingActuallyReorders, CreateByteOffsetViewsSupported,
    /// Max1DDispatchSize, Max1DDispatchMeshSize.
    options22: Option<[u32; 4]>,
    /// ExplicitPsdbsSupported.
    databases: Option<[u32; 1]>,
    /// UAVOfDepthStencilSupported, D32S8Interleaved.
    depth: Option<[u32; 2]>,
    /// D3D12_ASYNC_COMMANDS_IMPL.
    copies: Option<[u32; 1]>,
    /// SupportedByOS, DumpFileDriverTier, DumpFileDriverOptionsMask.
    dumps: Option<[u32; 3]>,
    /// NodeIndex and CommandListType (asked for: the first, direct),
    /// FenceBarriersTier, SupportFlags.
    fences: Option<[u32; 4]>,
}

impl Answers {
    /// Asks through `check`, which fills the words and says whether it could.
    fn of(mut check: impl FnMut(D3D12_FEATURE, &mut [u32]) -> bool) -> Self {
        fn one<const N: usize>(
            check: &mut impl FnMut(D3D12_FEATURE, &mut [u32]) -> bool,
            feature: D3D12_FEATURE,
        ) -> Option<[u32; N]> {
            let mut words = [0; N];
            check(feature, &mut words).then_some(words)
        }
        Self {
            options22: one(&mut check, OPTIONS22),
            databases: one(&mut check, EXPLICIT_PSDBS),
            depth: one(&mut check, UAV_OF_DEPTH_STENCIL),
            copies: one(&mut check, ASYNC_COMMANDS),
            dumps: one(&mut check, DUMP_FILE),
            fences: one(&mut check, FENCE_BARRIERS),
        }
    }

    /// The most groups in x that one compute dispatch may have with one group
    /// in y and z.
    fn most_groups(&self) -> u32 {
        self.options22
            .map_or(EVERY_DEVICE, |[_, _, groups, _]| groups.max(EVERY_DEVICE))
    }

    fn text(&self) -> String {
        const REFUSED: &str = "not answered";
        let yes = |on: u32| if on != 0 { "yes" } else { "no" };
        let or_refused = |text: Option<String>| text.unwrap_or_else(|| REFUSED.to_owned());
        [
            format!(
                "groups in x of one dispatch: {}",
                or_refused(
                    self.options22
                        .map(|[_, _, groups, mesh]| format!("{groups}, of a mesh dispatch {mesh}"))
                )
            ),
            format!(
                "rays sorted by the card: {}",
                or_refused(self.options22.map(|[sorts, ..]| yes(sorts).to_owned()))
            ),
            format!(
                "shader databases of our own: {}",
                or_refused(self.databases.map(|[on]| yes(on).to_owned()))
            ),
            format!(
                "shaders write depth: {}",
                or_refused(self.depth.map(|[on, joined]| {
                    let how = if joined != 0 { ", with the stencil in one view" } else { "" };
                    format!("{}{how}", yes(on))
                }))
            ),
            format!(
                "copies in one call: {}",
                or_refused(self.copies.map(|[how]| {
                    match how {
                        0 => "no".to_owned(),
                        1 => "one after another, by the runtime".to_owned(),
                        2 => "yes, by the driver".to_owned(),
                        other => format!("{other}"),
                    }
                }))
            ),
            format!(
                "dump files: {}",
                or_refused(self.dumps.map(|[windows, tier, options]| {
                    format!("Windows {}, driver tier {tier}, options {options:#x}", yes(windows))
                }))
            ),
            format!(
                "fences inside a list: {}",
                or_refused(self.fences.map(|[.., tier, _]| format!("tier {tier}")))
            ),
        ]
        .join("; ")
    }
}

/// The host device, for [`driver_cache`].
struct Device(ID3D12Device);
// SAFETY: a D3D12 device is free-threaded.
unsafe impl Send for Device {}
// SAFETY: as above.
unsafe impl Sync for Device {}
static DEVICE: OnceLock<Device> = OnceLock::new();
static MOST_GROUPS: AtomicU32 = AtomicU32::new(EVERY_DEVICE);

/// Asks `device` and says its answers. Once, where the host device is made.
pub(crate) fn ask(device: &ID3D12Device, vendor: u32, device_id: u32) {
    if DEVICE.set(Device(device.clone())).is_err() {
        return;
    }
    let answers = Answers::of(|feature, words| {
        // SAFETY: a live device; it writes `words` of the given size.
        unsafe {
            device
                .CheckFeatureSupport(feature, words.as_mut_ptr().cast(), size_of_val(words) as u32)
        }
        .is_ok()
    });
    MOST_GROUPS.store(answers.most_groups(), Relaxed);
    tracing::info!(
        card = format_args!("{vendor:04x}:{device_id:04x}"),
        "card answers: {}",
        answers.text()
    );
}

/// The most groups in x that one compute dispatch may have with one group in y
/// and z: what the driver said, or what every device runs.
pub(crate) fn most_groups() -> u32 {
    MOST_GROUPS.load(Relaxed)
}

/// `ID3D12DeviceStatistics`.
const DEVICE_STATISTICS: GUID = GUID::from_u128(0x3d5ca1a8_a39e_4619_95e0_f9b0a40340f5);

/// `D3D12_CREATE_STATE_OBJECT_STATISTICS`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Created {
    created: u32,
    in_no_database: u32,
    in_no_cache: u32,
    unknown: u32,
}

/// `D3D12_STATE_OBJECT_STATISTICS`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Statistics {
    database: i32,
    pipelines: Created,
    state_objects: Created,
}

/// The counts of `device`, if its runtime keeps them.
fn statistics(device: &IUnknown) -> Option<Statistics> {
    type Get = unsafe extern "system" fn(*mut c_void, *mut Statistics) -> HRESULT;
    let mut raw: *mut c_void = std::ptr::null_mut();
    // SAFETY: a live object; `raw` takes a reference of its own.
    unsafe { device.query(&DEVICE_STATISTICS, &mut raw) }.ok().ok()?;
    if raw.is_null() {
        return None;
    }
    // SAFETY: the reference `query` gave.
    let object = unsafe { IUnknown::from_raw(raw) };
    let mut counts = Statistics::default();
    // SAFETY: a COM object's first word is its table of methods, which for this
    // interface is `IUnknown`'s three and `GetStateObjectStatistics`; `counts`
    // is written.
    unsafe {
        let get = *(*object.as_raw().cast::<*const Get>()).add(3);
        get(object.as_raw(), &raw mut counts)
    }
    .is_ok()
    .then_some(counts)
}

fn cache_line(at: &str, counts: Option<Statistics>) -> String {
    let Some(Statistics { pipelines: p, .. }) = counts else {
        return format!("driver cache, {at}: the runtime keeps no counts");
    };
    let known = p.created.saturating_sub(p.unknown);
    format!(
        "driver cache, {at}: {} pipelines created, {} found in a cache, {} in none, {} the driver \
         did not ask the runtime about",
        p.created,
        known.saturating_sub(p.in_no_cache),
        p.in_no_cache,
        p.unknown,
    )
}

/// Says how many of the pipelines created so far the runtime saw found in a
/// cache, and in none. A driver may keep a cache the runtime does not see, and
/// then does not ask: those are the last number.
pub(crate) fn driver_cache(at: &str) {
    let Some(device) = DEVICE.get() else { return };
    let line = cache_line(at, device.0.cast().ok().as_ref().and_then(statistics));
    tracing::info!("{line}");
}

#[cfg(test)]
mod tests;
