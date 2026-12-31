//! Shared plumbing for every jaxe crate and tool.
//!
//! * [`config`]: where the user's files live (never inside the repository).
//! * [`home`]: which folder below `%LOCALAPPDATA%` that is by itself.
//! * [`policy`]: the runtime half of rule #1, refusing to write
//!   game-derived data into the source tree.
//! * [`logging`]: one tracing setup for all binaries.
//! * [`own_names`]: switches given as `BUNT_X`.

pub mod config;
pub mod home;
pub mod i18n;
pub mod logging;
pub mod own_names;
pub mod pad;
pub mod policy;
pub mod support;

pub use config::Config;
pub use policy::{PolicyError, ensure_outside_repo};
