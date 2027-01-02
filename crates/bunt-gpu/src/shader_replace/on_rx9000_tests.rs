use super::*;
use by_hand::tests::{blur_translation, container, hits_translation, translation};
use bunt_shader::emit::{SLOT_SHIFTS, SLOT_TABLES};

/// Not measured with the eleven: one of `by-hand`, one of `tight`.
const SPARE: [&str; 2] = ["5a51983c7d66607b", "34fb51b8a0312e82"];
const SUN: &str = TIGHT[0];

#[test]
fn no_word_and_auto_leave_the_choice_to_the_card_and_any_other_word_makes_it() {
    for none in [None, Some(""), Some("  "), Some("auto")] {
        assert_eq!(word(none), None, "{none:?}");
    }
    for off in ["0", "off", "no"] {
        assert_eq!(word(Some(off)), Some(FastComputeMode::Off), "{off}");
    }
    assert_eq!(word(Some("1")), Some(FastComputeMode::All));
    assert_eq!(word(Some(SUN)), Some(FastComputeMode::Only(vec![SUN.to_owned()])));
}

#[test]
fn only_an_rx_9000_with_amds_own_driver_is_the_card() {
    for device in [0x7550, 0x7590] {
        assert!(is(0x1002, device, false));
        assert!(!is(0x1002, device, true), "another driver");
        assert!(!is(0x10de, device, false), "another maker");
    }
    for device in [0x744c, 0x747e, 0x73df, 0x73bf, 0x731f, 0] {
        assert!(!is(0x1002, device, false), "{device:#x}");
    }
}

/// Every program has its text, and every tight one its base.
#[test]
fn each_measured_program_has_its_text() {
    let texts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    let text = |folder: &str, hash: &str| texts.join(folder).join(format!("{hash}.compute.hlsl")).is_file();
    assert!(BY_HAND.iter().all(|hash| text("by-hand", hash)));
    assert!(TIGHT.iter().all(|hash| text("tight", hash) && text("fast-cs", hash)));
    let all: std::collections::BTreeSet<_> = BY_HAND.iter().chain(&TIGHT).chain(&SPARE).collect();
    assert_eq!(all.len(), 13);
}

/// What the translation of a program hands over, as its file by hand expects it.
fn handed_over(hash: &str) -> HostShader {
    let code = b"the translation".to_vec();
    match hash {
        "5cf00dc39042edaf" => {
            let mut of = translation(code);
            of.user_data.truncate(2);
            of.static_samplers = vec![of.static_samplers[0]; 4];
            of
        }
        "71883e40620a567a" => {
            let mut of = translation(code);
            of.user_data[2].index = 10;
            of.static_samplers.clear();
            of
        }
        "3d002bca51069e01" | "f753697c1c03772b" => blur_translation(code),
        "a53a7977fe762268" | "5a51983c7d66607b" | "2fe078146e7045ff" => hits_translation(hash, code),
        _ => translation(code),
    }
}

/// A pack as the build makes it, with a code of its own in each file.
fn pack(dir: &Path, own: bool) {
    let code = |n: u32| {
        let mut code = b"BC\xc0\xde".to_vec();
        code.extend(n.to_le_bytes());
        container(&code, &[[2, 0, 0], [4, 1, SLOT_TABLES as u32], [4, 1, SLOT_SHIFTS as u32]])
    };
    let mut made = 0;
    let mut write = |folder: PathBuf, hash: &str| {
        made += 1;
        std::fs::create_dir_all(dir.join(&folder)).unwrap();
        std::fs::write(dir.join(folder).join(format!("{hash}.compute.dxil")), code(made)).unwrap();
        blake3::hash(&code(made)).to_hex()[..16].to_owned()
    };
    for hash in BY_HAND.iter().chain(&SPARE[..1]) {
        write("by-hand".into(), hash);
    }
    for hash in TIGHT.iter().chain(&SPARE[1..]) {
        let base = write("fast-cs".into(), hash);
        write(Path::new("tight").join(base), hash);
    }
    write("".into(), SUN);
    write("".into(), "0123456789abcdef");
    if own {
        write("".into(), BY_HAND[0]);
    }
}

