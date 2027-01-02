//! Groups of switches that belong together: the `Set-*` functions `Get-Launch` calls.

use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

use crate::hardware::Hardware;
use crate::pairs::Pairs;
use crate::settings::Settings;

/// The low end's global illumination, also in `plan::LOW`.
pub const LOW_GLOBAL_ILLUMINATION: &str = "medium";

/// `Set-RadeonLighting`: the lighting fix needs the ordered graphics queue and its own shaders. Returns the Advanced
/// switches it took out of `extra`, this launch's copy, because they would undo it; diagnostics and unrelated switches
/// stay.
pub fn set_radeon_lighting(e: &mut Pairs, extra: &mut Pairs) -> Vec<String> {
    // Broad probe captures would disable the limit trace and change the synchronization under test.
    const OFF: [&str; 5] = [
        "BUNT_ASYNC_COMPUTE",
        "BUNT_PROBE_CHAIN",
        "BUNT_GUIDE_LEGACY",
        "BUNT_RT_FAST_TRACE",
        "BUNT_ALIAS_SHARE",
    ];
    const ON: [&str; 16] = [
        "BUNT_BARRIER_ORDER_FIX",
        "BUNT_RT_CURRENT_FRAME",
        "BUNT_LOCAL_SHADOW_ISOLATION",
        "BUNT_FINAL_GATHER_0",
        "BUNT_FINAL_GATHER_1",
        "BUNT_FINAL_GATHER_SYNC",
        "BUNT_FIXED_PARITY",
        "BUNT_GI_HISTORY",
        "BUNT_GI_NORMALS",
        "BUNT_REFLECTION_TRACK",
        "BUNT_SIGNED_GUIDE",
        "BUNT_RDNA_REFLECTIONS",
        "BUNT_REFLECTION_RULES",
        "BUNT_REFLECTION_SYNC",
        "BUNT_PROBE_CHAIN_SYNC",
        "BUNT_IRRADIANCE_GUARD",
    ];
    const QUIET: [&str; 9] = [
        "BUNT_ONE_QUEUE",
        "BUNT_LIGHTING_SYNC",
        "BUNT_LIGHTING_PROBES",
        "BUNT_LIGHTING_DEEP",
        "BUNT_LIGHTING_STATS",
        "BUNT_LIGHTING_EDGES",
        "BUNT_REFLECTION_PROBES",
        "BUNT_PROBE_WRITERS",
        "BUNT_FILTER_STATS",
    ];
    e.set("BUNT_FAST_COMPUTE_SHADERS", "b1317a69b11072be");
    e.set("BUNT_SUBRENDER_WORKERS", 5);
    for name in [
        "BUNT_SMART_TRIM",
        "BUNT_COMPACT_HEAPS",
        "BUNT_VIEW_RESIDENCY",
        "BUNT_OBJECT_DIRECT",
        "BUNT_COPY_ON_GRAPHICS",
    ] {
        e.remove(name);
    }
    let values = OFF.map(|name| (name, "0")).into_iter();
    let values = values.chain(ON.map(|name| (name, "1")));
    for (name, value) in values.clone().chain(QUIET.map(|name| (name, "0"))) {
        e.set(name, value);
    }
    e.set("BUNT_LIGHTING_MONITOR", 1);
    e.set("BUNT_IRRADIANCE_LIMIT_TRACE", 1);

    let mut taken = Vec::new();
    for (name, value) in values {
        if extra.get(name).is_some_and(|own| own != value) {
            extra.remove(name);
            taken.push(name.to_owned());
        }
    }
    if replaces_guarded_shaders(extra.text("BUNT_FAST_COMPUTE_SHADERS")) {
        extra.remove("BUNT_FAST_COMPUTE_SHADERS");
        taken.push("BUNT_FAST_COMPUTE_SHADERS".to_owned());
    }
    taken
}

/// The fast compute shaders run last. All of them, or one of these four, replace guarded FinalGather and history
/// shaders. Other lists and an explicit Off are fine.
fn replaces_guarded_shaders(list: &str) -> bool {
    static GUARDED: OnceLock<Regex> = OnceLock::new();
    let guarded = GUARDED.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|,)\s*(2dc364df5d3278b8|940c2635dc1312f4|34fb51b8a0312e82|f0c91b4d2578f5bf)\s*(?:,|$)",
        )
        .expect("a valid pattern")
    });
    is_one_of(list, &["1", "on", "true", "yes", "all"]) || guarded.is_match(list)
}

/// The shaders of the lighting fix, under `bin\shader-replace`. A fast compute shader with the same hash cannot stand in
/// for them.
pub const LIGHTING: [&str; 12] = [
    "radeon-lighting/4e816e1ef600ddcf",
    "radeon-lighting/559d9f0184e15fe3",
    "radeon-lighting/b1eb5db361c10621",
    "radeon-lighting/c07823591d4c66c0",
    "radeon-lighting/f22a76fcb967ee59",
    "radeon-lighting/f607780aa8e502d0",
    "radeon-lighting/finalgather-static/2dc364df5d3278b8",
    "radeon-lighting/finalgather-static/940c2635dc1312f4",
    "radeon-lighting/lighting-history/34fb51b8a0312e82",
    "radeon-lighting/lighting-history/f0c91b4d2578f5bf",
    "radeon-lighting/lighting-history/stability/34fb51b8a0312e82",
    "fast-cs/b1317a69b11072be",
];

/// `Test-RadeonLightingFiles`.
pub fn has_radeon_lighting(shaders: &Path) -> bool {
    let there = |name: &&str| shaders.join(format!("{name}.compute.dxil")).is_file();
    LIGHTING.iter().all(there)
}

