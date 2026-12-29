//! `Resolve-NativeFsrPath`: the optional Exact files of FSR 4 for the RX 6000 and the RX 7000, which the player puts
//! into `bin\fsr-exact\`. The stock files in `bin\fsr\` are never replaced.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use crate::files::sha256;
use crate::hardware::{Gen, Hardware};
use crate::launch::Plan;
use crate::settings::Settings;

use super::Kit;

/// The folder the engine loads FSR from. `is_own`: the player's own OptiScaler is in the way. The plan says who upscales
/// and what is missing.
pub fn resolve(
    kit: &Kit,
    hardware: &Hardware,
    settings: &Settings,
    plan: &mut Plan,
    is_own: bool,
) -> PathBuf {
    let stock = kit.bin.join("fsr");
    let pick = settings.get("NativeFsrExact");
    let is_auto = pick.eq_ignore_ascii_case("Auto");
    let is_old = |version: &str| version == "3" || version.starts_with("3.");
    if !(is_auto || pick.eq_ignore_ascii_case("On"))
        || settings.on("AmdNrEnabled")
        || plan.amdnr.is_some()
        || plan.opti.is_some()
        || is_own
        || !plan.env.text("JAXE_UPSCALER").eq_ignore_ascii_case("fsr")
        || plan.game.text("fsr_version") != "4.1"
        || kit.opti_ini().exists()
        || is_old(plan.env.text("JAXE_FSR_VERSION"))
        || !plan.env.text("JAXE_RECOVERY_SESSION").is_empty()
    {
        return stock;
    }
    let Some((family, hash)) = family(kit, hardware) else {
        return stock;
    };
    let folder = kit.bin.join("fsr-exact").join(family);
    // Most players have none of it.
    if is_auto && !folder.is_dir() {
        return stock;
    }
    if !is_whole(&folder, &stock, hash) {
        plan.summary += ", FSR Exact files missing or mismatched (stock)";
        return stock;
    }
    plan.env.set("JAXE_UPSCALER_VARIANT", "exact");
    let module = folder.join("amd_fidelityfx_upscaler_dx12.dll");
    plan.env.set("JAXE_UPSCALER_MODULE", module.display());
    plan.summary += &format!(", native FSR Exact requested ({family})");
    folder
}

fn family(kit: &Kit, hardware: &Hardware) -> Option<(&'static str, &'static str)> {
    static RX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bRX\s*([67])\d{3}").expect("a valid pattern"));
    if !hardware.is_amd {
        return None;
    }
    // PowerShell looks for the one number, wherever it is.
    let has = |digit: &str| RX.captures_iter(&hardware.gpu).any(|c| &c[1] == digit);
    match hardware.generation {
        Gen::Rdna2 if has("6") => Some(("rx6000", kit.pins.exact[0])),
        Gen::Rdna3 if has("7") => Some(("rx7000", kit.pins.exact[1])),
        _ => None,
    }
}

/// Exactly the three files, with the loader and the frame generation of this engine: the loader takes whatever else is
/// beside it.
fn is_whole(folder: &Path, stock: &Path, upscaler: &str) -> bool {
    let count = fs::read_dir(folder).map_or(0, |list| list.flatten().count());
    count == 3
        && ["loader", "framegeneration", "upscaler"]
            .iter()
            .all(|part| {
                let name = format!("amd_fidelityfx_{part}_dx12.dll");
                let file = folder.join(&name);
                let wanted = match *part {
                    "upscaler" => Some(upscaler.to_owned()),
                    _ => sha256(&stock.join(&name)).ok(),
                };
                fs::symlink_metadata(&file).is_ok_and(|m| m.is_file())
                    && wanted.is_some_and(|wanted| {
                        sha256(&file).is_ok_and(|hash| hash.eq_ignore_ascii_case(&wanted))
                    })
            })
}
