//! `bunt`: the command-line front end.
//!
//! Every command reads the user's own files and writes only to stdout or to
//! the user's cache directory (outside the repository).

mod advisor;
mod agility;
mod ahead;
mod aim_range;
mod allocator;
mod async_passes;
mod census;
mod copyback;
mod even_step;
mod fast_sim;
mod fog;
mod heap_events;
mod sent_table;
mod hooks;
mod inspect;
mod job_pools;
mod job_wakes;
mod load_workers;
mod mips;
mod mods;
mod native_render;
mod no_rt;
#[cfg(windows)]
mod nvprofile;
mod phase_order;
mod pieces;
mod rain;
mod recording;
mod run;
mod shader;
mod subrender;
mod texture_api;
mod translate;
mod weather;
mod ziplogs;

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};

/// The process's allocator: mimalloc, whose per-thread heaps keep the
/// translation workers and the title's threads from queueing on the system
/// heap's locks. It replaces no `malloc`: only what goes through Rust's
/// global allocator comes from mimalloc, while the title's CRT `malloc`,
/// `XMemVirtualAlloc`, the graphics runtime and the driver keep the system's
/// heaps and `VirtualAlloc`, and no block is freed by an allocator other than
/// its own. `allocator::hold_defaults` has its settings.
#[cfg(not(feature = "diagnostics"))]
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// In diagnostics builds every block of ours is counted on its way to
/// mimalloc (`bunt_gpu` `copystat`'s memory lines).
#[cfg(feature = "diagnostics")]
#[global_allocator]
static HEAP: bunt_gpu::Counting<mimalloc::MiMalloc> = bunt_gpu::Counting(mimalloc::MiMalloc);

