//! The settings the plans are made for, on which PC and in which install.

use bunt_launcher::cli::Options;
use bunt_launcher::hardware::{Hardware, Screen};
use bunt_launcher::launch::{Menus, Run};
use bunt_launcher::schema::schema;

use super::pcs;

/// The installs, see `rooms.rs`.
pub const PLAIN: usize = 0;
pub const RX6000: usize = 1;
pub const OLD: usize = 2;
pub const TITLE: usize = 3;
/// With a `cpu-balance.json` each.
pub const BALANCED: std::ops::Range<usize> = 4..11;
/// With a render scale the engine advised for the settings as they come.
pub const ADVISED: usize = 11;
/// With NVIDIA's own file for DLSS.
pub const DLSS: usize = 12;
/// Advice for a session at full size.
pub const ADVISED_NATIVE: usize = 13;

pub const SCREEN: Screen = Screen {
    width: 2560,
    height: 1440,
};

#[derive(Clone)]
pub struct Case {
    /// To find a case again, and which ones belong together.
    pub name: String,
    pub room: usize,
    pub pc: usize,
    /// The adapter the engine named, under the Classic rules.
    pub updated: Option<usize>,
    pub run: Run,
    pub menus: Option<Menus>,
    pub screen: Screen,
    pub hdr: bool,
    pub rust_log: &'static str,
    pub options: Options,
    pub settings: Vec<(String, String)>,
    /// Also the text of the preview.
    pub preview: bool,
    /// The player's own settings wait for their return from *Console match*.
    pub saved: bool,
}

impl Default for Case {
    fn default() -> Self {
        Self {
            name: String::new(),
            room: PLAIN,
            pc: 0,
            updated: None,
            run: Run::Preview,
            menus: None,
            screen: SCREEN,
            hdr: false,
            rust_log: "",
            options: Options::default(),
            settings: vec![],
            preview: false,
            saved: false,
        }
    }
}

impl Case {
    fn with(mut self, settings: &[(&str, &str)]) -> Self {
        let own = settings
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()));
        self.settings.extend(own);
        self
    }
}

/// Settings that others depend on, switched on together so that those can show what they do.
pub const EVERYTHING: &[(&str, &str)] = &[
    ("LensEffects", "Custom"),
    ("FwOn", "On"),
    ("AmdNrEnabled", "On"),
    ("AmdNrRuntime", "Auto"),
    ("FrameGen", "FSR 2x"),
    ("Kerosene", "On"),
    ("ModMenu", "On"),
    ("Hdr", "On"),
    ("Overlay", "On"),
    ("Multiplayer", "On"),
    ("AntiLag", "On"),
    ("SmoothOnce", "6"),
];

/// For the neural settings, which a plain pick of a frame generation would overrule.
const NEURAL: &[(&str, &str)] = &[("AmdNrQuickNr", "On"), ("AmdNrEnabled", "On")];

/// For the parts of *Hardware support*, on a PC that is small enough for all of them.
const HELPERS: &[(&str, &str)] = &[
    ("SupportPack", "Custom"),
    ("Extra", "BUNT_DSTORAGE_WORKERS=2"),
];

/// Every choice of every row, one at a time over the bases, on the five PCs of `pcs::EVERY`. `each/<base>/<PC>` is
/// the base itself, `each/<base>/<PC>/<key>=<value>` a choice.
fn each_choice(cases: &mut Vec<Case>) {
    let own = ["Extra", "GameDir", "TesterKey"];
    let keys: Vec<&str> = schema().defaults.iter().map(|(k, _)| k.as_str()).collect();
    for (base, settings) in [&[][..], EVERYTHING, NEURAL].into_iter().enumerate() {
        for pc in pcs::EVERY {
            let start = Case {
                name: format!("each/{base}/PC{pc}"),
                room: if pc == 2 { RX6000 } else { PLAIN },
                pc,
                run: if base == 0 { Run::Preview } else { Run::Play },
                ..Case::default()
            }
            .with(settings);
            let keys = keys.iter().filter(|key| !own.contains(key));
            for key in keys.filter(|key| base < 2 || key.starts_with("AmdNr")) {
                let hidden = hidden_values(key);
                let choices = schema().choices(key).iter().map(String::as_str);
                for value in choices.chain(hidden.iter().copied()) {
                    let mut case = start.clone().with(&[(key, value)]);
                    case.name = format!("{}/{key}={value}", start.name);
                    cases.push(case);
                }
            }
            cases.push(start);
        }
    }
    const PACK: &[&str] = &[
        "SupportPack",
        "PackStorage",
        "PackTextures",
        "PackRam",
        "PackApu",
        "PackDsp",
    ];
    for (base, pc, settings, keys) in [
        (3, pcs::SMALL, HELPERS, PACK),
        (3, pcs::SMALL_OLD, HELPERS, PACK),
        // Only a card without a profile of its own gets the one the player picked.
        (4, pcs::UNKNOWN, &[], &["Profile"]),
        (5, 2, &[("Upscaler", "NoExcuse-SR")], &["NoExcuseMode"]),
    ] {
        let start = Case {
            name: format!("each/{base}/PC{pc}"),
            pc,
            ..Case::default()
        }
        .with(settings);
        for key in keys {
            let choices = schema().choices(key).iter().map(String::as_str);
            for value in choices.chain(hidden_values(key).iter().copied()) {
                let mut case = start.clone().with(&[(key, value)]);
                case.name = format!("{}/{key}={value}", start.name);
                cases.push(case);
            }
        }
        cases.push(start);
    }
}

