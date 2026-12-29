//! Features of the current engine that wait for their measurement. A benchmark uses them too, so it measures what is
//! played. A switch in Advanced or in the launcher's own environment always wins.

use crate::hardware::Gen;
use crate::pairs::Pairs;

use super::plan::Draft;

/// `$HeldSwitches`, which `own` reads. `JAXE_ADAPTIVE_FSR` is the launcher's, not the engine's.
const NAMES: [&str; 9] = [
    "JAXE_ADAPTIVE_FSR",
    "JAXE_ALIAS_SHARE",
    "JAXE_BC7_DISK",
    "JAXE_DYNAMIC_ASYNC",
    "JAXE_FOG_DEFAULT",
    "JAXE_MIP_TILES",
    "JAXE_NATIVE_RENDER",
    "JAXE_RDNA4",
    "JAXE_VRR_HZ",
];

/// `$OwnSwitches`: what this launcher's environment says about them. Play passes on no other `JAXE_*` from there.
/// `jaxe.ps1` opens this launcher in its own place. It takes the names out first when they are of its last game.
pub fn own() -> Pairs {
    NAMES
        .into_iter()
        .filter_map(|name| Some((name, std::env::var(name).ok()?.trim().to_owned())))
        .filter(|(_, value)| !value.is_empty())
        .collect()
}

impl Draft<'_> {
    pub(super) fn hold(&mut self) {
        // Held until a matched Windows A/B: sharing tints water and grass, and its fix JAXE_ALIAS_ZERO_DISCARD is off.
        // Cards below 16 GB keep sharing for the memory it saves.
        let share = if self.hw.vram_gb >= 16 { "0" } else { "1" };
        self.hold_at("JAXE_ALIAS_SHARE", share);
        // Held until a matched Windows A/B: the only known pair has the worse p99. `workers-callbacks` turns it on.
        self.hold_at("JAXE_NATIVE_RENDER", "0");
        // Held until a matched Windows A/B: a texture grown in place does not wait for async compute that may read it.
        self.hold_at("JAXE_MIP_TILES", "0");
        // Held until a matched Windows A/B: it waits for 3 FPS below the monitor's advertised maximum, so 57 FPS on a
        // 60 Hz FreeSync screen even with FreeSync off. `auto` or a refresh rate turns it on.
        self.hold_at("JAXE_VRR_HZ", "0");
        // Held until a matched Windows A/B: every compute submission waits for the newest upload signal, which can be the
        // title's first group of the frame instead of the uploads alone.
        self.hold_at("JAXE_DYNAMIC_ASYNC", "0");
        // Held until a matched Windows A/B: it writes to the cache drive all session and serves 64 blocks at a start.
        self.hold_at("JAXE_BC7_DISK", "0");
        // Held until a matched Windows A/B: the engine picks the fog by the card, which is the full render size on an
        // RX 9070 XT, 4 to 7 times the cells of the title's own grid. A pick in F10 always counts.
        self.hold_at("JAXE_FOG_DEFAULT", "title");
        let named = self.around.adapter.as_ref().unwrap_or(self.hw);
        if self.hw.generation == Gen::Rdna4 || named.generation == Gen::Rdna4 {
            // Held until a matched Windows A/B: `dispatch`, `mesh`, `place` and `dxc`. `all` turns on every trial. The
            // engine reads an empty value as all, and an unknown name turns every trial off (`emit/rdna4.rs`).
            self.hold_at("JAXE_RDNA4", "tiles,probe,limit,mips,prebuild");
        }
        // A name without a value is no choice.
        for name in NAMES {
            if self
                .extra
                .get(name)
                .is_some_and(|own| own.trim().is_empty())
            {
                self.extra.remove(name);
            }
        }
    }

    fn hold_at(&mut self, name: &str, value: &str) {
        let value = self.around.own.get(name).unwrap_or(value);
        self.e.set(name, value);
    }
}

/// The engine's own reader of `JAXE_RDNA4`, and the parts of its neighbours it names.
#[cfg(test)]
#[allow(dead_code)]
#[rustfmt::skip] // as the engine formats it
#[path = "../../../../crates/jaxe-shader/src/emit/rdna4.rs"]
pub(crate) mod rdna4;
#[cfg(test)]
const FOLDED_PROGRAMS: [u64; 1] = [0xc7fe_ccae_4e01_e454];
#[cfg(test)]
const SPLIT_RAYMARCHED: [u64; 1] = [0x9c15_f00b_c280_65f6];
#[cfg(test)]
mod probe {
    pub const ACTIVATE_RAYS: u64 = 0;
}
