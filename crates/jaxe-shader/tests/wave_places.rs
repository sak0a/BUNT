//! Which threads of its group a host wave stands for, in our own texts.
//!
//! A program made for the console's waves of 64 runs here in waves of 32, so each wave has to know which 32 threads are its
//! own. The translation has the waves take a number each from a counter in group memory, and texts that started from it do
//! too. r3d (Tequila be52c671) saw a Radeon driver count some waves twice there: rays of lamp tiles that do not exist then
//! hung the card. Where a group is two waves, the wave that holds thread 0 is the first and no counter is needed.
//!
//! The texts that still count are in [`COUNTED`]. A new one fails here.
use std::collections::BTreeMap;
use std::path::Path;

/// What a wave counted twice would do, and the files below `shaders/replace` where that is so.
const COUNTED: &[(&str, &[&str])] = &[
    (
        "two waves a group, only the thread's place among 64 is used: half a tile is left out, the other half done twice",
        &["4e816e1ef600ddcf", "be1e7049f0bd75d0", "c44697c4f620d86e"],
    ),
    (
        "two waves a group, and their dwords of the exchange lie by the number: outside their own place or the array",
        &[
            "0f9382de73901605",
            "6871d6e4b3ac9a10",
            "926c46bab3b86bd6",
            "a10179ab7eda0dc3",
            "ca91c1392fd098a4",
            "caf96a3229145fa6",
            "d5f6125b52723fc9",
            "f76abe011ea678b3",
        ],
    ),
    (
        "32 waves a group, the number taken modulo the group's 1,024 threads: tiles left out of the lists, others in twice",
        &[
            "b8f3f7979d6bbc50",
            "nvidia/4e9b58cc637d9272",
            "nvidia/b8f3f7979d6bbc50",
        ],
    ),
];

/// The lines on which one lane of each wave adds to a counter in group memory and takes what stood there.
fn counters(text: &str) -> Vec<&str> {
    let lines = || {
        text.lines()
            .map(|l| l.split("//").next().unwrap_or("").trim())
    };
    let shared: Vec<&str> = lines()
        .filter_map(|l| {
            l.strip_prefix("groupshared ")?
                .split([' ', '[', ';'])
                .nth(1)
        })
        .collect();
    lines()
        .filter(|l| l.contains("WaveIsFirstLane()") || l.contains("WaveGetLaneIndex() == 0u"))
        .filter(|l| {
            let Some((_, of)) = l.split_once("InterlockedAdd(") else {
                return false;
            };
            // (the sum alone has two arguments)
            let name = of.split([',', '[']).next().unwrap();
            shared.contains(&name) && of.matches(',').count() == 2
        })
        .collect()
}

fn texts(below: &Path, named: &str, to: &mut BTreeMap<String, String>) {
    for entry in std::fs::read_dir(below).unwrap().map(Result::unwrap) {
        let name = entry.file_name().into_string().unwrap();
        if entry.file_type().unwrap().is_dir() {
            texts(&entry.path(), &format!("{named}{name}/"), to);
        } else if let Some(hash) = name.strip_suffix(".compute.hlsl") {
            to.insert(
                format!("{named}{hash}"),
                std::fs::read_to_string(entry.path()).unwrap(),
            );
        }
    }
}

#[test]
fn only_the_listed_texts_take_a_waves_place_from_a_counter() {
    let mut all = BTreeMap::new();
    texts(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace"),
        "",
        &mut all,
    );
    let found: Vec<&str> = all
        .iter()
        .filter(|(_, text)| !counters(text).is_empty())
        .map(|(name, _)| &**name)
        .collect();
    let mut listed: Vec<&str> = COUNTED
        .iter()
        .flat_map(|(_, names)| *names)
        .copied()
        .collect();
    listed.sort_unstable();
    assert_eq!(found, listed);
}

#[test]
fn the_full_lamp_trace_goes_by_its_own_threads() {
    let text = include_str!("../../../shaders/replace/07c93bfb77fecebb.compute.hlsl");
    for (part, times) in [
        ("[numthreads(64, 1, 1)]", 1),
        ("[WaveSize(32)]", 1),
        ("uint gl_LocalInvocationIndex : SV_GroupIndex;", 1),
        (
            "gl_LocalInvocationIndex = stage_input.gl_LocalInvocationIndex;",
            1,
        ),
        // the wave's number: 0 or 32, whatever lane a thread is in
        (
            "uint _108 = WaveActiveAnyTrue(gl_LocalInvocationIndex == 0u) ? 0u : 32u;",
            1,
        ),
        ("InterlockedAdd(_79", 0),
    ] {
        assert_eq!(text.matches(part).count(), times, "{part}");
    }
    assert!(counters(text).is_empty());
}

#[test]
fn a_counter_in_group_memory_is_told_from_a_buffers() {
    let count = |line: &str| counters(&format!("groupshared uint n[2];\n{line}")).len();
    assert_eq!(
        count("InterlockedAdd(n[1u], (WaveGetLaneIndex() == 0u) ? 32u : 0u, a);"),
        1
    );
    assert_eq!(
        count("if (WaveIsFirstLane()) InterlockedAdd(n[1], 1u, a);"),
        1
    );
    assert_eq!(
        count("if (WaveIsFirstLane()) InterlockedAdd(n[1], sum);"),
        0
    );
    assert_eq!(
        count("if (WaveIsFirstLane()) buffer.InterlockedAdd(4u, lanes, a);"),
        0
    );
    assert_eq!(
        count("if (WaveIsFirstLane()) InterlockedAdd(out_counts[1], lanes, a);"),
        0
    );
    assert_eq!(
        count("// InterlockedAdd(n[1u], (WaveGetLaneIndex() == 0u) ? 32u : 0u, a);"),
        0
    );
}