/// Values of settings without a row, and ones a row does not list.
fn hidden_values(key: &str) -> &'static [&'static str] {
    match key {
        "Profile" => &["RX 9000", "RX 7000", "RX 6000", "Other", "Ultra", "Auto"],
        "Ultrawide" => &[
            "Auto (this monitor)",
            "2560x1080 (21:9)",
            "3440x1440 (21:9)",
            "3840x1600 (21:9)",
            "5120x2160 (21:9)",
            "3840x1080 (32:9)",
            "5120x1440 (32:9)",
        ],
        "SmoothOnce" => &["", "0", "6", "7"],
        "StreamBudget" => &["1650", "1650 MB", "0 MB", "1650 mb", "MB"],
        "ShowUltraPill" | "CheckUpdatesOnPlay" => &["On", "Off"],
        "Shortcut" | "CrashSeen" | "ShaderOptSeen" | "ShaderDriverSeen" | "FlickerSaved" => &["1"],
        "CacheDir" => &["/somewhere/else"],
        "RayTracing" => &["Profile", "Off", "High"],
        "NativeFsrExact" => &["Auto", "Off", "On"],
        "GraphicsDriver" => &["DX12 (Default)", "RADV (Experimental)"],
        "FlickerProtection" => &["Auto", "Off", "Aggressive"],
        "AmdNrRayRegen" => &["Off", "FSR-RR (Native)"],
        // Saved before their rows went out. They still reach the game's file.
        "D_grass_lod" => &["0.25", "1.5"],
        "D_volumetrics_quality" => &["low", "high"],
        "AmdNrOtterRR" | "AmdNrQuickRr" | "AmdNrQuickPt" => &["On", "Off"],
        "AmdNrRrPreRdna4" | "AmdNrRrPathTraced" | "AmdNrRrSkinSmooth" | "AmdNrRrStability" => {
            &["Auto", "On", "Off"]
        }
        _ => &[],
    }
}

/// Values nobody picks: files of other versions, or edited by hand.
fn odd_values(cases: &mut Vec<Case>) {
    let odd = [
        "", "garbage", "on", "OFF ", "★ high", "3", "-1", "Custom", "100 %",
    ];
    for (key, default) in &schema().defaults {
        // By its name, so that a new setting does not give the others another PC.
        let n: usize = key.bytes().map(usize::from).sum();
        if ["Extra", "GameDir", "TesterKey"].contains(&key.as_str()) {
            continue;
        }
        let upper = default.to_uppercase();
        for (m, value) in odd.into_iter().chain([upper.as_str()]).enumerate() {
            let case = Case {
                name: format!("odd/{key}={value}"),
                pc: pcs::EVERY[(n + m) % 5],
                run: Run::Play,
                ..Case::default()
            };
            let base = if m % 2 == 0 { EVERYTHING } else { &[] };
            cases.push(case.with(base).with(&[(key, value)]));
        }
    }
}

/// Every PC with the settings as they come, with the older rules, and as a benchmark.
fn every_pc(cases: &mut Vec<Case>, pcs: &[Hardware]) {
    for (pc, hardware) in pcs.iter().enumerate() {
        let case = Case {
            name: format!("pc/PC{pc} {} {}", hardware.gpu, hardware.cpu),
            pc,
            ..Case::default()
        };
        cases.push(case.clone());
        // The Intel processors only differ in the balancing.
        if pc < 200 {
            let classic = case.clone().with(&[("ProfileRules", "Classic")]);
            cases.push(classic.clone());
            for updated in [0, 1, 2, 4, 6, pcs::POLARIS.start, pcs::OLDER.start] {
                cases.push(Case {
                    updated: Some(updated),
                    ..classic.clone()
                });
            }
            for room in [RX6000, OLD] {
                for engine in ["Auto", "Newest"] {
                    let case = Case {
                        room,
                        run: Run::Play,
                        ..case.clone()
                    };
                    cases.push(case.with(&[("Engine", engine), ("LensEffects", "Soft")]));
                }
            }
            for custom in [false, true] {
                cases.push(Case {
                    run: Run::Bench { custom },
                    ..case.clone()
                });
            }
        }
    }
}

