//! Exports the two data symbols the D3D12 loader reads to pick the Agility
//! SDK's runtime (`src/agility.rs`), and compiles the replacement shaders.
//!
//! The replacement shaders (`shaders/replace/`, its `README.md`) are loaded
//! by the layer from `target/shader-replace/`, compiled. They are compiled
//! here so that no build of the program leaves them out or behind their
//! sources: each `<16 hex>.<stage>.hlsl` into `<16 hex>.<stage>.dxil` when
//! that is missing or older than the source or than any include (`*.hlsli`,
//! `*.h` under `shaders/`); and a `.views` or `.interface` file beside a
//! source is copied beside the output. A file that fails, or is misnamed,
//! fails the build.
//!
//! The compiler is dxc: the one `DXC` names, else on a Windows host the
//! newest of the Windows Kits, else `dxc` on the path. Flags: `-O3` (dxc's
//! default, stated); validation on, which also writes the container's hash
//! (native D3D12 refuses a container without one outside developer mode);
//! `-Qstrip_reflect` drops the reflection part, which no runtime reads.
//!
//! The script runs again when anything under `shaders/` changes, and when
//! the output folder does: a compiled file taken out of it (to see a fault
//! go with a replacement) is put back by the next build. A build that
//! wrote into that folder is therefore followed by one more run of the
//! script, which writes nothing.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

mod ray_guards;
mod tight_guards;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Cargo reads the repository's .cargo/config.toml only when it is started inside it.
    println!("cargo:rerun-if-env-changed=MIMALLOC_DEFINES");
    if std::env::var_os("MIMALLOC_DEFINES").is_none() {
        println!(
            "cargo:warning=MIMALLOC_DEFINES of .cargo/config.toml is missing: blocks of 80 to 512 KiB will cost \
             about ten times as much. Start cargo inside the repository."
        );
    }
    steam_input_runtime();
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/EXPORT:D3D12SDKVersion,DATA");
        println!("cargo:rustc-link-arg-bins=/EXPORT:D3D12SDKPath,DATA");
        // Live texture overrides for native mods (`src/texture_api.rs`).
        for f in ["api_version", "list", "override", "clear"] {
            println!("cargo:rustc-link-arg-bins=/EXPORT:larp_texture_{f}");
        }
        // Exports from an executable need no import library: none is
        // written (link.exe's "Creating library" line, a build warning
        // where the tools' messages are not in English).
        println!("cargo:rustc-link-arg-bins=/NOIMPLIB");
        println!("cargo:rustc-link-arg-bins=/NOEXP");
    }
    replacements();
}

/// With the Steam Input feature, keep the runtime DLL, action manifest, and
/// one-time installation patch beside the executable.
fn steam_input_runtime() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_STEAM_INPUT");
    if std::env::var_os("CARGO_FEATURE_STEAM_INPUT").is_none() {
        return;
    }
    // steam_api64.dll is loaded the first time Steam Input is used, not at start: without it beside bunt-engine.exe
    // (every install but those that picked Steam Controller Support) the program would not start at all.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:steam_api64.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let profile = out
        .ancestors()
        .nth(3)
        .expect("OUT_DIR is below the target profile");
    let build = profile.join("build");
    let dll = std::fs::read_dir(&build)
        .unwrap_or_else(|e| panic!("{}: {e}", build.display()))
        .flatten()
        .map(|entry| entry.path().join("out/steam_api64.dll"))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("Steam Input is enabled but steam_api64.dll was not built"));
    println!("cargo:rerun-if-changed={}", dll.display());
    let destination = profile.join("steam_api64.dll");
    std::fs::copy(&dll, &destination)
        .unwrap_or_else(|e| panic!("{}: {e}", destination.display()));

    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let manifest = repo.join("release/steam-controller-support/steam-controller-support.vdf");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let manifest_out = profile.join("steam-controller-support/steam-controller-support.vdf");
    std::fs::create_dir_all(manifest_out.parent().expect("manifest has a parent"))
        .unwrap_or_else(|e| panic!("{}: {e}", manifest_out.display()));
    std::fs::copy(&manifest, &manifest_out)
        .unwrap_or_else(|e| panic!("{}: {e}", manifest_out.display()));
}

