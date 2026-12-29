//! `Test-NoExcuseFiles`: NoExcuse-SR, a plugin for OptiScaler that the player installs with its author's own installer.
//! It wraps AMD's upscaler and reads shaders that the installer made on this PC.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use crate::files::sha256;

use super::Kit;
use super::exact::UPSCALER;

/// AMD's file under the name the plugin looks for.
const CORE: &str = "amd_fidelityfx_upscaler_dx12_orig.dll";
const CACHE: &str = "fsr412_rdna3_opt.bin";
/// The start of the shaders' file, and of each entry in its index: the length, the place and what it is for.
const HEAD: usize = 16;
const ENTRY: usize = 88;
const FIELDS: usize = 12;
const MOST: u32 = 1024;
const LARGEST: u32 = 16 << 20;

/// Its author's page with the installer. The launcher only opens it, and downloads nothing from there.
pub const PAGE: &str = "https://github.com/versodv/NoExcuse-Launcher/releases/latest";

/// `Open-NoExcuseSetup`, without the page: the installer knows an OptiScaler by this folder, also before the first start
/// with one.
pub fn prepare_folder(kit: &Kit) -> io::Result<()> {
    let own = kit.bin.join("OptiScaler");
    for dir in [&kit.bin, &own, &own.join("custom")] {
        if dir != &kit.bin && !dir.is_dir() {
            fs::create_dir(dir)?;
        }
        // A link leads elsewhere.
        if !fs::symlink_metadata(dir)?.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
    }
    Ok(())
}

/// Whether everything the mode needs is there: the plugin it is known for, AMD's file and the shaders of this mode.
/// Without the shaders the plugin falls back without a word.
pub fn is_whole(kit: &Kit, folder: &Path, mode: u32) -> bool {
    let is_file = |path: &Path| fs::symlink_metadata(path).is_ok_and(|m| m.is_file());
    let shared = kit.local.join("FSR412_RDNA3_Opt");
    let (mut core, mut cache) = (folder.join(CORE), folder.join(CACHE));
    if !(core.is_file() && cache.is_file())
        && !fs::symlink_metadata(&shared).is_ok_and(|m| m.is_dir())
    {
        return false;
    }
    if !core.is_file() {
        core = shared.join("fsr412_core.dll");
    }
    if !cache.is_file() {
        cache = shared.join(CACHE);
    }
    // The plugin takes this one before the shared file.
    if fs::symlink_metadata(folder.join(format!("{UPSCALER}.old"))).is_ok() {
        return false;
    }
    let Ok(list) = fs::read_dir(folder) else {
        return false;
    };
    let suits = |path: &Path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let is_dll = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("dll"));
        let is_known = [UPSCALER, CORE]
            .iter()
            .any(|own| name.eq_ignore_ascii_case(own));
        is_file(path) && (!is_dll || is_known)
    };
    let mut paths = list.map(|entry| entry.map(|e| e.path()));
    if !paths.all(|path| path.is_ok_and(|path| suits(&path))) {
        return false;
    }
    let plugin = folder.join(UPSCALER);
    let is = |path: &Path, pin: &str| sha256(path).is_ok_and(|hash| hash.eq_ignore_ascii_case(pin));
    [&plugin, &core, &cache].iter().all(|path| is_file(path))
        && is(&plugin, kit.pins.noexcuse)
        && is(&core, kit.pins.stock)
        && is(&kit.bin.join("fsr").join(UPSCALER), kit.pins.stock)
        && has_shaders(&cache, mode).unwrap_or(false)
}

/// Whether the index of the shaders' file is whole and has those of *Quality* and of this mode.
fn has_shaders(cache: &Path, mode: u32) -> io::Result<bool> {
    let mut file = File::open(cache)?;
    let size = file.metadata()?.len();
    let mut head = [0; HEAD];
    file.read_exact(&mut head)?;
    let number = |bytes: &[u8], at: usize| {
        u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
    };
    let count = number(&head, 8);
    if number(&head, 0) != 0x3352_3446 || number(&head, 4) != 2 || !(1..=MOST).contains(&count) {
        return Ok(false);
    }
    let end = HEAD as u32 + ENTRY as u32 * count;
    let mut modes = [false; 3];
    let mut entry = [0; ENTRY];
    for _ in 0..count {
        file.read_exact(&mut entry)?;
        let own = &entry[FIELDS..];
        let (length, start, flags) = (number(own, 0), number(own, 4), number(own, 8));
        if !(1..=LARGEST).contains(&length)
            || start < end
            || u64::from(start) + u64::from(length) > size
        {
            return Ok(false);
        }
        let variant = match flags {
            _ if flags & 128 != 0 => 2,
            _ if flags & 8 != 0 => 1,
            _ => 0,
        };
        modes[variant] = true;
    }
    Ok(modes[0] && modes.get(mode as usize) == Some(&true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn its_installer_finds_the_folder_and_the_page_is_that_of_jaxe_ps1() {
        let test = testing::ctx("noexcuse-setup");
        let kit = Kit::of(&test.ctx);
        fs::remove_dir_all(&kit.bin).unwrap();
        prepare_folder(&kit).unwrap_err();
        assert!(!kit.bin.exists(), "no engine, nothing to set up");
        fs::create_dir(&kit.bin).unwrap();
        for _ in 0..2 {
            prepare_folder(&kit).unwrap();
            assert!(kit.bin.join("OptiScaler/custom").is_dir());
        }
        // A link would let the installer write somewhere else.
        fs::remove_dir(kit.bin.join("OptiScaler/custom")).unwrap();
        fs::create_dir(test.dir().join("elsewhere")).unwrap();
        testing::link(
            &test.dir().join("elsewhere"),
            &kit.bin.join("OptiScaler/custom"),
        );
        prepare_folder(&kit).unwrap_err();
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../release/jaxe.ps1");
        let script = fs::read_to_string(script).unwrap();
        assert!(script.contains(&format!("Start-Process -FilePath '{PAGE}'")));
    }
}