/// Console match on every PC, whole and with one value that is not its own.
fn console_match(cases: &mut Vec<Case>, pcs: &[Hardware]) {
    let all: Vec<(&str, &str)> = schema()
        .console_match
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    for (pc, hardware) in pcs.iter().enumerate().take(pcs::CARDS.len()) {
        let case = Case {
            name: format!("console match/PC{pc} {}", hardware.gpu),
            pc,
            ..Case::default()
        };
        let case = case.with(&all).with(&[("Resolution", "1440p")]);
        for other in [
            ("Resolution", "Monitor"),
            ("D_reflection_quality", "medium"),
            ("D_lod_scale", "Profile"),
            ("D_directional_shadow_quality", "Profile"),
            // Their rows are gone, and what was saved for them is no pick of it.
            ("D_grass_lod", "1.5"),
            ("D_volumetrics_quality", "low"),
            ("Extra", "BUNT_VRS=1"),
        ] {
            cases.push(case.clone().with(&[other]));
            // It is on all the same, and a change is all that differs. The same in a start, and in no benchmark.
            let changed = case.clone().with(&[
                other,
                ("ShadowDistance", "low"),
                ("D_grass_lod", "1.5"),
                ("D_volumetrics_quality", "high"),
            ]);
            let changed = Case {
                saved: true,
                ..changed
            };
            cases.push(changed.clone());
            cases.push(Case {
                run: Run::Play,
                ..changed.clone().with(&[("Quality", "Auto")])
            });
            cases.push(Case {
                run: Run::Bench { custom: true },
                ..changed
            });
        }
    }
}

/// Each level on every PC, with every console, with picks of the player's own and where the level does not count.
fn quality_levels(cases: &mut Vec<Case>, pcs: &[Hardware]) {
    for (pc, hardware) in pcs.iter().enumerate().take(pcs::CARDS.len()) {
        for level in ["Low", "Medium", "High", "ultra", "Nonsense"] {
            let case = Case {
                name: format!("quality/{level}/PC{pc} {}", hardware.gpu),
                pc,
                ..Case::default()
            };
            let case = case.with(&[("Quality", level), ("Anisotropy", "Profile")]);
            cases.push(case.clone());
            for console in ["Series S", "PS5 Pro"] {
                cases.push(case.clone().with(&[("Console", console)]));
            }
            cases.push(case.clone().with(&[
                ("D_lod_scale", "1"),
                ("DrawDistance", "75%"),
                ("D_reflection_quality", "ultra"),
                ("D_directional_shadow_quality", "high"),
                ("Anisotropy", "Game"),
            ]));
            cases.push(case.clone().with(&[
                ("LegacyGpu", "Experimental"),
                ("D_reflection_quality", "low"),
                ("D_tex_lod_scale_global", "0.5"),
                ("D_local_shadow_quality", "low"),
                ("D_full_size_water", "on"),
            ]));
            cases.push(Case {
                room: OLD,
                run: Run::Play,
                ..case.clone()
            });
            cases.push(Case {
                run: Run::Bench { custom: false },
                ..case
            });
        }
    }
}

fn screens(cases: &mut Vec<Case>) {
    let sizes = [
        (0, 1080),
        (1280, 720),
        (1366, 768),
        (1600, 900),
        (1664, 936),
        (1680, 1050),
        (1920, 1080),
        (1920, 1200),
        (1919, 1079),
        (2560, 1080),
        (2560, 1440),
        (2560, 1600),
        (2879, 1620),
        (2880, 1800),
        (2881, 1621),
        (3440, 1440),
        (3839, 2159),
        (3840, 1080),
        (3840, 1600),
        (3840, 2160),
        (5120, 1440),
        (5120, 2160),
        (7680, 4320),
        (1080, 1920),
        (2000, 1080),
        (1998, 1080),
    ];
    for (width, height) in sizes {
        for pc in [0, 2, 3, 4, 13, 18, 23, 26, 27, 29] {
            for rules in ["Updated", "Classic"] {
                for (size, wide) in [("Profile", "Off"), ("Monitor", "Auto (this monitor)")] {
                    let case = Case {
                        name: format!("screen/{width}x{height}/PC{pc}"),
                        pc,
                        screen: Screen { width, height },
                        hdr: width % 3 == 0,
                        ..Case::default()
                    };
                    cases.push(case.with(&[
                        ("ProfileRules", rules),
                        ("Resolution", size),
                        ("Ultrawide", wide),
                        ("Hdr", "Auto"),
                    ]));
                }
            }
        }
    }
}

