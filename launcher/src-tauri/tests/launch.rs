//! What a launch uses, for every choice of every setting and for every kind of PC: the plan of `launch::plan` is what
//! `tests/known/plans-*.txt` say. Those files are read to review a change: each line is a case with what it changes.
//!
//! They were written while the PowerShell launcher, which made the same plans for over 15,000 cases, was compared with
//! this one and both agreed.

#[path = "launch/cases.rs"]
mod cases;
#[path = "launch/pcs.rs"]
mod pcs;
#[path = "launch/rooms.rs"]
mod rooms;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use jaxe_launcher::ctx::Ctx;
use jaxe_launcher::hardware::Hardware;
use jaxe_launcher::ini::Document;
use jaxe_launcher::launch::{self, Plan, Run, Surroundings, engine, intel};
use jaxe_launcher::pairs::Pairs;
use jaxe_launcher::schema::schema;
use jaxe_launcher::settings::Settings;
use jaxe_launcher::testing::known;
use regex::Regex;

use cases::Case;

/// Between the lines of a field.
const PART: char = '\u{1f}';
const FIELDS: [&str; 23] = [
    "engine",
    "lens effects",
    "env",
    "cmd",
    "game",
    "summary",
    "headline",
    "opti",
    "amdnr",
    "release",
    "capture once",
    "cpu policy",
    "flicker engine",
    "nvidia mesh available",
    "lighting available",
    "lighting default",
    "lighting conflicts",
    "NVIDIA 4 GB",
    "automatic DLSS",
    "bench",
    "trial",
    "preview",
    "dry run",
];

type Fields = Vec<String>;

/// Settings that change nothing about a plan, and why. The test fails for one that is missing here and for one that
/// does change something.
const WITHOUT_EFFECT: &[(&str, &[&str])] = &[
    (
        "the launcher's own window and habits",
        &[
            "AutoHideHelp",
            "CheckUpdatesOnPlay",
            "CrashReports",
            "CrashSeen",
            "DiscordPresence",
            "Language",
            "ShaderDriverSeen",
            "ShaderOptSeen",
            "Shortcut",
            "ShowUltraPill",
            "UiScale",
        ],
    ),
    (
        "add-ons, which are files put in place before the start",
        &[
            "KeroseneChannel",
            "AddAutoUpdate",
            "AddContractor",
            "AddEmotes",
            "AddGarage",
            "AddHustling",
            "AddLeonida",
            "AddPandaMart",
            "AddProne",
            "AddProtagonist",
            "AddViceNet",
            "FixOwnOpti",
        ],
    ),
    (
        "the start adds them, and the preview shows them",
        &["CacheDir", "Intro", "NativeFsrExact"],
    ),
    (
        "the shadow test before a start",
        &["FlickerProtection", "FlickerSaved"],
    ),
    (
        "hidden: a launch takes both as Off",
        &["AmdNrOtterRR", "AmdNrRayRegen"],
    ),
    (
        "the step of the saved settings, which only reading them looks at",
        &["SmoothOnce"],
    ),
    (
        "without a use",
        &["AmdNrQuickPt", "AmdNrQuickRr", "RayTracing"],
    ),
];

fn defaults() -> Settings {
    Settings::read(&Document::parse(""))
}

fn table(pairs: &Pairs) -> String {
    let list: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect();
    list.join(&PART.to_string())
}

fn sorted(pairs: &Pairs) -> String {
    let mut list: Vec<_> = pairs.iter().collect();
    list.sort_by_key(|(name, _)| name.replace('_', " "));
    table(&list.into_iter().collect())
}

fn boolean(value: bool) -> String {
    if value { "True" } else { "False" }.to_owned()
}

fn join(list: &[String]) -> String {
    list.join(&PART.to_string())
}

