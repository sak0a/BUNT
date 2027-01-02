//! What the launcher finds out about the PC it runs on. The rules behind it are in `hardware.rs`, on made-up PCs.
//!
//! With `BUNT_TEST_ENGINE` set to a `bunt-engine.exe`, its check of the graphics card is read as well.
#![cfg(windows)]

use std::process::Command;

use bunt_launcher::hardware::rebar;
use bunt_launcher::hardware::{self, detect, read};
use bunt_launcher::text;
use bunt_launcher::text::Text;

#[test]
fn this_pc_has_a_card_memory_and_a_screen() {
    let found = detect::hardware(&read::readings());
    assert!(!found.gpu.is_empty() && !found.cpu.is_empty() && !found.adapters.is_empty());
    assert!(found.ram_gb > 0 && found.threads > 0);
    let system = read::system();
    assert!(system.build >= 10_240 && !system.windows.is_empty());
    let screen = hardware::screen();
    assert!(screen.width >= 640 && screen.height >= 480);
    let Some(engine) = std::env::var_os("BUNT_TEST_ENGINE") else {
        return;
    };
    let output = Command::new(engine)
        .arg("gpu-probe")
        .env("VK_LOADER_LAYERS_DISABLE", "~implicit~")
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stdout);
    let probe = rebar::parse(&report, &text!("app.ok")).expect("a report");
    let today = chrono::Local::now().date_naive();
    let details = rebar::details(&probe, &system, &found, today);
    assert!(
        details
            .tip
            .iter()
            .map(Text::english)
            .all(|line| !line.is_empty())
    );
}
