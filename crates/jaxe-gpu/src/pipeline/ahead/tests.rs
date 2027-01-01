use super::*;
use crate::host::test_card::apart_with;
use crate::pipeline::known::drawn;
use crate::pipeline::{self, make};

const SWITCH: &str = "JAXE_PREPARE_NEW";

fn container(name: &str) -> Vec<u8> {
    let mut bytes = [&b"DXBC"[..], &[0; 28], name.as_bytes()].concat();
    let len = bytes.len() as u32;
    bytes[24..28].copy_from_slice(&len.to_le_bytes());
    bytes
}

fn hash(name: &str) -> String {
    blake3::hash(&container(name)).to_hex()[..16].to_owned()
}

/// What the title would be listed with for a pipeline of this one shader.
fn record(stage: &str, name: &str) -> Vec<u8> {
    let at = created::STAGES.iter().position(|s| *s == stage).unwrap();
    let hash = u64::from_str_radix(&hash(name), 16).unwrap();
    let body = [&[1, at as u8][..], &hash.to_le_bytes(), &[0]].concat();
    [&(body.len() as u32).to_le_bytes()[..], &body].concat()
}

fn list<'a>(records: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<u8> {
    let records = records
        .into_iter()
        .flat_map(|(stage, name)| record(stage, name));
    b"VICPSOS1".iter().copied().chain(records).collect()
}