/// This launcher's answer in the same form.
fn here(ctx: &Ctx, pcs: &[Hardware], case: &Case) -> Fields {
    let mut settings = defaults();
    for (key, value) in &case.settings {
        settings.set(key, value);
    }
    let pc = &pcs[case.pc];
    let around = Surroundings {
        screen: case.screen,
        hdr: case.hdr,
        rust_log: !case.rust_log.is_empty(),
        adapter: case.updated.map(|pc| pcs[pc].clone()),
        matched: case.saved,
        ..Surroundings::default()
    };
    let plan = launch::plan_in(ctx, pc, &settings, case.run, case.menus, &around);
    let program = engine::select(&ctx.install, pc, &settings, case.run);
    let lens = engine::can_use_lens_effects(&ctx.install, pc, &settings, case.run);
    let (preview, dry) = if case.preview {
        let mut arguments = vec!["run".to_owned()];
        arguments.extend(plan.cmd.iter().cloned());
        (
            launch::preview_lines(ctx, pc, &settings, &plan, &program, &arguments),
            launch::dry_run_in(ctx, pc, &settings, &around),
        )
    } else {
        (vec![], vec![])
    };
    let Plan {
        env,
        cmd,
        game,
        summary,
        headline,
        opti,
        amdnr,
        release,
        capture_once,
        cpu_policy,
        flicker_engine,
        nvidia_mesh_available,
        lighting_available,
        lighting_default,
        lighting_conflicts,
        nvidia_4gb,
        auto_dlss,
        bench,
        // For the window only: the PowerShell launcher has nothing like it to compare with.
        suited: _,
    } = plan;
    let opti = opti.map(|o| {
        // Those that only stand in for the upscaler have neither.
        let own = ["lite", "dittosr", "noexcuse"].contains(&o.mode.as_str());
        let [count, fsr31] = match own {
            true => [String::new(), String::new()],
            false => [o.count.to_string(), boolean(o.fsr31)],
        };
        let sr_mode = match o.mode.as_str() {
            "noexcuse" => o.sr_mode.to_string(),
            _ => String::new(),
        };
        [o.mode, count, o.upscaler, fsr31, sr_mode].join("|")
    });
    let trial = bench.as_ref().and_then(|bench| bench.trial.as_ref());
    let trial = trial.map(|trial| {
        let number = |n: Option<f64>| n.map(|n| n.to_string()).unwrap_or_default();
        let (fps, low) = (trial.first.map(|f| f.0), trial.first.map(|f| f.1));
        join(&[trial.key.clone(), number(fps), number(low)])
    });
    let bench = bench.map(|bench| if bench.custom { "custom" } else { "1" });
    vec![
        program.to_str().unwrap().to_owned(),
        boolean(lens),
        table(&env),
        join(&cmd),
        sorted(&game),
        summary,
        headline,
        opti.unwrap_or_default(),
        amdnr.as_ref().map(table).unwrap_or_default(),
        release,
        boolean(capture_once),
        cpu_policy,
        flicker_engine,
        boolean(nvidia_mesh_available),
        boolean(lighting_available),
        boolean(lighting_default),
        join(&lighting_conflicts),
        boolean(nvidia_4gb),
        boolean(auto_dlss),
        bench.unwrap_or_default().to_owned(),
        trial.unwrap_or_default(),
        join(&preview),
        join(&dry),
    ]
}

/// The names of new folders differ each time.
fn without_names(text: &str) -> String {
    static NAMES: OnceLock<Regex> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        Regex::new(r"(bench-)\d{8}-\d{6}-[0-9a-f]{32}|(bench-data.)[0-9a-f]{32}").unwrap()
    });
    names.replace_all(text, "${1}${2}<new>").into_owned()
}

/// What a case gives, one line for each thing, and what it is called in `known`.
struct Result {
    fields: Fields,
    lines: BTreeSet<String>,
}

impl Result {
    fn new(fields: Fields, rooms: &Path) -> Self {
        let rooms = rooms.to_string_lossy();
        let line = |line: &str| without_names(line).replace(&*rooms, "@").replace('\\', "/");
        let lines = FIELDS.iter().zip(&fields).flat_map(|(name, field)| {
            let lines = field.split(PART).filter(|line| !line.is_empty());
            lines.map(move |one| format!("{name}: {}", line(one)))
        });
        Self {
            lines: lines.collect(),
            fields,
        }
    }

