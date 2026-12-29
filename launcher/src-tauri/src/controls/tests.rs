use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::*;
use crate::testing::{self, Test};

/// An install with this `bindings.ini` in its `bin`.
fn with_file(name: &str, content: &str) -> (Test, PathBuf) {
    let t = testing::ctx(name);
    let file = t.file("jaxe/bin/bindings.ini", content);
    (t, file)
}

fn run(t: &Test, action: &str, input: Value) -> Reply {
    super::action(&t.ctx, action, input)
}

fn text(file: &Path) -> String {
    fs::read_to_string(file).unwrap()
}

fn said(reply: &Reply) -> &str {
    match reply {
        Err(Refusal::Failed { lines }) => &lines[0].key,
        other => panic!("{other:?}"),
    }
}

fn keys(content: &str, control: &str) -> Vec<String> {
    file::read(content).keys[control]
        .iter()
        .map(|binding| keys::name(binding.vk))
        .collect()
}

/// The defaults of the engine's source, `DEFAULT_BINDINGS`.
fn engine_defaults() -> String {
    let source = keys::tests::engine();
    let from = "DEFAULT_BINDINGS: &str = \"\\\n";
    let rest = &source[source.find(from).unwrap() + from.len()..];
    rest[..rest.find("\";").unwrap()].to_owned()
}

#[test]
fn a_new_file_says_what_the_engine_and_the_release_have() {
    let ours = file::read(&fresh());
    assert!(ours.problems.is_empty());
    let release = concat!(env!("CARGO_MANIFEST_DIR"), "/../../bindings.ini");
    for theirs in [engine_defaults(), fs::read_to_string(release).unwrap()] {
        let theirs = file::read(&theirs);
        assert!(theirs.problems.is_empty(), "{:?}", theirs.problems);
        assert_eq!(theirs.keys, ours.keys);
        assert_eq!(theirs.mouse, ours.mouse);
    }
    // Every control has a line, but for the one older engines refuse.
    let lines = fresh()
        .lines()
        .filter(|line| !line.starts_with('#'))
        .count();
    assert_eq!(lines, schema().defaults.len() - 1);
    assert!(!fresh().contains("OnFootHold"));
}

/// The launcher and F10 wrote a line for every control, with `AircraftFire` among them until the engine dropped it.
#[test]
fn a_file_from_before_a_control_was_dropped_is_still_read_and_changed() {
    let gear = "AircraftGear = G\n";
    let fire = format!("{gear}AircraftFire = Mouse1, Space\n");
    let old = engine_defaults().replace(gear, &fire);
    assert!(old.contains(&fire));
    let read = file::read(&old);
    assert!(read.problems.is_empty(), "{:?}", read.problems);
    assert_eq!(read.keys, file::read(&engine_defaults()).keys);

    let (t, file) = with_file("controls-dropped", &old);
    run(&t, "look", Value::Null).unwrap();
    assert_eq!(t.facts()["controls"]["problems"], json!([]));
    run(&t, "keys", json!({ "Y": ["G"] })).unwrap();
    assert_eq!(text(&file), old.replace("Y = F\n", "Y = G\n"));
    assert_eq!(file::repaired(&old), old);

    // As in the engine, a wrong key on that line and any other unknown name are still wrong lines.
    for wrong in ["AircraftFire = Oops", "AircraftBrake = Space"] {
        assert_eq!(file::read(wrong).problems.len(), 1, "{wrong}");
    }
}

#[test]
fn a_change_touches_its_own_line_only() {
    let old = engine_defaults()
        .replace("Y = F\n", "  y=F # out of the car\n")
        .replace('\n', "\r\n");
    let (t, file) = with_file("controls-one", &old);
    run(&t, "keys", json!({ "Y": ["g", "Mouse5"] })).unwrap();
    assert_eq!(
        text(&file),
        old.replace("  y=F # out", "Y = G, Mouse5 # out")
    );
    run(&t, "keys", json!({ "Y": [] })).unwrap();
    assert_eq!(text(&file), old.replace("  y=F # out", "Y = none # out"));
    // Two at once, as when a key moves from one action to the other.
    run(&t, "keys", json!({ "Y": ["F"], "RB": [] })).unwrap();
    assert_eq!(
        text(&file),
        old.replace("  y=F # out", "Y = F # out")
            .replace("RB = Q", "RB = none")
    );
    assert_eq!(
        fs::read_dir(file.parent().unwrap()).unwrap().count(),
        1,
        "nothing else is left"
    );
}

