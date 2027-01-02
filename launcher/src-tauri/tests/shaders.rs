//! The shader archive, the cache and shader packs on made-up files. What comes of them is in `tests/known/shaders-*.txt`,
//! written while the PowerShell launcher's functions did the same with the same files.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;

use serde_json::json;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use bunt_launcher::files::{copy_tree, sha256};
use bunt_launcher::hardware::Hardware;
use bunt_launcher::shaders::{
    archive_tag, check_pack, engine_archive, groups, initialize_cache, read_archive, write_archive,
};
use bunt_launcher::testing::{self, Test};
use bunt_launcher::ui::{Script, Stop};

const TAG: &str = "1A2B3C4D|Sample GPU ®|32.0.1|ABC";

fn shader(fill: u8, size: usize) -> Vec<u8> {
    let mut bytes = vec![fill; size];
    bytes[..4].copy_from_slice(b"VSH1");
    bytes[8..12].copy_from_slice(&(size as u32 - 12).to_le_bytes());
    bytes[12..16].copy_from_slice(b"DXBC");
    bytes
}

/// Every file below a folder by its path in it. Links are listed, not followed.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                walk(root, &path, found);
            } else {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                found.insert(name.to_owned(), fs::read(&path).unwrap_or_default());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(folder, folder, &mut found);
    found
}

fn prepare_archive(t: &Test) {
    let name = |c: &str| c.repeat(62);
    t.file(
        &format!("cases/archive/cache/00/{}", name("a")),
        shader(1, 44),
    );
    t.file(
        &format!("cases/archive/cache/7f/{}", name("0")),
        shader(2, 70_000),
    );
    t.file(
        &format!("cases/archive/cache/ff/{}", name("9")),
        shader(3, 45),
    );
    t.file(
        &format!("cases/archive/cache/fe/{}", name("1")),
        vec![0; 100],
    );
    t.file(
        &format!("cases/archive/cache/fd/{}", name("B")),
        shader(4, 44),
    );
    let mut short = shader(5, 60);
    short[8] = 49;
    t.file(&format!("cases/archive/cache/fc/{}", name("2")), short);
    // One is there already, and stays.
    t.file(&format!("cases/archive/launcher/00/{}", name("a")), "own");
}

fn prepare_inventory(t: &Test) {
    let hex = |c: &str, length: usize| c.repeat(length);
    let full = |case: &str| {
        let put = |path: String, size: usize| {
            t.file(&format!("cases/inventory/{case}/{path}"), vec![0; size]);
        };
        put(format!("pipelines/blobs/0a/{}", hex("b", 30)), 1000);
        put(format!("shaders/00/{}", hex("1", 62)), 7);
        put(format!("shaders/FF/{}", hex("A", 62)), 9);
        put("dstorage/data.bin".into(), 5);
        put("dstorage/index.bin".into(), 6);
        put(format!("images/bunt-image-{}.dll", hex("0", 16)), 3);
    };
    full("good");
    full("odd");
    t.file("cases/inventory/odd/shaders/00/notes.txt", "mine");
    t.file("cases/inventory/odd/pipelines/blobs/created.bin", "x");
    t.file("cases/inventory/odd/dstorage/other.bin", "x");
    t.file("cases/inventory/odd/images/00/x", "x");
    full("half");
    fs::remove_file(t.dir().join("cases/inventory/half/dstorage/index.bin")).unwrap();
    fs::remove_dir_all(t.dir().join("cases/inventory/half/images")).unwrap();
    fs::create_dir_all(t.dir().join("cases/inventory/half/images")).unwrap();
    fs::remove_dir_all(t.dir().join("cases/inventory/half/pipelines")).unwrap();
    full("links");
    let links = t.dir().join("cases/inventory/links");
    let other = t.file("elsewhere/x", "mine");
    testing::link(&other, &links.join(format!("shaders/00/{}", hex("2", 62))));
    fs::remove_dir_all(links.join("images")).unwrap();
    testing::link(&t.dir().join("elsewhere"), &links.join("images"));
    fs::create_dir_all(t.dir().join("cases/inventory/empty")).unwrap();
}

/// A program in the engine's place that writes down what it is asked and says 7.
fn prepare_engine(t: &Test) {
    let path = "cases/archive/asks.exe";
    #[cfg(unix)]
    testing::program(
        &t.dir().join(path),
        "printf '%s\\n' \"$@\" > \"$(dirname \"$0\")/asked.txt\"; echo 7",
    );
    #[cfg(windows)]
    t.file(path, testing::compiled(ASKS));
    t.file("cases/archive/new.buntshaders", "BuntShaders2\nand more");
}

