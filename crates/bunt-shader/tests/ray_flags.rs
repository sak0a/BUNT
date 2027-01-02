//! Every hand-written ray query says that it meets no procedural geometry, as the translated
//! ones do (`emit/rayquery.rs`), and the structures hold none.

use std::path::{Path, PathBuf};

fn files(dir: &Path, kinds: &[&str], out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for path in entries.map(|entry| entry.unwrap().path()) {
        if path.is_dir() {
            files(&path, kinds, out);
        } else if path.extension().is_some_and(|e| kinds.iter().any(|k| e == *k)) {
            out.push(path);
        }
    }
}

/// The text of the files below `dir`, each without its comment lines.
fn sources(dir: &str, kinds: &[&str]) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    files(&Path::new(env!("CARGO_MANIFEST_DIR")).join(dir), kinds, &mut found);
    found.sort();
    found
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.lines().filter(|l| !l.trim_start().starts_with("//"));
            let code = code.collect::<Vec<_>>().join("\n");
            (path, code)
        })
        .collect()
}

/// The flags each `RayQuery<..>` of `code` is declared with.
fn declared(code: &str) -> impl Iterator<Item = &str> {
    code.match_indices("RayQuery<").map(|(at, name)| {
        let flags = &code[at + name.len()..];
        &flags[..flags.find('>').expect("the end of the flags")]
    })
}

#[test]
fn every_replacements_ray_query_skips_procedural_geometry() {
    let mut queries = 0;
    let mut without = Vec::new();
    for (path, code) in sources("../../shaders/replace", &["hlsl", "hlsli"]) {
        let missing = declared(&code)
            .inspect(|_| queries += 1)
            .filter(|flags| !flags.split('|').any(|f| f.trim() == "RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES"))
            .count();
        if missing != 0 {
            without.push((path.file_name().unwrap().to_string_lossy().into_owned(), missing));
        }
    }
    assert!(queries > 300, "{queries} found");
    assert!(without.is_empty(), "without the flag: {without:?}");
}

/// The flag leaves a hit out where there is procedural geometry. The one place that gives a build
/// its geometry makes triangles of it, and refuses a title's record of another kind
/// (`bunt-gpu` `rt.rs` `describe`, tested there).
#[test]
fn the_structures_are_given_triangles_alone() {
    let given = |kind: &str| -> usize {
        let name = format!("D3D12_RAYTRACING_GEOMETRY_TYPE_{kind}");
        sources("../bunt-gpu/src", &["rs"])
            .iter()
            .chain(&sources("../../apps/bunt-engine/src", &["rs"]))
            .map(|(_, code)| {
                code.matches(&format!("Type: {name}")).count()
                    + code.matches(&format!("Type = {name}")).count()
            })
            .sum()
    };
    assert!(given("TRIANGLES") >= 1);
    assert_eq!(given("PROCEDURAL_PRIMITIVE_AABBS"), 0);
}
