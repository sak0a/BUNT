use super::*;
use crate::pipeline::make::key_of;

/// Walks the whole file with no code of the engine: all of it is lengths, stage
/// numbers, shader hashes and state subobjects of the sizes D3D12 gives them.
#[test]
fn the_shipped_records_are_hashes_and_state_and_nothing_else() {
    fn take<'a>(at: &mut &'a [u8], n: usize) -> &'a [u8] {
        let (taken, rest) = at.split_at(n);
        *at = rest;
        taken
    }
    fn number(at: &mut &[u8]) -> usize {
        u32::from_le_bytes(take(at, 4).try_into().unwrap()) as usize
    }
    let mut at = RECORDS;
    assert_eq!(take(&mut at, 8), b"VICPSOS1");
    let (mut records, mut hashes, mut state, mut frame) = (0, 0, 0, 8);
    while !at.is_empty() {
        let len = number(&mut at);
        let mut body = take(&mut at, len);
        let shaders = take(&mut body, 1)[0];
        assert!((1..=2).contains(&shaders));
        for _ in 0..shaders {
            // The stage's number and eight bytes of a hash.
            assert!(matches!(take(&mut body, 9)[0], 0 | 1 | 7));
            hashes += 9;
        }
        assert_eq!(take(&mut body, 1), [1], "a stream");
        frame += 4 + 2;
        while !body.is_empty() {
            let (kind, size) = (number(&mut body), number(&mut body));
            let data = take(&mut body, size);
            frame += 8;
            state += size;
            let tail = match kind {
                8 => &data[328..],         // blend
                9 | 14 | 16 => &data[4..], // sample mask, topology, depth format
                10 => &data[44..],         // rasterizer
                15 => &data[36..],         // target formats
                17 => &data[8..],          // samples
                21 => &data[56..],         // depth and stencil with bounds
                12 => {
                    // Elements: a semantic's name and six numbers.
                    let mut layout = data;
                    for _ in 0..number(&mut layout) {
                        let len = number(&mut layout);
                        let name = take(&mut layout, len);
                        assert!([&b"POSITION"[..], b"COLOR", b"TEXCOORD"].contains(&name));
                        take(&mut layout, 24);
                    }
                    layout
                }
                other => panic!("subobject {other}"),
            };
            // What the title's own structures leave unused: at most two words, empty.
            assert!(
                tail.len() <= 8 && tail.iter().all(|&b| b == 0),
                "{kind}: {tail:?}"
            );
        }
        records += 1;
    }
    assert_eq!((records, hashes), (626, 1124 * 9));
    assert_eq!(hashes + state + frame, RECORDS.len());
}

#[test]
fn every_shipped_record_gives_a_state_and_a_key_of_its_own() {
    let (list, whole) = created::parse(RECORDS);
    assert_eq!(whole, RECORDS.len() as u64, "read to the end");
    assert!(created::valid_catalog(RECORDS, false));
    assert_eq!(list.len(), 626);
    for listed in list {
        let key = listed.key();
        let record = listed.prepare();
        let graphics = record.graphics.as_deref().expect("a stream");
        assert_eq!(record.key, key);
        let shaders = || record.shaders.iter().map(|(s, h)| (*s, h.as_str()));
        assert_eq!(key, key_of(shaders(), Some(graphics)));
        assert_ne!(key, key_of(shaders(), None), "the state is in the key");
        assert!(shaders().all(|(s, h)| matches!(s, "vertex" | "pixel" | "mesh") && h.len() == 16));
        assert!(keys().contains(&key));
    }
    // Each once.
    assert_eq!(keys().len(), 626);
}

/// The key follows the host in two things: whether it takes a target's format
/// (`crate::resource::target_format`), and how the title's 16-bit depth is biased
/// (`JAXE_D16_BIAS`). No record depends on either.
#[test]
fn no_shipped_key_depends_on_the_card_or_on_the_depth_bias() {
    for record in records() {
        let g = record.graphics().unwrap();
        // Zero steps of one format are zero of any other.
        assert!(g.describe().contains(" DepthBias: 0, "), "{}", g.describe());
        for format in g.targets.RTFormats {
            assert!(!matches!(format.0, 67 | 86 | 115), "{format:?}");
        }
    }
}

fn shader(stage: &'static str, name: &str) -> Arc<Shader> {
    crate::pipeline::shader(stage, name.as_bytes())
}

