//! *Saved setups*: five slots in `profiles.json` beside `jaxe.ini`, as every version has written them.

use std::path::{Path, PathBuf};
use std::{fs, io};

use chrono::{Local, NaiveDateTime};
use serde::Serialize;
use serde_json::{Map, Value};

use super::{before, not_saved, told};
use crate::actions::{Refusal, Reply, reply};
use crate::addons;
use crate::ctx::Ctx;
use crate::files;
use crate::ini::Document;
use crate::launch::profile::SERIES;
use crate::launch::quality::settings_line;
use crate::neural::gone;
use crate::schema::{schema, user_switches};
use crate::settings::{OF_THIS_PC, Settings, exact, retired};
use crate::store::SaveError;
use crate::text;
use crate::text::Text;
use crate::ui::Kind;

const FILE: &str = "profiles.json";
pub(super) const SLOTS: u8 = 5;
/// The longest name in UTF-16 units, as the PowerShell launcher's text box counts.
const LONGEST_NAME: usize = 64;
/// `Get-Date -Format s`.
const TIME: &str = "%Y-%m-%dT%H:%M:%S";
/// Taste, which a setup neither keeps nor changes.
const TASTE: [&str; 3] = ["Theme", "Language", "AutoHideHelp"];

/// `setups`: one for each slot.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
struct Setup {
    full: bool,
    /// The player's own name for it.
    name: Option<String>,
    /// In local time: `2026-12-24T18:30:00`.
    saved: Option<String>,
    /// The profile it was saved with.
    profile: String,
    /// Level, size, upscaler and frame rate, `Get-SettingsLine`.
    line: String,
}

pub fn number(slot: u8) -> Result<u8, Refusal> {
    (1..=SLOTS)
        .contains(&slot)
        .then_some(slot)
        .ok_or(Refusal::Unknown)
}

fn file(ctx: &Ctx) -> PathBuf {
    ctx.install.root.join(FILE)
}

pub(super) fn invalid() -> Text {
    text!("msg.slotInvalid")
}

/// `Get-ProfileSlots`. Nothing is written over a file that is not understood.
pub(super) fn read(ctx: &Ctx) -> Result<Map<String, Value>, Text> {
    read_in(&ctx.install.root)
}

pub(super) fn read_in(root: &Path) -> Result<Map<String, Value>, Text> {
    let bytes = match fs::read(root.join(FILE)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        bytes => bytes.map_err(|e| text!("app.fileError", &e))?,
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| invalid())
}

/// `Write-ProfileSlots`: with a byte-order mark, or Windows PowerShell would read it as ANSI.
pub(super) fn write(ctx: &Ctx, slots: &Map<String, Value>) -> Result<(), Text> {
    let json = serde_json::to_string_pretty(slots).expect("a map of texts is plain data");
    let text = format!("\u{feff}{}", json.replace('\n', "\r\n"));
    files::write_whole(&file(ctx), text.as_bytes()).map_err(|e| text!("app.fileError", &e))
}

/// A property without regard to case, as PowerShell finds it.
pub(super) fn get<'a>(map: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    map.iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
}

pub(super) fn set(map: &mut Map<String, Value>, name: &str, value: Value) {
    let own = map
        .keys()
        .find(|key| key.eq_ignore_ascii_case(name))
        .cloned();
    map.insert(own.unwrap_or_else(|| name.to_owned()), value);
}

/// `[string]$value`.
pub(super) fn plain(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(on)) => if *on { "True" } else { "False" }.to_owned(),
        Some(other) => other.to_string(),
    }
}

/// A slot that holds a setup: all of it and its settings.
struct Full<'a> {
    own: &'a Map<String, Value>,
    settings: &'a Map<String, Value>,
}

fn full(slots: &Map<String, Value>, slot: u8) -> Option<Full<'_>> {
    let own = get(slots, &format!("Slot{slot}"))?.as_object()?;
    let settings = get(own, "Settings")?.as_object()?;
    Some(Full { own, settings })
}

fn setup(slots: &Map<String, Value>, slot: u8) -> Setup {
    let Some(Full { own, settings }) = full(slots, slot) else {
        return Setup::default();
    };
    let saved = plain(get(own, "Saved"));
    let time = NaiveDateTime::parse_from_str(&saved, "%Y-%m-%dT%H:%M:%S%.f").ok();
    Setup {
        full: true,
        name: Some(plain(get(own, "Name"))).filter(|name| !name.is_empty()),
        saved: time.map(|time| time.format(TIME).to_string()),
        profile: plain(get(own, "Profile")),
        line: settings_line(&kept(settings)),
    }
}

