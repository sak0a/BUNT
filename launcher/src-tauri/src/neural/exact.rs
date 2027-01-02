//! `Resolve-NativeFsrPath`: the optional Exact files of FSR 4, which the player puts into `bin\fsr-exact\`: INT8 for the
//! RX 6000 and the RX 7000, FP8 for the RX 9000. Only the pick *Upscaler* turns them on. The stock files in `bin\fsr\`
//! are never replaced.

use std::fs;
use std::path::{Path, PathBuf};

use crate::files::sha256;
use crate::hardware::Hardware;
use crate::launch::Plan;
use crate::launch::profile::upscaler_series;
use crate::settings::{FP8, INT8, Settings};
use crate::text;
use crate::ui::Ui;

use super::Kit;

pub const UPSCALER: &str = "amd_fidelityfx_upscaler_dx12.dll";

/// The folder the engine loads FSR from. `is_own`: the player's own OptiScaler is in the way. The plan says who upscales
/// and what is missing.
pub fn resolve(
    kit: &Kit,
    ui: &dyn Ui,
    hardware: &Hardware,
    settings: &Settings,
    plan: &mut Plan,
    is_own: bool,
) -> PathBuf {
    let stock = kit.bin.join("fsr");
    let fp8 = settings.is("Upscaler", FP8);
    let is_set = |name: &str| !plan.env.text(name).is_empty();
    let is_old = |version: &str| version == "3" || version.starts_with("3.");
    if !(fp8 || settings.is("Upscaler", INT8))
        || settings.on("AmdNrEnabled")
        || settings.on("Multiplayer")
        || is_set("BUNT_FSR_PATH")
        || plan.amdnr.is_some()
        || plan.opti.is_some()
        || is_own
        || !plan.env.text("BUNT_UPSCALER").eq_ignore_ascii_case("fsr")
        || plan.game.text("fsr_version") != "4.1"
        || kit.opti_ini().exists()
        || is_old(plan.env.text("BUNT_FSR_VERSION"))
        || is_set("BUNT_RECOVERY_SESSION")
        || !hardware.is_amd
    {
        return stock;
    }
    let (family, pin) = match (fp8, upscaler_series(hardware)) {
        (true, Some(9)) => ("rx9000", approved_fp8(kit, &stock)),
        (true, _) => {
            plan.summary += ", FP8 Exact skipped (offline RX 9000 only)";
            return stock;
        }
        (_, Some(6)) => ("rx6000", Some(kit.pins.exact[0].to_owned())),
        (_, Some(7)) => ("rx7000", Some(kit.pins.exact[1].to_owned())),
        _ => {
            plan.summary += ", INT8 Exact skipped (offline RX 6000/7000 only)";
            return stock;
        }
    };
    let folder = kit.bin.join("fsr-exact").join(family);
    if !pin.is_some_and(|pin| is_whole(&folder, &stock, &pin)) {
        if !ui.is_console() {
            let help = match fp8 {
                true => text!("help.Fp8Exact"),
                false => text!("help.NativeFsrExact"),
            };
            ui.toast("E946", help);
        }
        plan.summary += match fp8 {
            true => ", FP8 Exact missing or unverified (stock)",
            false => ", FSR Exact files missing or mismatched (stock)",
        };
        return stock;
    }
    let (variant, name) = match fp8 {
        true => ("fp8-exact", "FSR 4 FP8 Exact"),
        false => ("exact", "FSR Exact"),
    };
    plan.env.set("BUNT_UPSCALER_VARIANT", variant);
    let module = folder.join(UPSCALER);
    plan.env.set("BUNT_UPSCALER_MODULE", module.display());
    plan.summary += &format!(", native {name} requested ({family})");
    folder
}

/// `Get-Fp8Pin`: the hash of the FP8 build that someone approved on this PC with `tools/confirm_fp8_exact.py`. The
/// launcher knows none by itself: without the file there is no FP8. AMD's own upscaler cannot be approved as one, and has
/// to be the version the approval was made for.
fn approved_fp8(kit: &Kit, stock: &Path) -> Option<String> {
    let file = kit.root.join("fp8-exact.sha256");
    if !fs::symlink_metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= 68) {
        return None;
    }
    let text = fs::read_to_string(&file).ok()?;
    let pin = text.trim_start_matches('\u{feff}').trim();
    let is_hash = pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit());
    let is_stock = |hash: &str| hash.eq_ignore_ascii_case(kit.pins.stock);
    let is_right = is_hash
        && !is_stock(pin)
        && sha256(&stock.join(UPSCALER)).is_ok_and(|hash| is_stock(&hash));
    is_right.then(|| pin.to_owned())
}

/// Exactly the three files, with the loader and the frame generation of this engine: the loader takes whatever else is
/// beside it.
fn is_whole(folder: &Path, stock: &Path, upscaler: &str) -> bool {
    let is_dir = |dir: &Path| fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir());
    let count = fs::read_dir(folder).map_or(0, |list| list.flatten().count());
    folder.parent().is_some_and(is_dir)
        && is_dir(folder)
        && count == 3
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