/// What the player wrote under Advanced switches, among it switches the launcher keeps for itself.
const EXTRAS: &[&str] = &[
    "BUNT_RADEON_LIGHTING=1",
    "BUNT_RADEON_LIGHTING=1;BUNT_ASYNC_COMPUTE=1;BUNT_GI_NORMALS=0;BUNT_ALIAS_SHARE=0",
    "BUNT_RADEON_LIGHTING=1;BUNT_FAST_COMPUTE_SHADERS=All",
    "BUNT_RADEON_LIGHTING=1;BUNT_FAST_COMPUTE_SHADERS=x, 34fb51b8a0312e82 ,y",
    "BUNT_RADEON_LIGHTING=1;BUNT_FAST_COMPUTE_SHADERS=b1317a69b11072be;BUNT_LOG=debug",
    "BUNT_RADEON_LIGHTING=1;BUNT_SHADER_REPLACE=C:\\shaders",
    "BUNT_RADEON_LIGHTING=0",
    "BUNT_SHADER_REPLACE=C:\\shaders",
    "BUNT_CPU_BALANCED=1",
    "BUNT_CPU_BALANCED=0",
    "BUNT_CPU_BALANCED=1;BUNT_SUBRENDER_WORKERS=3;BUNT_PRELOAD_CPU=1;BUNT_RECORD_PRIORITY=1",
    "BUNT_SUBRENDER_WORKERS=3;BUNT_PRELOAD_THREADS=2;BUNT_APU_WORKERS=2;BUNT_TITLE_PRIO_CLAMP=0",
    "BUNT_SUBRENDER_WORKERS=5",
    "BUNT_SUBMIT_AHEAD=0",
    "BUNT_HELPER_PRIORITY=above;BUNT_SUBMIT_AHEAD_PRIORITY=above;BUNT_SUBRENDER_ORDER=1;BUNT_TITLE_PRIO_CLAMP=Normal",
    "BUNT_RX6000_RENDER_AUTO=0;BUNT_RX7000_AUTO=Off",
    "BUNT_RX6000_LIVE_LANES=0;BUNT_RX7000_AUTO=1",
    "BUNT_NVIDIA_MESH_GUARD=0",
    "BUNT_STRICT_SHADERS=1;BUNT_NVIDIA_MESH_GUARD=1",
    "BUNT_DRIVE_BENCH=1",
    "BUNT_D3D12_DRED=0",
    "BUNT_D3D12_DRED=Off",
    "BUNT_D3D12_DRED=",
    "BUNT_D3D12_DRED=1;BUNT_COOP=host;BUNT_NATIVE_NR=pre,100,0",
    "BUNT_RT=off",
    "BUNT_RT=Off;BUNT_ALIAS_SHARE=1",
    "BUNT_IRRADIANCE_GUARD=1",
    "BUNT_ASYNC_COMPUTE=0",
    "BUNT_LIGHTING_TAA=1",
    "BUNT_FULL_SIZE_REFLECTIONS=1",
    "BUNT_MEMORY_AUTO=0",
    "BUNT_MEMORY_AUTO= off ;BUNT_STREAM_AUTO=1",
    "BUNT_STREAM_AUTO=1;BUNT_VRAM_RECLAIM=1",
    "BUNT_VRAM_RECLAIM=1",
    "BUNT_STREAM_FLOOR_MB=1000;BUNT_STREAM_KEEP_TOTAL=0",
    "BUNT_CARD_BUDGET_MB=7000",
    "BUNT_CARD_BUDGET_MB=7000 MB",
    "BUNT_ANTILAG2=0",
    "BUNT_ANTILAG2=1",
    "BUNT_ANTILAG2=",
    "BUNT_DRIVE_CAMERA=0",
    "BUNT_XESS_FG=2",
    "BUNT_XESS_FG=4;BUNT_FRAME_GENERATION=",
    "BUNT_FRAME_GENERATION=2x;BUNT_FRAME_GENERATOR=FSR",
    "BUNT_FRAME_GENERATION=4x",
    "BUNT_UPSCALER=off",
    " apu_workers=2 ; dsp_thread=1;; Bunt_Something=a b=c ;NOT_OURS=1;BUNT_BAD-NAME=1;BUNT_TWICE=1;BUNT_TWICE=2",
    "BUNT_LOG=",
    "BUNT_NO_MODS=0;BUNT_DOF=on",
    "BUNT_POLARIS_AUTO=0",
    "BUNT_GPU_PROFILE_SHOWN=stale;BUNT_POLARIS_AUTO=1",
    "BUNT_RDNA1_AUTO=False;BUNT_LEGACY_GPU=Experimental",
    "BUNT_LEGACY_GPU=Off;BUNT_SUPPORT_PACK=ram",
    "BUNT_DSTORAGE_AUTO_WORKERS=8;BUNT_DSTORAGE_WORKERS=4",
    "BUNT_GUARD_MESH_INDIRECT=Reported",
    "BUNT_MESH_GUARD_LITE=0;BUNT_MESH_BARRIER=off;BUNT_CABLE_BARRIER=",
    "BUNT_RX6000_TUNING=off",
    "BUNT_PRO_DETAIL=1",
    "BUNT_ADAPTIVE_FSR=0",
    "BUNT_ADAPTIVE_FSR= On ;BUNT_FSR_TARGET_FPS=50",
    "BUNT_ADAPTIVE_FSR=1;BUNT_FRAME_RATE=40",
    "BUNT_ADAPTIVE_FSR=1;BUNT_UPSCALER_SCALE=0.6",
    "BUNT_ALIAS_SHARE=1;BUNT_NATIVE_RENDER=1;BUNT_RDNA4=all",
    "BUNT_FAST_SIM=1",
    "BUNT_DYNAMIC_ASYNC=1;BUNT_BC7_DISK=1",
    "BUNT_PREPARE_AHEAD=1;BUNT_TRANSLATE_DEMAND=auto;BUNT_TRANSFER_LANES=1;BUNT_COPY_SHARED_BUDGET=;\
     BUNT_MIP_SAMPLE_SHADER=df939974040ca239;BUNT_SPARSE_UNMAP_BATCH=16",
    "BUNT_UPSCALER_BIAS=1;BUNT_RELAY_COPY_QUEUE=1;BUNT_WORLD_LIGHTING=",
    "BUNT_UPSCALER_BIAS=1;BUNT_ROAD_GRADIENTS=auto",
    "BUNT_SMEM_VEC=1;BUNT_BATCH_SIGNALS=1;BUNT_FED_HEAP_HIGH= ;BUNT_PIECES_DIRECT=1",
    "BUNT_FAST_SIM=;BUNT_PIECES_DIRECT= ",
    "BUNT_FAST_SIM=jobs;BUNT_GROUP_BARRIER_LISTS=1;BUNT_RECENT_PIPELINES=1",
];

