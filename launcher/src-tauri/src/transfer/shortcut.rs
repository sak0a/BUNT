//! `New-DesktopShortcut`: `BUNT.lnk` on the desktop, with jaxe's icon.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crate::ctx::Ctx;
use crate::install::Install;
use crate::process;

/// Marks a shortcut as made by a launcher. `New-DesktopShortcut` in jaxe.ps1 has the same.
#[cfg(any(windows, test))]
const OWN: &str = "BUNT launcher";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Link {
    target: PathBuf,
    arguments: String,
    folder: PathBuf,
    icon: PathBuf,
}

/// Open BUNT directly. Retain the CMD and script for older installs and source checkouts.
fn link(install: &Install) -> Link {
    let root = &install.root;
    let starter = root.join("BUNT.exe");
    let starter = if starter.is_file() {
        starter
    } else {
        root.join("jaxe Launcher.cmd")
    };
    let fallback = script_link(root);
    match starter.is_file() {
        true => Link {
            target: starter,
            arguments: String::new(),
            ..fallback
        },
        false => fallback,
    }
}

/// Source checkouts have the script but nothing to open it with.
fn script_link(root: &Path) -> Link {
    let script = root.join("jaxe.ps1");
    Link {
        target: process::system32(r"WindowsPowerShell\v1.0\powershell.exe"),
        arguments: format!(
            "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{}\"",
            script.display()
        ),
        folder: root.to_owned(),
        icon: root.join("jaxe.ico"),
    }
}

/// Whether the shortcut on the desktop is one a launcher made for this install, to an older starter or exactly to the
/// script. Any other is the player's.
#[cfg(any(windows, test))]
fn is_outdated(found: &Link, about: &str, new: &Link) -> bool {
    let same = |a: &Path, b: &Path| {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    };
    // Without a starter there is nothing better to open.
    if !new.arguments.is_empty() || !same(&found.folder, &new.folder) || about != OWN {
        return false;
    }
    let opens = |starter: &str| {
        found.arguments.is_empty() && same(&found.target, &new.folder.join(starter))
    };
    let script = script_link(&new.folder);
    opens("jaxe Launcher.exe")
        || (new.target.ends_with("BUNT.exe") && opens("jaxe Launcher.cmd"))
        || (same(&found.target, &script.target)
            && found.arguments == script.arguments
            && same(&found.icon, &script.icon))
}

/// Makes or renews it. False when it could not be written.
pub fn make(ctx: &Ctx) -> bool {
    let made = write(&link(&ctx.install));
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
    if cfg!(test) || TRIED.load(Ordering::Relaxed) {
        return;
    }
    let Ok(settings) = ctx.store.current() else {
        return;
    };
    let due = !settings.is("Shortcut", "Made");
    if !TRIED.swap(true, Ordering::Relaxed) {
        let ctx = ctx.clone();
        thread::spawn(move || {
            let link = link(&ctx.install);
            if !due && !link.arguments.is_empty() {
                return;
            }
            if automatic(&link, due) && due {
                let _ = ctx.change(&[("Shortcut", "Made")]);
            }
        });
    }
}

#[cfg(windows)]
fn write(link: &Link) -> bool {
    with_com(|| save(link, &file()?)).is_some()
}

#[cfg(windows)]
fn automatic(link: &Link, due: bool) -> bool {
    with_com(|| make_at(link, &file()?, due)).unwrap_or(false)
}

/// Only repairs a stock shortcut of this install, even when what it opens is gone.
#[cfg(windows)]
fn make_at(link: &Link, file: &Path, due: bool) -> windows::core::Result<bool> {
    if file.exists() {
        let (found, about) = load(file)?;
        if !is_outdated(&found, &about, link) {
            return Ok(false);
        }
    } else if !due {
        return Ok(false);
    }
    save(link, file)?;
    Ok(true)
}

