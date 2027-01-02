//! What a launch uses: `Get-Launch` and the rules before it.

pub mod console_match;
pub mod engine;
pub mod intel;
pub mod links;
pub mod policy;
pub mod profile;
pub mod quality;

mod cpu;
mod facts;
pub(crate) mod holds;
mod picture;
mod plan;
mod preview;
mod summary;
mod support;
mod switches;

use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::sync::Arc;
use std::{fs, io};

use serde_json::{Value, json};

use crate::actions::{Refusal, Reply, reply};
use crate::ctx::Ctx;
use crate::files;
use crate::hardware::{Hardware, Screen};
use crate::pairs::Pairs;
use crate::settings::Settings;

pub use cpu::has_own_compilers;
pub use facts::support_of;
pub use links::set_frame_gen_key;
pub use preview::{dry_run_in, dry_run_lines, preview_lines};

/// What the plan is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    /// To show: `Get-Launch $hw $s`.
    Preview,
    /// To play: `-ForGame`.
    Play,
    /// A step of Tune.
    Tune,
    /// The benchmark. `custom`: with settings of the tester's own, `_Bench` is `custom` and not `1`.
    Bench { custom: bool },
}

impl Run {
    /// `$s.Contains('_Bench')`.
    pub fn is_bench(self) -> bool {
        matches!(self, Self::Bench { .. })
    }
}

/// Whether the mod menus could be set up; `None` for a plan that is only shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Menus {
    pub vise: bool,
    pub kerosene: bool,
}

/// `$l.Opti`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opti {
    /// `xefg`, `anr`, `lite`, `dittosr` or `noexcuse`. The last three only stand in for the upscaler.
    pub mode: String,
    /// The mode of NoExcuse-SR: 0 is *Quality*, 1 *Balanced*, 2 *Performance*.
    pub sr_mode: u32,
    pub count: u32,
    pub upscaler: String,
    pub fsr31: bool,
}

/// What a benchmark run finds out about the CPU balancing.
#[derive(Clone, Debug, PartialEq)]
pub struct CpuTrial {
    /// The engine, the PC and the policy it is about.
    pub key: String,
    /// The average and the lows of the run with balancing, for the second run to compare with.
    pub first: Option<(f64, f64)>,
}

/// Where a benchmark run writes to, and what `bench-watch.ps1` has to do.
#[derive(Clone, Debug, PartialEq)]
pub struct BenchRun {
    /// `$benchDir`.
    pub dir: PathBuf,
    /// Not the standard lap, also because of a route of the tester's own (`next-route.txt`).
    pub custom: bool,
    pub trial: Option<CpuTrial>,
}

impl BenchRun {
    /// Makes the folder, with `cpu-trial.json` when the run decides about the CPU balancing. `Get-Launch` does this
    /// itself; here a plan changes nothing, so whoever starts the benchmark does it first.
    pub fn prepare(&self) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let Some(trial) = &self.trial else {
            return Ok(());
        };
        let mut text = json!({ "Key": trial.key });
        if let Some((fps, low)) = trial.first {
            text["Fps"] = json!(fps);
            text["Low"] = json!(low);
        }
        files::write_whole(
            &self.dir.join("cpu-trial.json"),
            format!("\u{feff}{text:#}\r\n").as_bytes(),
        )
    }
}

/// `$l`, what `Get-Launch` returns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The engine's switches, `$l.Env`.
    pub env: Pairs,
    /// The engine's arguments, `$l.Cmd`.
    pub cmd: Vec<String>,
    /// The game's own settings, `$l.Game`.
    pub game: Pairs,
    /// In English, as in the PowerShell launcher; it is also written to the log.
    pub summary: String,
    /// What a player compares with others, `$l.Headline`: level, size, upscaler and frame rate.
    pub headline: String,
    pub opti: Option<Opti>,
    /// `$l.AmdNr`: its fields by their PowerShell names (`Proxy`, `FgMode`, `Count`, `Runtime`, ...), as text. A
    /// `$true` is `True`, a `$null` is missing.
    pub amdnr: Option<Pairs>,
    pub release: String,
    pub capture_once: bool,
    pub cpu_policy: String,
    pub flicker_engine: String,
    pub nvidia_mesh_available: bool,
    /// An NVIDIA card with 4 GB that gets its own lighter detail, `$l.Nvidia4GB`.
    pub nvidia_4gb: bool,
    /// The engine picks DLSS by itself, and FSR where it cannot: `$l.AutoDlss`.
    pub auto_dlss: bool,
    pub lighting_available: bool,
    pub lighting_default: bool,
    pub lighting_conflicts: Vec<String>,
    /// For a benchmark. Call its `prepare` before the start.
    pub bench: Option<BenchRun>,
    pub suited: Suited,
}

