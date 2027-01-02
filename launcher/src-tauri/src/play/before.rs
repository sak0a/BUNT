//! *Console match* and the way back. What the player had is kept in `SlotBefore` of `profiles.json`, beside the five
//! setups and the same for both launchers. As long as it is there, *Back to my settings* is offered, whatever happened in
//! between, and nothing is saved over it.

use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Value};

use super::slots::{changes, get, invalid, now, plain, read, read_in, set, write};
use super::{not_saved, told};
use crate::actions::{Reply, reply};
use crate::ctx::Ctx;
use crate::launch::console_match;
use crate::schema::schema;
use crate::text;
use crate::text::Text;
use crate::ui::Kind;

const BEFORE: &str = "SlotBefore";

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Saved {
    No,
    Yes,
    /// There is a file or a setup in it that is not understood.
    Broken,
}

/// `consoleMatch`.
#[derive(Serialize)]
struct Told {
    saved: Saved,
    /// The settings that are not as *Console match* has them.
    differ: Vec<&'static str>,
}

/// `Get-SetupBefore`.
fn before(slots: &Map<String, Value>) -> Result<Option<&Map<String, Value>>, Text> {
    let Some(own) = get(slots, BEFORE) else {
        return Ok(None);
    };
    let own = own.as_object().ok_or_else(invalid)?;
    let settings = get(own, "Settings").and_then(Value::as_object);
    settings.map(|_| Some(own)).ok_or_else(invalid)
}

/// Whether the player's own settings wait for their return. Then *Console match* is on, whatever was changed in it.
pub(crate) fn is_saved(root: &Path) -> bool {
    let slots = read_in(root);
    slots.is_ok_and(|slots| matches!(before(&slots), Ok(Some(_))))
}

/// The player's own settings with their name in the file, for whoever replaces the other setups.
pub(crate) fn kept(ctx: &Ctx) -> Option<(String, Value)> {
    let slots = read(ctx).ok()?;
    let own = before(&slots).ok()??;
    Some((BEFORE.to_owned(), own.clone().into()))
}

pub fn tell(ctx: &Ctx) {
    let saved = match read(ctx).as_ref().map_err(Clone::clone).and_then(before) {
        Ok(None) => Saved::No,
        Ok(Some(_)) => Saved::Yes,
        Err(_) => Saved::Broken,
    };
    let gaps = console_match::gaps(&ctx.settings());
    let differ = gaps.iter().map(|gap| gap.key).collect();
    ctx.fact("consoleMatch", &Told { saved, differ });
}

/// Saves the player's own settings, unless they are saved already. Whether it did.
fn keep_own(ctx: &Ctx) -> Result<bool, Text> {
    let mut slots = read(ctx)?;
    if before(&slots)?.is_some() {
        return Ok(false);
    }
    let own = now(ctx)?;
    set(&mut slots, BEFORE, own.into());
    write(ctx, &slots)?;
    match before(&read(ctx)?)? {
        Some(_) => Ok(true),
        None => Err(invalid()),
    }
}

fn drop_own(ctx: &Ctx) -> Result<(), Text> {
    let mut slots = read(ctx)?;
    slots.retain(|key, _| !key.eq_ignore_ascii_case(BEFORE));
    write(ctx, &slots)
}

/// `Start-ConsoleMatch`. Nothing changes as long as the player's own settings are not safe.
pub fn start(ctx: &Ctx) -> Reply {
    let is_new = match keep_own(ctx) {
        Ok(is_new) => is_new,
        Err(why) => return told(Kind::Warning, text!("match.refused", why)),
    };
    let wanted = schema().console_match.iter();
    let mut changes: Vec<(&str, &str)> = wanted.map(|(k, v)| (k.as_str(), v.as_str())).collect();
    changes.push(("Extra", ""));
    let changed = ctx.change(&changes);
    if changed.is_err() && is_new {
        // It is not on, so there is nothing to go back from.
        let _ = drop_own(ctx);
    }
    tell(ctx);
    match changed {
        Ok(_) => reply(()),
        Err(error) => told(Kind::Warning, not_saved(&error)),
    }
}

