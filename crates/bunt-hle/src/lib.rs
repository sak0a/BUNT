//! Our implementation of the Xbox system API surface.
//!
//! A title imports from three kinds of DLLs, and each gets its own policy:
//!
//! | kind | examples | handled by |
//! |------|----------|------------|
//! | Windows API sets the console shares with PC | `api-ms-win-core-synch-*`, `ws2_32.dll` | host pass-through, overridden here where console behaviour differs (paths, memory) |
//! | console-only system APIs | `xgameruntime.dll`, `xmem.dll`, `d3d12_xs.dll` | implemented here, in [`modules`] |
//! | anything else | | an unimplemented-import stub from the loader |
//!
//! Resolution order for every import: an implementation in [`modules`],
//! then the host if [`HostPolicy`] allows that DLL, then `Missing`.

/// Asserts a struct's size and field offsets against the Xbox console ABI.
#[cfg(test)]
macro_rules! assert_layout {
    ($t:ty, $size:expr, { $($field:ident: $offset:expr),* $(,)? }) => {{
        assert_eq!(::core::mem::size_of::<$t>(), $size, "size of {}", stringify!($t));
        $(
            assert_eq!(
                ::core::mem::offset_of!($t, $field),
                $offset,
                "{}.{}",
                stringify!($t),
                stringify!($field)
            );
        )*
    }};
}

/// `BUNT_DRIVE_BENCH=1`: the unattended teleport + noclip benchmark route (off by default).
pub mod benchfly;
pub mod capture_audio;
pub mod coopui;
pub mod drillhook;
pub mod firstperson;
pub mod fov;
mod host;
pub mod iconswap;
pub mod joinwake;
pub mod mapmouse;
pub mod modules;
pub mod mousehook;
pub mod rainrange;
pub mod reflections;
mod registry;
pub mod runtime;
pub mod screenfx;
mod revstep;
pub mod settings;
mod snapgun;
pub mod switch;
pub mod taskcounts;
pub mod titledate;

pub use host::HostPolicy;
pub use bunt_gpu::antilag;
pub use bunt_gpu::bvh;
pub use bunt_gpu::cardmem;
pub use bunt_gpu::cardzones;
pub use bunt_gpu::console;
pub use bunt_gpu::copyback;
pub use bunt_gpu::descriptor::translate_as_host;
pub use bunt_gpu::descriptor::view_slot_freed;
pub use bunt_gpu::descriptor::view_slot_freeing;
pub use bunt_gpu::dlss;
pub use bunt_gpu::dlssfg;
pub use bunt_gpu::ffx;
pub use bunt_gpu::freeze;
pub use bunt_gpu::fsr;
pub use bunt_gpu::heapfeed;
pub use bunt_gpu::mips;
pub use bunt_gpu::pager;
pub use bunt_gpu::pieces;
pub use bunt_gpu::reflex;
pub use bunt_gpu::rootsize;
pub use bunt_gpu::sharpen;
pub use bunt_gpu::slotfree;
pub use bunt_gpu::streamed;
pub use bunt_gpu::tablefill;
#[cfg(feature = "diagnostics")]
pub use bunt_gpu::tableslots;
pub use bunt_gpu::texevents;
pub use bunt_gpu::title_wc_heap;
pub use bunt_gpu::wcdemand;
pub use bunt_gpu::wcheap;
pub use bunt_gpu::xess;
pub use bunt_gpu::{fence::wait_on_address, opt_fence_wait};
pub use bunt_gpu::{set_cursor_wanted, set_on_close};
pub use modules::xmem::{alias_pool_pages, reserve_low_bank};
pub use registry::{HleExport, HleModule, registry};

use bunt_loader::{ImportResolver, Provenance, Resolution};
use bunt_pe::ImportSymbol;

/// Resolves a title's imports against our runtime and the host.
#[derive(Debug, Default)]
pub struct HleResolver {
    pub host: HostPolicy,
}

impl HleResolver {
    pub fn new(host: HostPolicy) -> Self {
        HleResolver { host }
    }

    /// Where an import would come from, without binding anything.
    pub fn classify(&self, dll: &str, symbol: &ImportSymbol) -> Option<Provenance> {
        match self.resolve(dll, symbol) {
            Resolution::Found { provenance, .. } => Some(provenance),
            Resolution::Missing => None,
        }
    }
}

impl ImportResolver for HleResolver {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        // Ordinal imports look up `#n`.
        let name = symbol.to_string();
        if let Some(address) = registry::lookup(dll, &name) {
            return Resolution::Found {
                address: titledate::wrap(&name, address),
                provenance: Provenance::Hle,
            };
        }
        match self.host.resolve(dll, symbol) {
            Some(address) => Resolution::Found {
                address: titledate::wrap(&name, address),
                provenance: Provenance::Host,
            },
            None => Resolution::Missing,
        }
    }
}