fn advanced_switches(cases: &mut Vec<Case>) {
    // First without any, which the others are beside.
    for extra in [""].iter().chain(EXTRAS) {
        // 26: Polaris. 32: RX 5000. 48 and later: other processors and little memory.
        for pc in [0, 1, 2, 4, 7, 16, 18, 26, 32, 48, 54, 60, 87] {
            for (room, run) in [
                (PLAIN, Run::Preview),
                (RX6000, Run::Play),
                (OLD, Run::Play),
                (PLAIN, Run::Bench { custom: false }),
            ] {
                let case = Case {
                    name: format!("extra/PC{pc}/{room}/{extra}"),
                    room,
                    pc,
                    run,
                    rust_log: if pc == 7 { "info" } else { "" },
                    ..Case::default()
                };
                let quick = if pc % 3 == 1 { "Native Mochi" } else { "Off" };
                let settings = [
                    ("Extra", *extra),
                    ("AmdNrQuickNr", quick),
                    ("AntiLag", "On"),
                ];
                cases.push(case.with(&settings));
            }
        }
    }
}

/// The automatic profile of an RX 400 or 500: what turns it on and off, and two readings of the hardware that do not
/// agree on the card.
fn polaris(cases: &mut Vec<Case>) {
    let extras = [
        "",
        "BUNT_POLARIS_AUTO=0",
        "BUNT_POLARIS_AUTO=off",
        "BUNT_POLARIS_AUTO=Off",
        "BUNT_POLARIS_AUTO=OFF",
        "BUNT_POLARIS_AUTO=1",
        "BUNT_POLARIS_AUTO=",
        "BUNT_POLARIS_AUTO=false",
        "BUNT_POLARIS_AUTO=00",
        " bunt_polaris_auto= 0 ",
        "BUNT_POLARIS_AUTO=1;BUNT_POLARIS_AUTO=0",
        "BUNT_POLARIS_AUTO=0;BUNT_POLARIS_AUTO=on",
    ];
    let readings = [
        ("Updated", None),
        ("Classic", None),
        ("Classic", Some(0)),
        ("Classic", Some(pcs::POLARIS.start)),
        ("Classic", Some(pcs::POLARIS.end - 2)),
        ("Classic", Some(pcs::POLARIS.end - 1)),
    ];
    for pc in pcs::POLARIS.chain([0, 4]) {
        for extra in extras {
            for (rules, updated) in readings {
                for (profile, console, size) in [
                    ("Auto", "Profile", "Profile"),
                    ("auto", "Series X", "Monitor"),
                    ("Other", "Profile", "Profile"),
                    ("RX 6000", "Profile", "1440p"),
                ] {
                    let case = Case {
                        name: format!("polaris/PC{pc}/{updated:?}/{profile}/{extra}"),
                        pc,
                        updated,
                        ..Case::default()
                    };
                    cases.push(case.with(&[
                        ("Extra", extra),
                        ("ProfileRules", rules),
                        ("Profile", profile),
                        ("Console", console),
                        ("Resolution", size),
                    ]));
                }
            }
        }
    }
}

/// The other older cards: their own profile, what turns parts of it on and off, and what the player picks over it.
fn older(cases: &mut Vec<Case>) {
    let extras = [
        "",
        "BUNT_RDNA1_AUTO=0",
        "BUNT_RDNA1_AUTO=FALSE",
        "BUNT_RDNA1_AUTO=1",
        "BUNT_LEGACY_GPU=off",
        "BUNT_LEGACY_GPU=Experimental",
        "BUNT_LEGACY_GPU=auto",
        "BUNT_SHADER_REPLACE=C:\\shaders",
        "BUNT_LEGACY_GPU=experimental;BUNT_STREAM_AUTO=0",
        "BUNT_LEGACY_GPU=experimental;BUNT_MEMORY_AUTO=0",
    ];
    let picks: [&[(&str, &str)]; 14] = [
        &[],
        &[("GenericProfile", "On")],
        &[("Profile", "RX 6000")],
        &[("Profile", "High end")],
        &[("LegacyGpu", "Off")],
        &[("LegacyGpu", "Experimental")],
        &[("StreamBudget", "2048 MB")],
        &[("StreamBudget", "Game's own")],
        &[("SpeckleFilter", "Off")],
        &[("SpeckleFilter", "On")],
        &[("Console", "PS5 Pro")],
        &[
            ("D_texture_detail", "full"),
            ("D_volumetrics_quality", "medium"),
        ],
        &[("Resolution", "Monitor"), ("ProfileRules", "Classic")],
        &[("UpscaleQuality", "Quality"), ("FrameRate", "30")],
    ];
    let readings = [
        None,
        Some(0),
        Some(pcs::OLDER.start),
        Some(pcs::OLDER.end - 6),
    ];
    for pc in pcs::OLDER.chain([19]) {
        for (n, extra) in extras.into_iter().enumerate() {
            for (m, pick) in picks.into_iter().enumerate() {
                let bench = (n + m) % 7 == 3;
                let case = Case {
                    name: format!("older/PC{pc}/{n}/{m}"),
                    pc,
                    room: if (n * m) % 11 == 5 { OLD } else { PLAIN },
                    updated: readings[(pc + n + m) % 4],
                    run: match bench {
                        true => Run::Bench { custom: m % 2 == 0 },
                        false => Run::Preview,
                    },
                    ..Case::default()
                };
                let classic = case.updated.map(|_| ("ProfileRules", "Classic"));
                cases.push(
                    case.with(&[("Extra", extra)])
                        .with(classic.as_slice())
                        .with(pick),
                );
            }
        }
    }
}