#[test]
fn changing_a_key_and_back_drops_its_old_scan() {
    let (t, file) = with_file("controls-scan", "Camera = V\nY = M # jaxe-scan M:32\n");
    run(&t, "keys", json!({ "Y": ["N"] })).unwrap();
    let away = text(&file);
    run(&t, "keys", json!({ "Y": ["M"] })).unwrap();
    assert_eq!(text(&file), "Camera = V\nY = M\n");
    assert_eq!(away, "Camera = V\nY = N\n");
}

#[test]
fn both_french_positions_survive_replacement_and_reload() {
    let other = "Camera = V\r\n  A=Q # jaxe-scan Q:10\r\n";
    let (t, file) = with_file(
        "controls-positions",
        &format!("{other}Y = M # my M:32  \r\n"),
    );
    for id in ["M:32", "M:27", "M:32"] {
        run(&t, "keys", json!({ "Y": [id] })).unwrap();
        let expected = format!("{other}Y = M # jaxe-scan {id} # my M:32  \r\n");
        assert_eq!(text(&file), expected);
        run(&t, "look", Value::Null).unwrap();
        assert_eq!(t.facts()["controls"]["keys"]["Y"], json!([id]));
        assert_eq!(text(&file), expected);
    }
    run(&t, "keys", json!({ "Y": ["M"] })).unwrap();
    assert_eq!(text(&file), format!("{other}Y = M # my M:32  \r\n"));
}

#[test]
fn opposite_positions_can_be_swapped_between_actions() {
    let (t, file) = with_file("controls-swap-positions", "Camera = V\nY = H\nX = J\n");
    for (y, x) in [("M:27", "M:32"), ("M:32", "M:27")] {
        run(&t, "keys", json!({ "Y": [y], "X": [x] })).unwrap();
        let expected = format!("Camera = V\nY = M # jaxe-scan {y}\nX = M # jaxe-scan {x}\n");
        assert_eq!(text(&file), expected);
        run(&t, "look", Value::Null).unwrap();
        let saved = &t.facts()["controls"]["keys"];
        assert_eq!(saved["Y"], json!([y]));
        assert_eq!(saved["X"], json!([x]));
    }
    run(&t, "reset", Value::Null).unwrap();
    assert!(!text(&file).contains("jaxe-scan"));
}

#[test]
fn editing_one_slot_keeps_the_other_positions_and_realigns_the_tags() {
    let old = "Camera = V\nY = H, M, N # jaxe-scan h:23 M:27 X:2D\n";
    let (t, file) = with_file("controls-slots", old);
    run(&t, "look", Value::Null).unwrap();
    let keys = || t.facts()["controls"]["keys"]["Y"].clone();
    assert_eq!(keys(), json!(["H:23", "M:27", "N"]));
    assert_eq!(
        run(&t, "keys", json!({ "X": ["H:23"] })),
        Err(Refusal::Unknown)
    );
    assert_eq!(text(&file), old);
    let both = json!(["H:23", "M:27", "N", "M:32"]);
    run(&t, "keys", json!({ "Y": both })).unwrap();
    assert_eq!(keys(), both);
    assert_eq!(
        text(&file),
        "Camera = V\nY = H, M, N, M # jaxe-scan H:23 M:27 - M:32\n"
    );
    run(&t, "keys", json!({ "Y": ["N", "M:32"] })).unwrap();
    assert_eq!(text(&file), "Camera = V\nY = N, M # jaxe-scan - M:32\n");
    run(&t, "keys", json!({ "Y": ["F"] })).unwrap();
    assert_eq!(text(&file), "Camera = V\nY = F\n");
}

#[test]
fn a_change_keeps_the_other_scans_and_the_players_words() {
    let other = "Camera = V\r\n  x=M # jaxe-scan M:27  \n";
    let note = "  sortie\tdu  véhicule - #2  1:30  ";
    let old = format!("{other}Y = M, Space, N#\tjaxe-scan  m:32\t- 0x4e:e01a{note}\r\n");
    let (t, file) = with_file("controls-scan-note", &old);
    run(&t, "keys", json!({ "Y": ["H"] })).unwrap();
    assert_eq!(text(&file), format!("{other}Y = H #{note}\r\n"));

    // A word in place of a tag does not stop the engine reading the next one.
    let mixed = "Y = Q, M # jaxe-scan note M:+0032\tfor me";
    assert_eq!(file::with(mixed, "Y", Some("N")), "Y = N # note\tfor me");
    let punctuation = "Y = 0xBA#jaxe-scan 0xba:E0FE";
    assert_eq!(file::with(punctuation, "Y", Some("M")), "Y = M");
}