/// A replacement's stage names and dxc's target profiles.
const STAGES: [(&str, &str); 4] = [
    ("compute", "cs_6_6"),
    ("pixel", "ps_6_6"),
    ("vertex", "vs_6_6"),
    ("mesh", "ms_6_6"),
];

/// The target profile of a file named `<16 hex>.<stage>` (without its
/// extension); `None` for any other name.
fn profile(name: &str) -> Option<&'static str> {
    let (hash, stage) = name.split_once('.')?;
    if hash.len() != 16
        || !hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    STAGES.iter().find(|(s, _)| *s == stage).map(|(_, p)| *p)
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The newest include under `dir`, by modification time.
fn newest_include(dir: &Path, newest: &mut Option<SystemTime>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            newest_include(&path, newest);
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("hlsli" | "h")
        ) {
            *newest = (*newest).max(modified(&path));
        }
    }
}

fn dxc() -> PathBuf {
    if let Some(named) = std::env::var_os("DXC").filter(|d| !d.is_empty()) {
        return named.into();
    }
    #[cfg(windows)]
    {
        let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
        let mut found: Vec<PathBuf> = std::fs::read_dir(kits)
            .into_iter()
            .flatten()
            .flatten()
            .map(|version| version.path().join("x64").join("dxc.exe"))
            .filter(|exe| exe.is_file())
            .collect();
        found.sort();
        if let Some(newest) = found.pop() {
            return newest;
        }
    }
    "dxc".into()
}

// Tie the atlas format to the actual compiler output, including Radeon
// variants. Never issue a new stamp for a previously compiled file.
fn lit_atlas_source(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|s| s.contains("shadow_atlas_byte.hlsli"))
}

fn atlas_stamp(path: &Path) -> std::io::Result<String> {
    let digest = blake3::hash(&std::fs::read(path)?);
    Ok(format!("{} {digest}", path.file_name().unwrap().to_string_lossy()))
}

fn atlas_current(source: &Path, output: &Path) -> bool {
    !lit_atlas_source(source)
        || atlas_stamp(output).is_ok_and(|expected| {
            std::fs::read_to_string(output.with_extension("lit-v1")).is_ok_and(|s| s == expected)
        })
}

/// One file compiled; written beside the output and renamed, so a reader
/// never sees half a file, and on failure the old output stays.
fn compile(
    dxc: &Path,
    include_dir: &Path,
    from: &Path,
    to: &Path,
    profile: &str,
    defines: &[&str],
) -> Result<(), String> {
    let part = to.with_extension("dxil.part");
    let mut command = Command::new(dxc);
    if to.parent().and_then(Path::file_name) == Some(std::ffi::OsStr::new("finalgather-static")) {
        command.arg("-DBUNT_FIXED_PARITY=1");
    }
    // Programs of the title written anew: sums and products worked out as written, as its own are.
    if to.parent().and_then(Path::file_name) == Some(std::ffi::OsStr::new("by-hand")) {
        command.arg("-Gis");
    }
    let run = command
        .args([
            "-nologo",
            "-T",
            profile,
            "-E",
            "main",
            "-HV",
            "2021",
            "-O3",
            "-Qstrip_reflect",
        ])
        .args(defines.iter().flat_map(|&symbol| ["-D", symbol]))
        .arg("-I")
        .arg(include_dir)
        .arg(from)
        .arg("-Fo")
        .arg(&part)
        .output()
        .map_err(|e| {
            format!(
                "dxc ({}) did not start: {e}; name the compiler in DXC",
                dxc.display()
            )
        })?;
    if !run.status.success() {
        return Err(format!(
            "{}:\n{}",
            from.display(),
            String::from_utf8_lossy(&run.stderr)
        ));
    }
    std::fs::rename(&part, to).map_err(|e| format!("{}: {e}", to.display()))?;
    if lit_atlas_source(from) {
        atlas_stamp(to)
            .and_then(|stamp| std::fs::write(to.with_extension("lit-v1"), stamp))
            .map_err(|e| format!("{}: {e}", to.display()))?;
    }
    Ok(())
}

