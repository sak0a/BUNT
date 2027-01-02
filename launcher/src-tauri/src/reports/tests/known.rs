//! Made-up logs, and what becomes of them: `tests/known/reports-*.txt`. Those were written while the PowerShell launcher
//! made the same of the same logs.

use super::*;
use crate::reports::{diagnosis, save};

/// Lines from pieces that matter for the redaction, in every order.
fn lines(count: usize, folder: &str) -> Vec<String> {
    const PIECES: &[&str] = &[
        "2026-12-17T20:54:34.120Z  INFO bunt_gpu::host:",
        "bunt: panic on thread main",
        "\u{1b}[31m",
        "\u{1b}[0m",
        "C:\\Users\\ExampleTester\\AppData\\Local\\BUNT",
        "c:/users/EXAMPLETESTER/x",
        "EXAMPLE-PC",
        "\\\\example-pc\\share",
        "EXAMPLE-DOMAIN\\ExampleTester",
        "someone@example.org",
        "exampletester@example.org",
        "FOLDER",
        "jxt_abcdefghijklmnop0123",
        "JXT_ABCDEFGHIJKLMNOP",
        "jxt_short",
        "jxt_fx_AAAAAAAAAAAAAAAA-_b",
        "https://example.org/a?token=abc123&x=1",
        "https://example.org/?access_token=abc",
        "https://a:b@example.org/",
        "TesterKey=secret",
        "\"password\": \"secret\"",
        "Authorization: Bearer secret",
        "X-BUNT-Tester: jxt_x",
        "api_key=1",
        "apikey = 2",
        "client-secret:3",
        "refresh_token=4",
        "mytoken=5",
        "shaderDirectory=C:\\x",
        "BUNT_MESH_COUNTS=exact",
        "BUNT_A=1.5;",
        "BUNT_B = -20",
        "BUNT_C=on;BUNT_D=C:\\private",
        "BUNT_E=1.123456789",
        "bunt_url=1",
        "BUNT_COOP_NAME=1",
        "BUNT_COOP_MODE=1",
        "BUNT_API_KEY=12345",
        "'BUNT_F'='auto'",
        "BUNT_G=\u{e9}\u{e9}",
        "XBUNT_H=secret",
        "BUNT_I=trace x",
        "BUNT_FOG_DEFAULT=title",
        "BUNT_FOG_DEFAULT=Card;BUNT_J=titles",
        "BUNT_COOP_NAME=title",
        "BUNT_RDNA4=tiles,probe,limit,mips,prebuild",
        "BUNT_RDNA4=DXC;BUNT_J=tiles,private",
        "BUNT_RDNA4=tiles,,mips",
        "BUNT_RDNA4=tiles, mips",
        "BUNT_RDNA4=tiles,mips,",
        "BUNT_X_TOKEN=tiles,mips",
        "BUNT_J=",
        "192.168.0.12",
        "10.0.0.1:27015",
        "1.2.3.4.5",
        "999.1.1.1",
        "fe80::1",
        "::1",
        "2001:db8::ff00:42:8329",
        "1:2:3:4:5:6:7:8",
        "20:54:34",
        "12:34:56:78",
        "[fe80::1]:80",
        "a::b::c",
        "deadbeef",
        "0x887A0006",
        "\u{4f60}\u{597d}",
        "\u{1f600}",
        "=",
        ":",
        ";",
        ",",
        "(",
        ")",
        "\"",
        "'",
        "\t",
        "\r",
        "\n",
        "\r\n",
        ".fe80::1",
        "_token=7",
        "-token=8",
    ];
    let mut dice = Dice(20_261_217);
    (0..count)
        .map(|_| {
            let mut line = String::new();
            for _ in 0..=dice.below(6) {
                line += dice.pick(PIECES).replace("FOLDER", folder).as_str();
                line += dice.pick(&[" ", " ", " ", ";", "", "/", "\n", ", "]);
            }
            line
        })
        .collect()
}

