//! The settings in `bunt.ini`, also as earlier versions wrote them. tests/settings.rs has such files.

use crate::ini::Document;
use crate::schema::{schema, user_switches};

/// A value for every key of the schema, in the order of `$Defaults`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings(Vec<(&'static str, String)>);

/// What this PC needs, not what a player likes: such a choice stays here when setups are saved, shared or loaded.
pub const OF_THIS_PC: [&str; 8] = [
    "GenericProfile",
    "LegacyGpu",
    "SupportPack",
    "PackStorage",
    "PackTextures",
    "PackRam",
    "PackApu",
    "PackDsp",
];

/// Upscalers that stand in for FSR, whose interface they have. The player installs all but `LITE`.
pub const LITE: &str = "FSR 4.1.2 Lite (Experimental)";
pub const DITTO: &str = "DittoSR (Experimental)";
pub const NOEXCUSE: &str = "NoExcuse-SR";
/// A choice of *Engine* until January 2027. `start::check_engine` tells the player.
pub const GONE_ENGINE: &str = "RX 6000 build";
pub const INT8: &str = "FSR 4 INT8 Exact (RX 6000/7000)";
pub const FP8: &str = "FSR 4 FP8 Exact (RX 9000)";
pub const STAND_INS: [&str; 5] = [LITE, DITTO, NOEXCUSE, INT8, FP8];
/// The graphics driver, which has no row: there is no other. BUNT also saves RADV, see `wants_radv`.
pub const DX12: &str = "DX12 (Default)";