/// Where the code comes from that the pipeline of `hash` gets.
fn runs(dir: &Path, hash: &str) -> String {
    let mut host = handed_over(hash);
    let Some(path) = apply(hash, "compute", &mut host) else {
        assert_eq!(host.dxil, b"the translation", "{hash}");
        return "title".to_owned();
    };
    assert_eq!(host.dxil, std::fs::read(path).unwrap(), "{hash}");
    let folder = path.strip_prefix(dir).unwrap().parent().unwrap().iter().next();
    folder.map_or("top", |f| f.to_str().unwrap()).to_owned()
}

/// What runs for the seven by hand, 5a51983c, the sun, the three others of `tight`, and 34fb51b8.
type Expected = [&'static str; 5];
type Case = (&'static str, [u32; 2], &'static [(&'static str, &'static str)], Expected);

const HAND: &str = "BUNT_BY_HAND_SHADERS";
const CLOSE: &str = "BUNT_TIGHT_COMPUTE_SHADERS";
const FAST: &str = "BUNT_FAST_COMPUTE_SHADERS";
const NAVI48: [u32; 2] = [0x1002, 0x7550];
const NAVI31: [u32; 2] = [0x1002, 0x744c];
const CASES: [Case; 14] = [
    ("the launchers, RX 9070 XT", NAVI48, &[(FAST, "1")], ["by-hand", "title", "tight", "tight", "fast-cs"]),
    ("the engine alone, RX 9060 XT", [0x1002, 0x7590], &[], ["by-hand", "title", "tight", "tight", "title"]),
    ("no word is no choice", NAVI48, &[(FAST, ""), (HAND, ""), (CLOSE, "auto")], ["by-hand", "title", "tight", "tight", "title"]),
    ("the launchers, RX 7900 XTX", NAVI31, &[(FAST, "1")], ["title", "title", "fast-cs", "fast-cs", "fast-cs"]),
    ("the engine alone, RX 7900 XTX", NAVI31, &[], ["title", "title", "top", "title", "title"]),
    ("NVIDIA", [0x10de, 0x2684], &[], ["title", "title", "top", "title", "title"]),
    ("another driver, RX 9070 XT", NAVI48, &[(FAST, "1")], ["title", "title", "fast-cs", "fast-cs", "fast-cs"]),
    ("turned off", NAVI48, &[(FAST, "1"), (HAND, "0"), (CLOSE, "0")], ["title", "title", "fast-cs", "fast-cs", "fast-cs"]),
    ("turned off, the engine alone", NAVI48, &[(HAND, "0"), (CLOSE, "0")], ["title", "title", "top", "title", "title"]),
    ("lists of the player", NAVI48, &[(FAST, "1"), (HAND, SPARE[0]), (CLOSE, SPARE[1])], ["title", "by-hand", "fast-cs", "fast-cs", "tight"]),
    ("all asked for, RX 7900 XTX", NAVI31, &[(FAST, "1"), (HAND, "1"), (CLOSE, "1")], ["by-hand", "by-hand", "tight", "tight", "tight"]),
    ("no bases", NAVI48, &[(FAST, "0")], ["by-hand", "title", "top", "title", "title"]),
    ("the list of Radeon lighting", NAVI48, &[(FAST, "b1317a69b11072be")], ["by-hand", "title", "top", "title", "title"]),
    ("one base", NAVI48, &[(FAST, SUN)], ["by-hand", "title", "tight", "title", "title"]),
];

/// From the card and the switches to the code the pipeline gets. Each case is a process of its own, as the pack and the
/// card are the process's.
#[test]
fn an_rx_9000_runs_the_measured_programs_unasked_and_no_other_card_does() {
    const CASE: &str = "BUNT_TEST_RX9000_CASE";
    const DIR: &str = "BUNT_TEST_RX9000_DIR";
    let Ok(case) = std::env::var(CASE) else {
        let dir = std::env::temp_dir().join(format!("bunt-rx9000-{}", std::process::id()));
        pack(&dir.join("bundled"), false);
        pack(&dir.join("own"), true);
        for n in 0..=CASES.len() {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(["--exact", std::thread::current().name().unwrap()]).env(CASE, n.to_string());
            for name in [HAND, CLOSE, FAST, "BUNT_SHADER_REPLACE", "BUNT_RDNA4", "BUNT_RAY_SOUND", "BUNT_MOTION_DENOISE", "BUNT_RT"] {
                child.env_remove(name);
            }
            // The last one: a folder the player names, with files of its own for the probes' filter and the sun.
            let own = n == CASES.len();
            child.env(DIR, dir.join(if own { "own" } else { "bundled" }));
            if own {
                child.env("BUNT_SHADER_REPLACE", dir.join("own"));
            } else {
                child.envs(CASES[n].2.iter().copied());
            }
            let run = child.output().unwrap();
            let said = String::from_utf8_lossy(&run.stdout);
            let what = CASES.get(n).map_or("a folder of the player", |c| c.0);
            assert!(run.status.success() && said.contains("1 passed"), "{what}: {said}{}", String::from_utf8_lossy(&run.stderr));
        }
        std::fs::remove_dir_all(dir).unwrap();
        return;
    };
    bunt_shader::emit::set_view_heap_limit(999_999);
    bunt_shader::emit::set_view_title_limit(606_782);
    bunt_shader::emit::set_host_max_wave(64);
    let dir = PathBuf::from(std::env::var_os(DIR).unwrap());
    let case = CASES.get(case.parse::<usize>().unwrap());
    if case.is_some() {
        // (As `open` does with the folder beside the engine.)
        assert!(FOLDER.set(read(&dir).map(|pack| pack.0)).is_ok());
    } else {
        open().unwrap();
    }
    let card = case.map_or(NAVI48, |c| c.1);
    bunt_shader::emit::set_host_amd(card[0] == 0x1002);
    // Before the card is known nobody runs what waits for it.
    if let Some((_, _, words, _)) = case
        && !words.iter().any(|w| w.0 == HAND)
    {
        assert!(BY_HAND.iter().all(|hash| super::super::file(hash, "compute").is_none()));
    }
    set(card[0], card[1], case.is_some_and(|c| c.0.starts_with("another driver")));
    let Some((what, _, _, expected)) = case else {
        assert_eq!((runs(&dir, BY_HAND[0]), runs(&dir, SUN)), ("top".to_owned(), "top".to_owned()));
        assert!(BY_HAND[1..].iter().all(|hash| runs(&dir, hash) == "by-hand"));
        assert!(TIGHT[1..].iter().all(|hash| runs(&dir, hash) == "tight"));
        return;
    };
    for hash in BY_HAND {
        assert_eq!(runs(&dir, hash), expected[0], "{what}: {hash}");
    }
    assert_eq!(runs(&dir, SPARE[0]), expected[1], "{what}");
    assert_eq!(runs(&dir, SUN), expected[2], "{what}");
    for hash in &TIGHT[1..] {
        assert_eq!(runs(&dir, hash), expected[3], "{what}: {hash}");
    }
    assert_eq!(runs(&dir, SPARE[1]), expected[4], "{what}");
    assert_eq!(runs(&dir, "0123456789abcdef"), "top", "{what}: a neighbour");
}

/// The pack of a build has all eleven where an RX 9000 looks for them, with the launchers' switch for the bases.
#[test]
#[ignore = "requires cargo build -p bunt-engine and BUNT_TEST_SHADER_PACK pointing to target"]
fn the_build_has_all_measured_programs() {
    let dir = PathBuf::from(std::env::var_os("BUNT_TEST_SHADER_PACK").unwrap()).join("shader-replace");
    let (files, _) = read(&dir).unwrap();
    for hash in BY_HAND {
        assert!(by_hand::made(&files[&(hash.to_owned(), STAGE)].path), "{hash}");
        assert!(!files.contains_key(&(hash.to_owned(), "compute")), "{hash}");
    }
    // `cargo test` has no word about the bases, so they wait as with the engine alone.
    for hash in TIGHT {
        let base = &files[&(hash.to_owned(), STAGE)];
        assert!(base.tight.is_some() && base.path.starts_with(dir.join("fast-cs")), "{hash}");
    }
}