/// What the choice *Profile* stands for on the rows of the picture, whatever they are set to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Suited {
    pub console: &'static str,
    pub resolution: &'static str,
    /// `Monitor` is no choice of the row: the engine takes a scale that fits the monitor.
    pub quality: &'static str,
    pub upscaler: &'static str,
    pub rate: &'static str,
    /// The console that runs, whose own values the game keeps where the profile has none.
    pub runs: String,
}

/// What a plan reads of the PC beside its hardware.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surroundings {
    /// The primary monitor's size.
    pub screen: Screen,
    /// `Test-WindowsHdr`: HDR is on in Windows.
    pub hdr: bool,
    /// `RUST_LOG` is set: logging was asked for.
    pub rust_log: bool,
    /// Workers of the game's sound set for the whole PC: `APU_WORKERS` and `DSP_THREAD`, names without `BUNT_`.
    pub apu_workers: bool,
    pub dsp_thread: bool,
    /// `$OwnSwitches`: what the launcher's environment says about features that wait for their measurement.
    pub own: Pairs,
    /// `$updatedHardware`: with the adapter the engine named, while the plan is for the one the Classic rules use.
    pub adapter: Option<Hardware>,
    /// The player's own settings wait for their return from *Console match*.
    pub matched: bool,
}

fn surroundings(ctx: &Ctx, settings: &Settings) -> Surroundings {
    let classic = settings.is("ProfileRules", "Classic");
    Surroundings {
        screen: ctx.machine.screen(),
        hdr: ctx.machine.hdr(),
        rust_log: std::env::var_os("RUST_LOG").is_some_and(|filter| !filter.is_empty()),
        apu_workers: std::env::var_os("APU_WORKERS").is_some(),
        dsp_thread: std::env::var_os("DSP_THREAD").is_some(),
        own: holds::own(),
        adapter: classic.then(|| (*ctx.machine.get()).clone()),
        matched: crate::play::is_match_saved(&ctx.install.root),
    }
}

/// `Get-Launch`. Reads files of the install, changes nothing.
pub fn plan(
    ctx: &Ctx,
    hardware: &Hardware,
    settings: &Settings,
    run: Run,
    menus: Option<Menus>,
) -> Plan {
    plan_in(
        ctx,
        hardware,
        settings,
        run,
        menus,
        &surroundings(ctx, settings),
    )
}

/// `plan` for a PC whose monitor and Windows are as given.
pub fn plan_in(
    ctx: &Ctx,
    hardware: &Hardware,
    settings: &Settings,
    run: Run,
    menus: Option<Menus>,
    around: &Surroundings,
) -> Plan {
    plan::plan(ctx, hardware, settings, run, menus, around)
}

/// The plan for the settings as they are, to show.
pub fn preview(ctx: &Ctx) -> Plan {
    let settings = ctx.settings();
    plan(
        ctx,
        &ctx.machine.for_rules(&settings),
        &settings,
        Run::Preview,
        None,
    )
}