#[test]
fn comments_the_engine_ignores_stay_as_written() {
    for comment in [
        "#",
        "#  my jaxe-scan note  ",
        "# mine # jaxe-scan M:32",
        "# JAXE-SCAN M:32",
        "# jaxe-scan\tM:32",
        "# jaxe-scan note",
        "# jaxe-scan M:0 M:ff M:e000 M:e0ff M:32, unknown:32",
    ] {
        let old = format!("Y = M {comment}");
        assert_eq!(file::with(&old, "Y", Some("N")), format!("Y = N {comment}"));
    }
    let mouse = "Enabled = on # jaxe-scan M:32";
    assert_eq!(
        file::with(mouse, "Enabled", Some("off")),
        "Enabled = off # jaxe-scan M:32"
    );
}

#[test]
fn removing_and_resetting_keys_clear_their_scans() {
    let old = "Camera = V\nY = M # jaxe-scan M:32\nX = H # jaxe-scan R:13 X:2D\nOnFootHold = P # jaxe-scan P:19\n";
    let (t, file) = with_file("controls-scan-clear", old);
    run(&t, "keys", json!({ "Y": [], "OnFootHold": [] })).unwrap();
    assert_eq!(
        text(&file),
        "Camera = V\nY = none\nX = H # jaxe-scan R:13 X:2D\n"
    );
    // Resetting one row sends its default keys.
    run(&t, "keys", json!({ "X": ["R", "X"] })).unwrap();
    assert_eq!(text(&file), "Camera = V\nY = none\nX = R, X\n");
}

#[test]
fn the_editor_reads_only_key_names_before_the_first_hash() {
    let tagged = "Y = M, N# jaxe-scan M:27 X:2d # Z, Tab";
    assert_eq!(keys(tagged, "Y"), ["M", "N"]);
    for comment in ["M:00", "M:ff", "M:e0ff", "M:32,", "N:27", "- M:32"] {
        let line = format!("Y = M # jaxe-scan {comment}");
        assert_eq!(file::read(&line).keys["Y"], [Binding::plain(b'M')]);
    }
    let nested = "Y = M # jaxe-scan M:27 # jaxe-scan M:32";
    let plain = file::with(nested, "Y", Some("M"));
    assert_eq!(file::read(&plain).keys["Y"], [Binding::plain(b'M')]);
}

#[test]
fn an_optional_control_comes_and_goes_with_its_line() {
    let (t, file) = with_file("controls-optional", &engine_defaults());
    run(&t, "keys", json!({ "OnFootHold": ["P"] })).unwrap();
    assert_eq!(text(&file), engine_defaults() + "OnFootHold = P\n");
    run(&t, "keys", json!({ "OnFootHold": [] })).unwrap();
    assert_eq!(text(&file), engine_defaults());
}

/// What the engine makes of a file from before some controls: its own tests in `mnk.rs` have the same cases.
#[test]
fn an_old_file_is_read_as_the_engine_reads_it() {
    let old = "View = V\nLS = Shift, Ctrl, H\nB = R, Backspace\nX = X\nA = U\n";
    assert_eq!(keys(old, "Camera"), ["V"]);
    assert_eq!(keys(old, "View"), ["M"]);
    assert_eq!(keys(old, "LS"), ["Shift", "H"]);
    assert_eq!(keys(old, "B"), ["Ctrl", "Backspace"]);
    assert_eq!(keys(old, "X"), ["R", "X"]);
    assert_eq!(keys(old, "Handbrake"), ["Space"]);
    assert_eq!(keys(old, "LightLT"), [""; 0], "U is taken");
    assert_eq!(keys(old, "LightRT"), ["O"]);
    assert_eq!(keys(old, "AircraftPitchUp"), ["Num5"]);
    assert_eq!(keys(old, "MoveUp"), [""; 0], "no line, no key");
    // A file with a Camera is not an old one.
    assert_eq!(keys("Camera = none\nView = V\nLS = Ctrl", "View"), ["V"]);
    assert_eq!(keys("Camera = none\nView = V\nLS = Ctrl", "LS"), ["Ctrl"]);
}

