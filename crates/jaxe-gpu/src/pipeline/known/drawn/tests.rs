use super::*;
use crate::pipeline::{created, make};
use std::sync::Arc;

/// What is read with `2` besides: keys too, none twice, and compute pipelines among them.
#[test]
fn the_other_list_is_keys_and_has_compute_pipelines() {
    let more: HashSet<_> = MORE.lines().collect();
    assert_eq!((more.len(), MORE.lines().count()), (2777, 2777));
    assert!(more.iter().all(|key| key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit())));
    assert!(KEYS.lines().all(|key| !more.contains(key)));
    // By the hashes of programs that we have a replacement for.
    let compute = |hash: &str| make::key_of(std::iter::once(("compute", hash)), None);
    for hash in ["191ecaed66eea3b1", "6d7fe7745ab9c6d8", "c07823591d4c66c0"] {
        assert!(more.contains(compute(hash).as_str()), "{hash}");
    }
}

#[test]
fn the_list_is_keys_and_nothing_else() {
    let keys: Vec<_> = KEYS.lines().collect();
    assert_eq!(keys.len(), 4700);
    for key in &keys {
        assert!(
            key.len() == 32 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "{key}"
        );
    }
    assert_eq!(keys.iter().collect::<HashSet<_>>().len(), 4700, "each once");
    // The keys are made as ours are: 250 of the shipped descriptions have theirs here.
    let described = crate::pipeline::known::keys();
    assert_eq!(
        keys.iter().filter(|key| described.contains(**key)).count(),
        250
    );
}

/// The order in which the workers take what the title creates at its first start, by the
/// real way in. `drawn`: this PC has drawn something before.
#[test]
fn a_new_folder_makes_the_known_ones_first_and_nothing_else_changes() {
    use crate::host::test_card::apart_with;
    const SWITCH: &str = "JAXE_KNOWN_DRAWN_FIRST";
    const DRAWN: &str = "JAXE_TEST_DRAWN_HERE";
    // (No `||`: each case is a process of its own.)
    let cases = [("0", "0"), ("1", "0"), ("1", "1"), ("2", "0"), ("2", "1")];
    if cases.map(|(on, drawn)| {
        apart_with(&[(SWITCH, on), (DRAWN, drawn), ("JAXE_PRELOAD_THREADS", "1")])
    }) == [true; 5]
    {
        return;
    }
    let is = |name: &str, value: &str| std::env::var(name).unwrap() == value;
    let first = !is(SWITCH, "0") && !is(DRAWN, "1");
    // One that no PC is known to dispatch.
    let light_last = is(SWITCH, "2");
    let dir = std::env::temp_dir().join(format!("jaxe-known-drawn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    if is(DRAWN, "1") {
        std::fs::write(dir.join("drawn-pipelines.txt"), "ab".repeat(16) + "\n").unwrap();
    }
    crate::pipeline::use_pipeline_cache(dir.clone());
    let one = |stage: &'static str, name: &str| {
        make::Pending::new(vec![crate::pipeline::shader(stage, name.as_bytes())], None)
    };
    let title = [
        ("pixel", "menu 1"),
        ("pixel", "known 1"),
        ("pixel", "menu 2"),
        ("mesh", "known 2"),
        ("compute", "light"),
    ];
    let key = |name: &str| {
        let &(stage, name) = title.iter().find(|c| c.1 == name).unwrap();
        one(stage, name).key().to_owned()
    };
    let faded = make::quad_key(&key("known 2"));
    // One of them is no pipeline of the title.
    IN_PLACE
        .set(
            [
                key("known 1"),
                key("known 2"),
                faded.clone(),
                "0".repeat(32),
            ]
            .join("\n"),
        )
        .unwrap();

    let order = make::order_of_work(title.map(|(stage, name)| one(stage, name)));
    let mut names: std::collections::HashMap<_, _> =
        title.iter().map(|c| (key(c.1), c.1)).collect();
    names.insert(faded.clone(), "known 2 faded");
    let order: Vec<_> = order.iter().map(|key| names[key]).collect();
    if first {
        let graphics = ["known 1", "known 2", "known 2 faded", "menu 1", "menu 2"];
        let expected = if light_last {
            [&graphics[..], &["light"]].concat()
        } else {
            [&["light"], &graphics[..]].concat()
        };
        assert_eq!(order, expected);
    } else if is(SWITCH, "2") {
        // The title is kept for them here too. A variant waits for a draw of this PC's.
        assert_eq!(order, ["known 1", "known 2", "menu 1", "menu 2", "light"]);
    } else {
        assert_eq!(order, ["light", "menu 1", "known 1", "menu 2", "known 2"]);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// After a preparation that was broken off, or with lists from another PC: what this one
/// drew comes first, then what is known, then the rest, each in its order.
#[test]
fn an_own_list_leads_and_the_known_ones_follow() {
    use crate::host::test_card::apart_with;
    const SWITCH: &str = "JAXE_KNOWN_DRAWN_FIRST";
    if ["0", "1"].map(|on| apart_with(&[(SWITCH, on)])) == [true; 2] {
        return;
    }
    let records = || {
        (0..5)
            .map(|n| super::super::tests::recipe([format!("{n:016x}").as_str()]))
            .collect::<Vec<_>>()
    };
    let keys: Vec<_> = records().iter().map(created::Listed::key).collect();
    IN_PLACE
        .set(
            [&keys[1], &keys[3], &keys[4]]
                .map(String::as_str)
                .join("\n"),
        )
        .unwrap();
    let order = |used: &[usize]| {
        let used = used.iter().map(|&n| keys[n].clone()).collect();
        let list = created::prepare_list(records(), &used);
        list.iter()
            .map(|p| keys.iter().position(|k| *k == p.key).unwrap())
            .collect::<Vec<_>>()
    };
    if on() {
        assert_eq!(order(&[2, 4]), [2, 4, 1, 3, 0]);
        assert_eq!(order(&[]), [1, 3, 4, 0, 2]);
    } else {
        assert_eq!(order(&[2, 4]), [2, 4, 0, 1, 3]);
        assert_eq!(order(&[]), [0, 1, 2, 3, 4]);
    }
}

/// A quad mask variant made ahead stays in memory because a draw here asked for it. One
/// only known from other PCs is made for its blob, so not at all where that is.
#[test]
fn a_variant_nobody_drew_here_is_not_kept_in_memory() {
    use crate::host::test_card::apart_with;
    const SWITCH: &str = "JAXE_KNOWN_DRAWN_FIRST";
    if ["0", "1"].map(|on| apart_with(&[(SWITCH, on)])) == [true; 2] {
        return;
    }
    const BLOB: &[u8] = b"made before";
    let dir = std::env::temp_dir().join(format!("jaxe-known-quad-{}", std::process::id()));
    crate::pipeline::use_pipeline_cache(dir.clone());
    let base = |name: &str| {
        let shader = crate::pipeline::shader("mesh", name.as_bytes());
        Arc::new(make::Pending::new(vec![shader], None))
    };
    let [known, other] = ["known base", "other base"].map(base);
    IN_PLACE.set(make::quad_key(known.key())).unwrap();
    let created_again = |base: &Arc<make::Pending>| {
        let name = make::quad_key(base.key());
        let file = dir.join("blobs").join(&name[..2]).join(&name[2..]);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            file,
            [&crate::pipeline::blobs::header(BLOB)[..], BLOB].concat(),
        )
        .unwrap();
        make::is_created(make::Pending::quad_of(base), &name, BLOB)
    };
    assert_eq!(created_again(&known), !on());
    assert!(
        created_again(&other),
        "the control: any other variant, as before"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
