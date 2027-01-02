//! Exports and imports. What is in an exported file and what an import changes is in `tests/known/transfer-*.txt`, written
//! while the PowerShell launcher made and read the same files. Players still have files of both.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use bunt_launcher::ini::Document;
use bunt_launcher::schema::schema;
use bunt_launcher::settings::Settings;
use bunt_launcher::testing::{self, Test};
use bunt_launcher::transfer::{
    apply_settings, export_profile, import_profile, read_settings, write_settings,
};

const TITLE: &str = "1A2B3C4D";

fn settings(path: &Path) -> Settings {
    Settings::read(&Document::decode(&fs::read(path).unwrap()))
}

/// The settings before and the file to import.
fn cases() -> Vec<(String, String)> {
    let mut cases: Vec<(String, String)> = [
        ("", "Resolution=4K\nUpscaleQuality=Quality\nFrameRate=60\n"),
        (
            "ShaderOptimizer=Original\nProfileRules=Updated",
            "Resolution=4K\nUpscaleQuality=Quality\nFrameRate=60\nCompile=Smooth\n",
        ),
        ("ProfileRules=Updated", "resolution=4k\nTHEME=gold\n"),
        ("Ultrawide=3440x1440 (21:9)", "Resolution=1440p"),
        ("Resolution=4K", "Resolution=3440x1440 (21:9)"),
        ("", "D_texture_detail=full\nD_lod_scale=★ 1.5\nD_lod_scale=★1.5"),
        ("", "Theme=Gold\nTheme=Nope\nTheme= Red\nOverlay=On \n"),
        ("StreamBudget=1650 MB", "StreamBudget=1650 mb"),
        ("StreamBudget=1650", "Theme=Gold"),
        ("StreamBudget=2000 MB", "StreamBudget=1650 MB\n"),
        ("Language=Deutsch", "Language=Français\nLanguage=français (french)"),
        (
            "TesterKey=synthetic\nExtra=BUNT_A=1\nGameDir=C:\\Games\\Title",
            "TesterKey=x\nExtra=BUNT_BAD=1\nGameDir=C:\\Bad\nCacheDir=C:\\Bad\nProfile=RX 6000\n\
             CrashReports=Always\nCrashData=Next game\nUltrawide=3440x1440 (21:9)\nNope=1\n=1\n # x\n",
        ),
        ("CrashData=On", ""),
        // Gone, but what it kept off must stay off.
        ("AmdNrQuickNr=On", "amdnrquicknr=native mochi\nAmdNrEnabled=On"),
        ("AmdNrQuickNr=Native Mochi\nAmdNrEnabled=On", "Theme=Gold"),
        ("CrashData=Next game\nCrashReports=Never", "just text"),
        (
            "LensExposure=Upscaler auto exposure",
            "LensExposure=Stabilize transitions\nLensPrecision=Both",
        ),
        ("LensExposure=Stabilize transitions", "lensexposure=both"),
        // The Exact files of FSR were a setting of their own.
        ("Upscaler=XeSS", "Upscaler=FSR\nFsrVersion=Auto\nNativeFsrExact=On"),
        ("", "NativeFsrExact=on\nUpscaler=Profile\nFsrVersion=4.1 (FSR 4)"),
        ("Upscaler=FSR", "NativeFsrExact=On"),
        ("Upscaler=XeSS", "NativeFsrExact=On"),
        ("", "Upscaler=FSR\nFsrVersion=3.1 (FSR 3)\nNativeFsrExact=On"),
        ("", "Upscaler=XeSS\nNativeFsrExact=On"),
        ("", "Upscaler=FSR\nNativeFsrExact=Auto"),
        ("Upscaler=FSR", "NativeFsrExact=On\nNativeFsrExact=Off"),
        // The default of texture filtering was Game before there were levels.
        ("", "Resolution=4K\nUpscaleQuality=Quality\nFrameRate=60\nAnisotropy=Game"),
        (
            "Quality=High\nAnisotropy=Game",
            "Resolution=4K\nUpscaleQuality=Quality\nFrameRate=60",
        ),
        ("Quality=High", "Anisotropy=Game"),
        // Play then downloads and runs what others release, which only the player's yes to a question allows.
        ("", "Kerosene=On\nMods=On\nKeroseneChannel=latest upstream"),
        ("KeroseneChannel=Latest upstream", "KeroseneChannel=Latest upstream\nTheme=Gold"),
        ("KeroseneChannel=Latest upstream", "KeroseneChannel=BUNT managed"),
    ]
    .into_iter()
    .map(|(now, file)| (now.to_owned(), file.to_owned()))
    .collect();
    // The last choice of every row: nothing that is exported is lost.
    let last: Vec<String> = schema()
        .defaults
        .iter()
        .filter_map(|(key, _)| Some(format!("{key}={}", schema().choices(key).last()?)))
        .collect();
    cases.push((last.join("\n"), last.join("\n")));
    cases
}

