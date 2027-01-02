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

#[path = "../../../apps/bunt-engine/ray_guards.rs"]
mod ray_guards;
#[path = "../../../apps/bunt-engine/tight_guards.rs"]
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

/// The release's shaders come from whatever DXC the newest Windows Kit of the machine has. Two tight texts give today's
/// bits with one version of it, so the build says when it is another.
#[test]
fn the_build_says_when_its_dxc_is_not_the_compared_one() {
    // What `dxc --version` prints: the newest Kit's on windows-2025, one of NuGet, and the one of these checks on Linux.
    let kit = "dxcompiler.dll: 1.9(5184-21d28f72)(1.9.2602.17) - 1.9.2602.17 (21d28f727)";
    assert_eq!(tight_guards::other_compiler(kit), None);
    for (version, number) in [
        ("dxcompiler.dll: 1.9(1-d355aa83)(1.9.2602.24) - 1.9.2602.24 (d355aa836)\n", "DXC 1.9.2602.24,"),
        ("libdxcompiler.so: 1.10(1.10.2611.0)", "DXC 1.10.2611.0,"),
        ("dxcompiler.dll: 1.9 - 1.9.2602.170 (21d28f727)", "DXC 1.9.2602.170,"),
        ("a build of my own\nof today", "DXC a build of my own,"),
        ("", "DXC no version,"),
    ] {
        let said = tight_guards::other_compiler(version).unwrap_or_default();
        assert!(said.contains(number) && said.contains(tight_guards::COMPARED_WITH) && !said.contains('\n'), "{version}: {said}");
    }
}

/// What DXC lists of the loop that counts the lanes of each bin, short: `turn` ends it.
fn counting_loop(turn: &str) -> String {
    format!(
        "; no more of the head\n\ndefine void @main() {{\n  %1 = call i32 @dx.op.rawBufferLoad.i32(i32 139)\n  br label %2\n\n\
         ; <label>:2                                       ; preds = %5, %0\n  %3 = phi i32 [ 0, %0 ], [ %6, %5 ]\n  \
         %4 = call i1 @dx.op.waveIsFirstLane(i32 110)  ; WaveIsFirstLane()\n  br i1 %4, label %9, label %5\n\n\
         ; <label>:9                                       ; preds = %2\n  %10 = icmp ult i32 %3, 77\n  br label %5\n\n\
         ; <label>:5                                       ; preds = %9, %2\n  %6 = add i32 %3, 1\n  {turn}\n\n\
         ; <label>:8                                       ; preds = %5\n  ret void\n}}\n\n; the rest\n"
    )
}

/// A ray program has to come to an end on a card whatever its waves do: DXC and the driver move questions about the
/// wave, and a loop that hangs on one alone ran for ever in another port.
#[test]
fn every_loop_of_a_ray_program_ends_by_a_count() {
    let read = |turn: &str| ray_guards::Guards::read(&counting_loop(turn));
    let today = read("%7 = icmp ult i32 %6, 4096\n  %11 = and i1 %4, %7\n  br i1 %11, label %2, label %8").unwrap();
    assert_eq!((today.walks.len(), &today.others[..]), (0, &[Some(4096)][..]));
    for (turn, most) in [
        ("%7 = icmp ugt i32 %6, 4095\n  %11 = or i1 %7, %4\n  br i1 %11, label %8, label %2", Some(4095)),
        ("%7 = icmp eq i32 %6, 32\n  br i1 %7, label %8, label %2", Some(32)),
        ("%7 = icmp ule i32 9, %6\n  %11 = xor i1 %7, true\n  br i1 %11, label %2, label %8", Some(9)),
        // Against a word of the title's: it ends, and no number says when.
        ("%7 = icmp ult i32 %6, %1\n  br i1 %7, label %2, label %8", None),
    ] {
        let read = read(turn).unwrap();
        assert_eq!(read.others, [most], "{turn}");
        assert_eq!(read.keep(&today).is_ok(), most.is_some(), "{turn}");
    }
    let why = read("%7 = icmp ult i32 %6, 9000\n  br i1 %7, label %2, label %8").unwrap().keep(&today).unwrap_err();
    assert!(why.contains("9000 turns, today's 4096"), "{why}");
    for turn in [
        // By the wave alone, as the tight texts had it.
        "br i1 %4, label %2, label %8",
        // The count and the wave have to agree, and the wave may never.
        "%7 = icmp ult i32 %6, 4096\n  %11 = or i1 %4, %7\n  br i1 %11, label %2, label %8",
        // A count that is asked the wrong way round, one that stands still, and one that needs the wave's word too.
        "%7 = icmp ult i32 %6, 4096\n  br i1 %7, label %8, label %2",
        "%7 = icmp ult i32 %1, 4096\n  br i1 %7, label %2, label %8",
        "%7 = and i1 %10, %4\n  br i1 %7, label %8, label %2",
    ] {
        assert!(read(turn).unwrap_err().contains("a loop without a count that ends it"), "{turn}");
    }
}

