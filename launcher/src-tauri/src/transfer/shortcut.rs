//! `BUNT.lnk` on the desktop, and the shortcuts of the player's that open what BUNT had before BUNT.exe.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crate::ctx::Ctx;
use crate::updates::former::PROGRAM;
#[cfg(any(windows, test))]
use crate::updates::former::{ICON, SCRIPT, STARTERS};

/// Marks a shortcut as made by a launcher.
#[cfg(windows)]
const OWN: &str = "BUNT launcher";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Link {
    target: PathBuf,
    arguments: String,
    folder: PathBuf,
    /// Empty for the icon of the target.
    icon: PathBuf,
}

/// BUNT.exe of this install. Beside a source checkout's files there is none, so there it is this program.
fn link(root: &Path) -> Option<Link> {
    let program = Some(root.join(PROGRAM)).filter(|program| program.is_file());
    Some(Link {
        target: program.or_else(|| std::env::current_exe().ok())?,
        arguments: String::new(),
        folder: root.to_owned(),
        icon: PathBuf::new(),
    })
}

#[cfg(any(windows, test))]
fn same(a: &Path, b: &Path) -> bool {
    let plain = |path: &Path| path.to_string_lossy().replace('/', r"\").to_lowercase();
    plain(a) == plain(b)
}

/// What follows `path` in a command line that names it, with or without quotes around it. In any case, as Windows does.
#[cfg(any(windows, test))]
fn after(line: &str, path: &Path) -> Option<String> {
    let path = path.to_string_lossy().replace('/', r"\");
    // By characters: the lower case of one can have more bytes.
    let (line, path): (Vec<char>, Vec<char>) = (line.chars().collect(), path.chars().collect());
    let alike = |a: &char, b: &char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let at = line
        .windows(path.len())
        .position(|part| part.iter().zip(&path).all(|(a, b)| alike(a, b)))?;
    let rest = &line[at + path.len()..];
    let ends = rest.first().is_none_or(|c| c.is_whitespace() || *c == '"');
    let begins = at == 0 || line[at - 1].is_whitespace() || line[at - 1] == '"';
    let rest: String = rest.iter().collect();
    (begins && ends).then(|| rest.trim_matches(['"', ' ']).to_owned())
}

/// A shortcut to an earlier starter of the install in `root`, or with the icon from there, as it has to be now. `None` for
/// any other. What the player changed about it, such as a picture of their own or its parameters, stays.
#[cfg(any(windows, test))]
fn renewed(found: &Link, root: &Path) -> Option<Link> {
    let is = |name: &str| {
        let name = name.to_lowercase();
        let target = found.target.to_string_lossy().to_lowercase();
        target.rsplit(['\\', '/']).next() == Some(&name)
    };
    let starter = STARTERS.iter().find_map(|(name, needs)| {
        let starter = root.join(name);
        let opens = same(&found.target, &starter)
            || is("cmd.exe") && after(&found.arguments, &starter).is_some();
        opens.then(|| (*needs).to_owned())
    });
    let script = || {
        let runs = is("powershell.exe") || is("pwsh.exe");
        let given = runs.then(|| after(&found.arguments, &root.join(SCRIPT)))??;
        let words = given
            .split_whitespace()
            .filter(|word| !word.eq_ignore_ascii_case("-Classic"));
        Some(words.collect::<Vec<_>>().join(" "))
    };
    // The icon of BUNT was a file of its own. The program has the same.
    let icon = same(&found.icon, &root.join(ICON));
    let program =
        || (icon && same(&found.target, &root.join(PROGRAM))).then(|| found.arguments.clone());
    Some(Link {
        arguments: starter.or_else(script).or_else(program)?,
        target: root.join(PROGRAM),
        folder: root.to_owned(),
        icon: match icon {
            true => PathBuf::new(),
            false => found.icon.clone(),
        },
    })
}

/// Makes or renews the one on the desktop. False when it could not be written.
pub fn make(ctx: &Ctx) -> bool {
    let made = link(&ctx.install.root).is_some_and(|link| write(&link));
    if made && is_due(ctx) {
        // Without it the next start makes the shortcut again, which does no harm.
        let _ = ctx.change(&[("Shortcut", "Made")]);
    }
    made
}

/// Whether the install never made one. A file that cannot be read may say that it did.
fn is_due(ctx: &Ctx) -> bool {
    let now = ctx.store.current();
    now.is_ok_and(|settings| !settings.is("Shortcut", "Made"))
}

/// Once per install, after its settings are there: deleting the shortcut is respected.
pub fn make_once(ctx: &Arc<Ctx>) {
    static TRIED: AtomicBool = AtomicBool::new(false);
    if cfg!(test) || TRIED.load(Ordering::Relaxed) || ctx.store.current().is_err() {
        return;
    }
    if TRIED.swap(true, Ordering::Relaxed) || !is_due(ctx) {
        return;
    }
    let ctx = ctx.clone();
    thread::spawn(move || {
        // In a source checkout there is nothing to open for good.
        let link = link(&ctx.install.root).filter(|link| link.target.ends_with(PROGRAM));
        if link.is_some_and(|link| add(&link)) {
            let _ = ctx.change(&[("Shortcut", "Made")]);
        }
    });
}

#[cfg(windows)]
fn write(link: &Link) -> bool {
    shell::with_com(|| shell::save(link, &shell::desktop()?.join("BUNT.lnk"))).is_some()
}

/// Leaves one that is there alone. Whether there is one now.
#[cfg(windows)]
fn add(link: &Link) -> bool {
    shell::with_com(|| {
        let file = shell::desktop()?.join("BUNT.lnk");
        match file.exists() {
            true => Ok(()),
            false => shell::save(link, &file),
        }
    })
    .is_some()
}

/// Lets every shortcut of this account to an earlier starter of this install open BUNT.exe: on the desktop, in the start
/// menu and in the task bar. False when one could not be changed.
#[cfg(windows)]
pub fn renew(root: &Path) -> bool {
    let all = shell::with_com(|| {
        let places = shell::places()?;
        let files = places.iter().flat_map(|place| links_in(place, 3));
        // One that cannot be read opens nothing of ours that is known.
        let stuck = files.filter(|file| !shell::change(file, root)).count();
        Ok(stuck == 0)
    });
    all.unwrap_or(false)
}

#[cfg(not(windows))]
pub fn renew(_: &Path) -> bool {
    true
}

#[cfg(not(windows))]
fn add(_: &Link) -> bool {
    false
}

#[cfg(not(windows))]
fn write(_: &Link) -> bool {
    false
}

/// The shortcuts in a folder and the ones below it, not through a link.
#[cfg(any(windows, test))]
fn links_in(folder: &Path, deep: u32) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && deep > 0 => found.extend(links_in(&path, deep - 1)),
            Ok(kind) if kind.is_file() => {
                let end = path.extension();
                found.extend(
                    end.is_some_and(|end| end.eq_ignore_ascii_case("lnk"))
                        .then_some(path),
                );
            }
            _ => {}
        }
    }
    found
}