#[test]
fn migrating_old_keys_keeps_the_engines_order_and_scans() {
    // The engine changes the action in place, even when its lines are interleaved.
    let old = "X = P\nB = Esc, R # jaxe-scan - R:13\nLS = Ctrl\nB = G\nX = U\n";
    let (t, file) = with_file("controls-old-order", old);
    let check = || {
        let facts = t.facts();
        let keys = &facts["controls"]["keys"];
        assert_eq!(keys["B"], json!(["Esc", "Ctrl", "G"]));
        assert_eq!(keys["X"], json!(["P", "R:13", "U"]));
    };
    run(&t, "look", Value::Null).unwrap();
    check();
    run(&t, "keys", json!({ "Y": ["F"] })).unwrap();
    run(&t, "look", Value::Null).unwrap();
    check();
    assert!(text(&file).contains("X = P, R, U # jaxe-scan - R:13 -"));
    // A Camera entry at the end disables the migration too.
    let modern = format!("{old}Camera = none\n");
    assert_eq!(keys(&modern, "LS"), ["Ctrl"]);
    assert_eq!(keys(&modern, "B"), ["Esc", "R", "G"]);
    assert_eq!(keys(&modern, "X"), ["P", "U"]);
}

#[test]
fn a_change_to_an_old_file_changes_no_other_control() {
    let old = "View = V\nLS = Shift, Ctrl\nB = R\nA = U\n  y=M # jaxe-scan M:27\n";
    let before = file::read(old).keys;
    // V for the map would be moved to M again without a line for the camera, and without U on A, Light LT would get it.
    let changes = file::Keys::from([
        ("View", vec![Binding::plain(b'V')]),
        ("A", vec![Binding::plain(32)]),
    ]);
    let new = file::with_changes(old, &changes);
    assert!(new.contains("  y=M # jaxe-scan M:27\n"));
    let after = file::read(&new).keys;
    for (name, own) in &before {
        assert_eq!(
            &after[name],
            changes.get(name).unwrap_or(own),
            "{name}\n{new}"
        );
    }
    assert_eq!(file::with_changes(&new, &changes), new);
}

#[test]
fn lines_that_belong_together_become_one() {
    let two = "Camera = V\nA = Space # jump\nMenu = Esc\nA = Enter\n";
    assert_eq!(keys(two, "A"), ["Space", "Enter"]);
    let new = file::with(two, "A", Some("E"));
    assert_eq!(new, "Camera = V\nA = E # jump\nMenu = Esc\n");
    let noted = "A = Space\nA = Enter # my pedal\n";
    assert_eq!(file::with(noted, "A", Some("E")), "A = E\n# my pedal\n");
    let tagged = "A = M # jaxe-scan M:32\nA = N # jaxe-scan N:31 my pedal\n";
    assert_eq!(file::with(tagged, "A", Some("E")), "A = E\n# my pedal\n");
}

#[test]
fn a_change_keeps_the_ends_of_all_other_lines() {
    let mixed = "# one\r\nCamera = V\nA = P\r\nB = C";
    assert_eq!(
        file::with(mixed, "A", Some("E")),
        "# one\r\nCamera = V\nA = E\r\nB = C"
    );
    assert_eq!(
        file::with(mixed, "X", Some("E")),
        format!("{mixed}\r\nX = E\r\n")
    );
}

/// The engine's own test for this in `mnk.rs` has the same files.
#[test]
fn a_wrong_line_costs_only_itself() {
    let bad = "Camera = V\nMoveUp = Ww\nA = Spcae, P\nB = Oops\nB = C\nMoveDown = none\nOnFootHold = Oops\n";
    let read = file::read(bad);
    let lines: Vec<_> = read.problems.iter().map(|(line, _)| *line).collect();
    assert_eq!(lines, [2, 3, 4, 7]);
    assert_eq!(keys(bad, "MoveUp"), ["W"], "its first key");
    assert_eq!(keys(bad, "A"), ["P"], "the part that is right");
    assert_eq!(keys(bad, "B"), ["C"], "it has another line");
    assert_eq!(keys(bad, "MoveDown"), [""; 0], "as the player wants");
    assert_eq!(keys(bad, "OnFootHold"), [""; 0]);
    assert_eq!(keys(bad, "Y"), [""; 0], "no line, no key");
    // Nothing says which control a line without a name or with a wrong one meant.
    let first = file::read(&engine_defaults()).keys;
    for bad in ["MoveUp W", "MovUp = W", "junk", "InvertY = maybe"] {
        let file = format!("Camera = V\n{bad}\nA = Space\nMoveDown = none\n");
        let read = file::read(&file);
        assert_eq!(read.problems, [(2, bad.to_owned())]);
        for (control, own) in read.keys {
            match control {
                "A" => assert_eq!(own, [Binding::plain(32)], "{bad}"),
                "MoveDown" => assert!(own.is_empty(), "{bad}"),
                _ => assert_eq!(own, first[control], "{bad}: {control}"),
            }
        }
    }
}

