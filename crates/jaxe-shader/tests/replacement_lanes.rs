//! A view a shader takes from the heap by an index of its own lane must be marked
//! (`NonUniformResourceIndex`), or an AMD driver reads one lane's descriptor for the whole wave. The
//! title reads such a view in a loop that serves one descriptor to the lanes that share it.
//!
//! This follows the values of the replacement shaders as they are written, from the lane's number and
//! the ray queries on. It sees no branches and no compiler: `tools/lane_indices.py` does the same on
//! the compiled containers, where a mark can also get lost.
use std::collections::{HashMap, HashSet};

fn names(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| w.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'))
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

/// `text` without the calls that give one value to the whole wave.
fn of_lanes(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("Wave") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let name = names(rest).next().unwrap();
        if name.starts_with("WaveRead") || name.starts_with("WaveActive") {
            let args = inside(&rest[name.len() + 1..]);
            rest = &rest[name.len() + 1 + args.len()..];
        } else {
            out.push_str(name);
            rest = &rest[name.len()..];
        }
    }
    out + rest
}

/// The unmarked indices of `src` that differ between lanes, each once, with how often it is used.
fn unmarked(src: &str) -> Vec<(String, usize)> {
    let code: String = src.lines().map(|l| l.split("//").next().unwrap()).collect::<Vec<_>>().join("\n");
    let mut made_of: HashMap<&str, Vec<&str>> = HashMap::new();
    let kept: Vec<(&str, String)> = code
        .split([';', '{', '}'])
        .filter_map(|line| line.split_once(" = "))
        .filter_map(|(to, from)| Some((names(to).last().filter(|_| !to.contains('['))?, of_lanes(from))))
        .collect();
    for (to, from) in &kept {
        for v in names(from) {
            made_of.entry(v).or_default().push(to);
        }
    }
    let mut todo = vec!["WaveGetLaneIndex", "gl_LocalInvocationIndex", "gl_LocalInvocationID"];
    todo.extend(code.split("RayQuery<").skip(1).filter_map(|q| names(q.split_once('>')?.1).next()));
    let mut own: HashSet<&str> = todo.iter().copied().collect();
    while let Some(v) = todo.pop() {
        for &to in made_of.get(v).into_iter().flatten() {
            if own.insert(to) {
                todo.push(to);
            }
        }
    }
    let mut found: Vec<(String, usize)> = Vec::new();
    for (at, call) in code.match_indices("heap_") {
        let name = names(&code[at..]).next().unwrap();
        let Some(args) = code[at + name.len()..].strip_prefix('(') else { continue };
        let index = inside(args);
        let part_of_a_name = code[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
        // Its declaration, a marked index, or a form that marks it (`*_nu`).
        if part_of_a_name || index.starts_with("uint ") || index.starts_with("NonUniform") || name.ends_with("_nu") {
            continue;
        }
        debug_assert_eq!(call, "heap_");
        if names(&of_lanes(index)).any(|v| own.contains(v)) {
            match found.iter_mut().find(|f| f.0 == index) {
                Some(f) => f.1 += 1,
                None => found.push((index.to_owned(), 1)),
            }
        }
    }
    found
}

#[test]
fn the_check_tells_a_lanes_index_from_the_waves() {
    let shader = |index: &str, read: &str| {
        format!(
            "uint a = WaveGetLaneIndex(); uint first = WaveReadLaneFirst(a * 4u);\n\
             uint slot = heap_raw(3u).Load({index}); // slot = a\n{read}(slot).Load(0u);"
        )
    };
    assert_eq!(unmarked(&shader("a * 4u", "heap_raw")), [("slot".to_owned(), 1)]);
    assert_eq!(unmarked(&shader("a * 4u", "heap_raw_nu")), []);
    assert_eq!(unmarked(&shader("first", "heap_raw")), []);
    assert_eq!(unmarked("RayQuery<0> q; uint i = q.CommittedInstanceID(); heap_raw(min(i, 9u));").len(), 1);
}

#[path = "../../../apps/jaxe/tight_guards.rs"]
mod tight_guards;

/// The build stops on a tight ray program whose guard is there by name alone: then two of its four files are one.
#[test]
fn a_tight_ray_program_with_a_dead_guard_stops_the_build() {
    let made = |codes: [&str; 4]| {
        let names = ["the plain one", "ray-binning-guard", "ray-limit", "ray-binning-limit"];
        names.into_iter().zip(codes).map(|(name, code)| (name.to_owned(), code.as_bytes().to_vec())).collect::<Vec<_>>()
    };
    assert_eq!(tight_guards::all_different(&made(["plain", "guard", "limit", "both"])), Ok(()));
    for (codes, pair) in [
        (["plain", "plain", "limit", "both"], ["ray-binning-guard", "the plain one"]),
        (["plain", "guard", "limit", "limit"], ["ray-binning-limit", "ray-limit"]),
        (["plain", "guard", "limit", "guard"], ["ray-binning-limit", "ray-binning-guard"]),
        (["plain", "guard", "limit", "plain"], ["ray-binning-limit", "the plain one"]),
    ] {
        let why = tight_guards::all_different(&made(codes)).unwrap_err();
        assert!(pair.iter().all(|name| why.contains(name)), "{why}");
    }
}

#[test]
fn a_tight_text_stands_only_for_the_text_it_was_compared_with() {
    let (name, base) = ("fast-cs/a25ed0e3d4d521ba.compute.hlsl", "float h = 1.0f;\n");
    let text = format!("// A head.\n{}\nfloat h = 1;\n", tight_guards::base_line(name, base));
    assert_eq!(tight_guards::names_base(&text, name, base), Ok(()));
    // Git's line ends on Windows are no change, in either of the two.
    assert_eq!(tight_guards::names_base(&text.replace('\n', "\r\n"), name, &base.replace('\n', "\r\n")), Ok(()));
    for (text, name, base, why) in [
        (&text[..], name, "float h = 2.0f;\n", "is not the text this one was compared with"),
        (&text[..], "a25ed0e3d4d521ba.compute.hlsl", base, "it stands for a25ed0e3d4d521ba.compute.hlsl and says"),
        ("float h = 1;\n", name, base, "does not say what it was compared with"),
    ] {
        let found = tight_guards::names_base(text, name, base).unwrap_err();
        assert!(found.contains(why), "{found}");
    }
}

/// Each tight text with the base in the tree now, as the build script picks it.
#[test]
fn the_tight_texts_were_compared_with_todays() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    let mut failures = Vec::new();
    for file in std::fs::read_dir(root.join("tight")).unwrap() {
        let name = file.unwrap().file_name().into_string().unwrap();
        if !name.ends_with(".hlsl") {
            continue;
        }
        let fast = format!("fast-cs/{name}");
        let base = if root.join(&fast).is_file() { fast } else { name.clone() };
        let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
        if let Err(why) = tight_guards::names_base(&read(&format!("tight/{name}")), &base, &read(&base)) {
            failures.push(format!("tight/{name}: {why}"));
        }
    }
    failures.sort();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The ray programs that keep the hit triangle's vertices read three views by the hit's record: its
/// indices, its vertices and its material. Reading another lane's vertices bends the reflections and
/// the bounced light of whatever the neighbouring rays hit.
#[test]
fn views_a_hit_names_are_marked_as_different_between_lanes() {
    // Read by hand: one slot of the program's table, or 0 on lanes that do not reach the read.
    const ONE_SLOT: &[(&str, &str)] = &[
        ("191ecaed66eea3b1.compute.hlsl", "w.x"),
        ("fast-cs/191ecaed66eea3b1.compute.hlsl", "min(x >> 5u, TITLE_SLOTS_END)"),
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    let (mut checked, mut failures) = (0, Vec::new());
    for dir in ["", "fast-cs", "finalgather", "lighting-history", "shader-work", "tight"] {
        for file in std::fs::read_dir(root.join(dir)).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|e| e != "hlsl") {
                continue;
            }
            let name = path.strip_prefix(&root).unwrap().to_str().unwrap().replace('\\', "/");
            let src = std::fs::read_to_string(&path).unwrap();
            checked += usize::from(src.contains("heap_"));
            // A tight text reads what the text it stands in for reads.
            let read = name.replace("tight/", "fast-cs/");
            for (index, uses) in unmarked(&src) {
                if !ONE_SLOT.contains(&(&name, &index)) && !ONE_SLOT.contains(&(&read, &index)) {
                    failures.push(format!("{name}: {index}, {uses} uses"));
                }
            }
        }
    }
    assert!(checked >= 60, "{checked}");
    failures.sort();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
