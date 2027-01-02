use super::*;

const COUNT: usize = 94_411;
const HASHES: usize = 19_139;
const STATES: usize = 1_635;
const STAGE_COUNTS: [(&str, usize); 5] = [
    ("compute", 2734),
    ("mesh", 6328),
    ("mesh+pixel", 28_921),
    ("vertex", 61),
    ("vertex+pixel", 56_367),
];
/// BLAKE3 of the keys in order, a line each. All but 72 are in the other project's file
/// under the same key; the description of those is there under another one.
const KEYS: &str = "0baf8b073f71f0e69199df2aa943834432183acc216ea77a7a89c40520b3e8a4";
/// Of the keys known to be drawn with: described, a quad mask variant of one that is, and
/// all.
const KNOWN: [usize; 3] = [6679, 648, 7477];

fn keys(list: &[Listed]) -> Vec<String> {
    list.iter().map(Listed::key).collect()
}

/// A record of these shaders with these subobjects.
fn record(shaders: &[(&'static str, u64)], state: Option<Vec<(u32, Vec<u8>)>>) -> Listed {
    Listed {
        shaders: shaders
            .iter()
            .map(|(s, h)| (*s, format!("{h:016x}")))
            .collect(),
        state,
    }
}

/// Reads the whole list by what it says and finds hashes, and numbers of the sizes that
/// D3D12 gives them, and nothing else. It has no byte that [`unpack`] does not read.
#[test]
fn the_list_is_hashes_and_states_and_nothing_else() {
    let list = unpack(PACKED).expect("not damaged");
    assert_eq!(list.len(), COUNT);
    let mut stages: BTreeMap<String, usize> = BTreeMap::new();
    let (mut hashes, mut states) = (HashSet::new(), HashSet::new());
    for l in &list {
        let named: Vec<&str> = l.shaders.iter().map(|(stage, _)| *stage).collect();
        *stages.entry(named.join("+")).or_default() += 1;
        for (_, hash) in &l.shaders {
            assert!(hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
            hashes.insert(hash);
        }
        let Some(state) = &l.state else {
            assert_eq!(named, ["compute"]);
            continue;
        };
        if !states.insert(state) {
            continue;
        }
        for (kind, data) in state {
            let size = match kind {
                8 => 328,              // blend
                9 | 13 | 14 | 16 => 4, // sample mask, strip cut, topology, depth format
                10 => 44,              // rasterizer
                15 => 36,              // target formats
                17 => 8,               // samples
                21 => 56,              // depth and stencil with bounds
                12 => {
                    // Elements: a semantic's name and six numbers.
                    let mut layout = &data[4..];
                    while !layout.is_empty() {
                        let len = layout[0] as usize;
                        let name = std::str::from_utf8(&layout[4..4 + len]).unwrap();
                        assert!(
                            [
                                "POSITION",
                                "COLOR",
                                "TEXCOORD",
                                "NORMAL",
                                "TANGENT",
                                "BLENDWEIGHT",
                                "BLENDINDICES"
                            ]
                            .contains(&name)
                        );
                        assert_eq!(layout[1..4], [0; 3]);
                        layout = &layout[4 + len + 24..];
                    }
                    data.len()
                }
                other => panic!("subobject {other}"),
            };
            assert_eq!(data.len(), size, "{kind}");
        }
    }
    let stages: Vec<_> = stages.iter().map(|(name, n)| (&name[..], *n)).collect();
    assert_eq!(stages, STAGE_COUNTS);
    assert_eq!((hashes.len(), states.len()), (HASHES, STATES));
    assert!(pack(vec![list]) == PACKED, "as `pack-pipelines` writes it");
}

/// The keys are worked out here, of hashes and states alone. They are those the list was
/// made from, each once, so its states are read as the title's own would be.
#[test]
fn the_keys_are_those_of_the_other_project() {
    // (Without a card none of the title's formats has another in its place.)
    if crate::host::test_card::apart() {
        return;
    }
    let mut keys = keys(&records());
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), COUNT);
    let digest = blake3::hash((keys.join("\n") + "\n").as_bytes());
    assert_eq!(digest.to_hex().as_str(), KEYS);
    // Nearly all that the title is known to draw is described.
    let plain: HashSet<&str> = keys.iter().map(String::as_str).collect();
    let quads: HashSet<String> = keys
        .iter()
        .map(|k| crate::pipeline::make::quad_key(k))
        .collect();
    let known = [
        include_str!("../../known-drawn.txt"),
        include_str!("../../known-drawn-more.txt"),
    ];
    let known = || known.iter().flat_map(|list| list.lines());
    let count = |is: &dyn Fn(&str) -> bool| known().filter(|key| is(key)).count();
    assert_eq!(
        [
            count(&|k| plain.contains(k)),
            count(&|k| quads.contains(k)),
            known().count()
        ],
        KNOWN
    );
}

#[test]
fn a_list_reads_as_it_was_packed_sheet_after_sheet() {
    let target = |format: u32, pad: u8| {
        let mut blend = vec![0; 328];
        blend[8 + 37..48].fill(pad);
        let formats = [format, 0, 0, 0, 0, 0, 0, 0, 1]
            .map(u32::to_le_bytes)
            .concat();
        // (What the title's structures have at their end is no number of the state.)
        Some(vec![(8, blend), (15, [formats, vec![pad; 4]].concat())])
    };
    let layout = [
        &1u32.to_le_bytes()[..],
        &[8, 0, 0, 0],
        b"POSITION",
        &[7; 24],
    ]
    .concat();
    let first = || {
        vec![
            record(&[("vertex", 9), ("pixel", 3)], target(28, 0xaa)),
            record(&[("compute", u64::MAX)], None),
            record(&[("vertex", 9), ("pixel", 1)], target(28, 0xbb)),
            record(&[("vertex", 2)], Some(vec![(12, layout.clone())])),
        ]
    };
    let second = || {
        vec![
            // Nothing but what lies in the gaps differs from one of the first.
            record(&[("vertex", 9), ("pixel", 1)], target(28, 0xcc)),
            record(&[("mesh", 4)], target(10, 0xdd)),
        ]
    };
    let packed = pack(vec![first(), second()]);
    let got = unpack(&packed).unwrap();
    let of = |list: &[Listed], order: &[usize]| {
        let keys = keys(list);
        order.iter().map(|&i| keys[i].clone()).collect::<Vec<_>>()
    };
    // By stages, then by shaders. What comes twice is where it came first.
    let expected = [of(&first(), &[3, 2, 0, 1]), of(&second(), &[1])].concat();
    assert_eq!(keys(&got), expected);
    for l in &got {
        for (kind, data) in l.state.iter().flatten() {
            assert!(
                *kind == 12 || data.iter().all(|b| ![0xaa, 0xbb, 0xcc, 0xdd].contains(b)),
                "{kind}: what was in the title's memory"
            );
        }
    }
    let again = pack(vec![first(), second()]);
    assert_eq!(packed, again, "the same lists give the same bytes");
    assert!(unpack(&pack(vec![])).unwrap().is_empty());
}

#[test]
fn a_damaged_list_is_none() {
    let packed = pack(vec![vec![
        record(&[("mesh", 4), ("pixel", 5)], Some(vec![(9, vec![1; 4])])),
        record(&[("compute", 6)], None),
    ]]);
    assert_eq!(unpack(&packed).unwrap().len(), 2);
    for end in 0..packed.len() {
        assert!(unpack(&packed[..end]).is_none(), "cut at {end}");
    }
    // Numbers that name what is not there, and a byte too many.
    let raw = {
        let size = u32::from_le_bytes(packed[8..12].try_into().unwrap()) as usize;
        let mut raw = vec![0; size];
        let config = zlib_rs::InflateConfig::default();
        zlib_rs::decompress_slice(&mut raw, &packed[12..], config);
        raw
    };
    let wrap = |raw: &[u8]| {
        let mut stream = vec![0; zlib_rs::compress_bound(raw.len())];
        let config = zlib_rs::DeflateConfig::new(9);
        let (stream, _) = zlib_rs::compress_slice(&mut stream, raw, config);
        [&TAG[..], &(raw.len() as u32).to_le_bytes(), stream].concat()
    };
    assert_eq!(unpack(&wrap(&raw)).unwrap().len(), 2);
    assert!(unpack(&wrap(&[&raw[..], &[0]].concat())).is_none());
    for i in 0..raw.len() {
        // (No panic, whatever it is taken for.)
        let _ = unpack(&wrap(&[&raw[..i], &[0xff], &raw[i + 1..]].concat()));
        assert!(unpack(&wrap(&raw[..i])).is_none(), "cut at {i}");
    }
}

/// What the release is made with: another PC's list comes first, the one in here fills up.
#[test]
fn a_new_list_has_the_other_pcs_first() {
    let other = |hash: u64| {
        let body = [&[1, 5][..], &hash.to_le_bytes(), &[0]].concat();
        [&b"VICPSOS1"[..], &(body.len() as u32).to_le_bytes(), &body].concat()
    };
    let (packed, counts) = pack_lists(&[other(1), other(2)]).unwrap();
    assert_eq!(counts, [1, 1, COUNT]);
    let list = unpack(&packed).unwrap();
    assert_eq!(list.len(), COUNT + 2);
    assert_eq!(list[0].shaders, [("compute", format!("{:016x}", 1))]);
    assert_eq!(list[1].shaders, [("compute", format!("{:016x}", 2))]);
    for bad in [vec![], b"VICPSOS1".to_vec(), other(1)[..20].to_vec()] {
        assert!(pack_lists(&[bad]).is_err());
    }
}
