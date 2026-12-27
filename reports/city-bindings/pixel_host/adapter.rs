//! Isolated, one-direct-list experiment. Not linked to jaxe-gpu.
use std::mem::ManuallyDrop;
pub const ABI: &[u8] = b"BUNT_PIXEL_METADATA_V1 t1 space8 R32G32_UINT 2097152 stride shift\n";
pub const COUNT: usize = 1 << 21;
pub const BYTES: usize = COUNT * size_of::<[u32; 2]>();

fn descriptor(cpu: usize, gpu: u64, step: u32, count: u32, slot: u32) -> Option<(usize, u64)> {
    if cpu == 0 || gpu == 0 || step == 0 || slot >= count {
        return None;
    }
    let offset = u64::from(step) * u64::from(slot);
    Some((
        cpu.checked_add(usize::try_from(offset).ok()?)?,
        gpu.checked_add(offset)?,
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Epoch {
    pub heap: u64,
    pub version: u64,
}

pub struct Writer {
    epoch: Epoch,
    data: Vec<[u32; 2]>,
    failed: bool,
}
impl Writer {
    // One ascending, complete stream. Poison even if the caller ignores failure.
    #[must_use]
    pub fn pair(&mut self, epoch: Epoch, slot: u32, stride: u32, shift: u32) -> bool {
        if self.failed
            || epoch != self.epoch
            || slot as usize != self.data.len()
            || self.data.len() == COUNT
        {
            self.failed = true;
            return false;
        }
        self.data.push([stride, shift]);
        true
    }
    /// Adapter for BUNT's *already quiescent* CPU mirrors. Relaxed loads
    /// are valid only after all producers have been joined and excluded.
    /// A shorter stride mirror needs independent proof the entire tail of
    /// both original zero-initialized tables was never writable. Merely
    /// seeing zero shift entries cannot establish zero strides.
    pub fn frozen_mirrors(
        &mut self,
        epoch: Epoch,
        stride: &[std::sync::atomic::AtomicU32],
        shift: &[std::sync::atomic::AtomicU8],
        certified_null_from: Option<usize>,
    ) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        if shift.len() != COUNT
            || stride.is_empty()
            || stride.len() > COUNT
            || stride.len() != certified_null_from.unwrap_or(COUNT)
        {
            self.failed = true;
            return false;
        }
        for (i, y) in shift.iter().enumerate() {
            let y = u32::from(y.load(Relaxed));
            if !matches!(y, 0 | 4 | 8 | 12 | 0x80) || (i >= stride.len() && y != 0) {
                self.failed = true;
                return false;
            }
            let x = stride.get(i).map_or(0, |v| v.load(Relaxed));
            if !self.pair(epoch, i as u32, x, y) {
                return false;
            }
        }
        true
    }
}

/// # Safety
/// Own the entire sealed heap generation, reserved descriptor, all backing
/// allocations and command allocator exclusively until Drop. No aliases
/// may mutate them. No live reads of GPU mappings or concurrent shadows.
/// The epoch must never be repurposed or wrap around. Every pair must come
/// from the same authoritative CPU state, including all null slots.
/// For frozen_mirrors prove strides_held is enabled and complete for
/// every writable slot, no writer can truncate a shift outside the
/// documented byte domain, and any omitted tail is permanently null.
pub unsafe trait Lease: 'static {
    fn epoch(&self) -> Epoch;
    fn emit(&self, out: &mut Writer) -> bool;
}

#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub epoch: Epoch,
    pub manifest: &'a [u8],
    pub budget_bytes: usize,
    pub variant_verified: bool,
    pub exclusive_direct: bool,
    pub indirect: bool,
    pub async_use: bool,
}
#[derive(PartialEq, Eq, Debug)]
#[must_use]
pub enum Route {
    Original, // no command-list change, use untouched original path
    Submitted,
    Stop, // post-bind fault. No replay. Keep the generation pinned.
}

struct Bank<T> {
    active: Option<ManuallyDrop<(Box<dyn Lease>, T)>>,
    last: u64,
    signaled: bool,
    lost: bool,
}

impl<T> Bank<T> {
    const fn new() -> Self {
        Self {
            active: None,
            last: 0,
            signaled: false,
            lost: false,
        }
    }

    fn stopped(&self) -> bool {
        self.lost || (self.active.is_some() && !self.signaled)
    }

    // Recheck even if preparation failed before a fence existed. A lost
    // device must never be treated as an unsupported variant.
    fn health(&mut self, route: Route, healthy: bool) -> Route {
        self.lost |= !healthy;
        if self.stopped() {
            Route::Stop
        } else {
            route
        }
    }

    fn submit(
        &mut self,
        req: Request<'_>,
        lease: Box<dyn Lease>,
        prepare: impl FnOnce(&[[u32; 2]]) -> Option<T>,
        run: impl FnOnce(&T) -> bool,
    ) -> Route {
        // Never suggest a fallback after a possible submission or lost
        // device, even if a caller retries with a new epoch.
        if self.stopped() {
            return Route::Stop;
        }
        if self.active.is_some()
            || !req.variant_verified
            || !req.exclusive_direct
            || req.indirect
            || req.async_use
            || req.manifest != ABI
            || req.budget_bytes < 2 * BYTES
            || req.epoch.heap == 0
            || req.epoch.version <= self.last
            || lease.epoch() != req.epoch
        {
            return Route::Original;
        }
        let mut writer = Writer {
            epoch: req.epoch,
            data: Vec::new(),
            failed: false,
        };
        if writer.data.try_reserve_exact(COUNT).is_err()
            || !lease.emit(&mut writer)
            || writer.failed
            || writer.data.len() != COUNT
            || lease.epoch() != req.epoch
        {
            return Route::Original;
        }
        let Some(resources) = prepare(&writer.data) else {
            return Route::Original;
        };
        if lease.epoch() != req.epoch {
            return Route::Original;
        }
        // Install before recording. Panics, Close/Signal failure and lost
        // devices must not drop an owner the GPU might still reference.
        self.last = req.epoch.version;
        self.signaled = false;
        self.active = Some(ManuallyDrop::new((lease, resources)));
        if !run(&self.active.as_ref().unwrap().1) {
            return Route::Stop;
        }
        self.signaled = true;
        Route::Submitted
    }

    fn retire(&mut self, completed: impl FnOnce(&T) -> u64) -> bool {
        if self.lost {
            return false;
        }
        let Some(active) = &self.active else {
            return true;
        };
        if !self.signaled {
            return false;
        }
        match completed(&active.1) {
            0 => false,
            1 => {
                self.signaled = false;
                drop(ManuallyDrop::into_inner(self.active.take().unwrap()));
                true
            }
            // UINT64_MAX is removal. Any other unexpected value means this
            // was not the unique fresh fence promised by our adapter.
            _ => {
                self.signaled = false;
                false
            }
        }
    }
}

#[cfg(windows)]
pub mod d3d12;
#[cfg(bunt_fixture)]
mod real;
#[cfg(bunt_fixture)]
include!("exercise.rs");