impl Settings {
    /// What the file means: defaults for missing keys, and the values older versions wrote brought up to date.
    /// (Left out: an empty `GameDir`, for which the PowerShell launcher looks beside the install. It comes with
    /// the Play page; until then nothing here reads it.)
    pub fn read(doc: &Document) -> Self {
        let mut s = Self(
            schema()
                .defaults
                .iter()
                .map(|(key, value)| (key.as_str(), doc.get(key).unwrap_or(value).to_owned()))
                .collect(),
        );

        // Profile and Monitor picks from before the rules changed keep their meaning.
        if !s.is("ProfileRules", "Updated") {
            s.set("ProfileRules", "Classic");
        }
        if let Some(now) = retired("FsrFgPacing", s.get("FsrFgPacing")) {
            s.set("FsrFgPacing", now);
        }
        // Older versions saved the picker's label: "Español (Spanish)".
        let language = plain_language(s.get("Language")).to_owned();
        s.set("Language", &language);
        // Local builds saved On for a selection made by hand.
        if s.on("SupportPack") {
            s.set("SupportPack", "Custom");
        }
        if let Some(now) = exact(
            s.get("NativeFsrExact"),
            s.get("Upscaler"),
            s.get("FsrVersion"),
        ) {
            s.set("Upscaler", now);
        }
        s.set("NativeFsrExact", "Off");
        for (key, valid, other) in [
            ("SupportPack", &["Auto", "Custom", "Off"][..], "Off"),
            ("KeroseneChannel", &["Latest upstream"], "BUNT managed"),
            (
                "NoExcuseMode",
                &["Quality", "Balanced", "Performance"],
                "Quality",
            ),
            ("FlickerProtection", &["Auto", "Off", "Aggressive"], "Auto"),
            ("Quality", &["Low", "Medium", "High", "Ultra"], "Auto"),
            (
                "FastSimulation",
                &["Work batches", "Background updates", "Combined"],
                "Off",
            ),
        ] {
            if !valid.iter().any(|value| s.is(key, value)) {
                s.set(key, other);
            }
        }
        for key in ["LensExposure", "Engine"] {
            if let Some(now) = retired(key, s.get(key)) {
                s.set(key, now);
            }
        }
        // Before there were levels Game was the default of this row, and nobody's pick.
        if doc.get("Quality").is_none() && s.is("Anisotropy", "Game") {
            s.set("Anisotropy", "Profile");
        }
        // A preview version saved ultrawide sizes under Resolution.
        let resolution = s.get("Resolution").to_owned();
        if !resolution.eq_ignore_ascii_case("Off")
            && schema()
                .ultrawide
                .iter()
                .any(|w| w.eq_ignore_ascii_case(&resolution))
        {
            s.set("Ultrawide", &resolution);
            s.set("Resolution", "Profile");
        }
        let switches = user_switches(s.get("Extra"));
        s.set("Extra", &switches);
        // Ultra is only offered for reflections now.
        for (key, value) in &mut s.0 {
            if key.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("D_")) && is_ultra(value) {
                *value = if *key == "D_reflection_quality" {
                    "ultra"
                } else {
                    "high"
                }
                .to_owned();
            }
        }
        if s.get("Console").to_ascii_lowercase().contains("ultra") {
            s.set("Console", "Profile");
        }
        // Other was the generic profile, which is a setting of its own now.
        let profile = s.get("Profile").trim();
        if ["Ultra", "Other"]
            .iter()
            .any(|old| profile.eq_ignore_ascii_case(old))
        {
            s.set("Profile", "Auto");
        }
        s.set("ShowUltraPill", "Off");
        // Step 7: the limit behind another window did nothing before, and 15 was its default. So nobody can have
        // chosen that by what it does. An older launcher replaces saved settings where it finds a step below 6.
        let step = s.get("SmoothOnce");
        let step = Some(step)
            .filter(|step| step.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|step| step.parse::<u32>().ok());
        if step.is_none_or(|step| step < 7) {
            if step.is_some() && s.is("BackgroundFps", "15") {
                s.set("BackgroundFps", "30");
            }
            s.set("SmoothOnce", "7");
        }
        s
    }

    pub fn get(&self, key: &str) -> &str {
        self.0
            .iter()
            .find(|(k, _)| *k == key)
            .map_or("", |(_, v)| v)
    }

    /// Whether a setting that is On or Off is on, whatever its case, as PowerShell compares.
    pub fn on(&self, key: &str) -> bool {
        self.is(key, "On")
    }

    /// BUNT can save RADV, AMD's open driver, as the player's choice. This build does not have it, so it runs with DX12
    /// and says so.
    pub fn wants_radv(&self) -> bool {
        let driver = self.get("GraphicsDriver").as_bytes();
        driver
            .get(..4)
            .is_some_and(|start| start.eq_ignore_ascii_case(b"RADV"))
    }

    /// `$s.Key -eq 'value'`: without regard to case.
    pub fn is(&self, key: &str, value: &str) -> bool {
        self.get(key).eq_ignore_ascii_case(value)
    }

    /// Whether `Upscaler` is one of those that stand in for FSR.
    pub fn stands_in(&self) -> bool {
        STAND_INS.iter().any(|name| self.is("Upscaler", name))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.0.iter().map(|(k, v)| (*k, v.as_str()))
    }

    /// Changes this copy only; `Ctx::change` saves.
    pub fn set(&mut self, key: &str, value: &str) {
        if let Some((_, slot)) = self.0.iter_mut().find(|(k, _)| *k == key) {
            value.clone_into(slot);
        }
    }
}

/// `\s*\([^)]+\)$` taken off.
fn plain_language(value: &str) -> &str {
    let Some(inner) = value.strip_suffix(')') else {
        return value;
    };
    let from = inner.rfind(')').map_or(0, |at| at + 1);
    match inner[from..].find('(') {
        Some(at) if from + at + 1 < inner.len() => inner[..from + at].trim_end(),
        _ => value,
    }
}

/// `Get-ExposureChoice`: what a choice stands for that is offered no more. The engine waits for the exposure histogram
/// by default now, so *Stabilize transitions* has nothing left to do. Two other choices had Jaxe's name.
pub fn retired(key: &str, value: &str) -> Option<&'static str> {
    let was = |old: &str| value.eq_ignore_ascii_case(old);
    if key.eq_ignore_ascii_case("Engine") {
        return was(GONE_ENGINE).then_some("Auto");
    }
    if key.eq_ignore_ascii_case("FsrFgPacing") {
        return was(bunt_names::old_text!(b"Bunt")).then_some("BUNT");
    }
    if key.eq_ignore_ascii_case("KeroseneChannel") {
        return was(bunt_names::old_text!(b"Bunt managed")).then_some("BUNT managed");
    }
    if !key.eq_ignore_ascii_case("LensExposure") {
        return None;
    }
    if was("Stabilize transitions") {
        return Some("Default");
    }
    was("Both").then_some("Upscaler auto exposure")
}