    /// What is different from another one: a value that is new or changed, and a name that is gone.
    fn against(&self, base: &Self) -> Vec<String> {
        let name = |line: &str| {
            let is_pair = ["env:", "game:", "amdnr:"]
                .iter()
                .any(|kind| line.starts_with(kind));
            line.split_once('=')
                .filter(|_| is_pair)
                .map(|(name, _)| name.to_owned())
        };
        let names: BTreeSet<_> = self.lines.iter().filter_map(|line| name(line)).collect();
        let gone = base
            .lines
            .difference(&self.lines)
            .filter_map(|line| match name(line) {
                Some(name) => (!names.contains(&name)).then(|| format!("- {name}")),
                // The new one is enough.
                None if ["summary:", "headline:"]
                    .iter()
                    .any(|kind| line.starts_with(kind)) =>
                {
                    None
                }
                None => Some(format!("- {line}")),
            });
        let new = self
            .lines
            .difference(&base.lines)
            .map(|line| format!("+ {line}"));
        gone.chain(new).collect()
    }
}

/// What a case is called, without the PC, and what is special about it beside its settings.
fn title(case: &Case) -> String {
    let pc = format!("PC{}", case.pc);
    let parts = case
        .name
        .split('/')
        .filter(|part| part.split(' ').next() != Some(&pc));
    let own = parts.collect::<Vec<_>>().join("/");
    let plain = Case::default();
    let mut more = vec![];
    if case.run != plain.run {
        more.push(format!("{:?}", case.run));
    }
    if case.room != plain.room {
        more.push(format!("install {}", case.room));
    }
    if let Some(updated) = case.updated {
        more.push(format!("the engine names PC {updated}"));
    }
    if (case.screen.width, case.screen.height) != (plain.screen.width, plain.screen.height) {
        more.push(format!("{}x{}", case.screen.width, case.screen.height));
    }
    for (on, name) in [
        (case.hdr, "HDR"),
        (!case.rust_log.is_empty(), "RUST_LOG"),
        (case.saved, "matched"),
    ] {
        more.extend(on.then(|| name.to_owned()));
    }
    if let Some(menus) = case.menus {
        more.push(format!("{menus:?}"));
    }
    if case.options != plain.options {
        more.push(format!("{:?}", case.options));
    }
    let more = if more.is_empty() {
        String::new()
    } else {
        format!(" [{}]", more.join(", "))
    };
    let over = is_over_everything(case);
    let settings = case.settings.iter().filter(|(key, _)| key != "GameDir");
    let settings = settings.skip(if over { cases::EVERYTHING.len() } else { 0 });
    let settings = settings.map(|(key, value)| format!("{key}={value}"));
    // Most names have them already.
    let has = |setting: &String| {
        let value = setting.split_once('=').map_or("", |(_, value)| value);
        own.ends_with(setting.as_str()) || value.len() > 8 && own.contains(value)
    };
    let settings: Vec<_> = settings.filter(|setting| !has(setting)).collect();
    match own.split('/').next() {
        // Their names have all of it.
        Some("each") => own,
        Some("console match") => format!("{own}{more} {}", settings.last().map_or("", |last| last)),
        _ => format!(
            "{own}{more}{}{}",
            if over { " over everything " } else { " " },
            settings.join("; ")
        ),
    }
}

/// On top of the settings of `each/1`.
fn is_over_everything(case: &Case) -> bool {
    let given = case
        .settings
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()));
    case.settings.len() > cases::EVERYTHING.len()
        && given.zip(cases::EVERYTHING).all(|(a, b)| a == *b)
}