#[test]
fn a_repair_changes_no_key_of_the_game() {
    for bad in [
        "Camera = V\nMoveUp = Ww\nA = Spcae, P\nB = Oops, D\nB = C\nMoveDown = none\nOnFootHold = Oops\nNew = 1",
        "Camera = V\nA = P\nMoveDown = none\nMovUp = W\n",
        "Focus = Oops\nFocus = Ups\nView = V, Oops\nLS = Ctrl\njunk\n",
        "InvertY = maybe\r\nCamera = V\r\n",
    ] {
        let new = file::repaired(bad);
        let after = file::read(&new);
        assert!(after.problems.is_empty(), "{new}");
        assert_eq!(after.keys, file::read(bad).keys, "{new}");
        assert_eq!(file::repaired(&new), new);
        for line in bad.lines() {
            assert!(new.contains(line), "{line}: {new}");
        }
    }
}

#[test]
fn a_repair_keeps_the_exact_positions_the_game_used() {
    let bad = "Camera = V\nY = M, Oops # jaxe-scan M:32\nX = N # jaxe-scan N:31\n";
    let (t, file) = with_file("controls-scan-repair", bad);
    run(&t, "look", Value::Null).unwrap();
    assert_eq!(t.facts()["controls"]["keys"]["Y"], json!(["M:32"]));
    run(&t, "repair", Value::Null).unwrap();
    assert_eq!(
        text(&file),
        "Camera = V\n# Y = M, Oops # jaxe-scan M:32\nY = M # jaxe-scan M:32\nX = N # jaxe-scan N:31\n"
    );
}

#[test]
fn what_a_new_pad_ini_would_lose_is_seen() {
    let written = Pad::default().write();
    for own in [
        "",
        &written,
        "VIBRATION = 80%\nA = b\nb = a\nlayout = Xbox\n",
    ] {
        assert!(!pad::has_more(own), "{own}");
    }
    for own in [
        "# mine",
        "vibration = 0 ; my note",
        "a = b # mine",
        "layout = steam",
        "new = 1",
        "note",
        "a = b",
    ] {
        assert!(pad::has_more(&format!("{written}{own}\n")), "{own}");
    }
}

fn copies(file: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(file.parent().unwrap()).unwrap();
    let all = all.map(|entry| entry.unwrap().path());
    all.filter(|path| path != file).collect()
}

#[test]
fn a_file_the_game_reads_in_another_encoding_can_be_changed() {
    let marked = format!("\u{feff}{}", engine_defaults());
    let (t, file) = with_file("controls-mark", &marked);
    refresh(&t.ctx);
    let fact = &t.facts()["controls"];
    assert_eq!(
        (&fact["encoding"], &fact["problems"]),
        (&json!(false), &json!([]))
    );
    run(&t, "keys", json!({ "A": ["P"] })).unwrap();
    let new = engine_defaults().replace("A = Space, Enter\n", "A = P\n");
    assert_eq!(text(&file), new);
    assert_eq!(copies(&file), [PathBuf::new(); 0]);

    // An old editor's umlaut in a comment. It is only guessed at, so the player's bytes stay in a copy.
    let old = [b"# f\xfcr mich\n", engine_defaults().as_bytes()].concat();
    fs::write(&file, &old).unwrap();
    refresh(&t.ctx);
    assert_eq!(t.facts()["controls"]["problems"], json!([]));
    run(&t, "keys", json!({ "A": ["P"] })).unwrap();
    assert!(text(&file).ends_with(&new));
    let [copy] = &copies(&file)[..] else {
        panic!("one copy")
    };
    assert_eq!(fs::read(copy).unwrap(), old);
}

#[test]
fn a_file_the_game_cannot_read_at_all_is_only_changed_after_its_repair() {
    let (t, file) = with_file("controls-utf16", "");
    let wide = |text: &str| -> Vec<u8> {
        let units = "\u{feff}"
            .encode_utf16()
            .chain(text.encode_utf16())
            .collect::<Vec<_>>();
        units.into_iter().flat_map(u16::to_le_bytes).collect()
    };
    let old = wide(&engine_defaults());
    fs::write(&file, &old).unwrap();
    refresh(&t.ctx);
    assert_eq!(t.facts()["controls"]["encoding"], true);
    let change = json!({ "A": ["P"] });
    assert_eq!(
        said(&run(&t, "keys", change.clone())),
        "controls.repairFirst"
    );
    assert_eq!(fs::read(&file).unwrap(), old);
    run(&t, "repair", Value::Null).unwrap();
    assert_eq!(text(&file), engine_defaults());
    assert_eq!(copies(&file).len(), 1);
    run(&t, "keys", change).unwrap();
}

