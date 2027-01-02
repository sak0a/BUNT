//! The engine that runs, and the command line.

use serde_json::json;

use super::*;
use crate::cli::{Line, PortableSave};
use crate::start::engine::{check_engine, wants_package};
use crate::ui::{Script, Stop};

#[test]
fn the_known_cards_get_their_shaders() {
    let mut all = vec![];
    for pick in ["Auto", "auto", "Newest"] {
        for generation in [Gen::Rdna2, Gen::Rdna3, Gen::Polaris, Gen::Other] {
            for run in [Run::Play, Run::Bench { custom: false }] {
                let hw = hardware("Test GPU", generation, 12, 32);
                let wants = wants_package(&hw, &defaults(&[("Engine", pick)]), run);
                let benchmark = if run.is_bench() { ", benchmark" } else { "" };
                all.push((format!("{pick}, {generation:?}{benchmark}"), json!(wants)));
            }
        }
    }
    testing::known_values("start-engine", &[], all);
}

/// BUNT had a second engine for RX 6000 cards. Who had picked it hears once that it is gone, and plays with Auto.
#[test]
fn a_start_says_once_that_the_picked_engine_is_gone() {
    let place = Place::new("start-engine-gone");
    let ctx = place.ctx(Options::default());
    place.file("jaxe/jaxe.ini", "Theme=Gold\r\nEngine=rx 6000 build\r\n");
    assert_eq!(ctx.settings().get("Engine"), "Auto");
    for told in [1, 0, 0] {
        let ui = Script::default();
        check_engine(&ctx, &ui).unwrap();
        assert_eq!(ui.told().len(), told);
        assert!(ui.told().iter().all(|lines| lines.contains("Auto")));
        assert_eq!(ctx.store.raw("Engine").as_deref(), Some("Auto"));
    }
    assert_eq!(ctx.settings().get("Theme"), "Gold");
    // Nobody who picked another one hears of it, and nothing is written.
    place.file("jaxe/jaxe.ini", "Engine=Newest\r\n");
    let before = fs::read(place.at("jaxe/jaxe.ini")).unwrap();
    let ui = Script::default();
    check_engine(&ctx, &ui).unwrap();
    assert!(ui.told().is_empty());
    assert_eq!(fs::read(place.at("jaxe/jaxe.ini")).unwrap(), before);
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
        let place = Place::new(&format!("start-radv-{n}"));
        for file in *files {
            place.file(&format!("jaxe/bin/{file}"), "somebody's");
        }
        let ctx = place.ctx(Options::default());
        match check_engine(&ctx, &Script::default()) {
            Ok(()) => assert!(files.len() < 2, "{files:?}"),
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