/// By the real way in, without the driver. `here`: what the title did on this PC before.
#[test]
fn a_new_pc_makes_what_its_first_drive_needs_and_then_the_rest() {
    const HERE: &str = "JAXE_TEST_TITLE_HERE";
    let run =
        |(asked, here)| apart_with(&[(SWITCH, asked), (HERE, here), ("JAXE_PRELOAD_THREADS", "1")]);
    let cases = [
        ("1", "nothing"),
        ("1", "menu"),
        ("1", "world"),
        ("0", "nothing"),
    ];
    if cases.map(run) == [true; 4] {
        return;
    }
    let on = std::env::var(SWITCH).unwrap() == "1";
    let here = std::env::var(HERE).unwrap();
    let dir = std::env::temp_dir().join(format!("jaxe-ahead-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // The title's, in the order of the list: of the last one its files have no shader.
    let title = [
        ("compute", "lamp"),
        ("compute", "unused"),
        ("mesh", "hill"),
        ("mesh", "car"),
        ("mesh", "of another version"),
    ];
    let key = |name: &str| {
        let shaders = title.iter().filter(|t| t.1 == name);
        make::key_of(
            shaders
                .map(|t| (t.0, hash(name)))
                .collect::<Vec<_>>()
                .iter()
                .map(|t| (t.0, &t.1[..])),
            None,
        )
    };
    known::all::IN_PLACE
        .set(known::all::pack(vec![created::parse(&list(title)).0]))
        .unwrap();
    let faded = make::quad_key(&key("car"));
    drawn::IN_PLACE
        .set([key("lamp"), key("car"), faded.clone()].join("\n"))
        .unwrap();
    let names: Vec<String> = (0..WORLD).map(|n| n.to_string()).collect();
    let own = match here.as_str() {
        "nothing" => vec![],
        "menu" => list([("mesh", "hill")]),
        _ => list(names.iter().map(|name| ("mesh", &name[..]))),
    };
    std::fs::write(dir.join("created-pipelines.bin"), &own).unwrap();
    pipeline::use_pipeline_cache(dir.clone());

    let search = search();
    assert_eq!(search.is_some(), on && here != "world");
    let Some(search) = search else {
        std::fs::remove_dir_all(dir).unwrap();
        return;
    };
    assert!(search.offer(b"no shader of the list"));
    for (_, name) in &title[..4] {
        assert!(search.offer(&container(name)), "the last one is missing");
        assert!(search.offer(&container(name)), "{name} twice");
    }
    assert_eq!(search.done(), (4, 5));
    let order = make::order_of_preparation();
    let said = |one: &String| {
        let of = |name: &str| (key(name) == *one).then(|| name.to_owned());
        let shader = |name: &str| (hash(name) == *one).then(|| format!("{name}'s shader"));
        let names = || title.iter().map(|t| t.1);
        (faded == *one)
            .then(|| "car, faded".to_owned())
            .or_else(|| names().find_map(of))
            .or_else(|| names().find_map(shader))
            .unwrap()
    };
    let order: Vec<_> = order.iter().map(said).collect();
    let mut expected = vec!["lamp's shader", "car's shader", "lamp", "car", "car, faded"];
    // (What this PC's own list has of the rest comes first in it.)
    expected.extend(match here.as_str() {
        "menu" => ["hill's shader", "unused's shader"],
        _ => ["unused's shader", "hill's shader"],
    });
    expected.extend(["hill", "unused"]);
    assert_eq!(order, expected);
    // Nothing is written into the lists, which are of what the title did.
    assert_eq!(
        std::fs::read(dir.join("created-pipelines.bin")).unwrap(),
        own
    );
    assert!(!dir.join("created-shaders.bin").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

/// A damaged container store of a killed run ends the reading there, and what was found
/// in the title's files is not behind it.
#[test]
fn what_was_found_comes_before_a_store_that_is_cut_short() {
    if apart_with(&[(SWITCH, "1")]) {
        return;
    }
    let framed = |name: &str| {
        let bytes = container(name);
        [&(bytes.len() as u32).to_le_bytes()[..], &bytes].concat()
    };
    let own = [&b"VICPSHD1"[..], &framed("own"), &framed("cut")[..20]].concat();
    for (own, names) in [(own, &["found", "own"][..]), (vec![], &["found"])] {
        let search = Search {
            wanted: 1,
            state: Mutex::new((HashSet::from([hash("found")]), Vec::new())),
        };
        assert!(!search.offer(&container("found")), "that was all");
        assert_eq!(search.done(), (1, 1));
        let (mut list, mut bytes) = (Vec::new(), own);
        add(&mut list, &mut bytes);
        assert_eq!(list.len(), known::all::records().len());
        let mut stored = created::ListedShaders::new(&bytes);
        for name in ["found", "own", "cut"] {
            let there = stored.resolve("mesh", &hash(name)).is_some();
            assert_eq!(there, names.contains(&name), "{name}");
        }
        // Once: a second preparation in the same process has its own search.
        let (mut list, mut bytes) = (Vec::new(), Vec::new());
        add(&mut list, &mut bytes);
        assert!(list.is_empty() && bytes.is_empty());
    }
}

#[test]
fn the_time_left_is_that_of_what_was_not_on_disk() {
    let after = |seconds| Some(Duration::from_secs(seconds));
    // Nothing to do, nothing done, and too little of it to tell.
    assert_eq!(left([0, 0, 0], None), (0, None));
    assert_eq!(left([1000, 0, 0], after(60)), (0, None));
    assert_eq!(left([1000, 10, 10], after(60)), (1, None));
    assert_eq!(left([1000, 500, 500], after(9)), (50, None));
    assert_eq!(left([1000, 250, 250], after(50)), (25, Some(150)));
    // A second preparation passes over the first half in no time. The other half is
    // not expected to go as fast.
    assert_eq!(left([1000, 500, 0], after(60)), (50, None));
    assert_eq!(left([1000, 600, 100], after(50)), (60, Some(200)));
    assert_eq!(left([1000, 1000, 500], after(50)), (100, Some(0)));
}

/// The kinds of work by what they take, in the line that the launchers read.
#[test]
fn the_line_says_what_part_it_is_and_how_far() {
    if apart_with(&[(SWITCH, "1")]) {
        return;
    }
    let said = || console(KEPT.load(Relaxed), 2);
    static KEPT: AtomicU64 = AtomicU64::new(0);
    shaders(1, 2);
    assert_eq!(WORK[1][0].load(Relaxed), 0, "no preparation of a new PC");
    RUNNING.store(true, Relaxed);
    shaders(1, 2);
    for (kind, first) in [
        (Kind::Compute, true),
        (Kind::Mesh, true),
        (Kind::Mesh, false),
        (Kind::Shadow, false),
        (Kind::Other, false),
    ] {
        expect(first, kind);
    }
    assert_eq!(said(), "first drive 0%");
    translated(0, Duration::from_micros(300));
    assert!(BEGAN.get().is_none(), "from the cache");
    did(true, Kind::Compute, true);
    assert!(BEGAN.get().is_some());
    // 635.6 of 742.6 ms.
    assert_eq!(said(), "first drive 85%");
    did(true, Kind::Mesh, false);
    KEPT.store(2, Relaxed);
    // 742.6 of 901.2 ms.
    assert_eq!(said(), "ready to play, the rest 82%");
    let fresh = || WORK[1][2].load(Relaxed);
    assert_eq!(fresh(), Kind::Compute as u64);
    did(false, Kind::Shadow, false);
    assert_eq!(
        fresh(),
        Kind::Compute as u64 + Kind::Shadow as u64,
        "found as expected"
    );
    translated(1, Duration::from_millis(30));
    did(false, Kind::Mesh, true);
    did(false, Kind::Other, true);
    assert_eq!(said(), "ready to play, the rest 100%");
}