#[test]
fn keys_the_file_has_already_do_not_stop_a_change() {
    let own = "Camera = V\nMoveUp = W, WheelUp\nA = 1, 2, 3, 4, 5, 6, 7, 8\n";
    let (t, file) = with_file("controls-kept", own);
    run(&t, "keys", json!({ "MoveUp": ["WheelUp"] })).unwrap();
    assert_eq!(keys(&text(&file), "MoveUp"), ["WheelUp"]);
    run(
        &t,
        "keys",
        json!({ "A": ["1", "2", "3", "4", "5", "6", "7"] }),
    )
    .unwrap();
    assert_eq!(keys(&text(&file), "A").len(), 7);
    let more = json!({ "MoveUp": ["WheelUp", "WheelDown"] });
    assert_eq!(run(&t, "keys", more), Err(Refusal::Unknown));
}

#[test]
fn a_file_with_wrong_lines_can_be_changed_and_repaired() {
    let bad = "# mine\r\nCamera = V\r\nA = Spcae\r\nJump\r\nB = Ctrl\r\nInvertY = maybe\r\n";
    let (t, file) = with_file("controls-bad", bad);
    refresh(&t.ctx);
    let fact = t.facts()["controls"].clone();
    assert_eq!(
        fact["problems"],
        json!([{ "line": 3, "text": "A = Spcae" }, { "line": 4, "text": "Jump" }, { "line": 6, "text": "InvertY = maybe" }])
    );
    assert_eq!(fact["keys"]["A"], json!(["Space", "Enter"]));
    assert_eq!(fact["keys"]["MoveUp"], json!(["W"]));
    run(&t, "keys", json!({ "B": ["C"] })).unwrap();
    let new = bad.replace("B = Ctrl", "B = C");
    assert_eq!(text(&file), new, "the other lines are the player's");
    // The keys do not go with the wrong lines they hang on.
    run(&t, "mouse", json!({ "invertY": true })).unwrap();
    run(&t, "keys", json!({ "A": ["P"] })).unwrap();
    assert_eq!(
        text(&file),
        new.replace("maybe", "on").replace("A = Spcae", "A = P")
    );
    let before = t.facts()["controls"]["keys"].clone();
    assert_eq!(before["MoveUp"], json!(["W"]));
    assert_eq!(copies(&file), [PathBuf::new(); 0]);

    let old = text(&file);
    run(&t, "repair", Value::Null).unwrap();
    assert!(text(&file).starts_with(
        "# mine\r\nCamera = V\r\nA = P\r\n# Jump\r\nB = C\r\nInvertY = on\r\nMoveUp = W\r\n"
    ));
    let fact = t.facts()["controls"].clone();
    assert_eq!((&fact["problems"], &fact["keys"]), (&json!([]), &before));
    assert_eq!(
        copies(&file)
            .iter()
            .map(|copy| text(copy))
            .collect::<Vec<_>>(),
        [old]
    );
}

#[test]
fn a_setting_that_replaces_the_last_wrong_line_takes_no_key_away() {
    let old = "InvertY = maybe\nCamera = V\n";
    let new = file::with_settings(old, &[("InvertY", "on".to_owned())]);
    let after = file::read(&new);
    assert!(after.problems.is_empty() && after.mouse.invert_y);
    assert_eq!(after.keys, file::read(old).keys);
    assert_eq!(keys(&new, "MoveUp"), ["W"]);
}

#[test]
fn a_reset_keeps_the_mouse_and_the_comments_and_a_copy() {
    let (t, file) = with_file(
        "controls-reset",
        "# mine\nInvertY = on\nA = P\nCamera = none\nY = N # jaxe-scan F:21\nNew = 1\n",
    );
    run(&t, "reset", Value::Null).unwrap();
    let new = file::read(&text(&file));
    assert_eq!(new.keys, file::read(&fresh()).keys);
    assert!(new.mouse.invert_y && new.problems.is_empty());
    assert!(text(&file).starts_with("# mine\nInvertY = on\nA = Space, Enter\n"));
    assert!(text(&file).contains("\nY = F\n"));
    assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 2);
}

