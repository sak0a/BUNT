//! Features of the current engine that wait for their measurement. A benchmark uses them too, so it measures what is
//! played. A switch in Advanced or in the launcher's own environment always wins.

use crate::pairs::Pairs;

use super::plan::Draft;

/// `$HeldSwitches`, which `own` reads. `JAXE_ADAPTIVE_FSR` is the launcher's, not the engine's.
const NAMES: [&str; 25] = [
    "JAXE_ADAPTIVE_FSR",
    "JAXE_ALIAS_SHARE",
    "JAXE_BATCH_SIGNALS",
    "JAXE_BC7_DISK",
    "JAXE_COPY_SHARED_BUDGET",
    "JAXE_DYNAMIC_ASYNC",
    "JAXE_FED_HEAP_HIGH",
    "JAXE_FOG_DEFAULT",
    "JAXE_GROUP_BARRIER_LISTS",
    "JAXE_MIP_SAMPLE_SHADER",
    "JAXE_MIP_TILES",
    "JAXE_NATIVE_RENDER",
    "JAXE_PREPARE_AHEAD",
    "JAXE_RDNA4",
    "JAXE_RECENT_PIPELINES",
    "JAXE_RELAY_COPY_QUEUE",
    "JAXE_RETAIN_GEOMETRY",
    "JAXE_ROAD_GRADIENTS",
    "JAXE_SMEM_VEC",
    "JAXE_SPARSE_UNMAP_BATCH",
    "JAXE_TRANSFER_LANES",
    "JAXE_TRANSLATE_DEMAND",
    "JAXE_UPSCALER_BIAS",
    "JAXE_VRR_HZ",
    "JAXE_WORLD_LIGHTING",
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

/// The parts of `JAXE_RDNA4` that are sent, and those that wait for their measurement.
const RDNA4: &str = "tiles,probe,limit,mips,prebuild";
const RDNA4_HELD: [&str; 4] = ["dispatch", "mesh", "place", "dxc"];

/// Whether a switch is a feature that waits for its measurement.
pub fn is_held(name: &str) -> bool {
    NAMES.iter().any(|own| own.eq_ignore_ascii_case(name))
}

/// A list for the RX 9000 without the parts that wait for their measurement, or nothing where the launcher's own list is
/// the calmer one. It gets no part that it does not have. A list that has none of them comes back as it is, as one with a
/// name that the engine does not know: that turns every part off.
pub fn calm_rdna4(list: &str) -> Option<String> {
    let is = |part: &str, names: &[&str]| names.iter().any(|own| own.eq_ignore_ascii_case(part));
    let everything = |part: &&str| is(part, &["all", "1", "auto"]);
    let held = |part: &&str| is(part, &RDNA4_HELD);
    let parts: Vec<&str> = list.split(',').map(str::trim).collect();
    let sent: Vec<&str> = RDNA4.split(',').collect();
    if !parts
        .iter()
        .all(|part| is(part, &sent) || held(part) || everything(part))
    {
        return Some(list.to_owned());
    }
    if parts.iter().any(everything) {
        return None;
    }
    if !parts.iter().any(held) {
        return Some(list.to_owned());
    }
    let calm: Vec<&str> = parts.into_iter().filter(|part| !held(part)).collect();
    Some(if calm.is_empty() {
        "0".to_owned()
    } else {
        calm.join(",")
    })
}

impl Draft<'_> {
    pub(super) fn hold(&mut self) {
        // On for every Radeon since two matched pairs on an RX 9070 XT: 0.7 GiB less in use at 1920x1080, the same frame
        // times, and no fault in pictures of five places. What players saw at water and on wet grass the engine keeps
        // apart now. Others below 16 GB share for the memory it saves. Held on those from 16 GB on until someone
        // measures it there. The engine alone goes by the same rule (`cardmem.rs`).
        let shares = self.adapter.is_amd || self.card_gb() < 16;
        let share = if shares { "1" } else { "0" };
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
        // Held until a matched Windows A/B: one more thread between the title and the sender of its GPU work, which runs at
        // the highest priority and can wait for this one, which does not.
        self.hold_at("JAXE_PREPARE_AHEAD", "0");
        // Held until a matched Windows A/B: work on later lists stops while one list is sent. That shortens this wait and
        // can lengthen the next.
        self.hold_at("JAXE_TRANSLATE_DEMAND", "0");
        // Held until a matched Windows A/B: it starts a new thread for every copy of 4 MiB or more.
        self.hold_at("JAXE_TRANSFER_LANES", "0");
        // Held until a matched Windows A/B: buffer uploads use up the 32 MiB a frame that textures have on the copy queue.
        // The rest of the textures goes to the graphics queue.
        self.hold_at("JAXE_COPY_SHARED_BUDGET", "0");
        // Held until a matched Windows A/B: four pixel shaders count on the GPU at every sample, and are translated anew at
        // every start.
        self.hold_at("JAXE_MIP_SAMPLE_SHADER", "0");
        // Held until a matched Windows A/B: at most 16 unmaps a submission, so while there are more every submission makes
        // graphics wait for compute again. 0 is no limit, as before.
        self.hold_at("JAXE_SPARSE_UNMAP_BATCH", "0");
        // Held until a matched Windows A/B: `dispatch`, `mesh`, `place` and `dxc`. `dxc` lost an RX 9070 XT. `all` turns on
        // every trial. The engine reads an empty value as all, and an unknown name turns every trial off
        // (`emit/rdna4.rs`). Sent on every card: the engine goes by the PCI id and reads it on an RX 9000 alone, while the
        // name can be missing here.
        self.hold_at("JAXE_RDNA4", RDNA4);
        // Held until a matched Windows A/B: what shaders wrote is fetched by a copy queue of its own, and graphics waits
        // for that queue each time.
        self.hold_at("JAXE_RELAY_COPY_QUEUE", "0");
        // Held until it was compared in play: another light for both final gathers. Only with ray tracing off, on Radeon.
        self.hold_at("JAXE_WORLD_LIGHTING", "0");
        // Held until a matched Windows A/B: materials are sampled one level finer at the native size and two at half of it.
        // The game loads those levels anyway, but reading them costs the card time, and they can shimmer. The row *Texture
        // sharpness* turns it on.
        let sharp = super::quality::console_textures(&self.s);
        self.hold_at("JAXE_UPSCALER_BIAS", if sharp { "1" } else { "0" });
        // Held until a matched Windows A/B: compute waits longer, for one signal behind all the parts of a submission.
        self.hold_at("JAXE_BATCH_SIGNALS", "0");
        // Held until a matched Windows A/B: its author saw longer frames with a higher priority in some runs.
        self.hold_at("JAXE_FED_HEAP_HIGH", "0");
        // Held until a matched Windows A/B: its author found nothing to group on the test route.
        self.hold_at("JAXE_GROUP_BARRIER_LISTS", "0");
        // Held until a matched Windows A/B: its author saw longer frames in some runs. It only orders the start.
        self.hold_at("JAXE_RECENT_PIPELINES", "0");
        // Held until a matched Windows A/B: with `1` every shader is translated and prepared again. With `0` none is.
        self.hold_at("JAXE_SMEM_VEC", "0");
        // Held until a matched Windows A/B: work for each ray tracing structure that can move, in every frame, for a gain
        // only right after ray tracing was turned back on in F10.
        self.hold_at("JAXE_RETAIN_GEOMETRY", "0");
        // A name without a value is no choice. The last two are settings, which the engine has on without a word.
        for name in NAMES
            .into_iter()
            .chain(["JAXE_FAST_SIM", "JAXE_PIECES_DIRECT"])
        {
            if self
                .extra
                .get(name)
                .is_some_and(|own| own.trim().is_empty())
            {
                self.extra.remove(name);
            }
        }
        // Concrete is kept from that sharpening, which the engine has as one feature with it, on every card. Without it
        // the road shader stays as it was: gradients of its own on Radeon alone.
        let sharp = "JAXE_UPSCALER_BIAS";
        let is_sharp = self.extra.get(sharp).unwrap_or(self.e.text(sharp)) == "1";
        let road = if is_sharp { "protected" } else { "auto" };
        self.hold_at("JAXE_ROAD_GRADIENTS", road);
    }

    /// The card's memory for what depends on the card and not on the profile. Classic's reading can be Windows' 4 GB for
    /// any larger card, or that of a card the engine does not use. 0 is a chip without memory of its own, or that 4 GB
    /// before the engine was asked: a small card in both cases.
    pub(super) fn card_gb(&self) -> u32 {
        self.adapter.vram_gb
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