/// An install that knows its game, card and driver.
fn prepare_tag(t: &Test) {
    let (title, gpu, driver) = ("1A2B3C4D", "Sample GPU ®", "32.0.1");
    let engine = "synthetic engine";
    t.file("bunt/bin/bunt-engine.exe", engine);
    let config = format!("<Executable Name=\"Game.exe\"/><TitleId>{title}</TitleId>");
    t.file("game/MicrosoftGame.Config", config);
    let game = t.dir().join("game");
    t.ctx
        .change(&[("GameDir", game.to_str().unwrap())])
        .unwrap();
    t.machine.set(Hardware {
        gpu: gpu.to_owned(),
        driver: driver.to_owned(),
        ..Hardware::default()
    });
}

/// An install before its first start with the shared cache, by what the shared one has.
fn prepare_moves(t: &Test) {
    let old = |case: &str| {
        t.file(
            &format!("cases/move/{case}/bunt/cache/pipelines/created-pipelines.bin"),
            "old",
        );
        t.file(
            &format!("cases/move/{case}/bunt/cache/shaders/0a/one"),
            "old",
        );
        t.file(
            &format!("cases/move/{case}/bunt/cache/shaders/0b/two"),
            "old",
        );
    };
    old("new");
    old("both");
    let shared = "cases/move/both/local/BUNT/cache";
    t.file(
        &format!("{shared}/pipelines/created-pipelines.bin"),
        "shared",
    );
    t.file(&format!("{shared}/shaders/0a/one"), "shared");
    t.file(&format!("{shared}/shaders/0c/three"), "shared");
    // A file where the shared cache has a folder of that name, and the other way round: nothing of either goes.
    old("clash");
    for (path, text) in [
        ("bunt/cache/shaders/0d", "old"),
        ("bunt/cache/shaders/0e/five", "old"),
        ("local/BUNT/cache/shaders/0d/four", "shared"),
        ("local/BUNT/cache/shaders/0e", "shared"),
    ] {
        t.file(&format!("cases/move/clash/{path}"), text);
    }
    t.file("cases/move/none/bunt/bunt.ini", "");
    fs::create_dir_all(t.dir().join("cases/move/empty/bunt/cache")).unwrap();
}

/// A zip with these entries, as any tool may write it: also with odd names, and with one twice. The writer refuses a name
/// it has, so another one of the same length is put over it.
fn zip(names: &[&str]) -> Vec<u8> {
    let stand_ins: Vec<String> = names
        .iter()
        .zip('A'..)
        .map(|(name, letter)| letter.to_string().repeat(name.len()))
        .collect();
    let mut writer = ZipWriter::new(Cursor::new(vec![]));
    for (name, stand_in) in names.iter().zip(&stand_ins) {
        writer
            .start_file(stand_in, SimpleFileOptions::default())
            .unwrap();
        if !name.ends_with('/') {
            writer.write_all(b"synthetic").unwrap();
        }
    }
    let mut bytes = writer.finish().unwrap().into_inner();
    for (name, stand_in) in names.iter().zip(&stand_ins) {
        let is_here = |part: &[u8]| part == stand_in.as_bytes();
        while let Some(at) = bytes.windows(name.len()).position(is_here) {
            bytes[at..at + name.len()].copy_from_slice(name.as_bytes());
        }
    }
    bytes
}

const PACKS: [&[&str]; 18] = [
    &[
        "shader-replace/ps/0a1b2c3d.dxil",
        "shader-replace/manifest-v1.interface",
    ],
    &[
        r"shader-replace\cs\0a1b2c3d.lit-v1",
        "shader-replace/ps/x.views",
    ],
    &["shader-replace/ps/", "shader-replace/ps/x.dxil"],
    &["Shader-Replace/PS/X.DXIL"],
    &["shader-replace/a.dxil", "shader-replace/A.dxil"],
    &["shader-replace/a.dxil", r"shader-replace\a.dxil"],
    &["shader-replace/a.dxil", "shader-replace/a.dxil"],
    &["../shader-replace/x.dxil"],
    &["shader-replace/../../x.dxil"],
    &[r"shader-replace\..\..\x.dxil"],
    &["/shader-replace/x.dxil"],
    &[r"C:\shader-replace\x.dxil"],
    &["shader-replace/x.dxil/../y.dxil"],
    &["shader-replace/x.dxil:stream"],
    &["shader-replace/x.dll", "shader-replace/x.dxil"],
    &["other/x.dxil"],
    &["shader-replace"],
    &["shader-replace//x.dxil"],
];