const STATES: &[&str] = &[
    "Error: no table of the pieces' functions for this build (pieces): streamed buffers cannot be bound",
    "Error: no table of the pieces' functions for this build (pieces): streamed buffers cannot be bound (build 0123456789ABCDEF)",
    "Error: no page near the image\r\n\r\nCaused by:\r\n    no memory (os error 1455)",
    "Error: no page near the image\r\n\r\nCaused by:\r\n    not that (os error 87)",
    "Error: BUNT requires D3D12 enhanced barriers (0x887A0004).",
    "Error: BUNT requires D3D12 enhanced barriers (0x887A0005).",
    "Error: BUNT could not initialize Direct3D 12 (0x887A0004).",
    "Error: BUNT could not initialize Direct3D 12 (0x887E0003).  ",
    "bunt: host GPU failure: no compatible hardware adapter selected; D3D12 returned a software adapter",
    "error: no replacement shaders: none of these folders exists",
    "Error: the replacement shaders' folder custom cannot be read: x",
    " Error: no replacement shaders: indented",
    "Error: precompile stalled during pipelines after 60s without progress",
    "Error: precompile incomplete after 7 driver or memory failures",
    "Error: precompile incomplete after 0 driver or memory failures",
    "warning: Error: precompile incomplete after 7 driver or memory failures",
    "Error: precompile incomplete after 12 driver or memory failures and more",
    "The configuration of the host exe is invalid. (0x887E0003)",
    "Error: no D3D12 device",
    "streamed memory: the host refused to commit pages of the arena len=0x730000 win32_error\u{1b}[0m=\u{1b}[0m1455 system_committed_bytes=3145728 system_commit_limit_bytes=4508876",
    "the host refused to commit pages of the arena; error=Windows (os error 1455)",
    "the host refused to commit pages of the arena; error=Windows (os error 1450)",
    "win32_error=1455",
    " memory allocation of 3998691 bytes failed",
    "memory allocation of 12 bytes failed badly",
    "bunt: unhandled exception",
    "title: suspending (quit)",
    "Error: creating C:\\Users\\someone\\bunt\\cache\\images\r\n\r\nCaused by:\r\n    Access is denied. (os error 5)",
    "error: creating D:/cache/pipelines: Access is denied. (os error 5)",
    "Error: creating D:\\cache\\shaders\nCaused by:\n    The system cannot find the path specified. (os error 3)",
    "Error: creating D:\\cache\\images\\0123ABCD\\storage: Access is denied. (os error 5)",
];

fn player() -> Names {
    Names {
        folder: FOLDER.to_owned(),
        ..names()
    }
}

#[test]
fn texts_are_made_safe_as_known() {
    let shield = Shield::new(&player());
    let all = lines(600, FOLDER).into_iter().map(|line| {
        let safe = json!({ "keys": secrets(&line), "all": shield.text(&line) });
        (format!("{line:?}"), safe)
    });
    testing::known_values("reports-safe", &[], all);
}

#[test]
fn the_end_of_an_engine_is_explained_as_known() {
    let mut states: Vec<(String, String)> = vec![];
    for (n, a) in STATES.iter().enumerate() {
        states.push(((*a).to_owned(), String::new()));
        // A few of the others with each.
        for b in STATES.iter().cycle().skip(n + 1).step_by(7).take(4) {
            states.push((format!("{a}\r\n{b}"), String::new()));
            states.push(((*a).to_owned(), format!("{b}\n")));
            let failed = " memory allocation of 3998691 bytes failed";
            states.push((format!("{a}\n{a}\nx {b}\n{failed}"), String::new()));
        }
    }
    let all = states.iter().map(|(tail, commit)| {
        let lines: Vec<_> = diagnosis(tail, commit, None)
            .iter()
            .map(Text::english)
            .collect();
        (format!("{tail:?} after {commit:?}"), lines.into())
    });
    testing::known_values("reports-diagnosis", &[], all);
}

