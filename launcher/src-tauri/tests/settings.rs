//! `jaxe.ini`, also as earlier versions and the PowerShell launcher left it: what is read from it, and what a save leaves
//! of it, is in `tests/known/settings*.txt`. Those were written while both launchers read and wrote the same.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use jaxe_launcher::ini::Document;
use jaxe_launcher::schema::schema;
use jaxe_launcher::settings::Settings;
use jaxe_launcher::store::Store;
use jaxe_launcher::testing::{known, known_values};

use serde_json::Value;

type Pairs = Vec<(String, String)>;

/// A folder with a `jaxe.ini`, removed afterwards.
struct Case(PathBuf);

impl Case {
    fn new(name: &str, ini: &[u8]) -> Self {
        let dir = std::env::temp_dir().join(format!("jaxe-settings-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("jaxe.ini"), ini).unwrap();
        Self(dir)
    }

    fn ini(&self) -> PathBuf {
        self.0.join("jaxe.ini")
    }

    fn bytes(&self) -> Vec<u8> {
        fs::read(self.ini()).unwrap()
    }

    fn here(&self) -> Pairs {
        let settings = Settings::read(&Document::decode(&self.bytes()));
        settings
            .iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }

    fn save(&self, key: &str, value: &str) {
        let changes = BTreeMap::from([(key.to_owned(), value.to_owned())]);
        Store::new(self.ini()).save(&changes, |_| true).unwrap();
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What a file gives that is not the default, or a choice that it does not have.
fn read(name: &str, ini: &str) -> (Pairs, Value) {
    let case = Case::new(name, ini.as_bytes());
    let here = case.here();
    let default = |key: &str| schema().defaults.iter().find(|(name, _)| name == key);
    let own = here
        .iter()
        .filter(|(key, value)| default(key).is_none_or(|(_, usual)| usual != value));
    let own = own.map(|(key, value)| format!("{key}={value}")).collect();
    (here, own)
}

/// A file an earlier launcher left: keys missing, retired values and spellings, one key twice, and lines that a newer
/// version or the player put there.
const OLD: &str = "\u{feff}; my settings\r\n\
    Profile=Ultra\r\nConsole=Series X Ultra\r\nResolution=3440x1440 (21:9)\r\nprofilerules=updated\r\n\
    D_reflection_quality=★ Ultra\r\nD_volumetrics_quality=ultra\r\nD_global_illumination_quality=ULTRA\r\n\
    D_lens_flare_intensity=ultraviolet\r\nFlickerProtection=Sometimes\r\nLanguage=Español (Spanish)\r\n\
    Extra=JAXE_A=1;;JAXE_INPUT_SCRIPT=a:1;JAXE_B=x=y; \r\nShowUltraPill=On\r\nSmoothOnce=3\r\nBackgroundFps=15\r\n\
    Theme=Gold\r\nTHEME=Midnight\r\nGameDir=D:\\Games\\Título\r\nTesterKey=jxt_not_a_real_key\r\n\
    FutureSetting=keep me\r\nA line of text\r\n =nothing\r\nStreamBudget=1650\r\n";

#[test]
fn an_empty_file_has_the_defaults_after_the_same_clean_up() {
    let (here, own) = read("defaults", "");
    assert!(here.len() == schema().defaults.len() && here.len() > 100);
    known_values("settings-empty", &[], [("changed".to_owned(), own)]);
}

#[test]
fn an_old_file_is_read_as_before() {
    let (here, own) = read("old", OLD);
    known_values("settings-old", &[], [("read".to_owned(), own)]);
    // And the file does exercise the old spellings.
    let get = |key: &str| here.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
    assert_eq!(get("Ultrawide"), Some("3440x1440 (21:9)"));
    assert_eq!(get("ProfileRules"), Some("updated"));
    assert_eq!(get("D_reflection_quality"), Some("ultra"));
    assert_eq!(get("D_volumetrics_quality"), Some("high"));
    assert_eq!(get("Language"), Some("Español"));
    assert_eq!(get("Extra"), Some("JAXE_A=1;JAXE_B=x=y; "));
    assert_eq!(get("Theme"), Some("Midnight"));
    assert_eq!(get("BackgroundFps"), Some("30"));
}

#[test]
fn every_value_of_every_row_is_read_as_it_was_saved() {
    let mut other = vec![];
    for key in schema().visible() {
        for choice in schema().choices(key) {
            let (here, _) = read("choice", &format!("\u{feff}{key}={choice}\n"));
            let now = here
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value);
            if now != Some(choice) {
                other.push((format!("{key}={choice}"), now.cloned().into()));
            }
        }
    }
    // The star of a recommended choice goes, and a few choices mean another one.
    known_values("settings-choices", &[], other);
}

/// The first version's own settings, and every choice or default that a later one took away, up to 2026.12.24.
const FIRST: &str = "GameDir=\nProfile=Auto\nConsole=Profile\nFrameRate=50\nResolution=Profile\nCoop=On\nShowUltraPill=On\n\
    AutoHideHelp=Yes\nD_texture_detail=full\nD_texture_streaming_quality=ultra\nD_lod_scale=1.5\nD_grass_lod=1.5\n\
    D_small_cull_threshold=0\nD_directional_shadow_quality=ultra\nD_global_illumination_quality=high\n\
    D_volumetrics_quality=ultra\nD_particle_quality=ultra\nD_hair_gpu_memory_budget=ultra\nD_rt_directional_shadows=ultra\n\
    D_rt_dynamic_shadows=on\nAmdNrRayRegen=Auto\nAmdNrRrPreRdna4=On\nAmdNrRrPathTraced=On\nAmdNrRrSkinSmooth=On\n\
    AmdNrRrStability=Stable\nAmdNrOtterRR=On\n";

#[test]
fn an_exposure_choice_that_is_gone_becomes_what_is_left_of_it() {
    for (n, (saved, now)) in [
        ("Stabilize transitions", "Default"),
        ("BOTH", "Upscaler auto exposure"),
        ("Upscaler auto exposure", "Upscaler auto exposure"),
        ("Default", "Default"),
    ]
    .into_iter()
    .enumerate()
    {
        // Both of the glare and bloom corrections are still offered.
        let ini = format!("LensEffects=Custom\nLensPrecision=Both\nLensExposure={saved}\n");
        let (here, _) = read(&format!("exposure-{n}"), &ini);
        let get = |key: &str| here.iter().find(|(k, _)| k == key).unwrap().1.as_str();
        assert_eq!((get("LensExposure"), get("LensPrecision")), (now, "Both"));
    }
}

#[test]
fn exact_files_turned_on_before_are_read_as_the_same_upscaler() {
    let versions = ["Auto", "4.1 (FSR 4)", "3.1 (FSR 3)"];
    let picks = ["Profile", "fsr", "XeSS", "Off", "NoExcuse-SR", "nonsense"];
    let mut ini = vec![];
    for old in ["On", "auto", "Off", "nonsense"] {
        for (n, pick) in picks.iter().enumerate() {
            let version = versions[(n + old.len()) % 3];
            ini.push(format!(
                "NativeFsrExact={old}\nUpscaler={pick}\nFsrVersion={version}\nNoExcuseMode={pick}\n"
            ));
        }
    }
    ini.extend(
        versions.map(|v| format!("NativeFsrExact=ON\nFsrVersion={v}\nNoExcuseMode=balanced\n")),
    );
    let mut moved = 0;
    let mut all = vec![];
    for (n, ini) in ini.iter().enumerate() {
        let (here, own) = read(&format!("exact-{n}"), ini);
        all.push((format!("{ini:?}"), own));
        moved += usize::from(
            here.contains(&("Upscaler".into(), "FSR 4 INT8 Exact (RX 6000/7000)".into())),
        );
    }
    assert!((3..ini.len() / 2).contains(&moved), "{moved}");
    known_values("settings-exact", &[], all);
}

#[test]
fn choices_that_are_gone_are_read_as_before() {
    let more = "Profile=off\nConsole= Ultra PC\nD_global_illumination_quality=ultra\nAmdNrRrStability=Responsive\n";
    // The default of texture filtering before there were levels, and a pick of the same name after.
    let filtering = ["Anisotropy=game\n", "Quality=high\nAnisotropy=Game\n"];
    let files = [
        ("first", FIRST),
        ("first-more", more),
        ("filtering", filtering[0]),
        ("filtering-level", filtering[1]),
    ];
    let all = files.map(|(name, ini)| (name.to_owned(), read(name, &format!("\u{feff}{ini}")).1));
    known_values("settings-gone", &[], all);
}

/// The file the PowerShell launcher would leave: a mark, CRLF, and every line where it was.
#[test]
fn a_save_changes_its_own_line_and_leaves_every_other_one() {
    let case = Case::new("save", OLD.as_bytes());
    case.save("Theme", "Slate");
    let before: Vec<&str> = OLD.trim_start_matches('\u{feff}').split("\r\n").collect();
    let text = String::from_utf8(case.bytes()).unwrap();
    assert!(text.starts_with('\u{feff}'));
    let after: Vec<&str> = text.trim_start_matches('\u{feff}').split("\r\n").collect();
    let changed: Vec<_> = before.iter().zip(&after).filter(|(a, b)| a != b).collect();
    assert_eq!(before.len(), after.len());
    assert_eq!(changed, [(&"THEME=Midnight", &"THEME=Slate")]);

    // A change that takes the place of an old spelling, and one of a setting that the file did not have.
    case.save("Ultrawide", "2560x1080 (21:9)");
    case.save("UiScale", "125%");
    let here = case.here();
    let get = |key: &str| here.iter().find(|(k, _)| k == key).unwrap().1.as_str();
    assert_eq!(get("Ultrawide"), "2560x1080 (21:9)");
    assert_eq!((get("Resolution"), get("UiScale")), ("Profile", "125%"));
    known(
        "settings-saved",
        String::from_utf8(case.bytes())
            .unwrap()
            .trim_start_matches('\u{feff}'),
    );
}