/// A record of pixel shaders with no graphics state, through the parser.
pub(super) fn recipe<'a>(hashes: impl IntoIterator<Item = &'a str>) -> Listed {
    let mut body = vec![0];
    for hash in hashes {
        body[0] += 1;
        body.push(1);
        body.extend(u64::from_str_radix(hash, 16).unwrap().to_le_bytes());
    }
    body.push(0);
    let len = (body.len() as u32).to_le_bytes();
    created::parse(&[&b"VICPSOS1"[..], &len, &body].concat())
        .0
        .remove(0)
}

#[test]
fn a_record_waits_until_every_shader_it_names_is_here() {
    let [a, b, c] = ["known a", "known b", "known c"].map(|n| shader("pixel", n));
    let record = |shaders: &[&Arc<Shader>]| recipe(shaders.iter().map(|s| s.hash.as_str()));
    let records = vec![record(&[&a, &b]), record(&[&c]), record(&[&b])];
    let here = [&a, &b];
    let (found, left) = split(records, |_, hash| {
        here.iter().find(|s| s.hash == hash).map(|s| Arc::clone(s))
    });
    assert_eq!(found.len(), 2);
    assert!(Arc::ptr_eq(&found[0].0[0], &a) && Arc::ptr_eq(&found[0].0[1], &b));
    assert!(found[1].0.len() == 1 && Arc::ptr_eq(&found[1].0[0], &b));
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].shaders[0].1, c.hash);
}

/// A new install: the store of earlier runs is empty and nothing is made at the
/// start. Once the title has created its materials the same run makes them.
#[test]
fn a_first_run_finds_the_shaders_the_title_has_created_since() {
    let here = shader("pixel", "known first run");
    *LEFT.lock().unwrap() = Left {
        records: vec![recipe([here.hash.as_str()]), recipe(["0123456789abcdef"])],
        looked: None,
        looks: 0,
    };
    let found = created(1);
    assert_eq!(found.len(), 1);
    assert!(Arc::ptr_eq(&found[0].0[0], &here));
    assert_eq!(LEFT.lock().unwrap().records.len(), 1);
    // Nothing new was created, or the last look was a moment ago: no look.
    assert!(created(1).is_empty() && created(2).is_empty());
    assert_eq!(LEFT.lock().unwrap().looks, 1);
    // A shader that never comes does not keep it looking.
    let mut left = LEFT.lock().unwrap();
    (left.looked, left.looks) = (None, LOOKS);
    drop(left);
    assert!(created(3).is_empty());
    assert_eq!(LEFT.lock().unwrap().looked, None);
    LEFT.lock().unwrap().records.clear();
}

#[test]
fn only_an_explicit_no_turns_them_off() {
    for value in [None, Some(""), Some("1"), Some("on"), Some("yes")] {
        assert!(asked(value), "{value:?}");
    }
    for value in ["0", " off ", "FALSE", "no"] {
        assert!(!asked(Some(value)), "{value}");
    }
}

/// How the list stands to a real install: `JAXE_LIST_BENCH_DIR` is its folder
/// `pipelines` (or a copy), `JAXE_TEST_KEYS` a file with other keys, a line each.
#[test]
#[ignore = "read-only: JAXE_LIST_BENCH_DIR is a populated pipeline cache"]
fn the_shipped_records_against_an_install() {
    let text = |path: std::path::PathBuf| std::fs::read_to_string(path).unwrap_or_default();
    let lines = |text: &str| text.lines().map(str::to_owned).collect::<HashSet<_>>();
    let known = keys();
    if let Some(path) = std::env::var_os("JAXE_TEST_KEYS") {
        let other = lines(&text(path.into()));
        let both = known.intersection(&other).count();
        println!(
            "{} keys in the other file, {both} of them on the list",
            other.len()
        );
    }
    let Some(dir) = std::env::var_os("JAXE_LIST_BENCH_DIR").map(std::path::PathBuf::from) else {
        return;
    };
    let own = created::prepare_list(
        created::parse(&std::fs::read(dir.join("created-pipelines.bin")).unwrap()).0,
        &HashSet::new(),
    );
    let bytes = std::fs::read(dir.join("created-shaders.bin")).unwrap();
    let mut stored = created::ListedShaders::new(&bytes);
    let drawn = lines(&text(dir.join("drawn-pipelines.txt")));
    let own_keys: HashSet<String> = own.iter().map(|p| p.key.clone()).collect();
    let found = listed(&own, &mut stored);
    let left = LEFT.lock().unwrap().records.len();
    println!(
        "created here {}, drawn here {}; of the list created here {}, drawn here {}, to make {}, without a shader here {left}",
        own_keys.len(),
        drawn.len(),
        known.intersection(&own_keys).count(),
        known.intersection(&drawn).count(),
        found.len(),
    );
    assert_eq!(
        known.intersection(&own_keys).count() + found.len() + left,
        known.len()
    );
}
