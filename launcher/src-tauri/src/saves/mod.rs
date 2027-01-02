//! Save games: where they are, save profiles, copies, backups and imports. Nothing here may lose a save.
//!
//! Folders, names and records are those of earlier versions and of BUNT, which read them too. Below
//! `%LOCALAPPDATA%\BUNT` (`home.rs`), or the folder of a save profile: `data\<title>\{saves,storage}` and
//! `backups\<title>\{save-<time>,auto\save-<time>}\{saves,storage,no-storage}`.

mod backup;
mod header;
pub mod home;
mod import;
mod migrate;
mod portable;
mod profiles;
mod slots;
mod sources;
mod swap;
mod tools;
pub(crate) mod tree;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use crate::actions::Reply;
use crate::ctx::Ctx;
use crate::text;
use crate::text::Text;
use crate::title;
use crate::ui::{Done, Ui};

/// The saves of one profile and title. Work keeps the one it began with, also when the other launcher changes the
/// active profile meanwhile.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    /// The name of the profile, for a question about its saves.
    name: String,
    data: PathBuf,
    backups: PathBuf,
    title: String,
}

impl Place {
    /// The title's folder, `$here`.
    fn here(&self) -> PathBuf {
        self.data.join(&self.title)
    }

    fn saves(&self) -> PathBuf {
        self.here().join("saves")
    }

    /// The account's folder below `saves`.
    fn account(&self) -> PathBuf {
        account_of(&self.title).split('\\').collect()
    }

    /// The backups made before each start.
    fn auto(&self) -> PathBuf {
        self.backups.join(&self.title).join("auto")
    }
}

/// `Set-Title $s.GameDir` before work on saves: the active profile and the game's title, with the data of an older
/// install brought over.
fn place(ctx: &Ctx) -> Done<Place> {
    let profile = profiles::active(&ctx.install)?;
    let title = title_id(ctx).ok_or_else(|| text!("save.pickGame"))?;
    initialize_title(ctx, &title)?;
    Ok(Place {
        name: profile.name,
        data: profile.data,
        backups: profile.backups,
        title,
    })
}

/// `$TitleId`: `None` without a game folder.
fn title_id(ctx: &Ctx) -> Option<String> {
    let title = title::current(&ctx.install, &ctx.settings()).map(|(_, title)| title.id);
    title.filter(|id| !id.is_empty())
}

/// Saves are only changed while the game is closed. `why` tells the player to close it.
fn closed(why: Text) -> Done {
    if runs() { Err(why.into()) } else { Ok(()) }
}

#[cfg(not(test))]
fn runs() -> bool {
    let engines = [
        "bunt-engine.exe",
        "bunt-rx6000.exe",
        "bunt-rx6000-auto.exe",
        "bunt-irradiance-limit.exe",
    ];
    !crate::process::running(&engines).is_empty()
}

#[cfg(test)]
use tests::runs;

/// `$DataRoot`: the data folder of the active save profile.
pub fn data_root(ctx: &Ctx) -> PathBuf {
    profiles::folders(&ctx.install).data
}

/// `Get-ActiveIdentity`: `default` or the id of a save profile. Empty when the record cannot be read.
pub fn active_identity(ctx: &Ctx) -> String {
    profiles::active_id(&ctx.install)
}

/// The active save profile's name, `$IdentityName`. Empty when it is not available.
pub fn identity_name(ctx: &Ctx) -> String {
    profiles::active(&ctx.install)
        .map(|p| p.name)
        .unwrap_or_default()
}

/// Fails when the folder with the saves is out of reach: `home::reachable`.
pub fn reachable(ctx: &Ctx) -> Done {
    home::reachable(&ctx.install)
}

/// `Set-SaveIdentity`: checks the active profile, and with `persist` makes `id` the active one.
pub fn set_identity(ctx: &Ctx, id: &str, persist: bool) -> Done {
    profiles::set(&ctx.install, id, persist)
}

/// `Get-IdentityList`, for `BUNT_SAVE_IDENTITIES`. Empty when the active profile is not available.
pub fn identity_list(ctx: &Ctx) -> String {
    profiles::list(&ctx.install).unwrap_or_default()
}

/// `Get-SaveAccount`: the account's folder name in the saves.
pub fn account(ctx: &Ctx) -> String {
    account_of(&title_id(ctx).unwrap_or_default())
}

fn account_of(title: &str) -> String {
    let title = title.to_ascii_lowercase();
    format!(r"0009000000000001\00000000-0000-0000-0000-0000{title}")
}

/// `Initialize-TitleData`: brings the data of an older install over once. Called when a game folder is first used.
pub fn initialize_title(ctx: &Ctx, title_id: &str) -> Done {
    let plain = !title_id.is_empty() && title_id.bytes().all(|b| b.is_ascii_hexdigit());
    // The older installs know no profiles: what they have belongs to the default one.
    if !plain || active_identity(ctx) != profiles::DEFAULT {
        return Ok(());
    }
    let legacy = ctx.install.root.join("data").join(title_id);
    migrate::bring(&legacy, &data_root(ctx).join(title_id))
}

/// `Install-BundledSave`: the save that skips the intro, for a player without any. A start goes on without it.
pub fn install_bundled(ctx: &Ctx) -> Done {
    if title_id(ctx).is_some() {
        import::bundled(&place(ctx)?, &ctx.install.root)?;
    }
    Ok(())
}

/// `Backup-LaunchSave`: a copy of the saves before each start. An error is a warning, the start goes on. The
/// one within comes after the copy was made.
pub fn backup_before_start(ctx: &Ctx) -> Done<Done> {
    match title_id(ctx) {
        Some(_) => backup::before_start(&place(ctx)?),
        None => Ok(Ok(())),
    }
}

/// `Initialize-BenchmarkSave`: a verified copy of the benchmark's save in `data`, a new folder. The error is the one to
/// show.
pub fn initialize_benchmark(ctx: &Ctx, data: &Path) -> Done {
    let made = place(ctx).and_then(|place| backup::benchmark(&place, &ctx.install.root, data));
    made.map_err(|_| text!("saves.benchmark").into())
}

/// `-PortableSave`: `Show-PortableSave`.
pub fn portable(ctx: &Arc<Ctx>, ui: &dyn Ui, restore: bool) -> Done {
    portable::ask(&place(ctx)?, ui, restore)
}

/// First of all, before anything is read from the folder or put into it.
pub fn begin(ctx: &Arc<Ctx>) {
    home::begin(ctx);
}

/// Whether Jaxe's folder has something newer. It can change with every game, import and change of the profile.
pub fn refresh(ctx: &Arc<Ctx>) {
    ctx.fact(
        "newerSaves",
        &home::newer(ctx).map(|newer| tools::newer_text(&newer)),
    );
}

pub fn action(ctx: &Arc<Ctx>, name: &str, value: Value) -> Reply {
    tools::action(ctx, name, value)
}

// At the end: tests/texts.test.mjs passes over what follows.
#[cfg(test)]
mod known;
#[cfg(test)]
pub(crate) mod tests;
