//! What is fetched and from where: `schema/addons.json`.

use std::sync::OnceLock;

use serde::Deserialize;

/// A download that is only used when it is exactly this file.
#[derive(Clone, Debug, Deserialize)]
pub struct Pin {
    pub url: String,
    pub sha: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pins {
    pub vise: Vise,
    pub sixm: Sixm,
    pub kerosene: Kerosene,
    pub agility: Agility,
    pub radio: Pin,
    pub mod_check_hours: u64,
    pub mods: Vec<Mod>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vise {
    pub repo: String,
    /// Files without which a copy is not whole.
    pub need: Vec<String>,
    /// Installed when the newest release cannot be had.
    pub first: Pin,
    /// Releases that break something, and the one used in their place.
    pub held_back: Vec<String>,
    pub instead: Pin,
    pub check_hours: u64,
}

#[derive(Deserialize)]
pub struct Sixm {
    pub repo: String,
    pub need: Vec<String>,
}

#[derive(Deserialize)]
pub struct Kerosene {
    pub tag: String,
    pub file: Pin,
}

#[derive(Deserialize)]
pub struct Agility {
    pub version: String,
    pub file: Pin,
}

/// One mod of the catalogue. It is off until the player turns it on. All but one come from their author's own release on
/// GitHub, are checked against the SHA-256 that GitHub lists for the file, and are kept in `addons\<key>\files`. Their
/// files are in `mods` or `bin` only while the mod is on.
#[derive(Deserialize)]
pub struct Mod {
    /// The setting that turns it on.
    pub key: String,
    pub name: String,
    /// Its page on GitHub and its file there. Empty for one that only comes with the package.
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub asset: String,
    /// `Needed`: the mod menu must be on. `Optional`, or empty: it loads by itself from the mods folder.
    pub vise: String,
    /// Its author has only made pre-releases.
    #[serde(default)]
    pub pre: bool,
    /// What a save made without the mod loses for good. Play asks before it leaves the mod out.
    pub loses: Option<String>,
    /// Scripts that the mod writes itself in play. They go with it.
    #[serde(default)]
    pub made: Vec<String>,
    /// A pattern for the names in the zip, and where such a file goes. Copies of VISE in it are never installed.
    pub map: Vec<(String, String)>,
    /// It comes as `preinstalled\<key>.zip` and is never looked for online.
    pub pin: Option<ModPin>,
}

#[derive(Deserialize)]
pub struct ModPin {
    pub tag: String,
    /// The hash of the zip.
    pub packed: String,
}

pub fn pins() -> &'static Pins {
    static PINS: OnceLock<Pins> = OnceLock::new();
    PINS.get_or_init(|| {
        serde_json::from_str(include_str!("../../../schema/addons.json"))
            .expect("schema/addons.json has all of it")
    })
}

/// A path as the PowerShell launcher writes it, `sixm\sixm.dll`, with the separators of this system.
pub fn local(path: &str) -> std::path::PathBuf {
    path.split('\\').collect()
}
