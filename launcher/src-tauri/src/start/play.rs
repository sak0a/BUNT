//! What Play does in the window: `$uiPlayBtn`'s click and `Start-ReviewedPlay`.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use crate::ctx::Ctx;
use crate::launch::{self, Run};
use crate::settings::Settings;
use crate::ui::{Done, Kind, Stop, Ui};
use crate::{shaders, text, updates};

use super::engine::select_engine;
use super::run::{How, prepare};
use super::{driver, follow};

/// The button.
pub fn play(ctx: &Arc<Ctx>, ui: &dyn Ui) -> Done {
    if !updates::check_before_play(ctx, ui)? {
        return Ok(());
    }
    offer_shaders(ctx, ui, &ctx.settings(), shaders::compile_for)?;
    launch(ctx, ui, &How::new(Run::Play))
}

/// *Preview Launch*, and with `replay` *Resume Previous Launch*.
pub fn reviewed(ctx: &Arc<Ctx>, ui: &dyn Ui, replay: bool) -> Done {
    if ctx.game.is_shown() {
        return Ok(());
    }
    // Nothing starts from half of an update.
    updates::recover(&ctx.install.root)?;
    let how = How {
        review: true,
        replay,
        ..How::new(Run::Play)
    };
    match launch(ctx, ui, &how) {
        Err(Stop::Failed(lines)) => {
            ui.say(Kind::Warning, lines);
            Ok(())
        }
        result => result,
    }
}

fn launch(ctx: &Arc<Ctx>, ui: &dyn Ui, how: &How) -> Done {
    let started = match prepare(ctx, ui, &ctx.settings(), how) {
        Ok(Some(launch)) => ctx.game.follow(|| launch.go(ctx, ui)),
        Ok(None) => Ok(()),
        Err(stop) => Err(stop),
    };
    // Also without a start: the player may have agreed to end the game that ran.
    follow::look(ctx);
    started
}

/// Other shader settings need other shaders, and a new driver, or one whose own shader cache was emptied, has none of
/// them any more. Making them now avoids stutter later. `compile` is told whether none is to be passed over.
fn offer_shaders(
    ctx: &Arc<Ctx>,
    ui: &dyn Ui,
    settings: &Settings,
    compile: impl FnOnce(&Arc<Ctx>, &dyn Ui, bool) -> Done,
) -> Done {
    let now = launch::preview(ctx).env.text("JAXE_SHADER_OPT").to_owned();
    let hardware = ctx.machine.for_rules(settings);
    let engine = select_engine(&ctx.install, &hardware, settings, Run::Play);
    let store = driver::store(&hardware, ctx.install.local(), &engine);
    let before = settings.get("ShaderDriverSeen");
    let gone = driver::is_gone(before, &store);
    let other = !settings.is("ShaderOptSeen", &now);
    let mut seen = vec![];
    if other {
        seen.push(("ShaderOptSeen", now));
    }
    if !store.is_empty() && before != store {
        seen.push(("ShaderDriverSeen", driver::noted(before, &store)));
    }
    if seen.is_empty() {
        return Ok(());
    }
    // No note of an earlier Play: the cache came from elsewhere, or from starts without the window. Nothing changed then.
    let first = settings.get("ShaderOptSeen").is_empty();
    let had = !first || has_file(&ctx.install.cache(settings));
    // Not saved, it is offered again at the next Play.
    let _ = super::save(ctx, &seen);
    let question = match (gone, other) {
        (true, _) => text!("msg.driverOffer"),
        (false, true) if first => text!("msg.shaderFirst"),
        (false, true) => text!("msg.shaderOffer"),
        (false, false) => return Ok(()),
    };
    if had && ui.confirm(vec![question]) {
        let compiled = compile(ctx, ui, gone);
        // The game prepares the rest as needed, so it starts however the compiler ended. Only a launcher that closes
        // starts nothing.
        ui.carry_on();
        if let Err(Stop::Failed(lines)) = compiled {
            ui.say(Kind::Warning, lines);
        }
    }
    ui.check()
}