/// What DXC lists of two rays in a row, short. Each goes along the same three numbers from the same place, and `asked`
/// says what the second one is asked before it is traced.
fn two_rays(asked: &str) -> String {
    let trace = "call void @dx.op.rayQuery_TraceRayInline(i32 179, i32 %9, %dx.types.Handle %8, i32 16, i32 218, \
                 float %1, float %2, float %3, float 0.000000e+00, float %4, float %5, float %6, float 1.000000e+02)";
    let first: String = (1..=6)
        .map(|n| format!("  %{0} = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %{n})  ; IsFinite(value)\n", n + 10))
        .collect();
    let all = "  %21 = and i1 %11, %12\n  %22 = and i1 %21, %13\n  %23 = and i1 %22, %14\n  %24 = and i1 %23, %15\n  \
               %25 = and i1 %24, %16\n  %31 = fcmp fast une float %4, 0.000000e+00\n  \
               %32 = fcmp fast une float %5, 0.000000e+00\n  %33 = fcmp fast une float %6, 0.000000e+00\n  \
               %34 = or i1 %31, %32\n  %35 = or i1 %33, %34\n  %36 = and i1 %25, %35\n";
    let values: String = (1..=6).map(|n| format!("  %{n} = call float @dx.op.loadInput.f32(i32 {n})\n")).collect();
    format!(
        "\ndefine void @main() {{\n{values}{first}{all}  br i1 %36, label %40, label %41\n\n\
         ; <label>:40                                      ; preds = %0\n  {trace}\n  br label %41\n\n\
         ; <label>:41                                      ; preds = %40, %0\n{asked}\n\n\
         ; <label>:42                                      ; preds = %41\n  {trace}\n  br label %43\n\n\
         ; <label>:43                                      ; preds = %42, %41\n  ret void\n}}\n"
    )
}