/// The settings a setup holds, without what it does not say.
fn kept(settings: &Map<String, Value>) -> Settings {
    let mut all = Settings::read(&Document::default());
    for (key, _) in &schema().defaults {
        all.set(key, &plain(get(settings, key)));
    }
    all
}

/// `Update-SlotButtons`.
pub fn tell(ctx: &Ctx) {
    let slots = read(ctx).unwrap_or_default();
    let setups: Vec<Setup> = (1..=SLOTS).map(|slot| setup(&slots, slot)).collect();
    ctx.fact("setups", &setups);
    before::tell(ctx);
}

fn failed(why: Text) -> Reply {
    told(Kind::Warning, text!("msg.slotFail", why))
}

fn star(value: &str) -> &str {
    let plain = value.strip_prefix('\u{2605}');
    plain.map_or(value, str::trim_start)
}

/// The choice a saved value stands for: the same text, one in another case, or one with the star that only this
/// launcher shows.
fn choice(key: &str, value: &str) -> Option<&'static str> {
    let choices = schema().choices(key);
    let find = |same: &dyn Fn(&str) -> bool| choices.iter().map(String::as_str).find(|c| same(c));
    find(&|c| c == value)
        .or_else(|| find(&|c| c.eq_ignore_ascii_case(value)))
        .or_else(|| find(&|c| star(c).eq_ignore_ascii_case(star(value))))
        .or_else(|| gone(key, value))
        .or_else(|| retired(key, value))
}

/// A `StreamBudget` set by hand: `1650` and `1650 MB`.
fn megabytes(value: &str) -> Option<String> {
    let digits = value.trim_end_matches(|c: char| !c.is_ascii_digit());
    let unit = value[digits.len()..].trim_start();
    // More than a million gigabytes is no amount either.
    let amount = (1..=9).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    (amount && (unit.is_empty() || unit.eq_ignore_ascii_case("MB"))).then(|| {
        match digits.trim_start_matches('0') {
            // The row shows its first choice for none at all.
            "" => "Auto".to_owned(),
            digits => format!("{digits} MB"),
        }
    })
}

/// The keys a setup keeps, sorted. `Extra` has its own place, and an ultrawide size is kept as the `Resolution`.
pub(super) fn keys() -> Vec<&'static str> {
    let kept = |key: &&str| {
        !schema().choices(key).is_empty() && !TASTE.contains(key) && !OF_THIS_PC.contains(key)
    };
    let mut keys: Vec<&str> = schema().visible().filter(kept).collect();
    keys.sort_by_key(|key| key.to_ascii_lowercase());
    keys
}

/// The ultrawide size in use. The row *Resolution* shows it, though it is kept under a key of its own.
fn wide(settings: &Settings) -> Option<&'static str> {
    let sizes = schema().ultrawide.iter().filter(|size| *size != "Off");
    let mut sizes = sizes.map(String::as_str);
    sizes.find(|size| settings.is("Ultrawide", size))
}

/// What the row of a setting shows (`Set-Val`): a value none of its choices match is the first of them.
pub fn shown(settings: &Settings, key: &str) -> String {
    if let Some(size) = wide(settings).filter(|_| key == "Resolution") {
        return size.to_owned();
    }
    let value = settings.get(key);
    let own = choice(key, value).map(str::to_owned);
    own.or_else(|| megabytes(value).filter(|_| key == "StreamBudget"))
        .unwrap_or_else(|| schema().choices(key)[0].clone())
}

/// `Get-SetupNow`: all that a saved setup keeps, as the settings are now.
pub(super) fn now(ctx: &Ctx) -> Result<Map<String, Value>, Text> {
    // Not `ctx.settings()`: a setup of defaults would replace the player's when jaxe.ini cannot be read.
    let settings = ctx.store.current().map_err(|error| match error {
        SaveError::Missing => text!("app.missing"),
        _ => text!("app.unreadable"),
    })?;
    let kept: Map<String, Value> = keys()
        .into_iter()
        .map(|key| (key.to_owned(), shown(&settings, key).into()))
        .collect();
    let mut own = Map::new();
    own.insert("Profile".into(), settings.get("Profile").into());
    own.insert("Extra".into(), user_switches(settings.get("Extra")).into());
    own.insert("Settings".into(), kept.into());
    let now = Local::now().format(TIME).to_string();
    own.insert("Saved".into(), now.into());
    Ok(own)
}