/// The parts of *Hardware support*, beside switches that keep them out.
fn support(cases: &mut Vec<Case>, count: usize) {
    let extras = [
        "",
        "BUNT_DSTORAGE_WORKERS=2",
        "BUNT_DSTORAGE_WORKERS= 2 ;BUNT_DSTORAGE_PRIORITY=auto",
        "BUNT_DSTORAGE_WORKERS=2;BUNT_DSTORAGE_PRIORITY=normal",
        "BUNT_DSTORAGE_WORKERS=2;BUNT_STREAM_GUARD=0",
        "BUNT_DSTORAGE_WORKERS=2;BUNT_STREAM_GUARD=0;BUNT_STREAM_COOPERATE=off",
        "BUNT_DSTORAGE_WORKERS=3;BUNT_APU_WORKERS=1;BUNT_MIP_READ_POOL=0",
        "BUNT_MEMORY_AUTO=0;BUNT_DSP_WORKERS=1",
        "BUNT_COMPACT_HEAPS=0;DSP_THREAD=1",
        "BUNT_TEX_BLOCK_MB=8",
        "BUNT_TEST_VRAM_GB=6",
    ];
    // Around every step of the memory, and the small processors.
    for pc in pcs::CARDS.len()..count.min(pcs::CARDS.len() + 130) {
        for (n, extra) in extras.into_iter().enumerate() {
            let modes = ["Auto", "Custom", "Off"];
            let mode = modes[(pc + n) % 3];
            let mut case = Case {
                name: format!("support/PC{pc}/{n}/{mode}"),
                pc,
                room: if (pc + n) % 13 == 0 { OLD } else { PLAIN },
                run: match (pc + n) % 17 {
                    0 => Run::Bench { custom: false },
                    _ => Run::Preview,
                },
                ..Case::default()
            }
            .with(&[("Extra", extra), ("SupportPack", mode)]);
            case.options.irradiance_limit = (pc + n) % 19 == 0;
            let parts = [
                "PackStorage",
                "PackTextures",
                "PackRam",
                "PackApu",
                "PackDsp",
            ];
            for (bit, part) in parts.into_iter().enumerate() {
                let on = (pc * 7 + n * 3) >> bit & 1 == 1;
                case = case.with(&[(part, if on { "On" } else { "Off" })]);
            }
            cases.push(case);
        }
    }
}