/// `0-3 7`.
fn ranges(numbers: &BTreeSet<usize>) -> String {
    let mut text = String::new();
    let mut all = numbers.iter().copied().peekable();
    while let Some(first) = all.next() {
        let mut last = first;
        while let Some(next) = all.next_if(|next| *next == last + 1) {
            last = next;
        }
        let one = if last == first {
            first.to_string()
        } else {
            format!("{first}-{last}")
        };
        text += &format!("{}{one}", if text.is_empty() { "" } else { " " });
    }
    text
}

/// A case on all its PCs: each change, and the PCs that have it where not all do.
#[derive(Default)]
struct Known {
    pcs: BTreeSet<usize>,
    lines: BTreeMap<String, BTreeSet<usize>>,
}

impl Known {
    fn text(&self, title: &str) -> String {
        let lines = self.lines.iter().map(|(line, pcs)| match *pcs == self.pcs {
            true => format!("\n  {line}"),
            false => format!("\n  {line} ({})", ranges(pcs)),
        });
        format!(
            "{title} on {}{}",
            ranges(&self.pcs),
            lines.collect::<String>()
        )
    }
}

#[test]
fn every_plan_is_the_one_that_is_known() {
    let pcs = pcs::all();
    let rooms = rooms::make(&pcs[0]);
    let mut cases = cases::all(&pcs);
    for case in &mut cases {
        if let Some(game) = rooms.list[case.room].game() {
            let game = game.to_str().unwrap().to_owned();
            case.settings.push(("GameDir".to_owned(), game));
        }
    }
    assert!(cases.len() > 12_000, "{} cases", cases.len());
    let mut ctxs: HashMap<(usize, String), Arc<Ctx>> = HashMap::new();
    let mut results: Vec<Result> = vec![];
    for case in &cases {
        let ctx = ctxs
            .entry((case.room, format!("{:?}", case.options)))
            .or_insert_with(|| rooms.list[case.room].ctx(&case.options));
        results.push(Result::new(here(ctx, &pcs, case), &rooms.dir));
    }

    // Each choice beside the base it is one of. The first case of another group on a PC beside that PC with the settings
    // as they come, and the others of the group beside this first one.
    let first = |name: &str| {
        cases
            .iter()
            .position(|case| case.name == name || case.name.starts_with(&format!("{name} ")))
    };
    let mut files: BTreeMap<String, Vec<(String, Known)>> = BTreeMap::new();
    let mut whole = vec![];
    for (at, (case, result)) in cases.iter().zip(&results).enumerate() {
        let mut parts = case.name.splitn(4, '/');
        let group = parts.next().unwrap();
        let is_plain =
            case.settings.is_empty() && case.run == Run::Preview && case.room == cases::PLAIN;
        let base = match (group, parts.next(), parts.next(), parts.next()) {
            ("each", Some(base), Some(pc), Some(_)) => Some(format!("each/{base}/{pc}")),
            ("each", ..) => None,
            ("pc", ..) if is_plain => (case.pc != 0).then(|| "pc/PC0".to_owned()),
            _ if is_over_everything(case) => Some(format!("each/1/PC{}", case.pc)),
            _ => Some(format!("pc/PC{}", case.pc)),
        };
        let like = |other: &Case| {
            let same = (other.pc, other.room, other.run) == (case.pc, case.room, case.run);
            same && other.name.split('/').next() == Some(group) && !is_over_everything(other)
        };
        let base = base.map(|name| {
            let usual = first(&name).unwrap_or_else(|| panic!("{name} is no case"));
            let is_own = ["each", "pc", "odd", "console match"].contains(&group);
            let beside = cases.iter().position(like).filter(|n| !is_own && *n < at);
            beside.unwrap_or(usual)
        });
        let Some(base) = base else {
            let lines: Vec<_> = result.lines.iter().cloned().collect();
            whole.push(format!("{}\n  {}", case.name, lines.join("\n  ")));
            continue;
        };
        let (title, lines) = (title(case), result.against(&results[base]));
        let title = match cases[base].name.split('/').next() == Some("pc") && group != "pc" {
            true => format!("{title} (beside the PC)"),
            false => title,
        };
        let file = files.entry(group.to_owned()).or_default();
        // One title can have the same PC twice.
        let free = file
            .iter()
            .rposition(|(name, known)| *name == title && !known.pcs.contains(&case.pc));
        let at = free.unwrap_or_else(|| {
            file.push((title, Known::default()));
            file.len() - 1
        });
        let known = &mut file[at].1;
        known.pcs.insert(case.pc);
        for line in lines {
            known.lines.entry(line).or_default().insert(case.pc);
        }
    }
    let list: Vec<_> = pcs
        .iter()
        .enumerate()
        .map(|(n, pc)| format!("{n}: {}, {}", pc.gpu, pc.cpu))
        .collect();
    known("plans-pcs", &list.join("\n"));
    known("plans-whole", &whole.join("\n"));
    for (group, cases) in files {
        let texts: Vec<_> = cases
            .iter()
            .map(|(title, known)| known.text(title))
            .collect();
        known(
            &format!("plans-{}", group.replace(' ', "-")),
            &texts.join("\n"),
        );
    }

    known(
        "intel",
        &names(&intel_here())
            .into_iter()
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let by_name = cases
        .iter()
        .zip(&results)
        .map(|(case, result)| (case.name.as_str(), &result.fields));
    every_setting_was_seen(&by_name.collect());
    let answers: Vec<_> = results
        .iter()
        .map(|result| result.fields.join(&PART.to_string()))
        .collect();
    every_branch_was_seen(&cases, &answers);
}

fn intel_here() -> String {
    let model = |m: intel::Model| {
        format!(
            "{} {} {} {} {}",
            m.name, m.fast, m.efficient, m.low_power, m.threads
        )
    };
    join(&intel::names().map(model).collect::<Vec<_>>())
}

fn names(list: &str) -> BTreeSet<&str> {
    list.split(PART).collect()
}

/// Each setting changed a plan somewhere, or is one of those known not to.
fn every_setting_was_seen(results: &BTreeMap<&str, &Fields>) {
    let mut seen = BTreeSet::new();
    let mut tried = BTreeSet::new();
    for (name, fields) in results {
        let mut parts = name.splitn(4, '/');
        let (Some("each"), Some(base), Some(pc), Some(own)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let key = own.split('=').next().unwrap();
        tried.insert(key);
        if **fields != *results[format!("each/{base}/{pc}").as_str()] {
            seen.insert(key);
        }
    }
    let known: BTreeSet<&str> = WITHOUT_EFFECT
        .iter()
        .flat_map(|(_, keys)| *keys)
        .copied()
        .collect();
    let without: BTreeSet<&str> = tried.difference(&seen).copied().collect();
    assert_eq!(without, known, "left: changed nothing, right: known to");
    let all: BTreeSet<&str> = schema().defaults.iter().map(|(k, _)| k.as_str()).collect();
    let untried: Vec<_> = all.difference(&tried).copied().collect();
    assert_eq!(
        untried,
        ["Extra", "GameDir", "TesterKey"],
        "tried elsewhere, or never read"
    );
}

/// The rare parts of a plan came up, so that a change of the cases cannot empty the test unnoticed.
fn every_branch_was_seen(cases: &[Case], answers: &[String]) {
    let count = |text: &str| {
        answers
            .iter()
            .filter(|answer| answer.contains(text))
            .count()
    };
    let texts = [
        "Radeon lighting (ignored JAXE_",
        "Radeon lighting unavailable",
        "PS5 Pro requires the newest engine",
        "1440p on Series S requires the newest engine",
        "936p on Series S requires the newest engine",
        "TAA kept on (frame gen)",
        "[ignored] JAXE_NATIVE_NR=",
        "Ryzen on",
        "Ryzen off",
        "overridden",
        "Intel Core on",
        "Intel hybrid on",
        "multiplayer compatibility file is missing",
        "setup failed",
        "native (TAA off)",
        "Anti-Lag 2 OFF",
        "BENCHMARK RUN",
        "JAXE_REPLAY_SCENE=1",
        "JAXE_NVIDIA_MESH_GUARD=1",
        "JAXE_RX6000_GATHER_OPT=1",
        "JAXE_RX7000_AUTO=1",
        "JAXE_FULL_SIZE_REFLECTIONS=1",
        "newest-rx6000",
        "--card-budget",
        "[ignored] ",
        "[overridden] ",
        "[advanced] ",
        "AMD-NR (",
        " (lighter)  |  ",
        "RX 400/500 (lighter)  |  Series S, 1080p, FSR Performance",
        "RX 400/500 (lighter)  |  Series S, 720p, FSR Performance",
        "RX 400/500 (lighter)  |  Series X",
        "JAXE_POLARIS_AUTO=1",
        "JAXE_POLARIS_AUTO=0",
        "JAXE_POLARIS_AUTO=Off",
        "JAXE_GPU_PROFILE_SHOWN=Legacy",
        "JAXE_GPU_PROFILE_SHOWN=RX 5000",
        "JAXE_GPU_PROFILE_SHOWN=GTX 10xx",
        "JAXE_GPU_PROFILE_SHOWN=RTX 40xx",
        "JAXE_GPU_PROFILE_SHOWN=Vega",
        "JAXE_GPU_PROFILE_SHOWN=Intel Arc",
        "JAXE_MOTION_DENOISE=spatial",
        "JAXE_LEGACY_GPU=off",
        "JAXE_LEGACY_GPU=experimental",
        " / NVIDIA 4 GB",
        "--stream-budget\u{1f}1200",
        "--stream-budget\u{1f}1800",
        "--stream-budget\u{1f}2400",
        "JAXE_FAST_SIM=jobs",
        "JAXE_DSTORAGE_AUTO_WORKERS=8",
        "JAXE_GUARD_MESH_INDIRECT=reported",
        "JAXE_CABLE_BARRIER=full8",
        "JAXE_PRO_DETAIL=1",
        "JAXE_PRO_DETAIL=0",
        "JAXE_RX6000_UPLOAD_RANGES=1",
        "JAXE_SUPPORT_PACK=storage,textures,ram,apu,dsp",
        "JAXE_FSR_LEARN_PROFILE=",
        "JAXE_UPSCALER_SCALE=0.55",
        "JAXE_FSR_TARGET_FPS=50",
        ", DittoSR requested",
        ", DittoSR skipped (offline Play only)",
        ", DittoSR skipped (other backend)",
        ", Lite requested",
        ", Lite skipped",
        ", RADV not available (DX12)",
        ", NoExcuse-SR requested (Balanced)",
        ", NoExcuse-SR requested (performance)",
        ", NoExcuse-SR skipped (offline RX 6000/7000 only)",
        ", NoExcuse-SR skipped (other backend)",
        "noexcuse||fsr||2",
        "JAXE_NVIDIA_4GB=1",
        "JAXE_AMBIENT=1",
        "JAXE_AMBIENT=0",
        "--stream-budget\u{1f}2000",
        "DLSS Performance, 30 fps",
        "screen_lighting=medium",
        "frame_rate=15",
    ];
    let missing: Vec<_> = texts.iter().filter(|text| count(text) == 0).collect();
    assert!(missing.is_empty(), "no plan has: {missing:#?}");
    // Tune tells its steps apart by these, as in `Invoke-Tune`.
    for (_, answer) in cases
        .iter()
        .zip(answers)
        .filter(|(case, _)| case.run == Run::Tune)
    {
        for name in [
            "fsr_version",
            "upscaler_mode",
            "lod_scale",
            "grass_lod",
            "small_cull_threshold",
        ] {
            assert!(answer.contains(&format!("{PART}{name}=")), "no {name}");
        }
    }
    let of = |run: Run| cases.iter().filter(|case| case.run == run).count();
    assert!(of(Run::Tune) > 50 && of(Run::Bench { custom: true }) > 50);
}
