//! The engine, and the shader package that goes with it on RX 6000 cards.

use crate::ctx::Ctx;
use crate::hardware::{Gen, Hardware};
use crate::launch::Run;
use crate::settings::{GONE_ENGINE, Settings};
use crate::text;
use crate::ui::{Done, Kind, Ui};

/// `Test-WantOldEngine`: an RX 6000 card gets its own shaders, unless the player wants the engine without them. The
/// benchmark always runs without.
pub fn wants_package(hardware: &Hardware, settings: &Settings, run: Run) -> bool {
    !run.is_bench() && !settings.is("Engine", "Newest") && hardware.generation == Gen::Rdna2
}

/// Before a start and before shaders are prepared. BUNT had a second, older engine for RX 6000 cards until January 2027.
/// Who had picked it is told once what happens now.
pub fn check_engine(ctx: &Ctx, ui: &dyn Ui) -> Done {
    // `Test-RadvFiles`. Windows loads both from beside the engine, in place of its own: somebody put a RADV pack into
    // `bin` itself. The game would not run with DX12 then, and shaders would be prepared for the wrong driver.
    if ["vulkan_radeon.dll", "d3d12.dll"]
        .iter()
        .all(|file| ctx.install.bin().join(file).is_file())
    {
        return Err(text!("msg.radvFiles").into());
    }
    let picked = ctx.store.raw("Engine").unwrap_or_default();
    if picked.eq_ignore_ascii_case(GONE_ENGINE) {
        ui.say(
            Kind::Info,
            vec![text!("start.engineGone"), text!("start.engineGoneHint")],
        );
        // When that cannot be saved it is said again at the next start, and the settings are read as Auto all the same.
        let _ = ctx.change(&[("Engine", "Auto")]);
    }
    Ok(())
}