#[test]
fn the_settings_of_the_mouse_are_checked_and_written() {
    let (t, file) = with_file("controls-mouse", &engine_defaults());
    let input = json!({ "sensitivity": 0.003, "invertY": true, "autoCenter": "off", "menuMouse": false, "enabled": false });
    run(&t, "mouse", input).unwrap();
    let mouse = file::read(&text(&file)).mouse;
    let wanted = file::Mouse {
        enabled: false,
        sensitivity: 0.003,
        invert_y: true,
        auto_center: "off",
        menu_mouse: false,
    };
    assert_eq!(mouse, wanted);
    for wrong in [
        json!({ "sensitivity": 1.0 }),
        json!({ "sensitivity": 0 }),
        json!({ "autoCenter": "maybe" }),
        json!({ "path": "x" }),
    ] {
        assert_eq!(run(&t, "mouse", wrong), Err(Refusal::Unknown));
    }
}

#[test]
fn the_window_can_only_name_controls_and_keys_that_fit() {
    let (t, file) = with_file("controls-checked", &engine_defaults());
    for wrong in [
        json!({}),
        json!({ "Jump": ["A"] }),
        json!({ "A": ["Space\nB = X"] }),
        json!({ "Y": ["M # jaxe-scan M:32"] }),
        json!({ "Y": ["M:31"] }),
        json!({ "Y": ["N:27"] }),
        json!({ "Y": ["M:27\nX = G"] }),
        json!({ "A": ["none"] }),
        json!({ "MoveUp": ["WheelUp"] }),
        json!({ "RT": ["F10"] }),
        json!({ "A": ["1", "2", "3", "4", "5", "6", "7"] }),
        json!({ "Enabled": ["A"] }),
    ] {
        assert_eq!(
            run(&t, "keys", wrong.clone()),
            Err(Refusal::Unknown),
            "{wrong}"
        );
    }
    assert_eq!(text(&file), engine_defaults());
    let mouse =
        json!({ "MoveUp": ["Mouse5"], "LookLeft": ["Mouse4"], "Camera": ["WheelUp", "Mouse3"] });
    run(&t, "keys", mouse).unwrap();
    assert_eq!(keys(&text(&file), "MoveUp"), ["Mouse5"]);
    assert_eq!(keys(&text(&file), "Camera"), ["WheelUp", "Mouse3"]);
    fs::write(&file, engine_defaults()).unwrap();
    // The same key twice is one.
    run(&t, "keys", json!({ "rt": ["Mouse1", "mouse1"] })).unwrap();
    assert_eq!(text(&file), engine_defaults());
}

#[test]
fn nothing_is_written_while_the_game_runs() {
    let (t, file) = with_file("controls-running", &engine_defaults());
    shaders::tests::IDLE.set(Some(false));
    for (action, input) in [
        ("keys", json!({ "A": ["P"] })),
        ("mouse", json!({ "enabled": false })),
        ("repair", Value::Null),
        ("reset", Value::Null),
        ("pad", json!({ "reset": true })),
    ] {
        assert_eq!(
            said(&run(&t, action, input)),
            "controls.running",
            "{action}"
        );
    }
    assert_eq!(text(&file), engine_defaults());
}

#[test]
fn the_file_is_where_the_engine_looks_for_it() {
    let t = testing::ctx("controls-where");
    let shared = t.dir().join("local/jaxe/bindings.ini");
    assert_eq!(bindings(&t), shared);
    run(&t, "keys", json!({ "A": ["P"] })).unwrap();
    assert_eq!(keys(&text(&shared), "A"), ["P"]);
    assert_eq!(keys(&text(&shared), "MoveUp"), ["W"]);
    let beside = t.file("jaxe/bin/bindings.ini", "");
    assert_eq!(bindings(&t), beside);
    let own = t.dir().join("own keys.ini");
    t.change(&[("Extra", &format!("jaxe_mnk_bindings={}", own.display()))])
        .unwrap();
    assert_eq!(bindings(&t), own);
}

fn with_game(name: &str) -> (Test, PathBuf) {
    let t = testing::ctx(name);
    let config = "<Executable Name=\"Game.exe\"/><TitleId>AB12</TitleId>";
    t.file("game/MicrosoftGame.Config", config);
    let game = t.dir().join("game");
    t.change(&[("GameDir", game.to_str().unwrap())]).unwrap();
    let file = t.dir().join("local/jaxe/data/AB12/pad.ini");
    (t, file)
}