fn replacements() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    // Every profile writes the same files: a second build waits here, then
    // finds them made. The lock ends with this function, also when it fails,
    // and its file stays out of the packaged folder.
    let target = repo.join("target");
    std::fs::create_dir_all(&target).expect("create the target folder");
    let lock = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(target.join("shader-replace.lock"))
        .expect("open the replacement shader lock");
    if let Err(e) = lock.lock() {
        println!("cargo:warning=replacement shaders built without a lock: {e}");
    }
    replacements_in(
        &repo.join("shaders").join("replace"),
        &repo.join("target").join("shader-replace"),
    );
    replacements_in(
        &repo.join("shaders").join("replace").join("finalgather"),
        &repo.join("target").join("shader-replace").join("finalgather"),
    );
    replacements_in(
        &repo.join("shaders").join("replace").join("finalgather"),
        &repo.join("target").join("shader-replace").join("finalgather-static"),
    );
    // Variants read in place of a replacement by a launch switch (the final pass with the title's vignette,
    // unless BUNT_VIGNETTE=off).
    replacements_in(
        &repo.join("shaders").join("replace").join("vignette"),
        &repo.join("target").join("shader-replace").join("vignette"),
    );
    // ReVIctory kernels use BUNT table slots and the original shader layout.
    replacements_in(
        &repo.join("shaders").join("replace").join("shader-work"),
        &repo.join("target").join("shader-replace").join("shader-work"),
    );
    // Keep the 32-lane NVIDIA classifiers out of the default shader set.
    replacements_in(
        &repo.join("shaders").join("replace").join("nvidia"),
        &repo.join("target").join("shader-replace").join("nvidia"),
    );
    // Opt-in structured -O3 / native Wave32 compute replacements (`BUNT_FAST_COMPUTE_SHADERS=1`).
    // Ported from victory-bogdy V2.4 (`vb-engine`, GPL-3.0-or-later) and `larp-sousa` (upstream #6164,
    // GPL-3.0-or-later).
    replacements_in(
        &repo.join("shaders").join("replace").join("fast-cs"),
        &repo.join("target").join("shader-replace").join("fast-cs"),
    );
    // Programs of the title written anew by others (`BUNT_BY_HAND_SHADERS`).
    replacements_in(
        &repo.join("shaders").join("replace").join("by-hand"),
        &repo.join("target").join("shader-replace").join("by-hand"),
    );
    lighting_variants(
        &repo.join("shaders").join("replace"),
        &repo.join("target").join("shader-replace"),
    );
}

