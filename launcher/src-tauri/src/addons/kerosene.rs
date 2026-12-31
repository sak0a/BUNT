//! Kerosene (MIT; github.com/ACDevkit/Kerosene): a second mod menu (F12), off by default. Its host `ViceHook.dll` and
//! data come from a release into `kerosene\`: the pinned one, or with the setting `KeroseneChannel` its author's newest
//! one into `kerosene.upstream\`. The menu of the pinned one is jaxe's rebuild in `kerosene-patched\`: no controller
//! buttons open it, and its quick actions have no key unless the player picks one.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::base::{Base, Download, Release, github, limited};
use super::pins::pins;
use super::place::{Slot, is_recent, keep, merge, place_all, read_word, remove};
use super::turn::Turn;
use super::version::version_text;
use super::vise_files;
use crate::files::{TempDir, copy_tree, sha256, unzip, write_whole};
use crate::settings::Settings;
use crate::text;
use crate::text::{Arg, Text};
use crate::ui::{Done, Kind, Ui};

const LARGEST: u64 = 2 << 30;
const FILES: [&str; 2] = ["ViceHook.dll", "Kerosene.asi"];
const REPO: &str = "ACDevkit/Kerosene";
/// Between two looks for a newer upstream release at a start.
const CHECK_HOURS: u64 = 6;
pub const CHANNEL: &str = "KeroseneChannel";
pub const MANAGED: &str = "Jaxe managed";
const UPSTREAM: &str = "Latest upstream";

/// Whether the window asks before it takes this choice, because Play then downloads and runs what others release. Nothing
/// else turns it on: no file, no setup and no assistant.
pub fn asks_first(key: &str, choice: &str) -> bool {
    key == CHANNEL && choice.eq_ignore_ascii_case(UPSTREAM)
}

/// Where updates come from. Each has a copy of its own, also while both have the same release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Managed,
    Upstream,
}

impl Channel {
    pub fn of(settings: &Settings) -> Self {
        match settings.is(CHANNEL, UPSTREAM) {
            true => Self::Upstream,
            false => Self::Managed,
        }
    }

    fn dir(self, base: &Base) -> PathBuf {
        base.root.join(match self {
            Self::Managed => "kerosene",
            Self::Upstream => "kerosene.upstream",
        })
    }
}

/// One release and the file it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Offer {
    tag: String,
    url: String,
    sha: String,
}

impl Offer {
    fn pinned() -> Self {
        let pin = &pins().kerosene;
        Self {
            tag: pin.tag.clone(),
            url: pin.file.url.clone(),
            sha: pin.file.sha.clone(),
        }
    }
}

/// `Test-KeroseneTree`.
fn is_whole(dir: &Path) -> bool {
    let mods = dir.join("mods");
    FILES.iter().all(|file| mods.join(file).is_file()) && mods.join("Kerosene").is_dir()
}

/// `Get-KeroseneVersion`: the version a menu says it has, as its release is named.
fn version(menu: &Path) -> Option<String> {
    static VERSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\d+\.\d+\.\d+(-[a-z0-9.]+)?$").expect("a fixed pattern")
    });
    let version = version_text(&fs::read(menu).ok()?, "ProductVersion")?;
    VERSION.is_match(&version).then(|| format!("v{version}"))
}

fn is_of(menu: &Path, tag: &str) -> bool {
    version(menu).is_some_and(|version| version.eq_ignore_ascii_case(tag))
}

/// `Get-KeroseneRelease`: the newest release, when exactly one file of it is the one with this host and GitHub lists a
/// checksum for it. The other variants have another host.
fn latest(base: &Base, ui: &dyn Ui) -> Done<Option<Offer>> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^v(\d+\.\d+\.\d+(-[a-z0-9.]+)?)$").expect("a fixed pattern")
    });
    let web = base.web.clone();
    let newest = limited(ui, 20, move |_| {
        github::<Release>(&*web, REPO, "releases/latest", 15)
    })?;
    let offer = |release: Release| {
        let name = format!("Kerosene-{}-larp.zip", &TAG.captures(&release.tag_name)?[1]);
        let mut files = release.assets.iter().filter(|a| a.name == name);
        let (file, None) = (files.next()?, files.next()) else {
            return None;
        };
        Some(Offer {
            url: format!(
                "https://api.github.com/repos/{REPO}/releases/assets/{}",
                file.id?
            ),
            sha: file.sha()?.to_owned(),
            tag: release.tag_name,
        })
    };
    Ok(newest.and_then(Result::ok).and_then(offer))
}