#[cfg(windows)]
mod shell {
    use std::path::{Path, PathBuf};
    use std::thread;

    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ, STGM_READWRITE,
    };
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_RoamingAppData, IShellLinkW, KF_FLAG_DEFAULT,
        SHGetKnownFolderPath, ShellLink,
    };
    use windows::core::{GUID, HSTRING, Interface, Result};

    use super::{Link, OWN, renewed};

    /// On a thread of its own: COM is set up for it alone.
    pub fn with_com<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Option<T> {
        thread::scope(|scope| {
            let work = scope.spawn(|| {
                // SAFETY: COM is taken down after `work` has dropped its last object, and only when it was set up.
                unsafe {
                    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
                    let result = work();
                    CoUninitialize();
                    result.ok()
                }
            });
            work.join().ok().flatten()
        })
    }

    fn known(folder: &GUID) -> Result<PathBuf> {
        // SAFETY: the shell's text is copied before it is freed, once.
        unsafe {
            let text = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None)?;
            let path = PathBuf::from(text.to_hstring().to_os_string());
            CoTaskMemFree(Some(text.0.cast()));
            Ok(path)
        }
    }

    pub fn desktop() -> Result<PathBuf> {
        known(&FOLDERID_Desktop)
    }

    /// Where a player has shortcuts.
    pub fn places() -> Result<Vec<PathBuf>> {
        let pinned = r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar";
        Ok(vec![
            desktop()?,
            known(&FOLDERID_Programs)?,
            known(&FOLDERID_RoamingAppData)?.join(pinned),
        ])
    }

    /// Everything about it is written but the description, which only a new one gets.
    fn set(shell: &IShellLinkW, link: &Link) -> Result<()> {
        // SAFETY: `with_com` has set COM up for this thread.
        unsafe {
            shell.SetPath(&HSTRING::from(link.target.as_path()))?;
            shell.SetArguments(&HSTRING::from(&link.arguments))?;
            shell.SetWorkingDirectory(&HSTRING::from(link.folder.as_path()))
        }
    }

    pub fn save(link: &Link, file: &Path) -> Result<()> {
        // SAFETY: `with_com` has set COM up for this thread.
        unsafe {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            set(&shell, link)?;
            shell.SetIconLocation(&HSTRING::from(link.icon.as_path()), 0)?;
            shell.SetDescription(&HSTRING::from(OWN))?;
            let saver: IPersistFile = shell.cast()?;
            saver.Save(&HSTRING::from(file), true)
        }
    }

    /// The shortcut in this file, and the number of its icon.
    pub fn load(shell: &IShellLinkW, file: &Path, write: bool) -> Result<Link> {
        let text = |buf: &[u16]| {
            let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
            String::from_utf16_lossy(&buf[..end])
        };
        // SAFETY: `with_com` has set COM up for this thread, and each buffer is as long as the call is told.
        unsafe {
            let loader: IPersistFile = shell.cast()?;
            let mode = if write { STGM_READWRITE } else { STGM_READ };
            loader.Load(&HSTRING::from(file), mode)?;
            let mut buf = [0u16; 2048];
            shell.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
            let target = text(&buf).into();
            shell.GetArguments(&mut buf)?;
            let arguments = text(&buf);
            shell.GetWorkingDirectory(&mut buf)?;
            let folder = text(&buf).into();
            let mut place = 0;
            shell.GetIconLocation(&mut buf, &mut place)?;
            Ok(Link {
                target,
                arguments,
                folder,
                icon: text(&buf).into(),
            })
        }
    }

    /// Changes the shortcut in this file if it opens an earlier starter. False when it does and could not be written.
    pub fn change(file: &Path, root: &Path) -> bool {
        // SAFETY: `with_com` has set COM up for this thread.
        let shell: Result<IShellLinkW> =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) };
        let Ok(shell) = shell else {
            return false;
        };
        let found = load(&shell, file, false);
        let Some((found, new)) = found
            .ok()
            .and_then(|found| renewed(&found, root).map(|new| (found, new)))
        else {
            return true;
        };
        let write = || -> Result<()> {
            set(&shell, &new)?;
            // SAFETY: as above.
            unsafe {
                if new.icon != found.icon {
                    shell.SetIconLocation(&HSTRING::from(new.icon.as_path()), 0)?;
                }
                let saver: IPersistFile = shell.cast()?;
                saver.Save(&HSTRING::from(file), true)
            }
        };
        write().is_ok()
    }

    /// A shortcut in a file, and its description.
    #[cfg(test)]
    pub fn read(file: &Path) -> Result<(Link, String)> {
        // SAFETY: as above, with a buffer as long as the call is told.
        unsafe {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let link = load(&shell, file, false)?;
            let mut buf = [0u16; 2048];
            shell.GetDescription(&mut buf)?;
            let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
            Ok((link, String::from_utf16_lossy(&buf[..end])))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    const ROOT: &str = r"D:\Games\BUNT";

    fn at(target: &str, arguments: &str) -> Link {
        Link {
            target: target.into(),
            arguments: arguments.into(),
            folder: ROOT.into(),
            icon: PathBuf::new(),
        }
    }

    fn opens(found: &Link) -> Option<(String, String)> {
        let new = renewed(found, Path::new(ROOT))?;
        assert_eq!(new.folder, Path::new(ROOT));
        let target = new.target.to_string_lossy().replace('/', r"\");
        Some((target, new.arguments))
    }

    #[test]
    fn a_shortcut_to_an_earlier_starter_opens_the_program_with_the_same_parameters() {
        const SHELL: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
        let script = |more: &str| {
            let first = r#"-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File"#;
            at(SHELL, &format!(r#"{first} "D:\games\bunt\JAXE.ps1"{more}"#))
        };
        for (found, arguments) in [
            (at(r"D:\Games\BUNT\jaxe Launcher.cmd", ""), ""),
            (at(r"d:\games\bunt\JAXE LAUNCHER.CMD", "ignored before"), ""),
            (at(r"D:\Games\BUNT\jaxe Launcher.exe", ""), ""),
            (at(r"D:\Games\BUNT\BUNT Classic.cmd", ""), ""),
            (
                at(r"D:\Games\BUNT\Jaxe-Irradiance-Limit.cmd", ""),
                "-NoGui -IrradianceLimit",
            ),
            (
                at(
                    r"C:\Windows\System32\cmd.exe",
                    r#"/c "D:\Games\BUNT\jaxe Launcher.cmd""#,
                ),
                "",
            ),
            (script(""), ""),
            (script(" -Classic"), ""),
            (
                script(" -NoGui -SaveIdentity abc"),
                "-NoGui -SaveIdentity abc",
            ),
            (script(" -classic -Tune 60"), "-Tune 60"),
            (
                at("pwsh.exe", r"-File D:\Games\BUNT\jaxe.ps1 -NoGui"),
                "-NoGui",
            ),
        ] {
            let program = r"D:\Games\BUNT\BUNT.exe".to_owned();
            assert_eq!(
                opens(&found),
                Some((program, arguments.into())),
                "{found:?}"
            );
        }
    }

    #[test]
    fn a_shortcut_to_anything_else_stays() {
        for found in [
            at(r"D:\Games\BUNT\BUNT.exe", ""),
            at(r"D:\Games\BUNT\BUNT.exe", "-NoGui"),
            at(r"D:\Games\Other\jaxe Launcher.cmd", ""),
            at(r"D:\Games\BUNT\logs", ""),
            at(r"C:\Windows\notepad.exe", r"D:\Games\BUNT\jaxe.ps1"),
            at("powershell.exe", r"-File D:\Games\BUNT\jaxe.ps1.bak"),
            at("powershell.exe", r"-File E:\D:\Games\BUNT\jaxe.ps1"),
            at("powershell.exe", r"-File D:\Games\BUNT 2\jaxe.ps1"),
            at("", ""),
        ] {
            assert_eq!(opens(&found), None, "{found:?}");
        }
    }

    #[test]
    fn a_picture_of_the_players_stays_and_the_earlier_icon_becomes_that_of_the_program() {
        let icon = |target: &str, icon: &str| {
            let found = Link {
                icon: icon.into(),
                ..at(target, "-NoGui")
            };
            renewed(&found, Path::new(ROOT)).map(|new| (new.icon, new.arguments))
        };
        const PROGRAM: &str = r"D:\Games\BUNT\BUNT.exe";
        const STARTER: &str = r"D:\Games\BUNT\jaxe Launcher.cmd";
        let (own, earlier) = (r"D:\Pictures\car.ico", r"D:\Games\BUNT\jaxe.ico");
        assert_eq!(icon(STARTER, own), Some((own.into(), String::new())));
        assert_eq!(icon(STARTER, earlier), Some(("".into(), String::new())));
        assert_eq!(icon(PROGRAM, earlier), Some(("".into(), "-NoGui".into())));
        assert_eq!(icon(PROGRAM, own), None);
    }

    #[test]
    fn a_new_shortcut_opens_the_program_of_the_install() {
        let t = testing::ctx("shortcut");
        let root = &t.ctx.install.root;
        let here = link(root).unwrap();
        assert_eq!(here.target, std::env::current_exe().unwrap());
        let program = t.file("bunt/BUNT.exe", "fixture");
        let new = link(root).unwrap();
        assert_eq!((&new.target, &new.folder), (&program, root));
        assert!(new.arguments.is_empty() && renewed(&new, root).is_none());
    }

    #[test]
    fn shortcuts_are_found_in_folders_below_but_not_everywhere() {
        let t = testing::ctx("shortcut-links");
        for file in ["a.lnk", "b.LNK", "c.txt", "x/d.lnk", "x/y/z/e.lnk"] {
            t.file(&format!("menu/{file}"), "");
        }
        testing::link(&t.dir().join("menu/x"), &t.dir().join("menu/again"));
        let mut found: Vec<_> = links_in(&t.dir().join("menu"), 2)
            .iter()
            .map(|file| file.file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        found.sort();
        assert_eq!(found, ["a.lnk", "b.LNK", "d.lnk"]);
        assert!(links_in(&t.dir().join("none"), 2).is_empty());
    }

    #[test]
    fn a_locked_file_does_not_bring_a_deleted_shortcut_back() {
        let t = testing::ctx("shortcut-locked");
        let ini = t.file("bunt/bunt.ini", "Shortcut=Made\r\n");
        let locked = testing::unreadable(&ini);
        assert!(!is_due(&t.ctx));
        drop(locked);
        assert!(!is_due(&t.ctx));
        t.file("bunt/bunt.ini", "Theme=Red\r\n");
        assert!(is_due(&t.ctx));
        std::fs::remove_file(ini).unwrap();
        assert!(!is_due(&t.ctx), "the first start makes the file first");
    }

    /// Real shortcuts, in a folder of their own and never on the desktop.
    #[cfg(windows)]
    #[test]
    fn a_real_shortcut_is_changed_in_its_file_and_one_that_cannot_be_written_is_told() {
        let t = testing::ctx("shortcut-real");
        let root = t.ctx.install.root.clone();
        t.file("bunt/BUNT.exe", "fixture");
        let file = t.file("made/x.txt", "").with_file_name("My game.lnk");
        let com = |work: &(dyn Fn() -> bool + Sync)| shell::with_com(|| Ok(work())).unwrap();
        let read = || shell::with_com(|| shell::read(&file)).unwrap();
        let old = Link {
            target: root.join("jaxe Launcher.cmd"),
            arguments: String::new(),
            folder: root.clone(),
            icon: root.join("jaxe.ico"),
        };
        shell::with_com(|| shell::save(&old, &file)).unwrap();
        let mut rights = std::fs::metadata(&file).unwrap().permissions();
        rights.set_readonly(true);
        std::fs::set_permissions(&file, rights.clone()).unwrap();
        assert!(!com(&|| shell::change(&file, &root)));
        assert_eq!(read().0, old);
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        std::fs::set_permissions(&file, rights).unwrap();
        assert!(com(&|| shell::change(&file, &root)));
        let (new, about) = read();
        assert_eq!((new.target, about.as_str()), (root.join("BUNT.exe"), OWN));
        assert!(new.icon.as_os_str().is_empty() && new.arguments.is_empty());
        // And again, when there is nothing to do.
        assert!(com(&|| shell::change(&file, &root)));
    }
}