#[test]
fn the_record_of_crashes_is_read_as_known() {
    let base = 1_797_000_000;
    let text: String = ["one", "", "bunt: two", "three", "four"]
        .iter()
        .enumerate()
        .map(|(i, line)| record(base + 100 * i as u64, 40 + i as u32 / 2, line))
        .collect();
    let mut all = vec![];
    for (name, text) in [
        ("cut", format!("cut record\r\n{text}")),
        ("empty", String::new()),
        ("none", "no record".to_owned()),
        ("lines", text.replace("\r\n", "\n")),
    ] {
        for started in [None, Some(0), Some(150), Some(900)] {
            for before in [None, Some(200), Some(301)] {
                for process in [None, Some(40), Some(41)] {
                    for made in [None, Some(at(200))] {
                        let session = session(started, before, process);
                        let found = json!({
                            "all": history(&text, &session, made),
                            "latest": latest(&text, &session, made),
                        });
                        let what = format!(
                            "{name}, started {started:?}, before {before:?}, process {process:?}, made {:?}",
                            made.map(|_| 200)
                        );
                        all.push((what, found));
                    }
                }
            }
        }
    }
    let words = [
        "prepare",
        "timeout",
        "offline",
        "http 500",
        "channel_error",
        "rate_limited",
    ];
    let results = words.map(|word| (word.to_owned(), Err(word.to_owned())));
    let results = results.into_iter().chain([
        ("again".to_owned(), Ok(false)),
        ("sent".to_owned(), Ok(true)),
    ]);
    all.extend(results.map(|(what, result)| {
        (
            format!("sending: {what}"),
            result_text(&result)[0].english().into(),
        )
    }));
    testing::known_values("reports-history", &[], all);
}

/// Secrets and what can make one of a value. They are put together with anything between them.
const SECRETS: &[&str] = &[
    "jxt_aaaaaaaaaaaaaaaa",
    "jxt_fx_bbbbbbbbbbbbbbbb",
    "jxt_",
    "-password=hunter2",
    "_TOKEN=abc123",
    "password: hunter3",
    "TesterKey=oldkeyvalue",
    "X-BUNT-Tester: oldkey4",
    "shaderDirectory=C:\\private5",
    "client_secret = value6",
    "BUNT_",
    "BUNT_API_KEY=value7",
    "BUNT_COOP_BIND\"=value8",
    "BUNT_SESSION_ID: value9",
    "BUNT_OWN=C:\\private10",
    "BUNT_A=1;",
    "BUNT_B = on",
    "=",
    "192.168.1.20",
    "10.0.0.113",
    ".127",
    "fe80::1",
    "2001:db8:1:2:3:4:5:6",
    "KioskTester",
    "KIOSK-PC",
    "KIOSK-FIRST",
];

/// Characters that end a word for one of .NET and Rust and not for the other, that are another case of an ASCII letter,
/// or digits and spaces outside ASCII.
const BETWEEN: &[&str] = &[
    "",
    "",
    "",
    "",
    " ",
    "\t",
    "\r",
    "\n",
    "_",
    "-",
    ".",
    ":",
    ";",
    "/",
    "\"",
    "x",
    "7",
    "%3D",
    "\u{20000}",
    "\u{903}",
    "\u{24b6}",
    "\u{212a}",
    "\u{17f}",
    "\u{130}",
    "\u{131}",
    "\u{e9}",
    "\u{b2}",
    "\u{200c}",
    "\u{200d}",
    "\u{301}",
    "\u{20dd}",
    "\u{a0}",
    "\u{2028}",
    "\u{85}",
    "\u{b}",
    "\u{663}",
    "\u{1d7d1}",
    "\u{10428}",
    "\u{feff}",
];

/// The same word with other letters that are the same without regard to case, also those outside ASCII.
fn disguised(word: &str, dice: &mut Dice) -> String {
    let mut other = |c: char| match (c.to_ascii_lowercase(), dice.below(24)) {
        ('k', 0..3) => '\u{212a}',
        ('s', 0..3) => '\u{17f}',
        ('i', 0..3) => '\u{130}',
        ('i', 3..6) => '\u{131}',
        ('1'..='9', 0) => '\u{663}',
        (_, 6) => c.to_ascii_uppercase(),
        (lower, 7) => lower,
        _ => c,
    };
    word.chars().map(&mut other).collect()
}

fn lines_with_secrets(count: usize) -> Vec<String> {
    let mut dice = Dice(20_261_224);
    let between = |dice: &mut Dice| match dice.below(4) {
        0 => char::from_u32(dice.below(0x3_0000) as u32).map_or_else(String::new, String::from),
        _ => dice.pick(BETWEEN).to_owned(),
    };
    let line = |_| {
        let mut line = between(&mut dice);
        for _ in 0..=dice.below(3) {
            let secret = dice.pick(SECRETS);
            line += &disguised(secret, &mut dice);
            line += &between(&mut dice);
        }
        line
    };
    (0..count).map(line).collect()
}