/// A truth value as PowerShell writes it.
fn boolean(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

/// 32 random hexadecimal digits, for the name of a new folder: `[guid]::NewGuid().ToString('N')`.
fn new_id() -> String {
    let [a, b] = [(); 2].map(|()| RandomState::new().hash_one(std::process::id()));
    format!("{a:016x}{b:016x}")
}

pub fn begin(_: &Arc<Ctx>) {}

pub fn refresh(ctx: &Arc<Ctx>) {
    ctx.fact("launch", &facts::read(ctx));
}

pub fn action(ctx: &Arc<Ctx>, name: &str, _: Value) -> Reply {
    match name {
        // `Copy Launch Info`: the window puts it on the clipboard.
        "info" => reply(preview::launch_info(ctx)),
        // `Copy Test Info`, the same way.
        "testInfo" => reply(console_match::test_info(ctx)),
        _ => Err(Refusal::Unknown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::schema;
    use crate::testing;

    fn trial(first: Option<(f64, f64)>) -> Option<CpuTrial> {
        let key = "cpu-v4|Ryzen".to_owned();
        Some(CpuTrial { key, first })
    }

    /// An older version can have read the same `bunt.ini`, and *Upscaler* has names that only a newer one knew.
    #[test]
    fn no_upscaler_that_can_be_picked_is_taken_for_none() {
        let test = testing::ctx("launch-upscalers");
        for choice in schema().choices("Upscaler") {
            test.ctx.change(&[("Upscaler", choice)]).unwrap();
            let sent = preview(&test.ctx).env.text("BUNT_UPSCALER").to_owned();
            let expected = match choice.as_str() {
                "Game" | "Off" => "off",
                "XeSS" => "xess",
                _ => "fsr",
            };
            assert_eq!(sent, expected, "{choice}");
        }
    }

    #[test]
    fn dualsense_profile_reaches_launch_and_respects_extra() {
        let test = testing::ctx("launch-dualsense");
        let ctx = &test.ctx;
        assert!(!preview(ctx).env.contains("BUNT_DUALSENSE"));
        ctx.change(&[
            ("DsWireless", "On"),
            ("DsGyro", "1.5"),
            ("DsTouch", "Split"),
            ("DsSwipeUp", "Cross"),
            ("DsSwipeRight", "Off"),
            ("DsLight", "Off"),
            ("DsStrength", "Medium"),
            ("DsGain", "0"),
            ("DsSpeaker", "Off"),
            ("Extra", "BUNT_DS_TRIGGER_STRENGTH=weak"),
        ])
        .unwrap();
        let sent = preview(ctx).env;
        for (key, value) in [
            ("BUNT_DUALSENSE", "1"),
            ("BUNT_DS_BT_AUDIO", "1"),
            ("BUNT_DS_GYRO", "1.5"),
            ("BUNT_DS_TOUCHPAD", "split"),
            ("BUNT_DS_SWIPE_UP", "cross"),
            ("BUNT_DS_SWIPE_RIGHT", "off"),
            ("BUNT_DS_LIGHTBAR", "off"),
            ("BUNT_DS_TRIGGER_STRENGTH", "weak"),
            ("BUNT_HAPTICS_GAIN_DB", "0"),
            ("BUNT_DUALSENSE_SPEAKER", "off"),
        ] {
            assert_eq!(sent.text(key), value, "{key}");
        }
        ctx.change(&[
            ("DsWireless", "Off"),
            ("DsGyro", "Off"),
            ("DsTouch", "Off"),
            ("Extra", ""),
        ])
        .unwrap();
        let sent = preview(ctx).env;
        assert!(!sent.contains("BUNT_DUALSENSE"));
        assert!(!sent.contains("BUNT_DS_BT_AUDIO"));
        assert_eq!(sent.text("BUNT_DS_TRIGGER_STRENGTH"), "medium");
    }

    #[test]
    fn every_frame_rate_and_every_detail_reaches_the_game() {
        let test = testing::ctx("launch-rows");
        for choice in schema().choices("FrameRate") {
            test.ctx.change(&[("FrameRate", choice)]).unwrap();
            let sent = preview(&test.ctx).game.text("frame_rate").to_owned();
            let linked = links::linked(links::RATE, choice);
            match choice.as_str() {
                "Profile" => assert_eq!(sent, "60"),
                "30 game, 60 shown" => assert_eq!(sent, "30"),
                _ => assert_eq!(Some(sent.as_str()), linked, "{choice}: F10 knows it too"),
            }
        }
        let rows = schema().places().filter(|row| row.key.starts_with("D_"));
        for row in rows {
            let last = row.choices.last().unwrap();
            let name = row.key.trim_start_matches("D_");
            let sent = |pick: &str| {
                test.ctx.change(&[(row.key, pick)]).unwrap();
                let game = preview(&test.ctx).game;
                game.get(name).map(str::to_owned)
            };
            assert_eq!(
                sent(last).as_deref(),
                Some(last.trim_start_matches("★ ")),
                "{name}"
            );
            // F10 has its own exposure, which the profile leaves alone.
            assert_eq!(sent("Profile").is_some(), name != "exposure", "{name}");
        }
    }

    /// It can stop the game for good: no processor gets it by itself, and the player's own word counts on every one.
    #[test]
    fn recording_order_is_only_what_the_player_set() {
        let test = testing::ctx("launch-order");
        let intel = |cpu: &str, cores, threads| Hardware {
            cpu: format!("Intel(R) Core(TM) {cpu}"),
            cpu_vendor: "GenuineIntel".to_owned(),
            threads,
            cpu_layout: Some(crate::hardware::CpuLayout {
                cores,
                threads,
                fast: 6,
                fast_threads: 12,
                classes: 2,
                middle: cores - 6,
            }),
            ..Hardware::default()
        };
        let sent = |pc: &Hardware, extra: &str, name: &str| {
            let mut settings = test.ctx.settings();
            settings.set("Extra", extra);
            let plan = plan(&test.ctx, pc, &settings, Run::Preview, None);
            plan.env.get(name).map(str::to_owned)
        };
        let (had_it, other) = (intel("i5-13600KF", 14, 20), intel("i5-12600K", 10, 16));
        for pc in [&had_it, &other, &Hardware::default()] {
            let order = |extra: &str| sent(pc, extra, "BUNT_SUBRENDER_ORDER");
            assert_eq!(order(""), None, "{}", pc.cpu);
            assert_eq!(order("BUNT_CPU_BALANCED=1"), None, "{}", pc.cpu);
            for own in ["1", "0"] {
                let extra = format!("BUNT_SUBRENDER_ORDER={own}");
                assert_eq!(order(&extra).as_deref(), Some(own), "{}", pc.cpu);
            }
        }
        // The profile of another model is as it was, and is not for the one beside it.
        let submit = "BUNT_SUBMIT_AHEAD_PRIORITY";
        assert_eq!(sent(&other, "", submit).as_deref(), Some("above"));
        assert_eq!(sent(&had_it, &format!("{submit}=above"), submit), None);
    }

    #[test]
    fn a_benchmark_gets_its_folder_and_what_it_compares() {
        let test = testing::ctx("launch-bench");
        let run = |name: &str, trial| BenchRun {
            dir: test.dir().join("bunt/bench").join(name),
            custom: false,
            trial,
        };
        let read = |bench: &BenchRun| -> Value {
            let text = fs::read_to_string(bench.dir.join("cpu-trial.json")).unwrap();
            serde_json::from_str(text.strip_prefix('\u{feff}').unwrap()).unwrap()
        };
        let first = run("a", trial(None));
        first.prepare().unwrap();
        assert_eq!(read(&first), json!({ "Key": "cpu-v4|Ryzen" }));
        let second = run("b", trial(Some((61.5, 44.0))));
        second.prepare().unwrap();
        assert_eq!(
            read(&second),
            json!({ "Key": "cpu-v4|Ryzen", "Fps": 61.5, "Low": 44.0 })
        );
        let plain = run("c", None);
        plain.prepare().unwrap();
        assert!(plain.dir.is_dir() && !plain.dir.join("cpu-trial.json").exists());
    }

    #[test]
    fn a_benchmark_whose_folder_cannot_be_made_says_so() {
        let test = testing::ctx("launch-bench-blocked");
        test.file("bunt/bench", "a file where the folder should be");
        let dir = test.dir().join("bunt/bench/run");
        let bench = BenchRun {
            dir,
            custom: false,
            trial: trial(None),
        };
        assert!(bench.prepare().is_err());
    }

    #[test]
    fn only_the_known_action_answers() {
        let test = testing::ctx("launch-action");
        let text = action(&test.ctx, "info", Value::Null).unwrap();
        assert!(text.as_str().unwrap().starts_with("BUNT launch info"));
        assert!(matches!(
            action(&test.ctx, "stock", Value::Null),
            Err(Refusal::Unknown)
        ));
    }

    #[test]
    fn a_change_of_the_settings_changes_the_dock_at_once() {
        let test = testing::ctx("launch-dock");
        refresh(&test.ctx);
        let summary = |test: &testing::Test| {
            test.facts()["launch"]["summary"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert!(summary(&test).contains("60 fps"), "{}", summary(&test));
        test.ctx.change(&[("FrameRate", "Uncapped")]).unwrap();
        let started = std::time::Instant::now();
        refresh(&test.ctx);
        let took = started.elapsed();
        assert!(
            summary(&test).contains(", no frame limit"),
            "{}",
            summary(&test)
        );
        // Milliseconds in truth; this only notices something slow that slipped in.
        assert!(took.as_millis() < 500, "{took:?}");
    }
}