#[derive(Parser)]
#[command(
    name = "bunt",
    version,
    about = "Run an Xbox Series title natively on Windows"
)]
struct Cli {
    /// Display language (e.g. en, de, fr, pl, tr, zh-CN, zh-TW, auto).
    #[arg(long, global = true, value_name = "TAG")]
    lang: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Report CPU-visible VRAM and D3D12 upload support for the selected GPU.
    GpuProbe,
    /// Replay one local BC1 dispatch capture on D3D12 and compare its output.
    ReplayBc1 { file: PathBuf },
    /// Replay one local screen lighting dispatch and compare the pre-HUD pixels.
    ReplayLight {
        file: PathBuf,
        /// Run the native depth restoration draw before the lighting dispatch.
        #[arg(long)]
        restore_depth: bool,
    },
    /// Rebuild the recorded frame composition on D3D12 and compare every output.
    ReplayFrame {
        file: PathBuf,
        /// Inspect an output pixel at each command, formatted as x,y.
        #[arg(long)]
        pixel: Option<String>,
    },
    /// Report usable CPU features without opening or starting a title.
    CpuProbe,
    /// Snapshot verified translated shaders for memory-mapped cache reads.
    PackShaders,
    /// Write the list of the title's pipelines that a build has in it
    /// (`known-pipelines.bin`) anew, with what other PCs created.
    PackPipelines {
        /// The list to write.
        to: PathBuf,
        /// `created-pipelines.bin` of those PCs, whose pipelines come first.
        from: Vec<PathBuf>,
    },
    /// Activate a complete extracted replacement folder for the next launch.
    InstallShaders { folder: PathBuf },
    /// Switch back to the previous replacement pack.
    RollbackShaders,
    /// Summarise one PE image: headers, sections, imports, TLS, build id.
    Inspect {
        file: PathBuf,
        /// List every imported function.
        #[arg(long)]
        imports: bool,
        /// List every exported function.
        #[arg(long)]
        exports: bool,
    },
    /// Aggregate the imports of every PE image under the given paths and
    /// show which ones our runtime covers. Defaults to the game directory
    /// (`BUNT_GAME_DIR`).
    Census {
        paths: Vec<PathBuf>,
        /// Do not count host pass-through as covered.
        #[arg(long)]
        strict: bool,
        /// List every missing `dll!function`, most used first.
        #[arg(long)]
        missing: bool,
    },
    /// List the `dll!export` pairs an import library describes.
    LibExports {
        lib: PathBuf,
        /// List every export, not just per-DLL counts.
        #[arg(long)]
        list: bool,
    },
    /// Find shader containers in files or directories (also inside engine
    /// archives, if uncompressed) and report their layout.
    ShaderInfo {
        paths: Vec<PathBuf>,
        /// Print one line per container found.
        #[arg(long)]
        verbose: bool,
        /// Also list the decoded native instructions (implies --verbose).
        #[arg(long)]
        disasm: bool,
    },
    /// Emit a diagnostic pixel shader for one sample into a new DXIL file.
    FeedbackShader {
        input: PathBuf,
        output: PathBuf,
        #[arg(long)]
        instruction: usize,
        #[arg(long)]
        texture: u32,
        #[arg(long)]
        feedback: u32,
    },
    /// Run every shader found (containers, SGD5 files) through the
    /// translator and report what it cannot handle yet.
    Translate {
        paths: Vec<PathBuf>,
        /// Check emitted DXIL with dxil.dll's validator (`BUNT_DXIL`,
        /// else the newest Windows SDK's).
        #[arg(long)]
        validate: bool,
        /// Also create a host D3D12 pipeline for each emitted shader.
        #[arg(long)]
        pipelines: bool,
        /// Print one line per program and outcome.
        #[arg(long)]
        list: bool,
        /// Worker threads (default: every logical core).
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Prepare, map and bind a title executable; with --execute, run it.
    Run {
        exe: PathBuf,
        /// What unimplemented imports do when called.
        #[arg(long, value_enum, default_value_t = Unimplemented::Trap)]
        unimplemented: Unimplemented,
        /// Disable host pass-through (everything must be implemented by us).
        #[arg(long)]
        strict: bool,
        /// Actually start the title. Without it, stop after binding.
        #[arg(long)]
        execute: bool,
        /// Console profile. PS5 Pro selects the game's graphics preset on Series X hardware.
        #[arg(long, value_enum, default_value_t = Console::SeriesX)]
        console: Console,
        /// The title's budget for streamed memory (texture levels and
        /// geometry) in MB, in place of the one it sets for the console it
        /// sees: for a card with less memory than that console. Lower
        /// only; the title drops levels to fit.
        #[arg(long, value_name = "MB")]
        stream_budget: Option<u64>,
        /// The budget of the card's memory the layer goes by, in MB, in
        /// place of the system's where it is lower: for a card other
        /// programs share, or to run as a smaller card.
        #[arg(long, value_name = "MB")]
        card_budget: Option<u64>,
        /// Arguments for the title, after `--` (it reads the whole command
        /// line; a title that relaunches itself passes some).
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Show the paths the environment gives (`BUNT_GAME_DIR`,
    /// `BUNT_CACHE_DIR`, `BUNT_DATA_DIR`) and check them.
    Config,
    /// Bundle the latest logs and settings into a `.zip` with the Windows
    /// username stripped out for safe bug reports.
    ZipLogs,
    /// Prepare the disk cache for known shader pipelines without starting the game.
    /// The game loads cached pipelines and can compile new ones during play.
    Precompile,
    /// Save a portable controls profile or import one with a backup. Close the game first.
    Bindings {
        /// Read this file into the active bindings instead of exporting.
        #[arg(long)]
        import: bool,
        file: PathBuf,
    },
    /// Import a readable ASAV story file into a free manual slot while offline.
    ImportPs5Save {
        #[arg(required_unless_present = "list_slots", conflicts_with = "list_slots")]
        file: Option<PathBuf>,
        /// Show existing profiles and available manual slots without writing.
        #[arg(long, conflicts_with_all = ["slot","profile"])]
        list_slots: bool,
        /// Existing profile name as printed by --list-slots.
        #[arg(long)]
        profile: Option<String>,
        /// Eight hexadecimal digits. Optional with just one local title.
        #[arg(long)]
        title: Option<String>,
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=15))]
        slot: Option<u32>,
    },
    /// Transfer a trusted, engine/adapter/driver-specific cache backup offline.
    ShaderArchive {
        root: PathBuf,
        file: PathBuf,
        identity: String,
        #[arg(long)]
        restore: bool,
    },
    /// Give a new cache folder the lists of what the title drew before, from
    /// another one. Never compiled code. Close the game first.
    TakePipelineLists {
        /// The cache folder to take them from.
        from: PathBuf,
        /// The one that gets them. It keeps every list it has.
        to: PathBuf,
    },
    /// Check cached driver pipelines offline. Close the game first.
    RepairPipelines {
        /// Rename damaged entries to .damaged for rebuilding on next use.
        #[arg(long)]
        apply: bool,
    },
    /// Inspect or set NVIDIA's shader heap (driver setting `0x001ABC0F`) to
    /// 1024 or 2048 MiB to prevent `0x887A0005` Device Lost crashes.
    #[cfg(windows)]
    NvProfile {
        /// Set the shader heap to 1024 or 2048 MiB (requires Administrator).
        #[arg(long, value_name = "MB")]
        mb: Option<u32>,
        /// Remove the "BUNT (shader heap)" profile (requires Administrator).
        #[arg(long)]
        remove: bool,
        /// Extra executable names to include alongside `bunt-engine.exe`.
        #[arg(long = "exe", value_name = "EXE")]
        exes: Vec<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Unimplemented {
    Trap,
    Zero,
}

#[derive(Clone, Copy, ValueEnum)]
enum Console {
    SeriesX,
    SeriesS,
    #[value(name = "ps5-pro")]
    Ps5Pro,
}

impl Console {
    fn model(self) -> bunt_hle::console::Console {
        match self {
            Self::SeriesX | Self::Ps5Pro => bunt_hle::console::Console::SeriesX,
            Self::SeriesS => bunt_hle::console::Console::SeriesS,
        }
    }
}

// Set process defaults before the first shader key or renderer option is
// read. The shader cache must see exactly the value the translator sees.
// Keep explicit settings (including "0") and all device eligibility checks.
fn launch_defaults(command: &Command) {
    let play = matches!(command, Command::Run { execute: true, .. });
    if !play && !matches!(command, Command::Precompile | Command::Translate { .. }) {
        return;
    }
    let default = |name: &str, value: &str| {
        if std::env::var_os(name).is_none() {
            // SAFETY: Windows supports updating this process's environment.
            // No title, renderer or shader workers have started yet.
            unsafe { std::env::set_var(name, value) };
        }
    };
    for (name, value) in HELD {
        default(name, value);
    }
    // The launchers send 0 here. Every shader made by a start without them has the 1 in its key,
    // and would be prepared again.
    default("BUNT_SMEM_VEC", "1");
    if play {
        // BUNT_NATIVE_BINDINGS inherits the native group. An explicit
        // group opt-out must also turn off bindings unless overridden.
        for key in [
            "BUNT_NATIVE_TRIALS",
            "BUNT_NATIVE_SLOTS",
            "BUNT_NATIVE_DYNAMIC",
            "BUNT_NATIVE_FIXED",
            "BUNT_PIECES_QUEUE",
        ] {
            default(key, "1");
        }
        // Settings the launchers have off.
        default("BUNT_PIECES_DIRECT", "0");
        default("BUNT_FAST_SIM", "0");
    }
}

/// Features that wait for their measurement, as the launcher holds them back (its
/// `launch/holds.rs` says why, one by one). Without these a start of the engine alone had all of
/// them on, a combination nobody plays: one part of `BUNT_RDNA4` lost an RX 9070 XT.
/// `BUNT_ALIAS_SHARE` is not here, as it goes by the card, for which the engine has the same rule
/// (`bunt_gpu`'s `cardmem::shares_on`). Nor is what would have shaders prepared again that such
/// starts have made: `BUNT_SMEM_VEC` (all of them), `BUNT_ROAD_GRADIENTS` (the road's) and the
/// part `place` of `BUNT_RDNA4`, which the launcher holds too, stay as they were.
const HELD: [(&str, &str); 21] = [
    ("BUNT_NATIVE_RENDER", "0"),
    ("BUNT_MIP_TILES", "0"),
    ("BUNT_VRR_HZ", "0"),
    ("BUNT_DYNAMIC_ASYNC", "0"),
    ("BUNT_BC7_DISK", "0"),
    ("BUNT_FOG_DEFAULT", "title"),
    ("BUNT_PREPARE_AHEAD", "0"),
    ("BUNT_TRANSLATE_DEMAND", "0"),
    ("BUNT_TRANSFER_LANES", "0"),
    ("BUNT_COPY_SHARED_BUDGET", "0"),
    ("BUNT_MIP_SAMPLE_SHADER", "0"),
    ("BUNT_SPARSE_UNMAP_BATCH", "0"),
    ("BUNT_RDNA4", "tiles,probe,limit,mips,prebuild,place"),
    ("BUNT_RELAY_COPY_QUEUE", "0"),
    ("BUNT_WORLD_LIGHTING", "0"),
    ("BUNT_UPSCALER_BIAS", "0"),
    ("BUNT_BATCH_SIGNALS", "0"),
    ("BUNT_FED_HEAP_HIGH", "0"),
    ("BUNT_GROUP_BARRIER_LISTS", "0"),
    ("BUNT_RECENT_PIPELINES", "0"),
    ("BUNT_RETAIN_GEOMETRY", "0"),
];

#[cfg(test)]
mod held_tests {
    use super::*;

    /// What the launcher sends for each feature it holds, read from its source, but for those that
    /// go by something else and those that key shaders ([`HELD`]).
    fn launcher() -> Vec<(&'static str, String)> {
        let source = include_str!("../../../launcher/src-tauri/src/launch/holds.rs");
        let body = source.split("fn hold(").nth(1).unwrap().split("fn card_gb").next().unwrap();
        // (The list for the RX 9000 is a constant there.)
        let rdna4 = source.split("const RDNA4: &str = \"").nth(1).unwrap().split('"').next().unwrap();
        let mut held = Vec::new();
        for call in body.split("self.hold_at(").skip(1) {
            let mut words = call.split(')').next().unwrap().split(',').map(str::trim);
            let mut text = || words.next().unwrap();
            let (name, value) = (text().trim_matches('"'), call.split_once(',').unwrap().1);
            let value = value.split(");").next().unwrap().trim();
            match name {
                "BUNT_ALIAS_SHARE" => {
                    assert_eq!(value, "share");
                    let rule = "let shares = self.adapter.is_amd || self.card_gb() < 16;";
                    assert!(body.contains(rule), "the launcher has another rule than `cardmem::shares_on`");
                }
                "BUNT_ROAD_GRADIENTS" => assert_eq!(value, "road"),
                "BUNT_SMEM_VEC" => assert_eq!(value, "\"0\""),
                // (By the row *Texture sharpness*, whose own value is off.)
                "BUNT_UPSCALER_BIAS" => {
                    assert_eq!(value, "if sharp { \"1\" } else { \"0\" }");
                    held.push((name, "0".to_owned()));
                }
                "BUNT_RDNA4" => {
                    assert_eq!(value, "RDNA4");
                    held.push((name, format!("{rdna4},place")));
                }
                _ => held.push((name, value.trim_matches('"').to_owned())),
            }
        }
        held
    }

    #[test]
    fn a_start_without_the_launcher_holds_what_the_launcher_holds() {
        const CHILD: &str = "BUNT_TEST_HELD";
        let held = launcher();
        assert_eq!(held.len(), HELD.len());
        // Nothing held here is in the key of every shader.
        assert!(HELD.iter().all(|(name, _)| !bunt_shader::SWITCHES.contains(name)));
        if std::env::var_os(CHILD).is_some() {
            // SAFETY: this test is the only one of its process.
            unsafe { std::env::set_var("BUNT_MIP_TILES", "1") };
            launch_defaults(&Command::Precompile);
            for (name, value) in held {
                // (What is asked for stays.)
                let value = if name == "BUNT_MIP_TILES" { "1" } else { &value };
                assert_eq!(std::env::var(name).as_deref(), Ok(value), "{name}");
            }
            // The keys of the shaders such starts have made.
            assert_eq!(std::env::var("BUNT_SMEM_VEC").as_deref(), Ok("1"));
            assert!(std::env::var_os("BUNT_ROAD_GRADIENTS").is_none());
            return;
        }
        let test = std::thread::current();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child.args(["--exact", test.name().unwrap()]).env(CHILD, "1");
        for name in held.iter().map(|h| h.0).chain(["BUNT_SMEM_VEC", "BUNT_ROAD_GRADIENTS"]) {
            child.env_remove(name);
        }
        let out = child.output().unwrap();
        let told = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && told.contains("1 passed"), "{told}{}", String::from_utf8_lossy(&out.stderr));
    }
}

fn main() -> Result<()> {
    allocator::hold_defaults();
    // Before anything reads a switch.
    let unheard = bunt_names::switches::adopt();
    bunt_names::switches::tell_mods();
    bunt_core::logging::init();
    if !unheard.is_empty() {
        tracing::warn!(names = %unheard.join(", "), "switches given twice: the value of BUNT_... counts");
    }
    // Before any library or thread of ours takes the low 4 GiB: the title's
    // 32-bit memory needs nearly all of it (`bunt_hle::reserve_low_bank`).
    bunt_hle::reserve_low_bank();
    bunt_tracy::thread_name("bunt-main");
    bunt_tracy::wait_for_profiler();
    let cli = Cli::parse();
    launch_defaults(&cli.command);
    bunt_core::i18n::initialize(cli.lang.as_deref());
    // Offline commands have no mapped title. Play uses the result of the actual
    // reflection setup instead, including F10 changes made since launcher preview.
    if matches!(
        &cli.command,
        Command::Precompile | Command::Translate { .. }
    ) && std::env::var("BUNT_FULL_SIZE_REFLECTIONS").as_deref() == Ok("1")
    {
        bunt_shader::native::enable_full_size_reflections();
    }
    match cli.command {
        Command::GpuProbe => Ok(bunt_gpu::rebar::probe()?),
        Command::ReplayFrame { file, pixel } => {
            let at = pixel
                .as_deref()
                .map(|s| -> Result<[u32; 2]> {
                    let (x, y) = s.split_once(',').ok_or_else(|| anyhow::anyhow!("expected x,y"))?;
                    Ok([x.parse()?, y.parse()?])
                })
                .transpose()?;
            for line in bunt_gpu::planes::replay::run(&file, at).map_err(anyhow::Error::msg)? {
                println!("{line}");
            }
            Ok(())
        }
        Command::ReplayLight { file, restore_depth } => {
            let count = if restore_depth {
                bunt_gpu::replay_depth(&file)?
            } else {
                bunt_gpu::replay_light(&file)?
            };
            println!("Screen lighting matched {count} pixels");
            Ok(())
        }
        Command::ReplayBc1 { file } => {
            let blocks = bunt_gpu::gpu_decode::replay_file(&file).map_err(anyhow::Error::msg)?;
            println!("BC1 replay matched {blocks} blocks");
            Ok(())
        }
        Command::CpuProbe => {
            // Use runtime detection, including OS vector state. This is an
            // inventory, not authorization to run unsupported instructions.
            #[cfg(target_arch = "x86_64")]
            {
                macro_rules! report {
                    ($($feature:tt),+) => {
                        $(println!("{}={}", $feature, std::is_x86_feature_detected!($feature));)+
                    };
                }
                report!("sse4.2", "popcnt", "avx", "avx2", "fma", "f16c", "bmi1", "bmi2", "lzcnt");
            }
            #[cfg(not(target_arch = "x86_64"))]
            println!("x86_64=false");
            println!("title_compatibility=unverified");
            Ok(())
        }
        Command::Inspect {
            file,
            imports,
            exports,
        } => inspect::run(&file, imports, exports),
        Command::Census {
            paths,
            strict,
            missing,
        } => census::run(paths, strict, missing),
        Command::LibExports { lib, list } => inspect::lib_exports(&lib, list),
        Command::ShaderInfo {
            paths,
            verbose,
            disasm,
        } => shader::run(paths, verbose || disasm, disasm),
        Command::FeedbackShader {
            input,
            output,
            instruction,
            texture,
            feedback,
        } => {
            use bunt_shader::emit::{
                SamplerFeedback, translate_with_sampler_feedback, validator::Validator,
            };
            use std::io::Write;
            let source = std::fs::read(input)?;
            let target = SamplerFeedback {
                instruction,
                texture_descriptor: texture,
                descriptor: feedback,
            };
            let mut probe = translate_with_sampler_feedback(&source, target)
                .map_err(|e| anyhow::anyhow!("{e:?}"))?;
            let mut validator = Validator::load(Validator::default_path().as_deref())
                .map_err(anyhow::Error::msg)?;
            validator
                .validate(&mut probe.dxil)
                .map_err(anyhow::Error::msg)?;
            std::fs::File::create_new(output)?.write_all(&probe.dxil)?;
            Ok(())
        }
        Command::Translate {
            paths,
            validate,
            pipelines,
            list,
            jobs,
        } => {
            // `BUNT_VIEW_LIMIT=<null slot>`: translate as on a host whose view heap is capped
            // there, with the end of the title's slots that follows from it.
            if let Some(n) = view_limit_from_env(std::env::var("BUNT_VIEW_LIMIT").ok().as_deref()) {
                bunt_hle::translate_as_host(n);
            }
            translate::run(paths, validate, pipelines, list, jobs)
        }
        Command::Run {
            exe,
            unimplemented,
            strict,
            execute,
            console,
            stream_budget,
            card_budget,
            title_args,
        } => {
            // For the overlay's profile row (`bunt_gpu::overlay::perf`).
            // SAFETY: at the start, before any other thread reads the environment.
            unsafe {
                std::env::set_var(
                    "BUNT_CONSOLE_SHOWN",
                    match console {
                        Console::SeriesX => "SERIES X",
                        Console::SeriesS => "SERIES S",
                        Console::Ps5Pro => "PS5 PRO",
                    },
                )
            };
            if execute {
                bunt_gpu::session::boot("start");
                advisor::check();
                mods::load_mfg();
                mods::load_mods();
            }
            run::run(
                &exe,
                unimplemented,
                strict,
                execute,
                console,
                stream_budget,
                card_budget,
                &title_args,
            )
        }
        Command::Config => show_config(),
        Command::ZipLogs => ziplogs::run(),
        Command::Bindings { import, file } => {
            let backup = bunt_hle::modules::gameinput::mnk::transfer_profile(&file, import)
                .map_err(anyhow::Error::msg)?;
            if let Some(path) = backup {
                println!("Previous bindings saved to {}", path.display());
            }
            Ok(())
        }
        Command::ImportPs5Save {
            file,
            slot,
            title,
            list_slots,
            profile,
        } => {
            let root = bunt_core::Config::load()?.data_dir;
            let mut candidates = Vec::new();
            for entry in std::fs::read_dir(root)? {
                let entry = entry?;
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.len() == 8
                    && name.bytes().all(|b| b.is_ascii_hexdigit())
                    && title
                        .as_ref()
                        .is_none_or(|id| id.eq_ignore_ascii_case(&name))
                    && entry.file_type()?.is_dir()
                    && entry.path().join("saves").is_dir()
                {
                    candidates.push(entry.path().join("saves"));
                }
            }
            let [saves] = &candidates[..] else {
                anyhow::bail!("Select one existing title with --title");
            };
            use bunt_hle::modules::xgamesave::ps5;
            if list_slots {
                for (id, free) in ps5::free_slots(saves).map_err(anyhow::Error::msg)? {
                    println!("Profile {id:?}  Free manual slots {free:?}");
                }
                return Ok(());
            }
            let file = file.context("Choose a readable story save")?;
            let name = ps5::import_into(&file, saves, profile.as_deref(), slot)
                .map_err(anyhow::Error::msg)?;
            println!("Imported story save into {name}");
            Ok(())
        }
        Command::ShaderArchive {
            root,
            file,
            identity,
            restore,
        } => {
            let count = bunt_gpu::pipeline::archive::transfer(&root, &file, &identity, restore)?;
            println!("{count}");
            Ok(())
        }
        Command::TakePipelineLists { from, to } => {
            let taken = bunt_gpu::pipeline::take_lists(&from, &to)?;
            println!(
                "Pipelines taken  created {}  drawn {}  used {}  first drawn {}  quad masks {}  \
                 opening compute {}  slow compute {}  not known here {}",
                taken.created,
                taken.drawn,
                taken.used,
                taken.hot,
                taken.quads,
                taken.opening,
                taken.slow,
                taken.unknown
            );
            Ok(())
        }
        Command::RepairPipelines { apply } => {
            let dir = bunt_core::Config::load()?.cache_subdir("pipelines")?;
            let report = bunt_gpu::pipeline::repair_pipelines(&dir, apply)?;
            println!(
                "Pipelines checked {}  damaged {}  isolated {}  skipped {}",
                report.checked, report.damaged, report.isolated, report.skipped
            );
            for (path, error) in &report.left {
                println!("Not deleted {}  {error}", path.display());
            }
            if report.skipped > 0 {
                anyhow::bail!("Some entries were inaccessible or already had a backup");
            }
            Ok(())
        }
        Command::InstallShaders { folder } => {
            println!(
                "Active shader pack {}",
                bunt_gpu::shader_replace::update_pack(Some(&folder))?
            );
            Ok(())
        }
        Command::RollbackShaders => {
            println!(
                "Active shader pack {}",
                bunt_gpu::shader_replace::update_pack(None)?
            );
            Ok(())
        }
        Command::PackShaders => {
            let dir = bunt_core::Config::load()?.cache_subdir("shaders")?;
            println!(
                "Packed {} translations",
                bunt_gpu::shader_cache::pack_shaders(&dir)?
            );
            Ok(())
        }
        Command::PackPipelines { to, from } => {
            let lists = from.iter().map(std::fs::read).collect::<Result<Vec<_>, _>>()?;
            let (packed, counts) = bunt_gpu::pipeline::pack_lists(&lists)?;
            std::fs::write(&to, &packed)?;
            println!("{} bytes of {counts:?} pipelines", packed.len());
            Ok(())
        }
        Command::Precompile => {
            let began = std::time::Instant::now();
            let cfg = bunt_core::Config::load()?;
            bunt_hle::modules::d3d12x::use_shader_cache(cfg.cache_subdir("shaders")?);
            bunt_hle::modules::d3d12x::shader_replace::open().map_err(anyhow::Error::msg)?;
            ahead::look(cfg.game_dir.as_deref());
            let n = bunt_hle::modules::d3d12x::precompile().map_err(anyhow::Error::msg)?;
            bunt_gpu::shader_cache::audit_result()?;
            // The cache builds its first snapshot as shaders are read. Only
            // `pack-shaders` should walk every past translation and rebuild it.
            if n == 0 {
                println!(
                    "No pipeline jobs were queued. Play to record pipelines for later preparation."
                );
                std::process::exit(3);
            }
            println!(
                "done: {n} pipeline jobs processed in {:.1}s including cache writes",
                began.elapsed().as_secs_f64()
            );
            Ok(())
        }
        #[cfg(windows)]
        Command::NvProfile { mb, remove, exes } => {
            let own = std::env::current_exe()
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            let names = nvprofile::exe_names(own.as_deref(), &exes);
            if remove {
                nvprofile::remove()
            } else if let Some(mb) = mb {
                nvprofile::install(mb, &names)
            } else {
                nvprofile::status(&names)
            }
        }
    }
}

fn show_config() -> Result<()> {
    let cfg = bunt_core::Config::load()?;
    let game = match &cfg.game_dir {
        Some(p) if p.exists() => format!("{}", p.display()),
        Some(p) => format!("{}  (does not exist)", p.display()),
        None => "(not set)".to_owned(),
    };
    let tag = bunt_core::i18n::language();
    let lang_name = bunt_core::i18n::language_name(tag).unwrap_or(tag);
    println!("language    : {tag} ({lang_name})");
    println!("game_dir    : {game}");
    println!("cache_dir   : {}", cfg.cache_dir.display());
    println!("data_dir    : {}", cfg.data_dir.display());
    for p in cfg.game_dir.iter().chain([&cfg.cache_dir, &cfg.data_dir]) {
        if let Err(e) = bunt_core::ensure_outside_repo(p) {
            println!("POLICY VIOLATION: {e}");
        }
    }
    Ok(())
}

/// Paths given on the command line, or the game directory (`BUNT_GAME_DIR`).
pub(crate) fn default_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if !paths.is_empty() {
        return Ok(paths);
    }
    let game = bunt_core::Config::load()?.game_dir;
    anyhow::ensure!(
        game.is_some(),
        "no paths given and BUNT_GAME_DIR is not set"
    );
    Ok(game.into_iter().collect())
}

/// Parses the diagnostic null-slot override. Trim shell-added whitespace, as other BUNT switches do.
fn view_limit_from_env(value: Option<&str>) -> Option<u32> {
    value.and_then(|value| value.trim().parse().ok())
}

#[cfg(test)]
mod view_limit_tests {
    use super::view_limit_from_env;

    #[test]
    fn view_limit_accepts_shell_whitespace() {
        assert_eq!(view_limit_from_env(Some(" 1024 ")), Some(1024));
        assert_eq!(view_limit_from_env(Some("1024 ")), Some(1024));
        assert_eq!(view_limit_from_env(Some("\t1024\n")), Some(1024));
    }

    #[test]
    fn view_limit_ignores_missing_or_invalid_values() {
        for value in [None, Some(""), Some("   "), Some("abc"), Some("4294967296")] {
            assert_eq!(view_limit_from_env(value), None, "{value:?}");
        }
    }
}