/// `Save-ProfileSlot`. A setup saved over another keeps its name.
pub fn save(ctx: &Ctx, slot: u8) -> Reply {
    let mut own = match now(ctx) {
        Ok(own) => own,
        Err(why) => return told(Kind::Warning, why),
    };
    // Meant for one game only.
    if let Some(Value::Object(kept)) = own.get_mut("Settings")
        && kept
            .get("CrashData")
            .is_some_and(|value| value == "Next game")
    {
        kept.remove("CrashData");
    }
    let mut slots = match read(ctx) {
        Ok(slots) => slots,
        Err(why) => return failed(why),
    };
    let key = format!("Slot{slot}");
    let before = get(&slots, &key).and_then(Value::as_object);
    if let Some(name) = before
        .and_then(|before| get(before, "Name"))
        .filter(|n| **n != "")
    {
        own.insert("Name".into(), name.clone());
    }
    set(&mut slots, &key, own.into());
    finish(ctx, &slots)
}

fn finish(ctx: &Ctx, slots: &Map<String, Value>) -> Reply {
    let written = write(ctx, slots);
    tell(ctx);
    match written {
        Ok(()) => reply(()),
        Err(why) => failed(why),
    }
}

/// `Rename-ProfileSlot`. A blank name takes the player's name away.
pub fn rename(ctx: &Ctx, slot: u8, name: &str) -> Reply {
    let name = name.trim();
    if name.encode_utf16().count() > LONGEST_NAME || name.chars().any(char::is_control) {
        return Err(Refusal::Unknown);
    }
    // Read again: another launcher may have saved a setup while the name was typed.
    let mut slots = match read(ctx) {
        Ok(slots) => slots,
        Err(why) => return failed(why),
    };
    let Some(Full { own, .. }) = full(&slots, slot) else {
        tell(ctx);
        return reply(());
    };
    if plain(get(own, "Name")) == name {
        return reply(());
    }
    let mut own = own.clone();
    if name.is_empty() {
        own.retain(|key, _| !key.eq_ignore_ascii_case("Name"));
    } else {
        set(&mut own, "Name", name.into());
    }
    set(&mut slots, &format!("Slot{slot}"), own.into());
    finish(ctx, &slots)
}

/// `Restore-ProfileSlot`.
pub fn load(ctx: &Ctx, slot: u8) -> Reply {
    let slots = read(ctx).unwrap_or_default();
    let Some(Full { own, settings }) = full(&slots, slot) else {
        return told(Kind::Info, text!("msg.slotEmpty", &slot));
    };
    let changes = changes(own, settings, &ctx.settings());
    let changes: Vec<(&str, &str)> = changes.iter().map(|(k, v)| (*k, &**v)).collect();
    match ctx.change(&changes) {
        Ok(_) => reply(()),
        Err(error) => told(Kind::Warning, not_saved(&error)),
    }
}

fn default(key: &str) -> &'static str {
    let defaults = &schema().defaults;
    defaults
        .iter()
        .find(|(own, _)| own == key)
        .map_or("", |(_, value)| value)
}