/// On a thread of its own: COM is set up for it alone.
#[cfg(windows)]
fn with_com<T: Send>(work: impl FnOnce() -> windows::core::Result<T> + Send) -> Option<T> {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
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

#[cfg(windows)]
fn file() -> windows::core::Result<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: the shell's text is copied before it is freed, once.
    unsafe {
        let desktop = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)?;
        let path = PathBuf::from(desktop.to_hstring().to_os_string());
        CoTaskMemFree(Some(desktop.0.cast()));
        Ok(path.join("BUNT.lnk"))
    }
}

#[cfg(windows)]
fn save(link: &Link, file: &Path) -> windows::core::Result<()> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};
    // SAFETY: `with_com` has set COM up for this thread.
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.SetPath(&HSTRING::from(link.target.as_path()))?;
        shell.SetArguments(&HSTRING::from(&link.arguments))?;
        shell.SetWorkingDirectory(&HSTRING::from(link.folder.as_path()))?;
        shell.SetIconLocation(&HSTRING::from(link.icon.as_path()), 0)?;
        shell.SetDescription(&HSTRING::from(OWN))?;
        let saver: IPersistFile = shell.cast()?;
        saver.Save(&HSTRING::from(file), true)
    }
}

/// A shortcut and its description. The icon only when it is the file's first one.
#[cfg(windows)]
fn load(file: &Path) -> windows::core::Result<(Link, String)> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};
    let text = |buf: &[u16]| {
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    };
    // SAFETY: `with_com` has set COM up for this thread, and each buffer is as long as the call is told.
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let loader: IPersistFile = shell.cast()?;
        loader.Load(&HSTRING::from(file), STGM_READ)?;
        let mut buf = [0u16; 2048];
        shell.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
        let target = text(&buf).into();
        shell.GetArguments(&mut buf)?;
        let arguments = text(&buf);
        shell.GetWorkingDirectory(&mut buf)?;
        let folder = text(&buf).into();
        shell.GetDescription(&mut buf)?;
        let about = text(&buf);
        let mut place = 0;
        shell.GetIconLocation(&mut buf, &mut place)?;
        let icon = if place == 0 {
            text(&buf)
        } else {
            String::new()
        };
        let link = Link {
            target,
            arguments,
            folder,
            icon: icon.into(),
        };
        Ok((link, about))
    }
}

#[cfg(not(windows))]
fn automatic(_: &Link, _: bool) -> bool {
    false
}