/// An install with everything a portable profile takes along.
fn install(name: &str) -> Test {
    let t = testing::ctx(name);
    let game = t.dir().join("game");
    t.file(
        "game/MicrosoftGame.Config",
        format!("<Executable Name=\"Game.exe\"/><TitleId>{TITLE}</TitleId>"),
    );
    t.file(
        "bunt/bunt.ini",
        format!(
            "\u{feff}Theme=Gold\r\nProfile=RX 6000\r\nResolution=1440p\r\nTesterKey=synthetic-key\r\nGameDir={}\r\n\
             Extra=BUNT_PRIVATE=1\r\nCrashData=On\r\nLanguage=Español\r\nD_texture_detail=★ full\r\n\
             KeroseneChannel=Latest upstream\r\n",
            game.display()
        ),
    );
    t.file(
        "bunt/bin/bindings.ini",
        "Jump=Space\r\nName=Señal \"x\" \\ \u{7}\r\n",
    );
    t.file("bunt/mods/order.ini", "First.dll=on");
    let data = format!("local/BUNT/data/{TITLE}");
    t.file(
        &format!("{data}/settings.ini"),
        "\u{feff}[Video]\r\nHud=1\r\n",
    );
    t.file(&format!("{data}/pad.ini"), "A=X");
    t.file(
        "bunt/profiles.json",
        r#"{"Slot1":{"Profile":"RX 7000","Extra":"BUNT_PRIVATE=2","Saved":"2026-01-02","Name":"Noche\tseñal",
            "Settings":{"Resolution":"4K","TesterKey":"synthetic-key","CrashData":"On","Theme":"Nope",
            "D_texture_detail":"★ full","D_lod_scale":"1.5","Upscaler":"FSR","LensExposure":"Both",
            "Kerosene":"On","KeroseneChannel":"Latest upstream"}},
            "Slot2":{"Settings":{"Upscaler":"FSR","FsrVersion":"Auto","NativeFsrExact":"On"}},
            "Slot3":{"Profile":"Unknown","Settings":{}},"Slot4":{"Name":"empty"},
            "Slot5":{"Settings":{"nativefsrexact":"on","Upscaler":"FSR","FsrVersion":"3.1 (FSR 3)"}}}"#,
    );
    t
}

