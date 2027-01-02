//! A loop of our own texts may not end by memory alone.
//!
//! Our translation stops every loop after 4,096 passes. The texts of `shaders/replace` run in place of it, without any
//! limit but what they write. Where a number a loop goes by is read from memory, that memory can hold anything while
//! the title gives one world back and loads the next: fourteen loops then had up to 2^32 passes, and a card that does
//! not come back within seconds is reset by Windows.
//!
//! So every loop here ends by a number in its head, by the bits of a word, by a ray's query, or is listed in [`ENDS`]
//! with what ends it. A new loop, or one whose head was changed, fails until somebody has looked at what ends it:
//! bound it (`memory_ends.hlsli`), then list it. What the bounds make of foreign numbers: `replacement_math.rs`.
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// What ends these loops: the file below `shaders/replace` (without `.compute.hlsl`, `.hlsl` or `.hlsli`), the loop's head, and
/// how often it stands there.
const ENDS: &[(&str, &[(&str, &str, usize)])] = &[
    (
        "numbers in the code, and a ray's query (read in the compiled code)",
        &[
            ("02737aba304c298a", "for (;;)", 1),
            ("08e50a381bf0a55d", "for (;;)", 6),
            ("0e64f14fae060d04", "for (;;)", 1),
            ("0f9382de73901605", "for (;;)", 6),
            ("0fa0a1fcb90a8d21", "for (;;)", 6),
            ("1250dc0656b3c091", "for (;;)", 1),
            ("306e8053bb5c7b83", "for (;;)", 11),
            ("3592426e3e9142d8", "for (;;)", 13),
            ("36f04a4ed0ad1d9b", "for (;;)", 4),
            ("381ef16494cc782d", "for (;;)", 6),
            ("3adb6fc86da11a5b", "for (;;)", 9),
            ("3d121c93c7f9a057", "for (;;)", 2),
            ("41d9434155880e8a", "for (;;)", 6),
            ("47c46db387f30d7e", "for (;;)", 5),
            ("645f920002a6a43f", "for (;;)", 5),
            ("6d7fe7745ab9c6d8", "for (;;)", 6),
            ("7ec122fc9eedf367", "for (;;)", 1),
            ("8e5d070d8d4793ea", "for (;;)", 6),
            ("96ccb14ef981fd85", "for (;;)", 2),
            ("9ac4b1d124bf5473", "for (;;)", 9),
            ("a74a0746279f960d", "for (;;)", 7),
            ("aeb93e0888250bd3", "for (;;)", 8),
            ("b0f711280e298008", "for (;;)", 2),
            ("b58eb3ca6ee46427", "for (;;)", 12),
            ("be1e7049f0bd75d0", "for (;;)", 5),
            ("be59cd593738e557", "for (;;)", 3),
            ("c44697c4f620d86e", "for (;;)", 5),
            ("ca91c1392fd098a4", "for (;;)", 6),
            ("caf96a3229145fa6", "for (;;)", 6),
            ("d5f6125b52723fc9", "for (;;)", 6),
            ("f22a76fcb967ee59", "for (;;)", 11),
            ("f76abe011ea678b3", "for (;;)", 6),
            ("fb515ca95d694c18", "for (;;)", 1),
            ("ffd9788ba9fec033", "for (;;)", 1),
            ("tight/6d7fe7745ab9c6d8", "for (;;)", 4),
            ("tight/f22a76fcb967ee59", "for (;;)", 3),
        ],
    ),
    (
        "a count from memory, held by `own_count`",
        &[
            ("07fb4c723c4241ed", "for (uint k = 1u;; ++k)", 1),
            ("1aa247ed3653b616", "for (uint slice = 0u; ;)", 1),
            ("a1bf269d5b19f025", "for (uint i = first;;)", 4),
            ("d3c330847c597f3c", "for (uint rec = 0u;;)", 2),
            ("d72397c79be4bd1a", "for (uint k = 1u;; ++k)", 1),
            ("ecbdc68c0c21db6f", "for (uint rec = 0u;;)", 2),
            ("fast-cs/0aa7934094794dbf", "for (uint round = 0; round < header.w; ++round)", 1),
            ("fast-cs/0aa7934094794dbf", "for (uint i = 0; i < operations; ++i)", 1),
            ("fast-cs/b1317a69b11072be", "for (uint i = tid; i < count; i += 256u)", 2),
        ],
    ),
    (
        "the title's 10,000 steps",
        &[
            ("136986812880cead", "for (uint pass = 0u;; pass++)", 1),
        ],
    ),
    (
        "two passes, up to 127",
        &[
            ("1f1fbd86759b3da2", "for (uint i = t;;)", 1),
        ],
    ),
    (
        "the words of a cell (`LAST_LIGHT`), the bits of a word, a count of one byte",
        &[
            ("2561af9577c47289", "for (;;)", 3),
        ],
    ),
    (
        "the host's waves in a group",
        &[
            ("6871d6e4b3ac9a10", "for (uint k = 0u; k < wave_n; k++)", 3),
            ("6871d6e4b3ac9a10", "for (uint k = 1u; k < wave_n; k++)", 1),
            ("926c46bab3b86bd6", "for (uint k = 0u; k < wave_n; k++)", 2),
            ("926c46bab3b86bd6", "for (uint k = 1u; k < wave_n; k++)", 1),
            ("a10179ab7eda0dc3", "for (uint k = 0u; k < wave_n; k++)", 3),
            ("a10179ab7eda0dc3", "for (uint k = 1u; k < wave_n; k++)", 1),
        ],
    ),
    (
        "a count of one byte",
        &[
            ("6871d6e4b3ac9a10", "while (kk < n)", 1),
            ("926c46bab3b86bd6", "while (kk < n)", 1),
            ("a10179ab7eda0dc3", "while (kk < n)", 1),
            ("by-hand/probe_lamps", "for (uint i = 0; i < count; i++)", 1),
            ("shader-work/889d32cc4e668148", "for (uint i = 2u; i <= last_v; ++i)", 2),
        ],
    ),
    (
        "the words of a cell (`LAST_LIGHT`), and slices 0 to 67",
        &[
            ("6871d6e4b3ac9a10", "for (;;)", 2),
            ("926c46bab3b86bd6", "for (;;)", 2),
            ("a10179ab7eda0dc3", "for (;;)", 2),
        ],
    ),
    (
        "the title's 10,000 steps, 4,096 passes, and what a 3-D texture can have",
        &[
            ("7c1419b5888b6d38", "for (;;)", 5),
        ],
    ),
    (
        "the lanes of a wave of 64, or three words",
        &[
            ("a1bf269d5b19f025", "for (uint j = t & ~63u; j != t; ++j)", 1),
            ("a1bf269d5b19f025", "for (uint k = 1u;;)", 2),
            ("a1bf269d5b19f025", "for (uint j2 = t & ~63u; j2 != t; ++j2)", 1),
        ],
    ),
    (
        "256 boxes",
        &[
            ("by-hand/5cf00dc39042edaf", "for (uint i = lane; i < end; i += 32)", 1),
        ],
    ),
    (
        "a lamp's 11 planes (`MOST_PLANES`)",
        &[
            ("by-hand/5cf00dc39042edaf", "for (uint i = 0; i < planes; i++)", 2),
        ],
    ),
    (
        "a side of 8 or 12",
        &[
            ("by-hand/71883e40620a567a", "for (int i = int(index); i < side * side; i += 64)", 1),
        ],
    ),
    (
        "the bits of seven words",
        &[
            ("by-hand/probe_lamps", "while (bits == 0)", 1),
            ("by-hand/probe_lamps", "while (true)", 2),
        ],
    ),
    (
        "the bits of a word",
        &[
            ("by-hand/probe_search", "while (mask != 0)", 1),
        ],
    ),
    (
        "a count from memory, 4,096 at most where it is read",
        &[
            ("by-hand/probe_surface", "for (uint i = 0; i < count; i++)", 1),
            ("nvidia/1b665832ef2a0ca6", "for (uint g = 0u; g < groups; g += 1u)", 1),
        ],
    ),
    (
        "32 slices: both ends are 0 to 31 whatever the memory says",
        &[
            ("c3f65a5eb6b8cbb3.pixel", "for (;;)", 2),
        ],
    ),
    (
        "the bits of four words",
        &[
            ("c4183d3cbee28e8e", "while (true)", 1),
            ("e4a9f58e3acfcf7b", "while (true)", 1),
        ],
    ),
    (
        "two counts from memory, each held by `MostValues`",
        &[
            ("fast-cs/0aa7934094794dbf", "for (uint i = thread; i < max(SharedWords / 4, initialGroups); i += GroupSize)", 1),
        ],
    ),
    (
        "a count from memory, 4,096 at most (`layerCap`)",
        &[
            ("fast-cs/2dc364df5d3278b8", "for (int layer = 0; layer < layerCap; ++layer)", 1),
            ("fast-cs/940c2635dc1312f4", "for (int layer = 0; layer < layerCap; ++layer)", 1),
            ("finalgather/2dc364df5d3278b8", "for (int layer = 0; layer < layerCap; ++layer)", 1),
            ("finalgather/940c2635dc1312f4", "for (int layer = 0; layer < layerCap; ++layer)", 1),
            ("tight/2dc364df5d3278b8", "for (int layer = 1; !(asfloat(pRaw.y) < 0.0f); ++layer)", 1),
            ("tight/940c2635dc1312f4", "for (int layer = 1; !(asfloat(pRaw.y) < 0.0f); ++layer)", 1),
        ],
    ),
    (
        "a lane's number in its group",
        &[
            ("fast-cs/b1317a69b11072be", "for (uint b = 0u; b < blk; ++b)", 1),
            ("nvidia/1b665832ef2a0ca6", "for (uint b = 0u; b < c; b += 1u)", 1),
        ],
    ),
    (
        "a number its callers state",
        &[
            ("screen_visibility", "for (int k=0;k<count;k++)", 1),
            ("shadow_atlas_byte", "for (uint t = 0u; t < tileCount; ++t)", 2),
        ],
    ),
    (
        "a strand's vertices, 32 at most",
        &[
            ("shader-work/1ea7e2dbf731c8dc", "for (uint i = 2u; i < max_vert; ++i)", 2),
        ],
    ),
    (
        "a radius of 3 at most",
        &[
            ("shader-work/27eda70a9b51b1b7", "for (int dx = -radius; dx <= radius; ++dx)", 1),
            ("shader-work/27eda70a9b51b1b7", "for (int dy = -radius; dy <= radius; ++dy)", 1),
            ("shader-work/27eda70a9b51b1b7", "for (int dz = -radius; dz <= radius; ++dz)", 1),
        ],
    ),
    (
        "a cell's rays (`most_rays`)",
        &[
            ("shader-work/2809db6c31de483d", "for (uint k = 0u; k < n; ++k)", 1),
        ],
    ),
];