/// The download of `Get-Kerosene`: `None` when there is nothing to fetch or it could not be had. `again` fetches this
/// release also when it is there.
fn fetch(
    base: &Base,
    ui: &dyn Ui,
    channel: Channel,
    again: Option<Offer>,
) -> Done<Option<(Offer, TempDir)>> {
    let dir = channel.dir(base);
    Slot::new(dir.clone()).restore(base, ui, is_whole)?;
    let installed = is_whole(&dir).then(|| read_word(&dir.join("version.txt")));
    let is_again = again.is_some();
    let offer = match (again, channel) {
        (Some(offer), _) => offer,
        (None, Channel::Managed) => Offer::pinned(),
        (None, Channel::Upstream) => {
            let checked = dir.join("checked.txt");
            if installed.is_some() && is_recent(&checked, CHECK_HOURS) {
                return Ok(None);
            }
            let offer = latest(base, ui)?;
            if let Some(installed) = &installed {
                let _ = write_whole(&checked, installed.as_bytes());
            }
            let Some(offer) = offer else { return Ok(None) };
            offer
        }
    };
    let is_there = installed.is_some_and(|tag| tag.eq_ignore_ascii_case(&offer.tag));
    if is_there && !is_again {
        return Ok(None);
    }
    let web = base.web.clone();
    let found = limited(ui, 310, move |ui| -> Done<(Offer, TempDir)> {
        let temp = TempDir::new("kerosene")?;
        let zip = temp.path().join("p.zip");
        let file = Download {
            name: "Kerosene",
            url: &offer.url,
            sha: &offer.sha,
        };
        web.file(ui, file, &zip, 300)?;
        unzip(&zip, &temp.path().join("x"), LARGEST)?;
        Ok((offer, temp))
    })?;
    Ok(found.and_then(Result::ok))
}

/// The rest of `Get-Kerosene`: what was fetched into the folder of its channel. Whether there is a copy to use. A start
/// may use a whole older one when there is no connection; a refresh that failed (`again`) must be said.
fn install(
    base: &Base,
    turn: &Turn,
    channel: Channel,
    fetched: Option<(Offer, TempDir)>,
    again: bool,
) -> bool {
    let slot = Slot::new(channel.dir(base));
    let is_new = fetched.is_some_and(|(Offer { tag, .. }, temp)| {
        let put = slot.install(turn, |new| {
            copy_tree(&temp.path().join("x").join("mods"), &new.join("mods"))?;
            fs::write(new.join("version.txt"), format!("{tag}\r\n"))?;
            if channel == Channel::Upstream {
                fs::write(new.join("checked.txt"), &tag)?;
            }
            match is_whole(new) && is_of(&new.join("mods").join(FILES[1]), &tag) {
                true => Ok(()),
                false => Err(io::ErrorKind::NotFound.into()),
            }
        });
        put.is_ok()
    });
    if is_new {
        let _ = remove(&slot.old);
    }
    is_new || !again && is_whole(&slot.live)
}

/// `Set-Kerosene`: its host, its menu and its data into `mods\` or out of it. Whether it is in.
pub fn set(base: &Base, ui: &dyn Ui, channel: Channel, on: bool) -> Done<bool> {
    let fetched = match on {
        true => fetch(base, ui, channel, None)?,
        false => None,
    };
    // One turn for both: the file in mods\ is told by the release in kerosene\.
    let turn = Turn::wait(base, ui)?;
    let known = known_hosts(base);
    if !on {
        let mods = base.mods();
        // Its settings in mods\Kerosene stay.
        let _ = remove(&mods.join(FILES[1]));
        let live = mods.join(FILES[0]);
        if sha256(&live).is_ok_and(|hash| known.contains(&hash)) {
            let _ = remove(&live);
        } else {
            keep_other_host(&live);
        }
        return Ok(false);
    }
    Ok(install(base, &turn, channel, fetched, false) && deploy(base, &turn, channel, &known))
}

/// The hosts of both channels: the one in `mods\` may be from the other one. To be asked before a newer release takes
/// the place of the one the file in `mods\` is from.
fn known_hosts(base: &Base) -> Vec<String> {
    [Channel::Managed, Channel::Upstream]
        .iter()
        .filter_map(|channel| sha256(&channel.dir(base).join("mods").join(FILES[0])).ok())
        .collect()
}