/// Whether there is a file somewhere in the folder.
fn has_file(dir: &Path) -> bool {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .map(|entry| entry.file_type().map(|kind| (kind, entry.path())))
        .any(|entry| {
            entry.is_ok_and(|(kind, path)| kind.is_file() || kind.is_dir() && has_file(&path))
        })
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use serde_json::Value;

    use super::*;
    use crate::hardware::Hardware;
    use crate::job::{self, Jobs};
    use crate::testing::{self, Test};
    use crate::ui::Script;

    /// The next news of the job of this type.
    fn wait(test: &Test, kind: &str) -> Value {
        let start = Instant::now();
        loop {
            let news = test.events().into_iter().find(|(_, e)| e["type"] == kind);
            if let Some((_, news)) = news {
                return news;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "no {kind}");
            sleep(Duration::from_millis(2));
        }
    }

    /// How a Play ends whose compile is stopped like this.
    fn stopped(name: &str, stop: fn(&Jobs)) -> Value {
        let test = testing::ctx(name);
        test.machine.set(Hardware::default());
        test.change(&[("ShaderOptSeen", "other")]).unwrap();
        let id = job::start(&test.ctx, "start.play", move |ctx, ui| {
            offer_shaders(ctx, ui, &ctx.settings(), |ctx, ui, _| {
                stop(&ctx.jobs);
                ui.check()
            })?;
            Ok(None)
        });
        let question = wait(&test, "question");
        let number = question["number"].as_u64().unwrap();
        test.jobs.answer(id.unwrap(), number, Some(0));
        wait(&test, "ended")["outcome"].clone()
    }

    #[test]
    fn a_cancelled_compile_does_not_cancel_the_play_it_was_offered_for() {
        assert_eq!(stopped("play-compile", Jobs::cancel), "done");
    }

    #[test]
    fn nothing_starts_after_a_compile_when_the_launcher_closes() {
        assert_eq!(stopped("play-closing", Jobs::close), "cancelled");
    }

    /// The launcher's own GPU check can name another card than Windows does first, and a Play can come before it or
    /// behind it. That is no driver update, and each Play of such a PC asked.
    #[test]
    fn another_card_is_no_new_driver() {
        let test = testing::ctx("play-two-cards");
        test.file("local/jaxe/cache/pipelines/blobs/ab/cd", "");
        let asked = |gpu: &str, driver: &str| {
            test.machine.set(Hardware {
                gpu: gpu.into(),
                driver: driver.into(),
                ..Hardware::default()
            });
            let ui = Script::answering(&[Some(1)]);
            offer_shaders(&test.ctx, &ui, &test.settings(), |_, _, _| Ok(())).unwrap();
            ui.told().contains(&text!("msg.driverOffer").english())
        };
        for _ in 0..2 {
            assert!(!asked("GeForce RTX 3060", "15.1"));
            assert!(!asked("Radeon RX 9070 XT", "21.1"));
        }
        // The control: the same card with another driver.
        assert!(asked("Radeon RX 9070 XT", "21.2"));
    }

    /// A cache that another install filled, or starts without the window: this launcher has no note of a Play, and
    /// nothing changed.
    #[test]
    fn a_first_play_over_a_cache_from_elsewhere_is_not_told_that_something_changed() {
        let test = testing::ctx("play-first");
        test.machine.set(Hardware::default());
        let play = || {
            let ui = Script::answering(&[Some(1)]);
            offer_shaders(&test.ctx, &ui, &test.settings(), |_, _, _| Ok(())).unwrap();
            ui.told().join(" ")
        };
        let cache = test.file("local/jaxe/cache/pipelines/blobs/ab/cd", "");
        let told = play();
        assert!(!told.contains("changed"), "{told}");
        assert!(told.contains("cannot tell whether the shaders"), "{told}");
        assert_eq!(play(), "", "once");
        // The control: a change is still called one.
        test.change(&[("ShaderOptSeen", "other")]).unwrap();
        assert!(play().starts_with("Shader settings changed."));
        // And with an empty cache there is nothing to say.
        fs::remove_file(cache).unwrap();
        test.change(&[("ShaderOptSeen", "")]).unwrap();
        assert_eq!(play(), "");
    }

    /// Asked once for each driver. The first one seen is no change, and neither is the next Play after a no.
    #[test]
    fn a_new_driver_is_asked_about_once_and_has_every_shader_made_again() {
        let test = testing::ctx("play-driver");
        test.file("local/jaxe/cache/pipelines/blobs/ab/cd", "");
        let play = |version: &str, answers: &[Option<usize>]| {
            test.machine.set(Hardware {
                driver: version.into(),
                ..Hardware::default()
            });
            let ui = Script::answering(answers);
            let mut all = None;
            offer_shaders(&test.ctx, &ui, &test.settings(), |_, _, every| {
                all = Some(every);
                Ok(())
            })
            .unwrap();
            (ui.told(), all)
        };
        let shader = text!("msg.shaderOffer").english();
        let driver = text!("msg.driverOffer").english();
        // (This launcher has no note of a Play yet. The driver is not asked about.)
        let first = text!("msg.shaderFirst").english();
        assert_eq!(play("1.0", &[Some(1)]), (vec![first], None));
        assert_eq!(play("1.0", &[]), (vec![], None));
        assert_eq!(play("1.1", &[Some(1)]), (vec![driver.clone()], None));
        assert_eq!(play("1.1", &[]), (vec![], None));
        assert_eq!(play("1.2", &[Some(0)]), (vec![driver.clone()], Some(true)));
        assert_eq!(test.settings().get("ShaderDriverSeen"), "1.2||");
        // Windows did not say which driver it is: nothing is asked, and nothing forgotten.
        assert_eq!(play("", &[]), (vec![], None));
        assert_eq!(test.settings().get("ShaderDriverSeen"), "1.2||");
        // The control: other settings alone pass over what is there.
        test.change(&[("ShaderOptSeen", "other")]).unwrap();
        assert_eq!(play("1.2", &[Some(0)]), (vec![shader], Some(false)));
    }
}