/// What may be left of `SECRETS`, whatever stands around them.
fn secret_left(safe: &str) -> Option<&'static str> {
    const VALUES: &[&str] = &[
        "aaaaaaaaaaaaaaaa",
        "bbbbbbbbbbbbbbbb",
        "KioskTester",
        "KIOSK-PC",
        "KIOSK-FIRST",
    ];
    VALUES.iter().find(|value| safe.contains(**value)).copied()
}

/// The logs of the version before an update are in a report as well.
#[test]
fn a_text_of_an_earlier_version_hides_its_secrets_too() {
    for (line, secret) in [
        ("BUNT_OWN=C:\\private10", "private10"),
        ("BUNT_COOP_PEER=10.0.0.7:4400", "4400"),
        ("x BUNT_DATA_DIR=D:\\Mara\\x", "Mara"),
        ("X-BUNT-Tester: oldkeyvalue", "oldkey"),
    ] {
        let former = bunt_names::was(line);
        assert!(former != line, "{line}");
        for text in [line, &former] {
            let safe = secrets(text);
            assert!(
                !safe.contains(secret) && safe.contains("<redacted>"),
                "{text}: {safe}"
            );
        }
        let simple = bunt_names::was("BUNT_VSYNC=0;BUNT_RT=auto");
        assert_eq!(secrets(&simple), simple);
    }
}

#[test]
fn what_hides_a_secret_keeps_doing_so() {
    let names = Names {
        user: "KioskTester".to_owned(),
        pc: "KIOSK-PC".to_owned(),
        folder: FOLDER.to_owned(),
        domain: "KIOSK-FIRST".to_owned(),
    };
    let shield = Shield::new(&names);
    let mut lines: Vec<String> = [
        "xjxt_aaaaaaaaaaaaaaaa-password=hunter2",
        "BUNT_jxt_aaaaaaaaaaaaaaaa_TOKEN=abc123",
        "\u{20000}192.168.1.20",
        "\u{20000}fe80::1",
        "\u{903}TesterKey=oldkeyvalue",
        "\u{24b6}password=hunter2",
        "\u{301}jxt_aaaaaaaaaaaaaaaa-192.168.1.20",
        "jxt_aaaaaaaaaaaaaaaa::1:2:3",
        "BUNT_x\u{24b6}shaderDirectory=1;private5",
        "BUNT_OWN=\u{1d7d1}\u{1d7d1}\u{1d7d1}\u{1d7d1}",
    ]
    .map(str::to_owned)
    .into();
    lines.extend(lines_with_secrets(6000));
    let all: Vec<_> = lines
        .iter()
        .map(|line| (format!("{line:?}"), shield.text(line)))
        .collect();
    let taken = all
        .iter()
        .zip(&lines)
        .filter(|((_, safe), line)| safe != *line)
        .count();
    assert!(taken > lines.len() / 2, "{taken}");
    // Keys and names in plain lines. An address beside a digit is none, and the other lines have letters that only look
    // the same: those are in the file.
    for ((_, safe), line) in all.iter().zip(&lines) {
        if line.is_ascii() {
            assert_eq!(secret_left(safe), None, "{line}\n{safe}");
        }
    }
    let some = all
        .into_iter()
        .take(400)
        .map(|(line, safe)| (line, safe.into()));
    testing::known_values("reports-secrets", &[], some);
}