/// What is in the channel's folder into `mods\`.
fn deploy(base: &Base, _: &Turn, channel: Channel, known: &[String]) -> bool {
    let (from, mods) = (channel.dir(base).join("mods"), base.mods());
    let live = mods.join(FILES[0]);
    let new = sha256(&from.join(FILES[0])).ok();
    if sha256(&live).is_ok_and(|hash| Some(&hash) != new.as_ref() && !known.contains(&hash)) {
        keep_other_host(&live);
    }
    // An update of the launcher alone can leave an older rebuild, or an older release without a connection. Then the
    // host and the menu of the release stay together.
    let (tag, own) = (&pins().kerosene.tag, from.join(FILES[1]));
    let rebuilt = base.root.join("kerosene-patched").join(FILES[1]);
    let is_managed = channel == Channel::Managed;
    let menu = match is_managed && is_of(&rebuilt, tag) && is_of(&own, tag) {
        true => rebuilt,
        false => own,
    };
    let placed = merge(
        &from.join("Kerosene"),
        &mods.join("Kerosene"),
        true,
        &["settings.ini"],
    )
    .and_then(|()| {
        let host = (from.join(FILES[0]), live);
        place_all(&mods, &[host, (menu, mods.join(FILES[1]))])
    });
    placed.is_ok()
}

/// ViceHook.dll is also what other mods come with. One that is not Kerosene's goes to `mods\yours`, where nothing loads
/// it, instead of being lost.
fn keep_other_host(live: &Path) {
    if live.is_file() {
        let _ = keep(live, &live.with_file_name("yours").join(FILES[0]));
    }
}

/// Whether the menu of an earlier start is still in the game.
pub fn is_in(base: &Base) -> bool {
    base.mods().join(FILES[1]).is_file()
}

/// `Update-Kerosene`: Tools, Update Kerosene. With `back` it is Restore managed Kerosene, and `back` saves the channel
/// once the bundled release is there.
pub fn update(
    base: &Base,
    ui: &dyn Ui,
    settings: &Settings,
    back: Option<&dyn Fn() -> Done>,
) -> Done<Option<Text>> {
    let warn = |text: Text| {
        ui.say(Kind::Warning, vec![text]);
        Ok(None)
    };
    if (base.game_open)() {
        return warn(text!("pkg.menuBusy"));
    }
    let pinned = Offer::pinned();
    let (channel, newest) = match back {
        Some(_) => (Channel::Managed, None),
        None => {
            ui.step(text!("addons.looking"), None);
            (Channel::of(settings), latest(base, ui)?)
        }
    };
    let dir = channel.dir(base);
    let in_dir = || version(&dir.join("mods").join(FILES[1])).filter(|_| is_whole(&dir));
    let installed = version(&base.mods().join(FILES[1])).or_else(in_dir);
    let offer = match channel {
        Channel::Managed => Some(pinned.clone()),
        Channel::Upstream => newest.clone(),
    };
    let installed = installed.map_or_else(|| text!("pkg.inactive").into(), Arg::Plain);
    let available = newest.map_or_else(|| text!("pkg.unknown").into(), |new| Arg::Plain(new.tag));
    let versions = text!("pkg.menuVersions", installed, &pinned.tag, available);
    let Some(offer) = offer else {
        ui.say(Kind::Warning, vec![versions, text!("pkg.menuUnavailable")]);
        return Ok(None);
    };
    let tag = offer.tag.clone();
    let lines = match back {
        Some(_) => vec![text!("pkg.menuRestore", &tag)],
        None => {
            let name: Arg = match channel {
                Channel::Managed => text!("opt.Jaxe managed").into(),
                Channel::Upstream => Arg::Plain(UPSTREAM.to_owned()),
            };
            vec![versions, text!("pkg.menuForce", &tag, name)]
        }
    };
    if !ui.confirm(lines) {
        return Ok(None);
    }
    let again = back.is_none();
    let fetched = fetch(base, ui, channel, again.then_some(offer))?;
    let activate = settings.on("Kerosene")
        && !settings.is("Mods", "Off")
        && (!settings.on("Multiplayer") || vise_files::works_with_multiplayer(base));
    {
        let turn = Turn::wait(base, ui)?;
        let known = known_hosts(base);
        let is_ready = install(base, &turn, channel, fetched, again)
            && (again || is_of(&dir.join("mods").join(FILES[1]), &pinned.tag));
        if !is_ready {
            return warn(text!("pkg.menuFailed", &tag));
        }
        ui.check()?;
        if activate && !deploy(base, &turn, channel, &known) {
            return warn(text!("pkg.menuLocked"));
        }
    }
    if let Some(keep_channel) = back {
        keep_channel()?;
    }
    Ok(Some(text!("pkg.menuReady", &tag)))
}