#[test]
fn a_swap_on_the_controller_loses_no_button() {
    let mut pad = Pad::default();
    pad.swap("a", "b").unwrap();
    pad.swap("x", "a").unwrap();
    // The game's A from B, its X from A, and its B from X.
    assert_eq!(pad.buttons[..4], ["b", "x", "a", "y"]);
    assert_eq!(Pad::read(&pad.write()), pad);
    assert!(pad.swap("a", "start").is_none());
    let mut sorted = pad.buttons.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 14);
}

#[test]
fn a_controllers_file_is_read_as_the_engine_reads_it() {
    let pad = Pad::read(
        "; note\nLayout = PlayStation\nvibration = 250%\ndead_zone=12\nA = B\nb = a\nstart = a\n",
    );
    assert_eq!(
        (pad.layout, pad.vibration, pad.dead_zone),
        ("playstation", 200, 12)
    );
    assert_eq!(pad.buttons[..3], ["b", "a", "x"]);
    // Two of the game's buttons from one: none is swapped.
    assert_eq!(Pad::read("a = b\n").buttons, Pad::default().buttons);
    assert_eq!(Pad::read(""), Pad::default());
}

#[test]
fn the_controller_is_changed_in_the_file_of_the_selected_game() {
    let none = testing::ctx("controls-no-game");
    refresh(&none.ctx);
    assert_eq!(none.facts()["controls"]["pad"], Value::Null);
    assert_eq!(
        run(&none, "pad", json!({ "vibration": 50 })),
        Err(Refusal::Unknown)
    );

    let (t, file) = with_game("controls-pad");
    run(
        &t,
        "pad",
        json!({ "swap": ["a", "b"], "vibration": 150, "layout": "xbox" }),
    )
    .unwrap();
    let pad = Pad::read(&text(&file));
    assert_eq!((pad.layout, pad.vibration, pad.dead_zone), ("xbox", 150, 0));
    assert_eq!(pad.buttons[..2], ["b", "a"]);
    assert_eq!(t.facts()["controls"]["pad"]["buttons"][0], "b");
    let before = text(&file);
    for wrong in [
        json!({ "deadZone": 31 }),
        json!({ "vibration": 201 }),
        json!({ "layout": "x" }),
        json!({ "swap": ["a", "z"] }),
    ] {
        assert_eq!(run(&t, "pad", wrong), Err(Refusal::Unknown));
    }
    assert_eq!(text(&file), before);
    let files = || fs::read_dir(file.parent().unwrap()).unwrap().count();
    assert_eq!(files(), 1, "the game's own file needs no copy");
    run(&t, "pad", json!({ "reset": true })).unwrap();
    assert_eq!(Pad::read(&text(&file)), Pad::default());
    assert_eq!(files(), 2);
}

#[test]
fn a_controllers_file_the_game_does_not_read_shows_what_the_game_has() {
    let (t, file) = with_game("controls-pad-read");
    let shown = |bytes: &[u8]| {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, bytes).unwrap();
        refresh(&t.ctx);
        t.facts()["controls"]["pad"]["vibration"].clone()
    };
    assert_eq!(shown(b"vibration = 0\n"), 0);
    // The mark belongs to the first name for the engine, and without UTF-8 it reads nothing.
    assert_eq!(shown(b"\xef\xbb\xbfvibration = 0\n"), 100);
    assert_eq!(shown(b"; f\xfcr mich\nvibration = 0\n"), 100);
    // What the player wrote into it is kept in a copy, once.
    for percent in [50, 75] {
        run(&t, "pad", json!({ "vibration": percent })).unwrap();
        let all = fs::read_dir(file.parent().unwrap()).unwrap().count();
        assert_eq!(all, 2, "{percent}");
    }
}

/// The words, limits and buttons of the engine's `padcfg.rs`.
#[test]
fn the_limits_are_the_engines() {
    let path = "../../crates/jaxe-hle/src/modules/gameinput/padcfg.rs";
    let source = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap();
    assert!(source.contains(&format!("LAYOUTS: [&str; 3] = {:?};", pad::LAYOUTS)));
    assert!(source.contains(&format!("percent.min({})", pad::STRONGEST)));
    assert!(source.contains(&format!("percent.min({})", pad::WIDEST)));
    let mnk = keys::tests::engine();
    assert!(mnk.contains(&format!(
        "MIN_NATIVE_SENS: f32 = {:?};",
        file::SENSITIVITY.start()
    )));
    assert!(mnk.contains(&format!(
        "MAX_NATIVE_SENS: f32 = {:?};",
        file::SENSITIVITY.end()
    )));
}