#[test]
fn the_end_of_a_log_is_cut_as_known() {
    let shield = Shield::new(&player());
    let test = testing::ctx("tails");
    let startup = "2026-12-17T20:54:34.120Z  INFO bunt_engine::advisor: memory configuration dimms=2 configured_min_mts=Some(6000) firmware_max_at_min_mts=None\n\
        2026-12-17T20:54:34Z  INFO bunt_gpu::overlay::threads: host processor cpu=\"Example CPU 9\" logical_threads=Some(16)\n\
        2026-12-17T20:54:34Z  INFO bunt_gpu::overlay::threads: host GPU pcie_current=Gen4x16 pcie_max=unknown\n\
        2026-12-17T20:54:34Z  INFO bunt_gpu::overlay::drives: storage device role=\"decoded_cache\" same_disk_as_game=true\n\
        2026-12-17T20:54:34Z  INFO bunt_gpu::overlay::drives: storage device role=\"game\" info=bus=NVMe media_hint=SSD model=\"Example ExampleTester\" pcie_current=Gen4x4 temperature_c=40\n";
    let line = "2026 line \u{e9} \u{1f600} of ExampleTester at 10.0.0.1\n";
    let secret = format!("BUNT_TEST_TOKEN={}\n", "synthetic-secret ".repeat(2000));
    let files = [
        ("short", "a\nb".to_owned()),
        ("empty", String::new()),
        ("exact", "x".repeat(30_000)),
        (
            "lines",
            startup.to_owned() + &line.repeat(9000) + DEVICE_REMOVED,
        ),
        ("masked", secret.repeat(20) + "bunt: host abort"),
        ("one-line", "\u{1f600}y".repeat(150_000)),
        (
            "long-secret",
            format!("BUNT_TEST_TOKEN={}\nend", "s".repeat(180_000)),
        ),
        (
            "huge",
            startup.to_owned() + &line.repeat(60_000) + &"z".repeat(70_000) + "\nend",
        ),
    ];
    let mut all = vec![];
    for (name, text) in &files {
        let wide = |big: bool| -> Vec<u8> {
            let units = std::iter::once(0xfeff).chain(text.encode_utf16());
            units
                .flat_map(|u: u16| {
                    if big {
                        u.to_be_bytes()
                    } else {
                        u.to_le_bytes()
                    }
                })
                .collect()
        };
        let marked = [b"\xef\xbb\xbf", text.as_bytes()].concat();
        let kinds = [
            ("utf8", text.clone().into_bytes()),
            ("mark", marked),
            ("le", wide(false)),
            ("be", wide(true)),
        ];
        let paths = kinds.map(|(kind, bytes)| test.file(&format!("{name}-{kind}.log"), bytes));
        for limit in [5000, 30_000, 120_000] {
            for hardware in [false, true] {
                let cut = |path: &PathBuf| tail(path, limit, hardware, &shield).unwrap();
                let all_kinds = paths.each_ref().map(cut);
                let ours = &all_kinds[0];
                assert!(!ours.contains("synthetic-secret"));
                // The same text comes of each encoding. The cut is made in bytes, so a long one begins elsewhere.
                let chars = |text: &str, back: bool| -> String {
                    let count = if back {
                        text.chars().count().saturating_sub(120)
                    } else {
                        0
                    };
                    text.chars().skip(count).take(120).collect()
                };
                let about = all_kinds.each_ref().map(|text| {
                    json!({ "length": text.chars().count(), "first": chars(text, false), "last": chars(text, true) })
                });
                let what = format!(
                    "{name}, {limit}{}",
                    if hardware { ", with the PC" } else { "" }
                );
                match about.iter().all(|one| *one == about[0]) {
                    true => all.push((what, about[0].clone())),
                    false => all.extend(
                        ["utf8", "mark", "le", "be"]
                            .iter()
                            .zip(about)
                            .map(|(kind, one)| (format!("{what}, {kind}"), one)),
                    ),
                }
            }
        }
    }
    testing::known_values("reports-tails", &[], all);
}

#[test]
fn the_newest_thirty_starts_stay() {
    let make = |name: &str| {
        let test = testing::ctx(name);
        for i in 10..45 {
            for file in [
                "run-S.log",
                "run-S.log.err",
                "settings-S.txt",
                "launcher/launcher-S.bunt.ini",
            ] {
                if i % 7 != 0 || file != "run-S.log" {
                    test.file(
                        &format!(
                            "bunt/logs/{}",
                            file.replace('S', &format!("202612{i}-000000"))
                        ),
                        "x",
                    );
                }
            }
        }
        for file in [
            "run-old.log.err",
            "perf.txt",
            "Run-20200101-000000.log",
            "launcher/launcher-20200101-000000.bunt.ini.bak",
            "run-20200101-000000.log.err.zip",
        ] {
            test.file(&format!("bunt/logs/{file}"), "x");
        }
        test
    };
    let ours = make("old-ours");
    save::remove_old(&ours.install.logs(), 30);
    let mut left = vec![];
    for folder in [ours.install.logs(), ours.install.logs().join("launcher")] {
        let files = fs::read_dir(folder).unwrap().map(|file| file.unwrap());
        left.extend(
            files
                .filter(|f| f.path().is_file())
                .map(|f| f.file_name().into_string().unwrap()),
        );
    }
    left.sort();
    testing::known("reports-old", &left.join("\n"));
    assert!(left.len() > 110 && !left.iter().any(|name| name.contains("20261211")));
}