/// `Test-MeshGuardGpu`: the cards whose drivers fail on the game's indirect mesh draws.
pub fn is_mesh_guard_gpu(hw: &Hardware) -> bool {
    static CARDS: OnceLock<Regex> = OnceLock::new();
    let cards = CARDS.get_or_init(|| {
        Regex::new(r"(?i)\bRX\s*(6700\s*(M|XT)|7900\s*XTX?)\b").expect("a valid pattern")
    });
    cards.is_match(&hw.gpu)
}

/// `Set-UploadPolicy`. Auto keeps the shipped direct feed. Advanced switches are applied last.
pub fn set_upload(s: &Settings, e: &mut Pairs) {
    let direct = !is_one_of(s.get("UploadMode"), &["Staged", "Off"]);
    e.set("BUNT_FEED_DIRECT", i32::from(direct));
    if s.is("UploadMode", "Off") {
        e.set("BUNT_GPU_UPLOAD", 0);
    }
    if s.on("DirectObjects") {
        e.set("BUNT_OBJECT_DIRECT", 1);
    }
    if s.is("DirectObjects", "Off") {
        e.set("BUNT_OBJECT_DIRECT", 0);
    }
    // Without a word the engine has it on.
    e.set("BUNT_PIECES_DIRECT", i32::from(s.on("DirectPieces")));
    let reserve = s.get("UploadReserve");
    if let Some(size) = ["512", "1024", "2048"]
        .iter()
        .find(|size| reserve.eq_ignore_ascii_case(&format!("{size} MB")))
    {
        e.set("BUNT_UPLOAD_RESERVE_MB", size);
    }
}

/// `Set-StreamPolicy`. The engine picks a profile for the graphics card it runs on, which may differ from the
/// launcher's on a PC with two; explicit budgets still win.
pub fn set_stream(hw: &Hardware, s: &Settings, series_s: bool, e: &mut Pairs) {
    let managed = !s.is("MemoryManagement", "Off");
    set_missing(e, "BUNT_MEMORY_AUTO", i32::from(managed));
    if !s.is("StreamBudget", "Auto") {
        set_missing(e, "BUNT_STREAM_AUTO", 0);
        return;
    }
    // Keep the native admission budget for required UI loads.
    if hw.is_amd {
        set_missing(e, "BUNT_STREAM_KEEP_TOTAL", 1);
    }
    // The explicit reclaim opt-in for larger cards works without the automatic choice of a profile. Its pool settings
    // can still be overridden.
    if hw.vram_gb > 12 && e.text("BUNT_VRAM_RECLAIM") == "1" && managed {
        set_missing(e, "BUNT_STREAM_AUTO", 1);
    }
    // The engine takes the default floor from the active console. Explicit floors stay.
    if e.text("BUNT_STREAM_AUTO") == "1" {
        let floor = if series_s { 2000 } else { 3600 };
        set_missing(e, "BUNT_STREAM_FLOOR_MB", floor);
    }
}

pub fn set_missing(e: &mut Pairs, name: &str, value: i32) {
    if !e.contains(name) {
        e.set(name, value);
    }
}

/// `Set-LensEffects`, for an engine that has them. Native leaves all of them out. The multiplier in F10 and the last
/// custom values stay when the preset changes.
pub fn set_lens_effects(s: &Settings, e: &mut Pairs) {
    if s.is("LensEffects", "Soft") {
        e.set("BUNT_STARBURST", 65);
        e.set("BUNT_LENS_GHOSTS", 50);
        e.set("BUNT_SOFT_BLOOM", 1);
        return;
    }
    for (key, name) in [
        ("StarburstStrength", "BUNT_STARBURST"),
        ("GhostStrength", "BUNT_LENS_GHOSTS"),
    ] {
        // 100 % is the game's own.
        let steps = (0..100).step_by(5).map(|n| n.to_string());
        let mut steps = steps.filter(|n| s.get(key).strip_suffix('%') == Some(n));
        if let Some(strength) = steps.next() {
            e.set(name, strength);
        }
    }
    let mut on = |key: &str, values: &[&str], name: &str| {
        if is_one_of(s.get(key), values) {
            e.set(name, 1);
        }
    };
    on("LensBloom", &["Soft"], "BUNT_SOFT_BLOOM");
    on("LensPrecision", &["Glare", "Both"], "BUNT_GLARE_PRECISION");
    on("LensPrecision", &["Bloom", "Both"], "BUNT_BLOOM_PRECISION");
    on(
        "LensExposure",
        &["Upscaler auto exposure"],
        "BUNT_UPSCALER_AUTO_EXPOSURE",
    );
}

/// `Set-ReflectionSettings`. Ultra traces car paint at full size with global illumination on High, which the engine uses
/// for such a session; an explicit pick stays on disk.
pub fn set_reflections(game: &mut Pairs, s: &Settings, low: bool) {
    let full = game
        .text("reflection_quality")
        .eq_ignore_ascii_case("ultra");
    game.set("full_size_reflections", if full { "on" } else { "off" });
    if low && s.is("D_global_illumination_quality", "Profile") {
        let quality = if full {
            "high"
        } else {
            LOW_GLOBAL_ILLUMINATION
        };
        game.set("global_illumination_quality", quality);
    }
}

/// `-in`: whether the value is one of these, whatever its case.
pub fn is_one_of(value: &str, list: &[&str]) -> bool {
    list.iter().any(|own| own.eq_ignore_ascii_case(value))
}