pub(super) fn changes(
    own: &Map<String, Value>,
    kept: &Map<String, Value>,
    now: &Settings,
) -> Vec<(&'static str, String)> {
    let mut changes: Vec<(&str, String)> = vec![];
    for key in keys() {
        let value = get(kept, key).map(|value| plain(Some(value)));
        let choice = value.as_deref().and_then(|value| choice(key, value));
        let value = match (key, choice) {
            // Setups from before these settings must not take over a trial of the player's, or the newer rules.
            ("ShaderOptimizer" | "RayLevel", None) => Some(default(key).to_owned()),
            ("ProfileRules", None) => Some("Classic".to_owned()),
            ("Quality", None) => Some("Auto".to_owned()),
            // The default of this row before there were levels.
            ("Anisotropy", Some("Game")) if get(kept, "Quality").is_none() => {
                Some("Profile".to_owned())
            }
            ("StreamBudget", None) => value.as_deref().and_then(megabytes),
            _ => choice.map(str::to_owned),
        };
        let Some(value) = value.filter(|value| !addons::asks_first(key, value)) else {
            continue;
        };
        if key == "Resolution" && schema().ultrawide.contains(&value) {
            // The row offers these too, but they are kept under their own key.
            changes.extend([("Ultrawide", value), (key, "Profile".to_owned())]);
            continue;
        }
        changes.push((key, value));
    }
    let next = |key: &str| {
        let own = changes.iter().find(|(k, _)| *k == key);
        own.map_or(now.get(key), |(_, value)| value)
    };
    let is_exact = plain(get(kept, "NativeFsrExact"));
    if let Some(upscaler) = exact(&is_exact, next("Upscaler"), next("FsrVersion")) {
        changes.retain(|(key, _)| *key != "Upscaler");
        changes.push(("Upscaler", upscaler.to_owned()));
    }
    let profile = plain(get(own, "Profile"));
    if ["Auto"]
        .iter()
        .chain(&SERIES)
        .any(|p| p.eq_ignore_ascii_case(&profile))
    {
        changes.push(("Profile", profile));
    }
    let extra = user_switches(&plain(get(own, "Extra")).replace(['\r', '\n'], " "));
    changes.push(("Extra", extra.trim().to_owned()));
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::neural::{GONE, resolve_quick};
    use crate::settings::INT8;
    use crate::testing::{self, Test};

    const NAMED: &str = r#"{ "Slot1": { "Profile": "Auto", "Settings": { "Console": "PS5 Pro" }, "Name": "Evening", "Mine": 1 }, "Mine": [1] }"#;

    fn kind(reply: Reply) -> String {
        let reply = reply.unwrap();
        reply["kind"].as_str().unwrap_or("done").to_owned()
    }

    fn slots_of(test: &Test) -> Value {
        read(test).unwrap().into()
    }

    #[test]
    fn a_file_that_is_not_understood_is_never_written_over() {
        for (i, damaged) in ["[1]", "", "{", "null", "{\"Slot1\":\u{1}}"]
            .iter()
            .enumerate()
        {
            let test = testing::ctx(&format!("play-slots-damaged-{i}"));
            let file = test.file("jaxe/profiles.json", damaged);
            assert_eq!(kind(save(&test, 1)), "warning", "{damaged}");
            assert_eq!(kind(rename(&test, 1, "New")), "warning", "{damaged}");
            assert_eq!(kind(load(&test, 1)), "info", "{damaged}");
            tell(&test);
            assert_eq!(test.facts()["setups"][0]["full"], false);
            assert_eq!(fs::read_to_string(file).unwrap(), *damaged);
        }
    }

    #[test]
    fn a_setup_keeps_its_name_and_what_others_wrote_beside_it() {
        let test = testing::ctx("play-slots-name");
        test.file("jaxe/profiles.json", NAMED);
        assert_eq!(kind(save(&test, 1)), "done");
        let slots = slots_of(&test);
        assert_eq!(
            (&slots["Slot1"]["Name"], &slots["Mine"][0]),
            (&"Evening".into(), &1.into())
        );
        assert_eq!(slots["Slot1"]["Settings"]["Console"], "Profile");
        assert_eq!(test.facts()["setups"][0]["name"], "Evening");
        assert_eq!(test.facts()["setups"][1]["full"], false);
        let bytes = fs::read(test.install.root.join("profiles.json")).unwrap();
        assert!(bytes.starts_with(b"\xef\xbb\xbf{\r\n"));
    }

    #[test]
    fn a_name_is_changed_or_taken_away_and_nothing_else() {
        let test = testing::ctx("play-slots-rename");
        test.file("jaxe/profiles.json", NAMED);
        let before = slots_of(&test);
        assert_eq!(kind(rename(&test, 1, "  Late \u{1f319} ")), "done");
        let mut expected = before.clone();
        expected["Slot1"]["Name"] = "Late \u{1f319}".into();
        assert_eq!(slots_of(&test), expected);
        assert_eq!(kind(rename(&test, 1, " ")), "done");
        expected["Slot1"].as_object_mut().unwrap().remove("Name");
        assert_eq!(slots_of(&test), expected);
        assert_eq!(test.facts()["setups"][0]["name"], Value::Null);
        // An empty slot has nothing to name.
        assert_eq!(kind(rename(&test, 2, "New")), "done");
        assert_eq!(slots_of(&test), expected);
        for refused in ["a\nb", "\u{7}", &"x".repeat(65), &"\u{1f319}".repeat(33)] {
            assert_eq!(rename(&test, 1, refused).unwrap_err(), Refusal::Unknown);
        }
        assert_eq!(slots_of(&test), expected);
    }

    #[test]
    fn a_setup_with_native_mochi_does_not_turn_amd_nr_on() {
        let test = testing::ctx("play-slots-mochi");
        let own = "AmdNrQuickNr=native mochi\r\nAmdNrEnabled=On\r\nAmdNrRuntime=Auto\r\n";
        test.file("jaxe/jaxe.ini", own);
        assert_eq!(kind(save(&test, 1)), "done");
        for before in [own, "AmdNrQuickNr=On\r\n", "Theme=Red\r\n"] {
            test.file("jaxe/jaxe.ini", before);
            assert_eq!(kind(load(&test, 1)), "done");
            let settings = test.settings();
            assert!(settings.is("AmdNrQuickNr", GONE) && settings.on("AmdNrEnabled"));
            assert!(!resolve_quick(&settings).on("AmdNrEnabled"), "{before}");
        }
    }

    #[test]
    fn the_filtering_of_a_setup_from_before_the_levels_follows_the_level() {
        let test = testing::ctx("play-slots-filtering");
        for (kept, now) in [
            (serde_json::json!({ "Anisotropy": "Game" }), "Profile"),
            (serde_json::json!({ "Anisotropy": "8x" }), "8x"),
            (
                serde_json::json!({ "Anisotropy": "Game", "Quality": "High" }),
                "Game",
            ),
        ] {
            let slots = serde_json::json!({ "Slot1": { "Profile": "Auto", "Settings": kept } });
            test.file("jaxe/profiles.json", slots.to_string());
            test.file("jaxe/jaxe.ini", "Quality=Ultra\r\nAnisotropy=4x\r\n");
            assert_eq!(kind(load(&test, 1)), "done");
            assert_eq!(test.settings().get("Anisotropy"), now, "{slots}");
        }
    }

    /// It was saved with the ray tracing of its level, whatever is picked now.
    #[test]
    fn a_setup_from_before_the_row_ray_tracing_goes_with_its_level() {
        let test = testing::ctx("play-slots-rays");
        for (kept, now) in [
            (serde_json::json!({ "Quality": "Ultra" }), "With the level"),
            (
                serde_json::json!({ "RayLevel": "no such choice" }),
                "With the level",
            ),
            (serde_json::json!({ "RayLevel": "PS5 Pro" }), "PS5 Pro"),
        ] {
            let slots = serde_json::json!({ "Slot1": { "Profile": "Auto", "Settings": kept } });
            test.file("jaxe/profiles.json", slots.to_string());
            test.file("jaxe/jaxe.ini", "RayLevel=PS5 Pro\r\n");
            assert_eq!(kind(load(&test, 1)), "done");
            assert_eq!(test.settings().get("RayLevel"), now, "{slots}");
        }
    }

    #[test]
    fn exact_files_picked_in_an_older_setup_are_the_upscaler_they_became() {
        let test = testing::ctx("play-slots-exact");
        for (upscaler, version, exact, now) in [
            ("FSR", "Auto", "On", INT8),
            ("Profile", "4.1 (FSR 4)", "on", INT8),
            ("FSR", "3.1 (FSR 3)", "On", "FSR"),
            ("XeSS", "Auto", "On", "XeSS"),
            ("FSR", "Auto", "Auto", "FSR"),
            ("FSR", "Auto", "Off", "FSR"),
        ] {
            let kept = serde_json::json!({ "Upscaler": upscaler, "FsrVersion": version, "NativeFsrExact": exact });
            let slots = serde_json::json!({ "Slot1": { "Profile": "Auto", "Settings": kept } });
            test.file("jaxe/profiles.json", slots.to_string());
            test.file("jaxe/jaxe.ini", "Upscaler=XeSS\r\n");
            assert_eq!(kind(load(&test, 1)), "done");
            assert_eq!(test.settings().get("Upscaler"), now, "{slots}");
        }
        // One from before the version could be picked takes that of now.
        let slots = r#"{ "Slot1": { "Settings": { "NativeFsrExact": "On" } } }"#;
        test.file("jaxe/profiles.json", slots);
        for (before, now) in [
            ("Upscaler=FSR\r\n", INT8),
            ("Upscaler=FSR\r\nFsrVersion=3.1 (FSR 3)\r\n", "FSR"),
        ] {
            test.file("jaxe/jaxe.ini", before);
            assert_eq!(kind(load(&test, 1)), "done");
            assert_eq!(test.settings().get("Upscaler"), now, "{before}");
        }
    }

    #[test]
    fn only_the_five_slots_exist() {
        assert_eq!((number(1).unwrap(), number(5).unwrap()), (1, 5));
        assert!(number(0).is_err() && number(6).is_err());
    }

    #[test]
    fn a_setup_that_cannot_be_applied_is_a_warning_and_changes_nothing() {
        let test = testing::ctx("play-slots-no-ini");
        test.file("jaxe/profiles.json", NAMED);
        fs::remove_file(test.install.ini()).unwrap();
        assert_eq!(kind(load(&test, 1)), "warning");
        assert!(!test.install.ini().exists());
        assert_ne!(test.settings().get("Console"), "PS5 Pro");
    }

    #[test]
    fn a_setup_is_not_replaced_by_defaults_when_the_settings_cannot_be_read() {
        let test = testing::ctx("play-slots-unread");
        let file = test.file("jaxe/profiles.json", NAMED);
        let unreadable = testing::unreadable(&test.install.ini());
        let said = save(&test, 1).unwrap();
        drop(unreadable);
        assert_eq!(said["lines"][0]["key"], "app.unreadable");
        fs::remove_file(test.install.ini()).unwrap();
        let said = save(&test, 1).unwrap();
        assert_eq!(said["lines"][0]["key"], "app.missing");
        assert_eq!(fs::read_to_string(file).unwrap(), NAMED);
    }

    #[test]
    fn an_ultrawide_size_from_a_setup_goes_where_it_is_kept() {
        let test = testing::ctx("play-slots-wide");
        let stored = r#"{ "Slot1": { "Settings": { "Resolution": "3440x1440 (21:9)" } } }"#;
        test.file("jaxe/profiles.json", stored);
        assert_eq!(kind(load(&test, 1)), "done");
        let settings = test.settings();
        assert_eq!(
            (settings.get("Ultrawide"), settings.get("Resolution")),
            ("3440x1440 (21:9)", "Profile")
        );
        // Reading would put it right too, so look at the file itself.
        let ini = fs::read_to_string(test.install.ini()).unwrap();
        assert!(ini.contains("Ultrawide=3440x1440 (21:9)\r\n"));
        assert!(!ini.contains("Resolution=3440"));
    }

    #[test]
    fn an_ultrawide_size_is_saved_with_a_setup_and_stays_when_one_without_is_loaded() {
        let test = testing::ctx("play-slots-wide-saved");
        let wide = "3440x1440 (21:9)";
        test.change(&[("Ultrawide", wide), ("Resolution", "1440p")])
            .unwrap();
        assert_eq!(kind(save(&test, 1)), "done");
        assert_eq!(slots_of(&test)["Slot1"]["Settings"]["Resolution"], wide);
        test.change(&[("Ultrawide", "Off")]).unwrap();
        assert_eq!(kind(save(&test, 2)), "done");
        assert_eq!(slots_of(&test)["Slot2"]["Settings"]["Resolution"], "1440p");
        assert_eq!(kind(load(&test, 1)), "done");
        assert_eq!(test.settings().get("Ultrawide"), wide);
        // As in the PowerShell launcher, whose row goes on showing the size in use.
        assert_eq!(kind(load(&test, 2)), "done");
        let settings = test.settings();
        assert_eq!(
            (settings.get("Ultrawide"), settings.get("Resolution")),
            (wide, "1440p")
        );
    }

    #[test]
    fn a_setup_that_cannot_be_written_leaves_the_old_ones() {
        let test = testing::ctx("play-slots-locked");
        let file = test.file("jaxe/profiles.json", NAMED);
        let held = testing::hold(&test.install.root);
        let answers = [kind(save(&test, 2)), kind(rename(&test, 1, "New"))];
        drop(held);
        assert_eq!(answers, ["warning", "warning"]);
        assert_eq!(fs::read_to_string(file).unwrap(), NAMED);
        assert_eq!(
            fs::read_dir(&test.install.root)
                .unwrap()
                .filter(|e| e
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains("profiles"))
                .count(),
            1
        );
    }
}