/// The files of an install, without the backups, whose folder has a name of its own each time.
fn files(t: &Test) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with("profile-backups") {
                continue;
            } else if path.is_dir() {
                walk(root, &path, found);
            } else {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                found.insert(name.replace('\\', "/"), fs::read(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    for part in ["bunt", "local"] {
        walk(t.dir(), &t.dir().join(part), &mut found);
    }
    found
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn text_of(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    text.trim_start_matches('\u{feff}').to_owned()
}

/// Changes a target install so that an import has something to do.
fn change(t: &Test) {
    t.ctx
        .change(&[
            ("Resolution", "720p"),
            ("Profile", "Auto"),
            ("Theme", "Red"),
            ("KeroseneChannel", "BUNT managed"),
        ])
        .unwrap();
    t.file(&format!("local/BUNT/data/{TITLE}/pad.ini"), "A=B");
    t.file(&format!("local/BUNT/data/{TITLE}/hud.ini"), "Own=1");
    fs::remove_file(t.dir().join("bunt/mods/order.ini")).unwrap();
    // Console match is on there.
    t.file(
        "bunt/profiles.json",
        r#"{"Slot4":{"Settings":{"Resolution":"4K"}},"SlotBefore":{"Profile":"Auto","Extra":"BUNT_OWN=1","Settings":{"Mods":"On"}}}"#,
    );
}

fn changed(before: &Settings, now: &Settings) -> Value {
    let now = now.iter().filter(|(key, value)| before.get(key) != *value);
    now.map(|(key, value)| format!("{key}={value}")).collect()
}

#[test]
fn settings_are_exported_and_imported_as_known() {
    let work = testing::ctx("transfer-settings");
    let usual = Settings::read(&Document::parse(""));
    let mut all = vec![];
    for (i, (now, file)) in cases().iter().enumerate() {
        let ini = work.file(&format!("{i}.ini"), format!("\u{feff}{now}\n"));
        let import = work.file(&format!("{i}.import.ini"), format!("\u{feff}{file}"));
        let (now, export) = (settings(&ini), work.dir().join(format!("{i}.export.ini")));
        write_settings(&now, &export).unwrap();
        let exported = text_of(&export);
        // The rest of it are defaults.
        let own = exported.lines().filter(|line| {
            let pair = line.split_once('=');
            pair.is_none_or(|(key, value)| usual.get(key) != value)
        });
        let accepted = read_settings(&import, &now).unwrap();
        let next = apply_settings(&now, &accepted);
        let is_upstream = |s: &Settings| s.is("KeroseneChannel", "Latest upstream");
        assert!(!is_upstream(&next) || is_upstream(&now), "{file}");
        assert!(
            !exported.contains("synthetic"),
            "the tester's key stays here"
        );
        all.extend([
            (format!("{i} has"), changed(&usual, &now)),
            (
                format!("{i} exports {} lines", exported.lines().count()),
                own.collect(),
            ),
            (format!("{i} imports"), file.lines().collect()),
            (
                format!("{i} takes {}", accepted.len()),
                changed(&now, &next),
            ),
        ]);
    }
    testing::known_values("transfer-settings", &[], all);
}

#[test]
fn a_portable_profile_is_written_and_read_as_known() {
    let (from, to) = (install("transfer-from"), install("transfer-to"));
    change(&to);
    let file = to.dir().join("portable.buntprofile");
    export_profile(&from, &file).unwrap();
    let own = json(&file);
    assert!(!own.to_string().contains("synthetic-key"));
    let mut parts = own.as_object().unwrap().clone();
    // The launcher's settings are those of `settings_are_exported_and_imported_as_known`.
    let usual = Settings::read(&Document::parse(""));
    for list in ["Launcher", "Settings"] {
        if let Some(Value::Object(settings)) = parts.get_mut(list) {
            settings.retain(|key, value| value.as_str() != Some(usual.get(key)));
        }
    }
    let parts = parts
        .into_iter()
        .filter(|(name, _)| !["Created", "Saved"].contains(&name.as_str()));
    testing::known_values("transfer-profile", &[(from.dir(), "")], parts);

    let before = files(&to);
    import_profile(&to, &file).unwrap();
    let here = files(&to);
    let ini = to.dir().join("bunt/bunt.ini");
    let was = Settings::read(&Document::decode(&before["bunt/bunt.ini"]));
    let mut all = vec![("bunt/bunt.ini".to_owned(), changed(&was, &settings(&ini)))];
    for (name, content) in &here {
        if before.get(name) == Some(content) || name.ends_with("bunt.ini") {
            continue;
        }
        let content = String::from_utf8_lossy(content).into_owned();
        let content = match name.ends_with(".json") {
            true => serde_json::from_str(content.trim_start_matches('\u{feff}')).unwrap(),
            false => content.into(),
        };
        all.push((name.clone(), content));
    }
    testing::known_values("transfer-import", &[(to.dir(), "")], all);

    assert!(here.contains_key("bunt/mods/order.ini") && here.contains_key("bunt/profiles.json"));
    assert_eq!(settings(&ini).get("KeroseneChannel"), "BUNT managed");
    let setups = json(&to.dir().join("bunt/profiles.json"));
    let setup = &setups["Slot1"]["Settings"];
    assert_eq!(setup["Kerosene"], "On");
    assert!(setup["KeroseneChannel"].is_null() && setups["Slot4"].is_null());
    let own = &setups["SlotBefore"];
    assert_eq!(
        (&own["Extra"], &own["Settings"]["Mods"]),
        (&"BUNT_OWN=1".into(), &"On".into())
    );
    let exact = "FSR 4 INT8 Exact (RX 6000/7000)";
    assert_eq!(setups["Slot2"]["Settings"]["Upscaler"], exact);
    assert_eq!(setups["Slot5"]["Settings"]["Upscaler"], "FSR");
    let backups = fs::read_dir(to.dir().join("bunt/profile-backups")).unwrap();
    assert_eq!(backups.count(), 1);
}