#[cfg(not(windows))]
fn write(_: &Link) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn packaged_shortcuts_use_the_cmd_and_source_checkouts_use_powershell() {
        let t = testing::ctx("shortcut");
        let root = t.ctx.install.root.clone();
        let old = link(&t.ctx.install);
        assert!(
            old.target
                .ends_with(r"WindowsPowerShell\v1.0\powershell.exe")
        );
        let script = root.join("jaxe.ps1");
        assert!(
            old.arguments
                .ends_with(&format!("-File \"{}\"", script.display()))
        );

        t.file("jaxe/jaxe Launcher.exe", "old");
        assert_eq!(link(&t.ctx.install), old);
        let starter = t.file("jaxe/jaxe Launcher.cmd", "");
        let new = link(&t.ctx.install);
        assert_eq!(
            new,
            Link {
                target: starter,
                arguments: String::new(),
                folder: root.clone(),
                icon: root.join("jaxe.ico"),
            }
        );
    }

    /// `New-DesktopShortcut` in jaxe.ps1, which leaves everything else alone too.
    #[test]
    fn a_shortcut_to_the_script_moves_to_the_starter_and_a_changed_one_stays() {
        let t = testing::ctx("shortcut-script");
        let script = link(&t.ctx.install);
        assert_eq!(script, script_link(&t.ctx.install.root));
        assert!(!is_outdated(&script, OWN, &script), "nothing better yet");
        for starter in ["jaxe Launcher.cmd", "BUNT.exe"] {
            t.file(&format!("jaxe/{starter}"), "");
            let new = link(&t.ctx.install);
            assert!(new.target.ends_with(starter));
            assert!(is_outdated(&script, OWN, &new));
            assert!(!is_outdated(&new, OWN, &new));
            let exe = Link {
                target: new.folder.join("jaxe Launcher.exe"),
                ..new.clone()
            };
            assert!(is_outdated(&exe, OWN, &new));
            let own = |change: fn(&mut Link)| {
                let mut link = script.clone();
                change(&mut link);
                link
            };
            for changed in [
                own(|link| link.arguments += " -Classic"),
                own(|link| link.arguments = link.arguments.replace("jaxe.ps1", "other.ps1")),
                own(|link| link.arguments = link.arguments.to_uppercase()),
                own(|link| link.icon = link.icon.with_file_name("custom.ico")),
                own(|link| link.icon = PathBuf::new()),
                own(|link| link.folder = link.folder.join("other")),
                own(|link| link.target = link.target.with_file_name("pwsh.exe")),
            ] {
                assert!(!is_outdated(&changed, OWN, &new), "{changed:?}");
            }
            assert!(!is_outdated(&script, "my launcher", &new));
        }
    }

    #[test]
    fn a_locked_file_does_not_bring_a_deleted_shortcut_back() {
        let t = testing::ctx("shortcut-locked");
        let ini = t.file("jaxe/jaxe.ini", "Shortcut=Made\r\n");
        let locked = testing::unreadable(&ini);
        assert!(!is_due(&t.ctx));
        drop(locked);
        assert!(!is_due(&t.ctx));
        t.file("jaxe/jaxe.ini", "Theme=Red\r\n");
        assert!(is_due(&t.ctx));
        std::fs::remove_file(ini).unwrap();
        assert!(!is_due(&t.ctx), "the first start makes the file first");
    }

    /// In a folder of its own, never on the desktop.
    #[cfg(windows)]
    #[test]
    fn only_a_stock_shortcut_of_this_install_is_repaired_even_after_made() {
        let t = testing::ctx("shortcut-read");
        let file = t.file("made/x.txt", "").with_file_name("BUNT.lnk");
        t.file("jaxe/jaxe Launcher.cmd", "");
        let new = link(&t.ctx.install);
        let once = |due| with_com(|| make_at(&new, &file, due)).unwrap();
        assert!(!once(false));
        assert!(!file.exists());
        assert!(once(true));
        assert!(!once(true));

        let mut old = link(&t.ctx.install);
        old.target = old.folder.join("jaxe Launcher.exe");
        let save_old = |link: &Link| with_com(|| save(link, &file)).unwrap();
        old.arguments = "-NoGui".into();
        save_old(&old);
        assert!(!once(true));
        old.arguments.clear();
        let other = t.file("other/jaxe.ps1", "");
        let own = old.folder.clone();
        old.folder = other.parent().unwrap().to_owned();
        save_old(&old);
        assert!(!once(true));
        old.folder = own;
        save_old(&old);
        assert!(once(false));
        assert!(!once(false));
        assert_eq!(with_com(|| load(&file)).unwrap().0, new);
        let exe = t.file("jaxe/BUNT.exe", "fixture");
        let direct = link(&t.ctx.install);
        assert_eq!(direct.target, exe);
        assert!(with_com(|| make_at(&direct, &file, false)).unwrap());
        assert_eq!(with_com(|| load(&file)).unwrap().0, direct);
        // The script made it in a source checkout, before there was a starter.
        let script = script_link(&new.folder);
        save_old(&script);
        assert_eq!(
            with_com(|| load(&file)).unwrap(),
            (script.clone(), OWN.to_owned())
        );
        let own = Link {
            arguments: format!("{} -Classic", script.arguments),
            ..script.clone()
        };
        save_old(&own);
        assert!(!with_com(|| make_at(&direct, &file, false)).unwrap());
        save_old(&script);
        assert!(!with_com(|| make_at(&script, &file, false)).unwrap());
        assert!(with_com(|| make_at(&direct, &file, false)).unwrap());
        assert_eq!(with_com(|| load(&file)).unwrap().0, direct);
    }
}
