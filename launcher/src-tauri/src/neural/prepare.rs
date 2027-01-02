//! The part of `Start-Game` that belongs here: what the plan needs is brought in or the plan does without it.

use crate::hardware::{Gen, Hardware};
use crate::launch::{Plan, Run};
use crate::pairs::Pairs;
use crate::settings::Settings;
use crate::text;
use crate::ui::{Done, Kind, Ui};

use super::amdnr::{self, is_off};
use super::fetch::Transfers;
use super::opti::{self, Mode, Placed};
use super::packages::Id;
use super::quick::GONE;
use super::{Kit, under};

const XESS_FG: &str = "BUNT_XESS_FG";
const UNCAPPED: &str = "BUNT_XESS_FG_UNCAPPED";

/// `engine`: the file name of the one that starts.
pub struct Start<'a> {
    pub kit: &'a Kit,
    pub ui: &'a dyn Ui,
    pub transfers: &'a dyn Transfers,
    pub hardware: &'a Hardware,
    pub settings: &'a Settings,
    pub engine: &'a str,
    pub run: Run,
}

fn is_xefg(amdnr: &Pairs) -> bool {
    let mode = amdnr.text("FgMode").get(..4).unwrap_or("");
    mode.eq_ignore_ascii_case("XeFG")
}

fn has_mode(plan: &Plan, mode: &str) -> bool {
    let opti = plan.opti.as_ref();
    opti.is_some_and(|o| o.mode.eq_ignore_ascii_case(mode))
}

/// The label is for the generator that runs.
fn forget_label(plan: &mut Plan) {
    let is = |name: &str, value: &str| plan.env.text(name).eq_ignore_ascii_case(value);
    if is("BUNT_FG_LABEL", "ANR") && !is("BUNT_FG_ROUTE", "anr") {
        plan.env.remove("BUNT_FG_LABEL");
    }
}

fn no_xess_fg(plan: &mut Plan) {
    plan.env.remove(XESS_FG);
    plan.env.remove(UNCAPPED);
}

/// The player's own OptiScaler makes the frames: none of the launcher's beside it.
fn no_frame_generation(plan: &mut Plan) {
    no_xess_fg(plan);
    plan.env.remove("BUNT_FRAME_GENERATION");
    plan.env.remove("BUNT_FRAME_GENERATOR");
    plan.game.set("frame_generation", "off");
}

fn mode(plan: &Plan) -> Option<Mode> {
    plan.opti.as_ref().map(Mode::of)
}