/// Keep optional temporal filters separate from the standard and Radeon packs.
fn lighting_variants(src: &Path, root: &Path) {
    let out = root.join("radeon-lighting");
    println!("cargo:rerun-if-env-changed=BUNT_LIGHTING_DXC");
    let compiler = dxc();
    // The RX 9070 XT capture used a newer DXC for these four shadows.
    let shadow_compiler = std::env::var_os("BUNT_LIGHTING_DXC")
        .filter(|s| !s.is_empty())
        .map_or_else(|| compiler.clone(), PathBuf::from);
    let mut newest = modified(&Path::new(env!("CARGO_MANIFEST_DIR")).join("build.rs"));
    newest_include(src.parent().expect("shaders directory"), &mut newest);
    // A compiler path change can select an older binary. Keep this stamp
    // outside shader-replace so it never gets packaged or loaded as DXIL.
    let stamp_path = out.parent().unwrap().with_file_name("radeon-compilers.txt");
    let compilers = format!("{compiler:?}\n{shadow_compiler:?}");
    let changed = std::fs::read_to_string(&stamp_path).ok().as_ref() != Some(&compilers);
    let compile_variant = |dxc: &Path, folder: &str, hash: &str, dest: &Path, flags: &[&str]| {
        let path = src.join(folder).join(format!("{hash}.compute.hlsl"));
        assert!(path.is_file(), "missing {}", path.display());
        std::fs::create_dir_all(dest).expect("create lighting variant folder");
        let to = dest.join(format!("{hash}.compute.dxil"));
        let stamp = modified(&path).max(newest).max(modified(dxc));
        if !changed && modified(&to).is_some_and(|made| Some(made) >= stamp)
            && atlas_current(&path, &to)
        {
            return;
        }
        compile(dxc, src, &path, &to, "cs_6_6", flags).unwrap_or_else(|e| panic!("{e}"));
    };
    // Pair this optional variant with the exact base DXIL. A custom shader
    // dropped into the pack must never pick up an unrelated guard.
    let binning = "6d7fe7745ab9c6d8";
    let base = std::fs::read(root.join(format!("{binning}.compute.dxil"))).expect("ray binning DXIL");
    let key = blake3::hash(&base).to_hex();
    compile_variant(
        &compiler,
        "",
        binning,
        &root.join("ray-binning-guard").join(&key[..16]),
        &["BUNT_RAY_BINNING_GUARD=1"],
    );
    // BUNT_RAY_SOUND: every replacement that traces once more, with a ray that has an infinity in it
    // or no direction as a miss. The ray binning and the probe trace have variants of their own for
    // it. The text that puts the check first stays outside shader-replace, as the stamp above.
    let traces = |path: &Path| {
        std::fs::read_to_string(path)
            .is_ok_and(|s| s.contains("TraceRayInline(") || s.contains("trace_shadow_rays.hlsli"))
    };
    let compile_sound = |dxc: &Path, pack: &Path, hash: &str, flags: &[&str]| {
        let path = src.join(format!("{hash}.compute.hlsl"));
        if matches!(hash, "6d7fe7745ab9c6d8" | "f22a76fcb967ee59") || !traces(&path) {
            return;
        }
        let base = std::fs::read(pack.join(format!("{hash}.compute.dxil"))).expect("base DXIL");
        let key = blake3::hash(&base).to_hex();
        let dest = pack.join("ray-sound").join(&key[..16]);
        std::fs::create_dir_all(&dest).expect("create ray check folder");
        let to = dest.join(format!("{hash}.compute.dxil"));
        let stamp = modified(&path).max(newest).max(modified(dxc));
        if !changed && modified(&to).is_some_and(|made| Some(made) >= stamp) && atlas_current(&path, &to) {
            return;
        }
        let text = root.with_file_name("ray-sound.hlsl");
        std::fs::write(&text, format!("#include \"ray_sound.hlsli\"\n#include \"{hash}.compute.hlsl\"\n"))
            .expect("write the ray check's text");
        compile(dxc, src, &text, &to, "cs_6_6", flags).unwrap_or_else(|e| panic!("{hash}: {e}"));
        if lit_atlas_source(&path) {
            let stamp = atlas_stamp(&to).expect("read the ray check's DXIL");
            std::fs::write(to.with_extension("lit-v1"), stamp).expect("write its atlas stamp");
        }
    };
    let mut sources: Vec<_> = std::fs::read_dir(src)
        .expect("replacement shaders")
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".compute.hlsl").map(str::to_owned))
        .collect();
    sources.sort();
    for hash in &sources {
        compile_sound(&compiler, root, hash, &[]);
    }
    for hash in include_str!("../../shaders/replace/volume-work.txt").lines() {
        let base = std::fs::read(root.join(format!("{hash}.compute.dxil")))
            .expect("water volume base DXIL");
        let key = blake3::hash(&base).to_hex();
        compile_variant(
            &compiler,
            "",
            hash,
            &root.join("volume-work").join(&key[..16]),
            &["BUNT_VOLUME_WORK=1"],
        );
    }
    // Keep miss variants separate and tied to the exact bundled base. Their
    // resource interfaces deliberately omit the native .views sidecars.
    for hash in include_str!("../../shaders/replace/polaris-compute.txt").lines() {
        let base = std::fs::read(root.join(format!("{hash}.compute.dxil")))
            .expect("Polaris base DXIL");
        let key = blake3::hash(&base).to_hex();
        compile_variant(
            &compiler,
            "",
            hash,
            &root.join("polaris").join(&key[..16]),
            &["BUNT_POLARIS_NO_RT=1"],
        );
        if include_str!("../../shaders/replace/contact-programs.txt")
            .lines()
            .any(|id| id == hash)
        {
            for (tier, name) in [(1, "low"), (2, "medium"), (3, "high")] {
                compile_variant(
                    &compiler,
                    "",
                    hash,
                    &root.join("contact").join(name).join(&key[..16]),
                    &["BUNT_POLARIS_NO_RT=1", &format!("BUNT_CONTACT_TIER={tier}")],
                );
            }
        }
    }
    let temporal = "34fb51b8a0312e82";
    let motion = "BUNT_MOTION_DENOISE=1";
    let shade = "BUNT_SHADE_DENOISE=1";
    let clear = "BUNT_GI_HALF_CLEAR=1";
    for (name, flags) in [
        ("motion-denoise", &[motion][..]),
        ("spatial-denoise", &[shade][..]),
        ("hybrid-denoise", &[motion, shade][..]),
    ] {
        let folder = root.join(name);
        compile_variant(&compiler, "fast-cs", temporal, &folder.join("fast"), flags);
        let mut flags = flags.to_vec();
        flags.push(clear);
        compile_variant(&compiler, "lighting-history", temporal, &folder, &flags);
        flags.extend(["BUNT_LIGHTING_STATS=1", "BUNT_IRRADIANCE_GUARD=1"]);
        compile_variant(&compiler, "lighting-history", temporal, &folder.join("stability"), &flags);
    }
    let build = |dxc: &Path, folder: &str, hash: &str, variant: &str, flags: &[&str]| {
        compile_variant(dxc, folder, hash, &out.join(variant), flags);
    };
    for hash in [
        "4e816e1ef600ddcf",
        "559d9f0184e15fe3",
        "b1eb5db361c10621",
        "c07823591d4c66c0",
    ] {
        build(&shadow_compiler, "", hash, "", &[]);
        compile_sound(&shadow_compiler, &out, hash, &[]);
    }
    for hash in ["f22a76fcb967ee59", "f607780aa8e502d0"] {
        build(&compiler, "", hash, "", &["precise="]);
        compile_sound(&compiler, &out, hash, &["precise="]);
    }
    // Pair each optional guard with the actual DXIL of its own pack.
    // Preserve the base's precision policy and explicit binning opt-out.
    for (folder, flags) in [
        ("ray-limit", &["RDNA4_RAY_LIMIT=1"][..]),
        ("ray-binning-limit", &["RDNA4_RAY_LIMIT=1", "BUNT_RAY_BINNING_GUARD=1"][..]),
    ] {
        compile_variant(&compiler, "", binning, &root.join(folder).join(&key[..16]), flags);
    }
    let probe = "f22a76fcb967ee59";
    for (pack, relaxed) in [(root, false), (out.as_path(), true)] {
        let base = std::fs::read(pack.join(format!("{probe}.compute.dxil"))).expect("probe DXIL");
        let digest = blake3::hash(&base).to_hex();
        for (folder, finite, limit) in [
            ("probe-finite", true, false),
            ("probe-limit", false, true),
            ("probe-finite-limit", true, true),
        ] {
            let mut flags = Vec::new();
            if relaxed { flags.push("precise="); }
            if finite { flags.push("RDNA4_PROBE_FINITE=1"); }
            if limit { flags.push("RDNA4_RAY_LIMIT=1"); }
            compile_variant(&compiler, "", probe, &pack.join(folder).join(&digest[..16]), &flags);
        }
    }
    // compile() adds BUNT_FIXED_PARITY for finalgather-static.
    for hash in ["2dc364df5d3278b8", "940c2635dc1312f4"] {
        build(
            &compiler,
            "finalgather",
            hash,
            "finalgather-static",
            &["BUNT_GI_CLEAR=1", "BUNT_AGE_GUARD=1", "BUNT_GI_HALF_CLEAR=1"],
        );
        // Match only the two shipped fixed-parity layouts. A user-supplied
        // replacement or an instrumented capture must keep its own program.
        for pack in [root.join("fast-cs"), out.join("finalgather-static")] {
            let base = std::fs::read(pack.join(format!("{hash}.compute.dxil")))
                .expect("base final gather DXIL");
            let key = blake3::hash(&base).to_hex();
            let mut flags = vec![
                "BUNT_FIXED_PARITY=1",
                "BUNT_GI_CLEAR=1",
                "BUNT_AGE_GUARD=1",
                "BUNT_GI_HALF_CLEAR=1",
                "BUNT_RT_OFF_INDIRECT=1",
            ];
            for folder in ["rt-off-indirect", "rt-off-world"] {
                if folder == "rt-off-world" {
                    flags.push("BUNT_WORLD_LIGHTING=1");
                }
                compile_variant(&compiler, "finalgather", hash, &pack.join(folder).join(&key[..16]), &flags);
            }
        }
    }
    for hash in ["34fb51b8a0312e82", "f0c91b4d2578f5bf"] {
        build(
            &compiler,
            "lighting-history",
            hash,
            "lighting-history",
            &["BUNT_GI_HALF_CLEAR=1"],
        );
    }
    build(
        &compiler,
        "lighting-history",
        "34fb51b8a0312e82",
        "lighting-history/stability",
        &[
            "BUNT_GI_HALF_CLEAR=1",
            "BUNT_LIGHTING_STATS=1",
            "BUNT_IRRADIANCE_GUARD=1",
        ],
    );
    // Match each diagnostic program to the actual compiled base. Custom packs
    // and older engines keep the original counter layout.
    let reads = |base: &Path, folder: &str, hash: &str, mut flags: Vec<&str>| {
        let bytes = std::fs::read(base.join(format!("{hash}.compute.dxil")))
            .expect("base for texture read counters");
        let digest = blake3::hash(&bytes).to_hex();
        let dest = base.join("texture-reads").join(&digest[..16]);
        flags.extend(["BUNT_LIGHTING_STATS=1", "BUNT_TEXTURE_READS=1"]);
        compile_variant(&compiler, folder, hash, &dest, &flags);
    };
    for hash in ["2dc364df5d3278b8", "940c2635dc1312f4"] {
        reads(&root.join("finalgather"), "finalgather", hash, vec![]);
        reads(&root.join("finalgather-static"), "finalgather", hash, vec!["BUNT_FIXED_PARITY=1"]);
        reads(&out.join("finalgather-static"), "finalgather", hash,
            vec!["BUNT_FIXED_PARITY=1", "BUNT_GI_CLEAR=1", "BUNT_AGE_GUARD=1", clear]);
    }
    reads(&out.join("lighting-history"), "lighting-history", temporal, vec![clear]);
    // BUNT_TIGHT_COMPUTE_SHADERS: each text was compared with one exact program, so it is kept under the hash of
    // that program: the one in fast-cs, where a Radeon takes it, else the ordinary one.
    // It names that program's text, and another one in its place stops the build.
    let tight = tight_texts(src);
    if !tight.is_empty() {
        let run = Command::new(&compiler).arg("--version").output();
        let run = run.unwrap_or_else(|e| panic!("dxc ({}) did not start: {e}", compiler.display()));
        if let Some(other) = tight_guards::other_compiler(&String::from_utf8_lossy(&run.stdout)) {
            println!("cargo:warning={other}");
        }
    }
    for hash in tight {
        let name = format!("{hash}.compute.dxil");
        let key = |file: &Path| {
            let base = std::fs::read(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            blake3::hash(&base).to_hex()[..16].to_owned()
        };
        let fast = src.join("fast-cs").join(format!("{hash}.compute.hlsl")).is_file();
        let pack = if fast { root.join("fast-cs") } else { root.to_owned() };
        let text = std::fs::read_to_string(src.join("tight").join(format!("{hash}.compute.hlsl"))).expect("tight text");
        let base = format!("{}{hash}.compute.hlsl", if fast { "fast-cs/" } else { "" });
        let today = std::fs::read_to_string(src.join(&base)).unwrap_or_else(|e| panic!("{base}: {e}"));
        tight_guards::names_base(&text, &base, &today)
            .unwrap_or_else(|e| panic!("shaders/replace/tight/{hash}.compute.hlsl: {e}"));
        let dest = root.join("tight").join(key(&pack.join(&name)));
        compile_variant(&compiler, "tight", &hash, &dest, &[]);
        // The guards of the ray programs, for the tight text as above for today's. The engine takes a tight one
        // only with the guard it would have today, so a text without them is a fault.
        let guards: &[(&str, &[&str])] = match hash.as_str() {
            "6d7fe7745ab9c6d8" => &[
                ("ray-binning-guard", &["BUNT_RAY_BINNING_GUARD=1"]),
                ("ray-limit", &["RDNA4_RAY_LIMIT=1"]),
                ("ray-binning-limit", &["RDNA4_RAY_LIMIT=1", "BUNT_RAY_BINNING_GUARD=1"]),
            ],
            "f22a76fcb967ee59" => &[
                ("probe-finite", &["RDNA4_PROBE_FINITE=1"]),
                ("probe-limit", &["RDNA4_RAY_LIMIT=1"]),
                ("probe-finite-limit", &["RDNA4_PROBE_FINITE=1", "RDNA4_RAY_LIMIT=1"]),
            ],
            _ => &[],
        };
        if guards.is_empty() {
            continue;
        }
        let plain = dest.join(&name);
        let mut made = vec![("the plain one".to_owned(), std::fs::read(&plain).expect("tight DXIL"))];
        // And each form keeps what today's with the same guards does to end, by what DXC made of both.
        let today = pack.join(&name);
        let ends_as = |today: &Path, tight: &Path, guard: &str| {
            let ends = |file: &Path| {
                let read = ray_guards::Guards::read(&listing(&compiler, file));
                read.unwrap_or_else(|e| panic!("{}: {e}", file.display()))
            };
            let there = ends(today);
            ends(tight).keep(&there).unwrap_or_else(|e| panic!("shaders/replace/tight/{hash}.compute.hlsl, {guard}: {e}"));
        };
        ends_as(&today, &plain, "no guard");
        for (folder, flags) in guards {
            for flag in *flags {
                let define = flag.trim_end_matches("=1");
                assert!(
                    text.lines().any(|line| line.trim_start().starts_with("#if") && line.contains(define)),
                    "shaders/replace/tight/{hash}.compute.hlsl has no #ifdef {define}: keep the guard of the base"
                );
            }
            let guarded = dest.join(folder).join(key(&plain));
            compile_variant(&compiler, "tight", &hash, &guarded, flags);
            ends_as(&root.join(folder).join(key(&today)).join(&name), &guarded.join(&name), folder);
            made.push(((*folder).to_owned(), std::fs::read(guarded.join(&name)).expect("guarded tight DXIL")));
        }
        tight_guards::all_different(&made).unwrap_or_else(|e| panic!("shaders/replace/tight/{hash}.compute.hlsl: {e}"));
    }
    if changed {
        std::fs::write(stamp_path, compilers).expect("record Radeon shader compilers");
    }
}

