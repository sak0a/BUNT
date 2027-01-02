//! What the engine can do, and which shaders go with it.

use crate::hardware::Hardware;
use crate::hardware::engine::{LENS, knows};
use crate::install::Install;
use crate::settings::Settings;
use crate::start::wants_package;

use super::Run;

/// `Test-Rx6000Package`.
pub fn has_rx6000_shaders(install: &Install, hw: &Hardware, s: &Settings, run: Run) -> bool {
    wants_package(hw, s, run) && install.has_rx6000_shaders()
}

/// `Get-LensEffectsIssue` has nothing to say: the engine can do the lens effects.
pub fn can_use_lens_effects(install: &Install) -> bool {
    knows(&install.engine(), LENS)
}