/// `Stop-ConsoleMatch`. `keep`: what is set now stays, and the saved settings go without coming back.
pub fn stop(ctx: &Ctx, keep: bool) -> Reply {
    let stuck = |why: Text| told(Kind::Warning, text!("match.stuck", why));
    let slots = match read(ctx) {
        Ok(slots) => slots,
        Err(why) => return stuck(why),
    };
    let own = match before(&slots) {
        Ok(Some(own)) => own,
        Ok(None) => {
            tell(ctx);
            return reply(());
        }
        Err(why) => return stuck(why),
    };
    if let Some(Value::Object(kept)) = get(own, "Settings").filter(|_| !keep) {
        let mut changes = changes(own, kept, &ctx.settings());
        // Other setups leave an ultrawide size alone. This one knows that there was none.
        let size = plain(get(kept, "Resolution"));
        if !size.is_empty() && !schema().ultrawide.contains(&size) {
            changes.push(("Ultrawide", "Off".to_owned()));
        }
        let changes: Vec<(&str, &str)> = changes.iter().map(|(k, v)| (*k, &**v)).collect();
        if let Err(error) = ctx.change(&changes) {
            return told(Kind::Warning, not_saved(&error));
        }
    }
    let dropped = drop_own(ctx);
    tell(ctx);
    match dropped {
        Ok(()) => reply(()),
        Err(why) => stuck(why),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::hardware::{Gen, Hardware};
    use crate::pairs::Pairs;
    use crate::play::slots;
    use crate::testing::{self, Test};

    /// What a player might have, with what Console match turns off or changes.
    const OWN: &str = "Theme=Gold\r\nQuality=Ultra\r\nD_reflection_quality=medium\r\nResolution=1440p\r\n\
        Upscaler=FSR\r\nUpscaleQuality=Balanced\r\nFrameRate=60\r\nFrameGen=FSR 2x\r\nAntiLag=On\r\nMods=On\r\n\
        ModMenu=On\r\nMultiplayer=On\r\nKerosene=On\r\nAddProne=On\r\nVignette=Off\r\nCompile=Smooth\r\n\
        CrashData=Next game\r\nAmdNrQuickNr=On\r\nExtra=JAXE_A=1;JAXE_B=two words\r\n";

    fn test(name: &str, more: &str) -> Test {
        let test = testing::ctx(name);
        test.file("jaxe/jaxe.ini", format!("{OWN}{more}"));
        test
    }

    fn kind(reply: Reply) -> String {
        let reply = reply.unwrap();
        reply["kind"].as_str().unwrap_or("done").to_owned()
    }

    /// Every setting as its row shows it, and the switches.
    fn all(ctx: &Ctx) -> Vec<(String, String)> {
        let settings = ctx.settings();
        let rows = slots::keys()
            .into_iter()
            .map(|key| (key.to_owned(), slots::shown(&settings, key)));
        rows.chain(
            ["Extra", "Theme", "Profile", "Ultrawide"]
                .map(|key| (key.to_owned(), settings.get(key).to_owned())),
        )
        .collect()
    }

    fn fact(test: &Test) -> Value {
        tell(test);
        test.facts()["consoleMatch"].clone()
    }

    fn stored(test: &Test) -> Value {
        read(test).unwrap()[BEFORE].clone()
    }

    #[test]
    fn a_saved_setup_keeps_every_setting_that_console_match_changes() {
        let kept = slots::keys();
        let lost: Vec<_> = schema()
            .console_match
            .iter()
            .filter(|(key, _)| !kept.contains(&key.as_str()))
            .collect();
        assert!(lost.is_empty(), "{lost:?}");
    }

    #[test]
    fn it_sets_all_of_it_and_the_way_back_brings_everything_back() {
        for (name, more) in [("plain", ""), ("wide", "Ultrawide=3440x1440 (21:9)\r\n")] {
            let test = test(&format!("match-{name}"), more);
            let before = all(&test);
            assert_eq!(fact(&test)["saved"], "no");
            assert_eq!(kind(start(&test)), "done");
            assert!(console_match::is_whole(&test.settings()));
            assert_eq!(test.settings().get("Extra"), "");
            assert_eq!(test.settings().get("Theme"), "Gold");
            assert_eq!(
                slots::shown(&test.settings(), "Resolution"),
                before.iter().find(|(k, _)| k == "Resolution").unwrap().1
            );
            assert_eq!(
                fact(&test),
                serde_json::json!({ "saved": "yes", "differ": [] })
            );
            assert_eq!(kind(stop(&test, false)), "done");
            assert_eq!(all(&test), before);
            assert_eq!(fact(&test)["saved"], "no");
        }
    }

    #[test]
    fn pressed_again_it_never_saves_over_the_players_own_settings() {
        let test = test("match-twice", "");
        let before = all(&test);
        assert_eq!(kind(start(&test)), "done");
        let kept = stored(&test);
        assert_eq!(kind(start(&test)), "done");
        assert_eq!(stored(&test), kept);
        // Also after the player changed something in it.
        test.change(&[("D_reflection_quality", "ultra"), ("Extra", "JAXE_C=3")])
            .unwrap();
        assert_eq!(
            fact(&test)["differ"],
            serde_json::json!(["D_reflection_quality", "Extra"])
        );
        assert_eq!(kind(start(&test)), "done");
        assert_eq!(stored(&test), kept);
        assert!(console_match::is_whole(&test.settings()));
        assert_eq!(kind(stop(&test, false)), "done");
        assert_eq!(all(&test), before);
    }

    #[test]
    fn the_players_own_settings_outlive_the_launcher_and_the_other_setups() {
        let first = test("match-closed", "");
        let before = all(&first);
        assert_eq!(kind(start(&first)), "done");
        assert_eq!(kind(slots::save(&first, 2)), "done");
        assert_eq!(kind(slots::rename(&first, 2, "Test")), "done");
        // As the next launcher finds it, whichever that is: nothing is known but the files.
        let root = &first.install.root;
        let files = ["jaxe.ini", "profiles.json"].map(|name| fs::read(root.join(name)).unwrap());
        let next = testing::ctx("match-opened");
        for (name, bytes) in ["jaxe.ini", "profiles.json"].iter().zip(files) {
            next.file(&format!("jaxe/{name}"), bytes);
        }
        assert_eq!(fact(&next)["saved"], "yes");
        assert_eq!(kind(stop(&next, false)), "done");
        assert_eq!(all(&next), before);
        assert_eq!(read(&next).unwrap()["Slot2"]["Name"], "Test");
    }

    #[test]
    fn what_cannot_be_read_is_refused_and_nothing_changes() {
        for (i, damaged) in [
            "{",
            "[1]",
            r#"{ "SlotBefore": null }"#,
            r#"{ "SlotBefore": { "Profile": "Auto" } }"#,
            r#"{ "slotbefore": { "Settings": "x" } }"#,
        ]
        .iter()
        .enumerate()
        {
            let test = test(&format!("match-damaged-{i}"), "");
            let file = test.file("jaxe/profiles.json", damaged);
            let before = fs::read(test.install.ini()).unwrap();
            assert_eq!(fact(&test)["saved"], "broken", "{damaged}");
            let said = start(&test).unwrap();
            assert_eq!(said["lines"][0]["key"], "match.refused", "{damaged}");
            assert_eq!(kind(stop(&test, false)), "warning", "{damaged}");
            assert_eq!(fs::read_to_string(file).unwrap(), *damaged);
            assert_eq!(fs::read(test.install.ini()).unwrap(), before);
        }
    }

    #[test]
    fn a_place_that_cannot_be_written_leaves_the_settings_alone() {
        let test = test("match-locked", "");
        let before = fs::read(test.install.ini()).unwrap();
        let held = testing::hold(&test.install.root);
        let said = start(&test).unwrap();
        drop(held);
        // Elsewhere the folder takes no new file, so the player's settings cannot be saved first. Windows holds the files
        // that are there: they are saved, then jaxe.ini refuses the change, and what was saved goes again.
        let key = said["lines"][0]["key"].as_str().unwrap();
        let known = ["match.refused", "app.saveBusy", "app.saveFailed"];
        assert!(known.contains(&key), "{said}");
        assert_eq!(fs::read(test.install.ini()).unwrap(), before);
        assert_eq!(fact(&test)["saved"], "no");
        // Nor is there a way back from something that never was on.
        fs::remove_file(test.install.ini()).unwrap();
        assert_eq!(kind(start(&test)), "warning");
        assert_eq!(fact(&test)["saved"], "no");
    }

    /// A tester changes one setting in it. Nothing else may change with it.
    #[test]
    fn a_setting_changed_in_it_changes_nothing_else_in_a_start() {
        let test = test(
            "match-changed",
            "D_grass_lod=1.5\r\nD_volumetrics_quality=low\r\n",
        );
        test.machine.set(Hardware {
            gpu: "AMD Radeon RX 6700 XT".to_owned(),
            generation: Gen::Rdna2,
            is_amd: true,
            vram_gb: 12,
            ram_gb: 32,
            threads: 16,
            ..Hardware::default()
        });
        assert_eq!(kind(start(&test)), "done");
        let whole = crate::launch::preview(&test);
        assert_eq!(whole.game.text("grass_lod"), "default");
        assert_eq!(whole.env.text("JAXE_VRS"), "0");
        test.change(&[("D_reflection_quality", "medium")]).unwrap();
        let changed = crate::launch::preview(&test);
        let differ = |a: &Pairs, b: &Pairs| -> Vec<String> {
            let all = a.iter().filter(|(key, value)| b.get(key) != Some(*value));
            all.map(|(key, value)| format!("{key}={value}")).collect()
        };
        assert_eq!(
            differ(&changed.game, &whole.game),
            ["reflection_quality=medium"]
        );
        assert_eq!(differ(&changed.env, &whole.env), Vec::<String>::new());
        assert_eq!(differ(&whole.env, &changed.env), Vec::<String>::new());
        assert!(
            changed
                .summary
                .contains(", quality Console match (1 setting changed)"),
            "{}",
            changed.summary
        );
        // Back, they reach the game's file as ever: nobody's start changed by the update.
        assert_eq!(kind(stop(&test, false)), "done");
        assert_eq!(crate::launch::preview(&test).game.text("grass_lod"), "1.5");
    }

    #[test]
    fn the_player_can_keep_what_is_set_now() {
        let test = test("match-keep", "");
        assert_eq!(kind(start(&test)), "done");
        test.change(&[("Mods", "On")]).unwrap();
        let now = all(&test);
        assert_eq!(kind(stop(&test, true)), "done");
        assert_eq!(all(&test), now);
        assert_eq!(fact(&test)["saved"], "no");
        // Without anything saved there is nothing to do.
        assert_eq!(kind(stop(&test, false)), "done");
        assert_eq!(all(&test), now);
    }
}