/// `text` without comments.
fn code(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find("//").into_iter().chain(rest.find("/*")).min() {
        out.push_str(&rest[..at]);
        let (end, past) = if rest[at..].starts_with("//") { ("\n", 0) } else { ("*/", 2) };
        rest = rest[at + 2..].find(end).map_or("", |n| &rest[at + 2 + n + past..]);
    }
    out + rest
}

/// `text` from the end of an opening bracket up to its closing one.
fn inside(text: &str) -> &str {
    let mut open = 1;
    let end = text.find(|c| {
        open += i32::from(c == '(') - i32::from(c == ')');
        open == 0
    });
    &text[..end.unwrap_or(text.len())]
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && !text.starts_with(|c: char| c.is_ascii_digit()) && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `text` is a number the code states: written out, or a constant or a macro of its own that is one.
fn is_number(text: &str, constants: &HashMap<&str, &str>) -> bool {
    let text = text.trim().trim_start_matches('-');
    match constants.get(text) {
        Some(stated) => *stated != text && is_number(stated, constants),
        None => {
            let digits = text.trim_end_matches(['u', 'U']);
            digits.starts_with(|c: char| c.is_ascii_digit()) && digits.trim_start_matches("0x").chars().all(|c| c.is_ascii_hexdigit())
        }
    }
}

/// The heads of the loops in `text` that no number in the code, no word's bits and no ray's query ends.
fn open_ended(text: &str) -> Vec<String> {
    let text = code(text);
    let mut constants = HashMap::new();
    for line in text.lines() {
        if let Some(stated) = line.trim().strip_prefix("#define ") {
            constants.extend(stated.trim().split_once(' ').map(|(name, number)| (name, number.trim())));
        } else if let Some((name, number)) = line.split_once("const ").and_then(|(_, rest)| rest.split_once('=')) {
            constants.extend(name.trim().rsplit(' ').next().map(|name| (name, number.split(';').next().unwrap().trim())));
        }
    }
    let has = |line: String| text.contains(&line);
    let mut out = Vec::new();
    for word in ["for", "while"] {
        for (at, _) in text.match_indices(word) {
            let whole = !text[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
            let Some(open) = text[at + word.len()..].trim_start().strip_prefix('(').filter(|_| whole) else { continue };
            let head = inside(open).split_whitespace().collect::<Vec<_>>().join(" ");
            let asked = if word == "for" { head.split(';').nth(1).unwrap_or_default() } else { &head };
            let ends = |part: &str| {
                let sides = ["<=", ">=", "<", ">"].iter().find_map(|by| part.split_once(by));
                sides.is_some_and(|(name, most)| {
                    let name = name.trim();
                    // By one with every pass, whatever else the loop does.
                    let steps = [format!("++{name}"), format!("{name}++"), format!("{name} += 1")];
                    let all = word == "for" && asked.trim() == part.trim();
                    is_name(name) && is_number(most, &constants) && (all || steps.into_iter().any(has))
                })
            };
            // All of what is asked has to hold for another pass, so one number is enough.
            let numbered = !asked.contains("||") && asked.split("&&").any(ends);
            let bits = asked.split_once("!=").map(|(name, zero)| (name.trim(), zero.trim()));
            let bits = bits.is_some_and(|(v, zero)| {
                matches!(zero, "0" | "0u")
                    && [format!("{v} &= {v} - 1"), format!("{v} = {v} & ({v} - 1"), format!("{v} ^= 1u << ")]
                        .into_iter()
                        .any(has)
            });
            let query = asked.ends_with(".Proceed()") || (is_name(asked) && asked != "true" && has(format!("{asked} = ")) && proceeds(&text, asked));
            if !(numbered || bits || query) {
                out.push(format!("{word} ({head})"));
            }
        }
    }
    out
}

/// Whether all `name` ever gets is the answer of a ray's query.
fn proceeds(text: &str, name: &str) -> bool {
    let set = format!("{name} = ");
    let mut gets = text.match_indices(&set).map(|(at, set)| text[at + set.len()..].split(';').next().unwrap());
    gets.all(|from| from.ends_with(".Proceed()"))
}

fn texts() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders");
    let (mut dirs, mut out): (Vec<PathBuf>, _) = (vec![root.clone()], Vec::new());
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "hlsl" || e == "hlsli") {
                let name = path.strip_prefix(&root).unwrap().to_str().unwrap().replace('\\', "/");
                let name = name.strip_prefix("replace/").unwrap_or(&name);
                let name = [".compute.hlsl", ".hlsl", ".hlsli"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name);
                out.push((name.to_owned(), std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    assert!(out.len() > 100, "{} texts", out.len());
    out
}

#[test]
fn no_loop_of_our_texts_ends_by_memory_alone() {
    let mut found: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (file, text) in texts() {
        for head in open_ended(&text) {
            *found.entry((file.clone(), head)).or_default() += 1;
        }
    }
    let listed: BTreeMap<(String, String), usize> = ENDS
        .iter()
        .flat_map(|(_, loops)| loops.iter())
        .map(|&(file, head, times)| ((file.to_owned(), head.to_owned()), times))
        .collect();
    assert_eq!(listed.len(), ENDS.iter().map(|(_, loops)| loops.len()).sum::<usize>(), "a loop is listed twice");
    let new: Vec<_> = found.iter().filter(|(k, n)| listed.get(k) != Some(n)).collect();
    assert!(new.is_empty(), "loops nobody has said the end of (see this file's head): {new:#?}");
    let gone: Vec<_> = listed.keys().filter(|k| !found.contains_key(k)).collect();
    assert!(gone.is_empty(), "listed, and not in the texts any more: {gone:#?}");
}

/// The check itself: what it lets pass, and what it stops at.
#[test]
fn the_check_tells_a_number_from_memory() {
    for held in [
        "for (uint i = 0u; i < 8u; ++i) {}",
        "static const uint ALL = 12;\nfor (uint i = 0; i < ALL; i += 2) {}",
        "#define ALL 12\nfor (int i = -ALL; i <= ALL; i++) {}",
        "do { turns += 1u; } while (!done && turns < 4096u);",
        "while (bits != 0u) { uint b = firstbitlow(bits); bits ^= 1u << b; }",
        "while (q.Proceed()) { }",
        "bool on = q.Proceed(); while (on) { on = q.Proceed(); }",
        "// for (;;)\n/* while (n) */",
        "waitfor (x); perform(a);",
    ] {
        assert_eq!(open_ended(held), [] as [String; 0], "{held}");
    }
    for open in [
        "for (uint i = 0u; i < n; ++i) {}",
        "uint n = counts.Load(0); uint k = 0; while (k < n) k++;",
        "static const uint MOST = Count();\nfor (uint i = 0; i < MOST; i++) {}",
        "for (;;) { if (i == n) break; }",
        "while (true) { }",
        "while (bits != 0u) { bits = list.Load(at); }",
        "while (more || turns < 4096u) { turns += 1u; }",
        "while (!done && turns < 4096u) { }",
        "bool on = q.Proceed(); while (on) { on = list.Load(0) != 0; }",
    ] {
        assert_eq!(open_ended(open).len(), 1, "{open}");
    }
}