/// What DXC lists of a compiled file.
fn listing(dxc: &Path, file: &Path) -> String {
    let run = Command::new(dxc).arg("-dumpbin").arg(file).output();
    let run = run.unwrap_or_else(|e| panic!("dxc ({}) did not start: {e}", dxc.display()));
    assert!(run.status.success(), "{}: {}", file.display(), String::from_utf8_lossy(&run.stderr));
    String::from_utf8_lossy(&run.stdout).replace("\r\n", "\n")
}

/// The programs `shaders/replace/tight/` has a text for, in order. None when the folder is empty or missing.
fn tight_texts(src: &Path) -> Vec<String> {
    let mut texts: Vec<String> = std::fs::read_dir(src.join("tight"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "hlsl"))
        .map(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            name.strip_suffix(".compute.hlsl")
                .filter(|hash| profile(&format!("{hash}.compute")).is_some())
                .unwrap_or_else(|| panic!("{}: not named <16 hex digits>.compute.hlsl", path.display()))
                .to_owned()
        })
        .collect();
    texts.sort();
    texts
}

fn replacements_in(sources: &Path, out: &Path) {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let shaders = repo.join("shaders");
    let include_dir = shaders.join("replace");
    let (sources, out) = (sources.to_path_buf(), out.to_path_buf());
    println!("cargo:rerun-if-changed={}", shaders.display());
    println!("cargo:rerun-if-changed={}", out.display());
    println!("cargo:rerun-if-env-changed=DXC");
    let Ok(entries) = std::fs::read_dir(&sources) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    std::fs::create_dir_all(&out).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    let mut include = None;
    newest_include(&shaders, &mut include);
    let mut compiler: Option<PathBuf> = None;
    let mut failed: Vec<String> = Vec::new();
    for path in &files {
        let (Some(name), Some(kind)) = (
            path.file_stem().and_then(|s| s.to_str()),
            path.extension().and_then(|e| e.to_str()),
        ) else {
            continue;
        };
        if !matches!(kind, "hlsl" | "views" | "interface") {
            continue;
        }
        let Some(profile) = profile(name) else {
            failed.push(format!(
                "{}: not named <16 hex digits>.<compute|pixel|vertex|mesh>.{kind}",
                path.display()
            ));
            continue;
        };
        let from = modified(path);
        if kind != "hlsl" {
            let to = out.join(format!("{name}.{kind}"));
            if modified(&to) < from
                && let Err(e) = std::fs::copy(path, &to)
            {
                failed.push(format!("{}: {e}", to.display()));
            }
            continue;
        }
        let extra = match name {
            "b58eb3ca6ee46427.compute" | "3592426e3e9142d8.compute" => {
                Some(("gather-verify", "BUNT_VERIFY_GATHER"))
            }
            "7c649c422f6208e4.pixel" => Some(("soft-bloom", "BUNT_SOFT_BLOOM")),
            _ => None,
        };
        if let Some((folder, define)) = extra {
            let dir = out.join(folder);
            std::fs::create_dir_all(&dir).expect("create shader variant directory");
            let variant = dir.join(format!("{name}.dxil"));
            if !modified(&variant).is_some_and(|made| Some(made) >= from && Some(made) >= include)
                && let Err(e) = compile(
                    compiler.get_or_insert_with(dxc),
                    &include_dir,
                    path,
                    &variant,
                    profile,
                    &[define],
                )
            {
                failed.push(e);
            }
        }
        let to = out.join(format!("{name}.dxil"));
        if modified(&to).is_some_and(|made| Some(made) >= from && Some(made) >= include)
            && atlas_current(path, &to)
        {
            continue;
        }
        if let Err(e) = compile(
            compiler.get_or_insert_with(dxc),
            &include_dir,
            path,
            &to,
            profile,
            &[],
        ) {
            failed.push(e);
        }
    }
    assert!(
        failed.is_empty(),
        "replacement shaders:\n{}",
        failed.join("\n")
    );
}
