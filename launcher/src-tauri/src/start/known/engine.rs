//! The engine that runs, and the command line.

use serde_json::json;

use super::*;
use crate::cli::{Line, PortableSave};
use crate::start::engine::{select_engine, use_engine, wants_package};
use crate::ui::{Script, Stop};

#[test]
fn the_known_engine_runs() {
    let mut all = vec![];
    for pick in ["Auto", "auto", "Newest", "RX 6000 build"] {
        for generation in [Gen::Rdna2, Gen::Rdna3, Gen::Polaris, Gen::Other] {
            for (old, version) in [
                (false, None),
                (false, Some("3")),
                (true, None),
                (true, Some("2")),
                (true, Some(" 3\r\n")),
            ] {
                for bench in [false, true] {
                    let place = Place::new(&format!("start-engine-{}", all.len()));
                    if old {
                        place.file("jaxe/bin/jaxe-rx6000.exe", "old");
                    }
                    if let Some(version) = version {
                        place.file("jaxe/bin/jaxe-rx6000.ver", version);
                        place.file("jaxe/bin/shader-replace-rx6000/test.dxil", "shader");
                    }
                    let ctx = place.ctx(Options::default());
                    let hw = hardware("Test GPU", generation, 12, 32);
                    let settings = defaults(&[("Engine", pick)]);
                    let run = match bench {
                        true => Run::Bench { custom: false },
                        false => Run::Play,
                    };
                    let engine = select_engine(&ctx.install, &hw, &settings, run);
                    let what = format!(
                        "{pick}, {generation:?}, {}, version {version:?}{}",
                        if old {
                            "with the older engine"
                        } else {
                            "without it"
                        },
                        if bench { ", benchmark" } else { "" },
                    );
                    let older = engine == ctx.install.rx6000_engine();
                    let package = wants_package(&hw, &settings, run);
                    all.push((
                        what,
                        json!({ "older": older, "wants its package": package }),
                    ));
                }
            }
        }
    }
    testing::known_values("start-engine", &[], all);
}

#[test]
fn the_command_line_means_what_it_meant_to_powershell() {
    let lines = [
        "",
        "-NoGui",
        "-nogui",
        "-N",
        "-No -T 60",
        "-Tune 60",
        "-Tune:60",
        "-tune: 45",
        "60",
        "-Tune 59.6",
        "-Tune 2.5",
        "-Tune 3.5",
        "-Tune 0x3C",
        "-Tune -5",
        "-Tune",
        "-Tune -NoGui",
        "-Tune x",
        "-Tune 9999999999",
        "-Tune ' 60 '",
        "-Tune 1e2",
        "-Tune ''",
        "-NoGui:$false",
        "-NoGui:$true",
        "-Foo",
        "-Mesh",
        "-MeshG",
        "-MeshLane -MeshGuard",
        "-NoGui -NoGui",
        "-B -I -R",
        "-P Export",
        "-PortableSave restore",
        "-PortableSave Other",
        "-PortableSave",
        "-Pr",
        "-SaveIdentity abc -NoGui",
        "-SaveIdentity",
        "-S ''",
        "60 abc Export",
        "abc",
        "-Tune 0 abc Restore",
        "60 abc Export more",
        "-SaveIdentity abc 60 Export",
        "-NoGui 60",
        // Only this launcher has it, and looks for it before it reads the others (`cli::mcp`).
        "-Mcp Read",
    ];
    let all = lines.map(|line| {
        let words = line
            .split(' ')
            .filter(|word| !word.is_empty())
            .map(|word| word.replace("''", ""));
        let words: Vec<_> = if line.contains("' 60 '") {
            vec!["-Tune".to_owned(), " 60 ".to_owned()]
        } else {
            words.collect()
        };
        let ours = match Line::parse(words) {
            Err(error) => error.english().into(),
            Ok(line) => {
                let o = &line.options;
                let on = [
                    ("-NoGui", o.no_gui),
                    ("-Benchmark", line.benchmark),
                    ("-IrradianceLimit", o.irradiance_limit),
                    ("-MeshGuardTest", o.mesh_guard_test),
                    ("-MeshLaneTest", o.mesh_lane_test),
                    ("-Rx6700Test", o.rx6700_test),
                    ("-PreviewLaunch", line.preview_launch),
                ];
                let on: Vec<_> = on.iter().filter(|(_, on)| *on).map(|(name, _)| name).collect();
                let portable = match line.portable_save {
                    Some(PortableSave::Export) => "Export",
                    Some(PortableSave::Restore) => "Restore",
                    None => "",
                };
                json!({ "on": on, "tune": line.tune, "identity": line.save_identity, "portable": portable })
            }
        };
        (line.to_owned(), ours)
    });
    testing::known_values("start-command-line", &[], all);
}

/// Windows loads both from beside the engine, in place of its own: the game would run with RADV and not with DX12.
#[test]
fn radv_files_beside_the_engine_stop_every_start() {
    let both = ["vulkan_radeon.dll", "d3d12.dll"];
    for (n, files) in [&both[..], &both[..1], &both[1..], &[]].iter().enumerate() {
        for (m, run) in [Run::Play, Run::Bench { custom: false }, Run::Tune]
            .into_iter()
            .enumerate()
        {
            let place = Place::new(&format!("start-radv-{n}-{m}"));
            for file in *files {
                place.file(&format!("jaxe/bin/{file}"), "somebody's");
            }
            let ctx = place.ctx(Options::default());
            let settings = at_game(&place, &[]);
            let found = use_engine(&ctx, &Script::default(), &ctx.machine.get(), &settings, run);
            match found {
                Ok(engine) => assert!(
                    files.len() < 2 && engine == ctx.install.engine(),
                    "{files:?}"
                ),
                Err(Stop::Failed(lines)) => {
                    let message = lines[0].english();
                    assert!(
                        files.len() == 2 && message.contains("bin") && message.contains("RADV"),
                        "{message}"
                    );
                }
                Err(Stop::Cancelled) => panic!("nobody cancelled"),
            }
        }
    }
}