impl Start<'_> {
    /// Whether an OptiScaler of the player's own is in the way.
    pub fn prepare(&self, plan: &mut Plan) -> Done<bool> {
        let Self { kit, ui, .. } = *self;
        let needs_xess = plan.env.text("BUNT_UPSCALER").eq_ignore_ascii_case("xess")
            || !plan.env.text(XESS_FG).is_empty()
            || has_mode(plan, "xefg")
            || plan.amdnr.as_ref().is_some_and(is_xefg);
        let needs_anr = has_mode(plan, "anr");
        let is_play = !self.run.is_bench() && self.run != Run::Tune;
        if is_play && !ui.is_console() && self.settings.is("AmdNrQuickNr", GONE) {
            ui.toast("E946", text!("neural.nativeGone"));
        }
        if is_play && (needs_xess || needs_anr || plan.amdnr.is_some()) {
            let amdnr = plan.amdnr.as_ref();
            kit.update_for_play(ui, self.transfers, needs_xess, needs_anr, amdnr)?;
        }
        if needs_xess && !kit.has_xess() && !kit.request(ui, self.transfers, Id::Xess)? {
            self.without_xess(plan);
        }
        self.suite(plan)?;
        if needs_anr && !kit.has_anr() && !kit.request(ui, self.transfers, Id::Anr)? {
            ui.say(Kind::Info, vec![text!("neural.noAnr")]);
            plan.opti = None;
            self.use_fsr(plan);
        }
        ui.check()?;

        if !mode(plan).is_some_and(Mode::is_upscaler) {
            opti::repair_own(kit, self.settings)?;
        }
        let wanted = plan.amdnr.as_ref().map(|nr| nr.text("Runtime").to_owned());
        let placed = match plan.amdnr.as_mut() {
            Some(nr) => amdnr::set(kit, ui, nr, &mut plan.env, self.engine)?,
            None => opti::set(kit, ui, plan.opti.as_ref())?,
        };
        ui.check()?;
        let is_skipped = |nr: &Pairs| nr.text("Runtime").eq_ignore_ascii_case("Off");
        if wanted.is_some_and(|r| !is_off(&r)) && plan.amdnr.as_ref().is_some_and(is_skipped) {
            plan.summary += ", neural rendering skipped (setup incomplete)";
        }
        if placed != Placed::Ours {
            self.without_opti(plan, placed);
        }
        self.name_provider(plan, placed);
        Ok(matches!(placed, Placed::Own { .. }))
    }

    /// Who upscales and who makes the frames, for F10's panel. Only after everything that can replace them: the panel
    /// checks the module apart from what was asked for.
    fn name_provider(&self, plan: &mut Plan, placed: Placed) {
        let bin = &self.kit.bin;
        let proxy = bin.join(opti::PROXY);
        let (route, module, value) = match (placed, mode(plan)) {
            (Placed::Ours, Some(Mode::Ditto)) => {
                let dll = under(
                    bin,
                    r"OptiScaler\custom\DittoSR\ffx\amd_fidelityfx_dx12.dll",
                );
                ("BUNT_UPSCALER_VARIANT", dll, "dittosr")
            }
            (Placed::Ours, Some(Mode::NoExcuse)) => {
                let dll = r"OptiScaler\custom\NoExcuse-SR\ffx\amd_fidelityfx_upscaler_dx12.dll";
                ("BUNT_UPSCALER_VARIANT", under(bin, dll), "noexcuse")
            }
            (Placed::Ours, Some(Mode::Lite)) => ("BUNT_UPSCALER_VARIANT", proxy, "lite"),
            (Placed::Ours, Some(Mode::Xefg)) => ("BUNT_FG_ROUTE", proxy, "xefg-opti"),
            (Placed::Ours, Some(Mode::Anr)) => {
                let dll = r"OptiScaler\custom\Apex Neural Rendering FG\dlssg\nvngx_dlssg.dll";
                ("BUNT_FG_ROUTE", under(bin, dll), "anr")
            }
            _ => {
                if placed == (Placed::Own { makes_frames: true }) {
                    plan.env.set("BUNT_FG_ROUTE", "manual");
                }
                return forget_label(plan);
            }
        };
        plan.env.set(route, value);
        let name = route
            .replace("_VARIANT", "_MODULE")
            .replace("_ROUTE", "_MODULE");
        plan.env.set(&name, module.display());
        forget_label(plan);
    }

    /// FSR's frame generation at 2x in place of a pick that is not there.
    fn use_fsr(&self, plan: &mut Plan) {
        plan.env.set("BUNT_FRAME_GENERATION", "2x");
        plan.env.set("BUNT_FRAME_GENERATOR", "fsr");
        plan.game.set("frame_generation", "2x");
        plan.game.set("frame_generator", "fsr");
        if self.hardware.generation != Gen::Rdna4 {
            plan.env.set("BUNT_FSR_FG_VERSION", "3.1");
        }
    }

    fn without_xess(&self, plan: &mut Plan) {
        self.ui.say(Kind::Info, vec![text!("neural.noXess")]);
        if plan.env.text("BUNT_UPSCALER").eq_ignore_ascii_case("xess") {
            plan.env.set("BUNT_UPSCALER", "fsr");
            if let Some(opti) = &mut plan.opti {
                opti.upscaler = "fsr".to_owned();
            }
            if let Some(amdnr) = &mut plan.amdnr {
                amdnr.set("Upscaler", "fsr");
            }
        }
        let has_xefg = plan.amdnr.as_ref().is_some_and(is_xefg);
        if plan.env.text(XESS_FG).is_empty() && !has_mode(plan, "xefg") && !has_xefg {
            return;
        }
        no_xess_fg(plan);
        if has_mode(plan, "xefg") {
            plan.opti = None;
        }
        if let Some(amdnr) = plan.amdnr.as_mut().filter(|_| has_xefg) {
            amdnr.set("FgMode", "Off");
            amdnr.set("Count", 0);
        }
        self.use_fsr(plan);
    }

    /// Asks before the first download of the suite.
    fn suite(&self, plan: &mut Plan) -> Done {
        let Self { kit, ui, .. } = *self;
        if plan.amdnr.is_none() {
            return Ok(());
        }
        if !kit.has_suite() {
            let version = kit.pins.suite.version;
            if !ui.confirm(vec![text!("neural.askSuite", version)]) {
                plan.amdnr = None;
            } else if !kit.request(ui, self.transfers, Id::Suite)? {
                ui.say(Kind::Warning, vec![text!("neural.noSuite")]);
                plan.amdnr = None;
            }
        }
        ui.check()?;
        // Only the suite makes more than four.
        let count = plan.env.text(XESS_FG).trim().parse::<i32>();
        if plan.amdnr.is_none() && count.is_ok_and(|n| n > 4) {
            no_xess_fg(plan);
        }
        Ok(())
    }

    /// OptiScaler is not there, or it is the player's own.
    fn without_opti(&self, plan: &mut Plan, placed: Placed) {
        let makes_frames = placed == Placed::Own { makes_frames: true };
        let is_own = matches!(placed, Placed::Own { .. });
        if let Some(amdnr) = plan.amdnr.take() {
            if makes_frames {
                no_frame_generation(plan);
            } else if is_xefg(&amdnr) {
                plan.env.set(XESS_FG, 2);
                plan.env.remove(UNCAPPED);
            }
            return;
        }
        let Some(mode) = mode(plan) else { return };
        if mode.provider().is_some() {
            let (asked, regular, said) = match mode {
                Mode::Ditto => (
                    "DittoSR requested (check Home)".to_owned(),
                    "DittoSR unavailable (using regular FSR 3.1)",
                    text!("msg.dittoUnavailable"),
                ),
                _ => (
                    format!(
                        "NoExcuse-SR requested ({})",
                        self.settings.get("NoExcuseMode")
                    ),
                    "NoExcuse-SR unavailable (regular FSR)",
                    text!("msg.noExcuseUnavailable"),
                ),
            };
            let manual = match mode {
                Mode::Ditto => "DittoSR unavailable (manual OptiScaler)",
                _ => "NoExcuse-SR unavailable (manual OptiScaler)",
            };
            let instead = if is_own { manual } else { regular };
            plan.summary = plan.summary.replace(&asked, instead);
            if !self.ui.is_console() {
                self.ui.toast("E946", said);
            }
            plan.opti = None;
        }
        if makes_frames {
            no_frame_generation(plan);
        } else if mode.provider().is_some() {
        } else if mode == Mode::Lite {
            plan.summary += ", Lite unavailable, using regular FSR";
            if !is_own && !self.ui.is_console() {
                self.ui.toast("E946", text!("neural.noLite"));
            }
        } else if mode == Mode::Xefg {
            if !is_own {
                self.ui.say(Kind::Info, vec![text!("neural.noOptiXess")]);
            }
            plan.env.set(XESS_FG, 2);
        } else {
            if !is_own {
                self.ui.say(Kind::Info, vec![text!("neural.noOptiFsr")]);
            }
            self.use_fsr(plan);
        }
    }
}