/// The PS5 Pro's detail, the mesh guard's own profile and the scale the engine advises.
fn own_details(cases: &mut Vec<Case>, count: usize) {
    let picks: [&[(&str, &str)]; 9] = [
        &[],
        &[("GenericProfile", "On")],
        &[("D_global_illumination_quality", "high")],
        &[("D_global_illumination_quality", "medium")],
        &[("D_reflection_quality", "low")],
        &[
            ("D_volumetrics_quality", "low"),
            ("D_texture_streaming_quality", "low"),
        ],
        &[("Extra", "BUNT_PRO_DETAIL=0")],
        &[("Extra", "BUNT_PRO_DETAIL=1;BUNT_RT= Off ")],
        &[("Extra", "BUNT_PRO_DETAIL=2")],
    ];
    for pc in 0..count.min(pcs::CARDS.len() + 100) {
        for (n, pick) in picks.into_iter().enumerate() {
            let updated = [None, None, Some(0), Some(46)][(pc + n) % 4];
            let case = Case {
                name: format!("pro/PC{pc}/{n}"),
                pc,
                updated,
                ..Case::default()
            };
            let classic = updated.map(|_| ("ProfileRules", "Classic"));
            let console = if n == 8 { "Series X" } else { "PS5 Pro" };
            cases.push(
                case.with(&[("Console", console)])
                    .with(classic.as_slice())
                    .with(pick),
            );
        }
    }
    let on = "BUNT_ADAPTIVE_FSR=1";
    for (n, pick) in [
        &[("Extra", on)][..],
        &[("Extra", "BUNT_ADAPTIVE_FSR=yes"), ("FrameRate", "60")],
        &[("Extra", on), ("FrameRate", "50")],
        &[("Extra", on), ("FrameRate", "120")],
        &[("Extra", on), ("FrameRate", "30 game, 60 shown")],
        &[("Extra", on), ("UpscaleQuality", "Quality")],
        &[("Extra", on), ("Upscaler", "XeSS")],
        &[("Extra", on), ("Upscaler", "DittoSR (Experimental)")],
        &[("Extra", on), ("Upscaler", "FSR 4.1.2 Lite (Experimental)")],
        &[("Extra", on), ("GenericProfile", "On")],
        &[("Extra", "BUNT_ADAPTIVE_FSR=2")],
        &[],
        &[("Extra", on), ("UpscaleQuality", "Native")],
    ]
    .into_iter()
    .enumerate()
    {
        for run in [Run::Play, Run::Bench { custom: false }] {
            for pc in [0, 1] {
                let native = pick.contains(&("UpscaleQuality", "Native"));
                let case = Case {
                    name: format!("advised/{n}/PC{pc}"),
                    room: if native { ADVISED_NATIVE } else { ADVISED },
                    pc,
                    run,
                    ..Case::default()
                };
                cases.push(case.with(pick));
            }
        }
    }
    for upscaler in [
        "DittoSR (Experimental)",
        "FSR 4.1.2 Lite (Experimental)",
        "NoExcuse-SR",
        "FSR 4 INT8 Exact (RX 6000/7000)",
        "FSR 4 FP8 Exact (RX 9000)",
    ] {
        for version in ["Auto", "3.1 (FSR 3.1)", "4.0 (FSR 4)"] {
            for fg in [
                "Off",
                "FSR 2x",
                "XeSS 2x",
                "XeSS 4x (OptiScaler)",
                "ANR 2x (OptiScaler)",
            ] {
                for own in [
                    ("Multiplayer", "On"),
                    ("AmdNrEnabled", "On"),
                    ("Taa", "Off"),
                    ("Extra", "BUNT_DRIVE_BENCH=1"),
                    ("Extra", "BUNT_UPSCALER=off"),
                    ("Extra", "BUNT_FSR_VERSION=3.1"),
                    ("Extra", "BUNT_FSR_PATH=C:\\fsr"),
                    ("NoExcuseMode", "Balanced"),
                    ("NoExcuseMode", "performance"),
                    ("Theme", "Windows"),
                ] {
                    for pc in [0, 2, 3, 4] {
                        let case = Case {
                            name: format!("upscaler/{upscaler}/{version}/{fg}/{own:?}/PC{pc}"),
                            pc,
                            run: Run::Play,
                            ..Case::default()
                        };
                        cases.push(case.with(&[
                            ("Upscaler", upscaler),
                            ("FsrVersion", version),
                            ("FrameGen", fg),
                            own,
                        ]));
                    }
                }
            }
        }
    }
}

/// *Experimental lighting* beside the ray tracing it turns off, and the trial for NVIDIA cards with 4 GB beside
/// everything that takes a part of it back.
fn trials(cases: &mut Vec<Case>, pcs: &[Hardware]) {
    for light in ["Profile", "off", "low", "medium", "high"] {
        for extra in [
            "",
            "BUNT_SCREEN_LIGHT=0",
            "BUNT_SCREEN_LIGHT=1",
            "BUNT_SCREEN_LIGHT=",
            "BUNT_RT=on",
            "BUNT_RT=off",
            "BUNT_RT=;BUNT_PRO_DETAIL=1",
        ] {
            for console in ["Profile", "PS5 Pro"] {
                for pc in [0, 1] {
                    let case = Case {
                        name: format!("light/{light}/{extra}/{console}/PC{pc}"),
                        pc,
                        ..Case::default()
                    };
                    cases.push(case.with(&[
                        ("D_screen_lighting", light),
                        ("Extra", extra),
                        ("Console", console),
                    ]));
                }
            }
        }
    }
    let picks: [&[(&str, &str)]; 17] = [
        &[],
        &[("LegacyGpu", "Auto")],
        &[("ProfileRules", "Classic")],
        &[("Console", "PS5 Pro")],
        &[("FrameRate", "20"), ("D_lod_scale", "1.5")],
        &[("FrameRate", "15"), ("DrawDistance", "50%")],
        &[("StreamBudget", "2100 MB"), ("D_grass_lod", "1.0")],
        &[("StreamBudget", "Game's own")],
        &[("MemoryManagement", "Off")],
        &[("Upscaler", "FSR"), ("D_screen_lighting", "medium")],
        &[("Upscaler", "XeSS"), ("D_particle_quality", "high")],
        &[("Upscaler", "Off")],
        &[("Taa", "Off")],
        &[("FrameGen", "XeSS 2x")],
        &[("FrameGen", "FSR 2x"), ("UpscaleQuality", "Quality")],
        &[("AmdNrEnabled", "On"), ("AmdNrRuntime", "Auto")],
        &[("D_screen_lighting", "off"), ("Multiplayer", "On")],
    ];
    let extras = [
        "",
        "BUNT_NVIDIA_4GB=0",
        "BUNT_NVIDIA_4GB=Off",
        "BUNT_NVIDIA_4GB=1",
        "BUNT_LEGACY_GPU=auto",
        "BUNT_RT=on;BUNT_AMBIENT=0;BUNT_REFLEX_SLEEP=1",
        "BUNT_UPSCALER=fsr",
        "BUNT_STREAM_FLOOR_MB=1600",
        "BUNT_STREAM_AUTO=0",
        "BUNT_STREAM_KEEP_TOTAL=0",
        "BUNT_MEMORY_AUTO=off",
        "BUNT_SHADOW_DISTANCE=high;BUNT_DLSS_PRESET=J",
    ];
    let names = ["GTX 1650 SUPER", "RTX 3050 Laptop GPU", "RTX 4090"];
    let of = |name: &str| pcs.iter().position(|pc| pc.gpu.contains(name)).unwrap();
    for pc in names.map(of) {
        for (n, extra) in extras.into_iter().enumerate() {
            for (m, pick) in picks.into_iter().enumerate() {
                let case = Case {
                    name: format!("nvidia/PC{pc}/{n}/{m}"),
                    pc,
                    room: if (n + m) % 3 == 0 { PLAIN } else { DLSS },
                    run: match (n + m) % 7 {
                        5 => Run::Bench { custom: true },
                        6 => Run::Tune,
                        _ => Run::Play,
                    },
                    ..Case::default()
                };
                let trial = [("LegacyGpu", "Experimental"), ("Extra", extra)];
                cases.push(case.with(&trial).with(pick));
            }
        }
    }
}