#[cfg(windows)]
const ASKS: &str = r#"class Program {
    static void Main(string[] a) {
        string here = System.IO.Path.GetDirectoryName(System.Reflection.Assembly.GetExecutingAssembly().Location);
        System.IO.File.WriteAllText(System.IO.Path.Combine(here, "asked.txt"), string.Join("\n", a) + "\n");
        System.Console.WriteLine("7");
    }
}"#;

fn prepare_packs(t: &Test) {
    for (i, names) in PACKS.iter().enumerate() {
        t.file(&format!("cases/packs/{i:02}.zip"), zip(names));
    }
}

#[test]
fn archives_are_written_and_read_as_known() {
    let t = testing::ctx("shaders-archives");
    prepare_archive(&t);
    prepare_engine(&t);
    prepare_tag(&t);
    let archive = t.dir().join("cases/archive");
    let ui = Script::default();
    let file = archive.join("launcher.buntshaders");
    assert_eq!(
        write_archive(&archive.join("cache"), &file, TAG, &ui),
        Ok(3)
    );
    // The hash of the made-up engine is in it.
    testing::known("shaders-tag", &archive_tag(&t).unwrap());
    // Two of the same file, whose bytes an older launcher has to read.
    let hash = sha256(&file).unwrap();
    testing::known(
        "shaders-archive",
        &format!("{hash} {}", fs::read(&file).unwrap().len()),
    );
    assert_eq!(
        read_archive(&archive.join("launcher"), &file, TAG, &ui),
        Ok(2)
    );
    let mut kept = files(&archive.join("cache"));
    kept.retain(|name, _| ["7f", "ff"].iter().any(|start| name.starts_with(start)));
    let mut read = files(&archive.join("launcher"));
    let own = read
        .iter()
        .find(|(name, _)| name.starts_with("00"))
        .map(|(name, _)| name.clone());
    assert_eq!(read.remove(&own.unwrap()).unwrap(), b"own");
    assert_eq!(read, kept);

    let asks = archive.join("asks.exe");
    let mut asked = vec![];
    for (name, restores) in [("out.buntshaders", false), ("new.buntshaders", true)] {
        let (cache, file) = (archive.join("cache"), archive.join(name));
        assert_eq!(
            engine_archive(&asks, &cache, &file, TAG, restores, &ui),
            Ok(7)
        );
        let words = fs::read_to_string(archive.join("asked.txt")).unwrap();
        asked.push((name.to_owned(), words.lines().collect()));
    }
    testing::known_values("shaders-asks", &[(t.dir(), "")], asked);
    assert_eq!(ui.told(), Vec::<String>::new());
}

#[test]
fn the_cache_is_counted_and_moved_as_known() {
    let t = testing::ctx("shaders-cache");
    prepare_inventory(&t);
    prepare_moves(&t);
    // The temporary folder of macOS is behind a link, and a cache behind one is left out.
    let cases = testing::real(&t.dir().join("cases"));
    let mut all = vec![];
    for case in ["good", "odd", "half", "links", "empty"] {
        for g in groups(&cases.join("inventory").join(case)).unwrap() {
            let found = json!({"bytes": g.bytes, "count": g.count, "safe": g.safe});
            all.push((format!("{case} {}", g.name), found));
        }
    }
    testing::known_values("shaders-inventory", &[], all);

    let mut all = vec![];
    for case in ["new", "both", "clash", "none", "empty"] {
        let t = testing::ctx(&format!("shaders-move-{case}"));
        for part in ["bunt", "local"] {
            let from = cases.join("move").join(case).join(part);
            if from.is_dir() {
                copy_tree(&from, &t.dir().join(part)).unwrap();
            }
        }
        initialize_cache(&t, &Script::default()).unwrap();
        for part in ["bunt/cache", "local"] {
            let folder = t.dir().join(part);
            let left = files(&folder).into_iter();
            let left: BTreeMap<_, _> = left
                .map(|(name, data)| (name.replace('\\', "/"), String::from_utf8(data).unwrap()))
                .collect();
            let left = folder.exists().then_some(left);
            all.push((format!("{case} {part}"), json!(left)));
        }
    }
    testing::known_values("shaders-moves", &[], all);
}

#[test]
fn only_a_zip_of_shaders_is_a_pack() {
    let t = testing::ctx("shaders-packs");
    prepare_packs(&t);
    let all = PACKS.iter().enumerate().map(|(i, names)| {
        let own = match check_pack(&t.dir().join(format!("cases/packs/{i:02}.zip"))) {
            Ok(()) => "can be installed".to_owned(),
            Err(Stop::Failed(lines)) => lines[0].english(),
            Err(Stop::Cancelled) => panic!("nobody cancelled"),
        };
        (format!("{names:?}"), own.into())
    });
    testing::known_values("shaders-packs", &[], all.collect::<Vec<_>>());
}