/// `Get-ExactChoice`: the upscaler that `NativeFsrExact` stands for beside these two choices. On was the only pick of
/// FSR's Exact files. Auto never said anything about the player's wish.
pub fn exact(exact: &str, upscaler: &str, version: &str) -> Option<&'static str> {
    let one_of = |value: &str, all: [&str; 2]| all.iter().any(|v| v.eq_ignore_ascii_case(value));
    let is_picked = exact.eq_ignore_ascii_case("On")
        && one_of(upscaler, ["Profile", "FSR"])
        && one_of(version, ["Auto", "4.1 (FSR 4)"]);
    is_picked.then_some(INT8)
}

/// `^\W*ultra$`: the word alone, or behind the star that marks the best choice.
fn is_ultra(value: &str) -> bool {
    value
        .trim_start_matches(|c: char| !c.is_alphanumeric() && c != '_')
        .eq_ignore_ascii_case("ultra")
}

/// Puts changes into the document so that whoever reads it finds the old settings with exactly these changes.
/// Only changed keys are written; all other lines stay as they are.
pub fn apply(doc: &mut Document, changes: &[(String, String)]) {
    let mut want = Settings::read(doc);
    for (key, value) in changes {
        want.set(key, value);
        doc.set(key, value);
    }
    // In a file from before there were levels this pick would be the old default.
    let picks_filtering = changes.iter().any(|(key, _)| key == "Anisotropy");
    if picks_filtering && doc.get("Quality").is_none() {
        doc.set("Quality", want.get("Quality"));
    }
    if Settings::read(doc) == want {
        return;
    }
    // A value from an older version still overrides a change (an ultrawide size under Resolution hides a new
    // Ultrawide): write the up-to-date values of what the file has.
    for (key, value) in want.iter() {
        if doc.get(key).is_some_and(|raw| raw != value) {
            doc.set(key, value);
        }
    }
    // What an older value stood for can be missing in the file.
    let now = Settings::read(doc);
    for (key, value) in want.iter().filter(|(key, value)| now.get(key) != *value) {
        doc.set(key, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(text: &str, changes: &[(&str, &str)]) -> Document {
        let mut doc = Document::parse(text);
        let changes: Vec<_> = changes
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect();
        apply(&mut doc, &changes);
        doc
    }

    #[test]
    fn a_missing_key_has_its_default() {
        let s = Settings::read(&Document::parse("Theme=Gold\n"));
        assert_eq!(
            (s.get("Theme"), s.get("UiScale"), s.get("SmoothOnce")),
            ("Gold", "Auto", "7")
        );
    }

    /// 15 pictures a second behind another window was the default while it did nothing.
    #[test]
    fn a_limit_in_the_background_from_when_it_did_nothing_is_no_choice() {
        let read = |text: &str| {
            let s = Settings::read(&Document::parse(text));
            assert!(s.is("SmoothOnce", "7"));
            s.get("BackgroundFps").to_owned()
        };
        assert_eq!(read(""), "30");
        assert_eq!(read("SmoothOnce=6\nBackgroundFps=15\n"), "30");
        for other in ["Off", "5", "30", "60"] {
            let text = format!("SmoothOnce=6\nBackgroundFps={other}\n");
            assert_eq!(read(&text), other);
        }
        // Chosen since then, in an old file too and in one that names nothing else.
        for file in ["SmoothOnce=6\nBackgroundFps=15\n", "SmoothOnce=7\n", ""] {
            let doc = change(file, &[("BackgroundFps", "15")]);
            assert!(Settings::read(&doc).is("BackgroundFps", "15"), "{file}");
        }
    }

    #[test]
    fn exact_files_turned_on_in_an_older_version_are_a_pick_of_the_upscaler() {
        let pick = |text: &str| {
            let s = Settings::read(&Document::parse(text));
            assert_eq!(s.get("NativeFsrExact"), "Off", "{text}");
            s.get("Upscaler").to_owned()
        };
        let on = "NativeFsrExact=On\n";
        assert_eq!(pick(on), INT8);
        assert_eq!(
            pick(&format!("{on}Upscaler=FSR\nFsrVersion=4.1 (FSR 4)\n")),
            INT8
        );
        // Neither another pick nor what was never one.
        assert_eq!(pick(&format!("{on}Upscaler=XeSS\n")), "XeSS");
        assert_eq!(pick(&format!("{on}FsrVersion=3.1 (FSR 3)\n")), "Profile");
        assert_eq!(pick("NativeFsrExact=Auto\nUpscaler=FSR\n"), "FSR");

        // Another pick then stays, and so does this one beside another change.
        for (before, change_, after) in [
            ("Upscaler=FSR\n", ("Upscaler", "FSR"), "FSR"),
            ("", ("Upscaler", "Profile"), "Profile"),
            ("", ("VSync", "On"), INT8),
            ("", ("FsrVersion", "3.1 (FSR 3)"), INT8),
        ] {
            let doc = change(&format!("{on}{before}"), &[change_]);
            assert_eq!(Settings::read(&doc).get("Upscaler"), after, "{change_:?}");
        }
    }

    #[test]
    fn a_change_leaves_every_other_line_alone() {
        let old = "Console=Ultra\nNewer=1\nTesterKey=jxt_secret\nVSync=Off\n";
        assert_eq!(
            change(old, &[("VSync", "On")]),
            Document::parse("Console=Ultra\nNewer=1\nTesterKey=jxt_secret\nVSync=On\n")
        );
    }

    #[test]
    fn a_missing_key_is_added_only_when_it_changes() {
        assert_eq!(
            change("Theme=Red\n", &[("VSync", "On")]),
            Document::parse("Theme=Red\nVSync=On\n")
        );
    }

    #[test]
    fn an_old_value_does_not_hide_a_new_pick() {
        let doc = change(
            "Resolution=3440x1440 (21:9)\nUltrawide=Off\nNewer=1\n",
            &[("Ultrawide", "2560x1080 (21:9)")],
        );
        let s = Settings::read(&doc);
        assert_eq!(
            (s.get("Resolution"), s.get("Ultrawide")),
            ("Profile", "2560x1080 (21:9)")
        );
        assert_eq!(doc.get("Newer"), Some("1"));
    }

    #[test]
    fn the_filtering_of_a_file_from_before_the_levels_follows_the_level() {
        let filtering = |doc: &Document| Settings::read(doc).get("Anisotropy").to_owned();
        let old = "Anisotropy=Game\n";
        for (text, now) in [
            (old, "Profile"),
            ("Anisotropy=8x\n", "8x"),
            ("Quality=Auto\nAnisotropy=Game\n", "Game"),
        ] {
            assert_eq!(filtering(&Document::parse(text)), now, "{text}");
        }
        for (pick, now) in [
            (("Quality", "Ultra"), "Profile"),
            (("VSync", "On"), "Profile"),
            // A pick stays one.
            (("Anisotropy", "Game"), "Game"),
        ] {
            assert_eq!(filtering(&change(old, &[pick])), now, "{pick:?}");
        }
    }

    #[test]
    fn only_a_trailing_note_in_brackets_is_taken_off_a_language() {
        assert_eq!(plain_language("Español (Spanish)"), "Español");
        assert_eq!(plain_language("Español"), "Español");
        assert_eq!(plain_language("a (b (c)"), "a");
        for odd in ["Español ()", "Español (a) b", "a)"] {
            assert_eq!(plain_language(odd), odd);
        }
    }
}