fn runs(cases: &mut Vec<Case>) {
    let menus = [
        None,
        Some((true, true)),
        Some((false, true)),
        Some((true, false)),
        Some((false, false)),
    ];
    for menus in menus {
        for (room, online, mods) in [
            (PLAIN, "On", "On"),
            (RX6000, "On", "On"),
            (PLAIN, "Off", "On"),
            (PLAIN, "Off", "Off"),
        ] {
            let case = Case {
                name: format!("menus/{menus:?}/{room}/{online}/{mods}"),
                room,
                run: Run::Play,
                menus: menus.map(|(vise, kerosene)| Menus { vise, kerosene }),
                ..Case::default()
            };
            cases.push(case.with(&[
                ("ModMenu", "On"),
                ("Kerosene", "On"),
                ("Multiplayer", online),
                ("Mods", mods),
            ]));
        }
    }
    for flags in 1..16 {
        let on = |bit| flags & bit != 0;
        let options = Options {
            irradiance_limit: on(1),
            rx6700_test: on(2),
            mesh_guard_test: on(4),
            mesh_lane_test: on(8),
            default_theme: false,
            plain_window: false,
            no_gui: false,
        };
        for pc in [0, 1, 2, 4, 13] {
            for run in [Run::Play, Run::Bench { custom: false }] {
                let case = Case {
                    name: format!("options/{flags}/PC{pc}"),
                    room: if pc == 2 { RX6000 } else { PLAIN },
                    pc,
                    run,
                    options: options.clone(),
                    ..Case::default()
                };
                cases.push(case.clone());
                cases.push(case.with(&[
                    ("Extra", "BUNT_RADEON_LIGHTING=1"),
                    ("D_reflection_quality", "ultra"),
                ]));
            }
        }
    }
    for room in (TITLE..TITLE + 1).chain(BALANCED) {
        for run in [
            Run::Preview,
            Run::Play,
            Run::Tune,
            Run::Bench { custom: false },
            Run::Bench { custom: true },
        ] {
            for extra in [
                "",
                "BUNT_CPU_BALANCED=1",
                "BUNT_X=1",
                "BUNT_NATIVE_NR=pre,100,0",
            ] {
                for threads in ["Auto", "Max"] {
                    let case = Case {
                        name: format!("runs/{room}/{run:?}/{extra}"),
                        room,
                        run,
                        ..Case::default()
                    };
                    cases.push(case.with(&[
                        ("Extra", extra),
                        ("CompileThreads", threads),
                        ("CrashData", "Next game"),
                        ("SmoothOnce", "6"),
                    ]));
                }
            }
        }
    }
}

/// What no other case has: switches that the launcher sets after the player's own.
fn rest(cases: &mut Vec<Case>) {
    for (n, (room, settings)) in [
        (
            TITLE,
            [
                ("Extra", "BUNT_GPU_PROFILE_SHOWN=x;BUNT_RELEASE=1;BUNT_ANTILAG2=0;BUNT_NO_MODS=0;BUNT_SDL_PATH=x"),
                ("Engine", "Newest"),
            ],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        for run in [Run::Preview, Run::Play] {
            let case = Case {
                name: format!("rest/{n}/PC2"),
                room,
                pc: 2,
                run,
                ..Case::default()
            };
            cases.push(case.with(&settings));
        }
    }
}

pub fn all(pcs: &[Hardware]) -> Vec<Case> {
    let mut cases = Vec::new();
    each_choice(&mut cases);
    odd_values(&mut cases);
    every_pc(&mut cases, pcs);
    quality_levels(&mut cases, pcs);
    console_match(&mut cases, pcs);
    screens(&mut cases);
    advanced_switches(&mut cases);
    polaris(&mut cases);
    older(&mut cases);
    support(&mut cases, pcs.len());
    own_details(&mut cases, pcs.len());
    trials(&mut cases, pcs);
    runs(&mut cases);
    rest(&mut cases);
    // Only Play is shown as text.
    for case in &mut cases {
        case.preview = case.room == TITLE && !case.run.is_bench();
    }
    cases
}