/// On RDNA 4 a ray with an infinite number in it never comes back. Each of today's rays is asked, so each of the tight
/// ones has to be: not the program once, and not as many times as there are rays.
#[test]
fn a_ray_that_is_not_asked_for_its_numbers_stops_the_build() {
    let read = |asked: &str| ray_guards::Guards::read(&two_rays(asked)).unwrap();
    let today = read("  br i1 %36, label %42, label %43");
    assert_eq!(today.rays, [[true; 4]; 2]);
    // The same by the numbers' bits, the largest of them, and a question whose answer comes another way.
    let size = |n: usize| format!("  %{0} = bitcast float %{n} to i32\n  %{1} = and i32 %{0}, 2147483647\n", n + 50, n + 60);
    let largest = "  %71 = call i32 @dx.op.binary.i32(i32 39, i32 %61, i32 %62)  ; UMax(a,b)\n  \
                   %72 = call i32 @dx.op.binary.i32(i32 39, i32 %71, i32 %63)  ; UMax(a,b)\n  \
                   %73 = call i32 @dx.op.binary.i32(i32 39, i32 %72, i32 %64)  ; UMax(a,b)\n  \
                   %74 = call i32 @dx.op.binary.i32(i32 39, i32 %73, i32 %65)  ; UMax(a,b)\n";
    let bits = |last: &str, limit: u32| {
        let sizes: String = (1..=6).map(size).collect();
        format!(
            "{sizes}{largest}  %75 = call i32 @dx.op.binary.i32(i32 39, i32 %74, i32 {last})  ; UMax(a,b)\n  \
             %76 = icmp ult i32 %75, {limit}\n  %77 = or i32 %54, %55\n  %78 = or i32 %77, %56\n  \
             %79 = and i32 %78, 2147483647\n  %80 = icmp eq i32 %79, 0\n  %81 = xor i1 %80, true\n  \
             %82 = and i1 %76, %81\n  br i1 %82, label %42, label %43"
        )
    };
    assert_eq!(read(&bits("%66", 0x7f80_0000)), today);
    for (asked, lost) in [
        // No question at all, the answer the wrong way round, and one number that none of them names.
        ("  br i1 true, label %42, label %43".to_owned(), "an infinity or a NaN"),
        ("  br i1 %36, label %43, label %42".to_owned(), "an infinity or a NaN"),
        ("  %37 = or i1 %36, %11\n  br i1 %37, label %42, label %43".to_owned(), "an infinity or a NaN"),
        ("  %37 = and i1 %24, %35\n  br i1 %37, label %42, label %43".to_owned(), "an infinity or a NaN"),
        (bits("%65", 0x7f80_0000), "an infinity or a NaN"),
        // Infinity goes through, and a direction of zeros.
        (bits("%66", 0x7f80_0001), "an infinity or a NaN"),
        ("  br i1 %25, label %42, label %43".to_owned(), "a direction of zeros"),
    ] {
        let why = read(&asked).keep(&today).unwrap_err();
        assert!(why.contains("ray 2 is traced without a question for") && why.contains(lost), "{asked}\n{why}");
        // Where today's does not ask either, as without the guard's switch, nothing is lost.
        assert_eq!(read(&asked).keep(&read("  br i1 true, label %42, label %43")), Ok(()), "{asked}");
    }
}

/// A ray's walk over its candidates: as many turns as `cap` lets it take.
#[test]
fn a_ray_may_not_walk_longer_than_todays() {
    let read = |cap: &str| {
        let text = counting_loop("%7 = icmp ult i32 %6, %12\n  br i1 %7, label %2, label %8")
            .replace("  br label %2\n\n; <label>:2 ", &format!("  {cap}\n  br label %2\n\n; <label>:2 "))
            .replace("  %10 = icmp", "  %13 = call i1 @dx.op.rayQuery_Proceed.i1(i32 180, i32 %1)\n  %10 = icmp");
        ray_guards::Guards::read(&text).unwrap()
    };
    let today = read("%12 = call i32 @dx.op.binary.i32(i32 40, i32 %1, i32 4095)  ; UMin(a,b)");
    assert_eq!((&today.walks[..], today.others.len()), (&[Some(4095)][..], 0));
    for (cap, why) in [
        ("%12 = call i32 @dx.op.binary.i32(i32 40, i32 %1, i32 65535)  ; UMin(a,b)", "65535 turns, today's 4095"),
        ("%12 = call i32 @dx.op.binary.i32(i32 39, i32 %1, i32 4095)  ; UMax(a,b)", "as the title says, today's 4095"),
        ("%12 = add i32 %1, 0", "as the title says, today's 4095"),
    ] {
        let found = read(cap).keep(&today).unwrap_err();
        assert!(found.contains(why), "{cap}: {found}");
        assert_eq!(today.keep(&read(cap)), Ok(()));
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
