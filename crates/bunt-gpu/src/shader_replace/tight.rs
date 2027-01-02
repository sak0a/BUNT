//! `BUNT_TIGHT_COMPUTE_SHADERS`: programs of `shaders/replace/tight/`, which give the picture of today's replacement with
//! less work for the card. `1` for all, hashes with commas between for some, `0` for none. Without a word an RX 9000 takes
//! the measured ones ([`super::on_rx9000`]) and no other card any.
//!
//! Each was compared with one exact program. So the build keeps it under that program's hash
//! (`tight/<first 16 hex of the base's BLAKE3>/<hash>.compute.dxil`), and it runs only where that very program would
//! run now. The base stays in [`Files`]: everything that looks for a variant by the base's bytes (ray checks, misses,
//! counters, denoise, light without ray tracing) still finds it and wins. [`chosen`] has the last word, in
//! [`super::apply`].
//!
//! The two ray programs run on RDNA 4 with guards against hangs ([`super::guard_folder`]). Their tight form has
//! variants with the same guards, beside it and under its own hash as [`super::ray_variant`] looks for them. Where a
//! guard is asked for and the tight form has none, today's guarded program stays.
//!
//! A tight form may ask for waves of another width than its base. Then it runs only on a Radeon that has waves of 32
//! and of 64, as the shader work kernels.

use super::{FastComputeMode, File, Files, OnceLock, Path, guard_folder, load, on_rx9000, ray_variant};

pub(super) const DIR: &str = "tight";

/// The tight form of a program, and its variant with the guard this card asks for.
pub(super) struct Tight {
    file: File,
    guarded: OnceLock<Option<File>>,
    /// Nobody has asked for it: for an RX 9000 alone.
    waits: bool,
}

impl Tight {
    fn of(file: File, waits: bool) -> Option<Box<Self>> {
        Some(Box::new(Self { file, guarded: OnceLock::new(), waits }))
    }
}

/// After all other choices: puts the tight forms beside the programs in use, those asked for or those that wait for an
/// RX 9000.
pub(super) fn choose(dir: &Path, files: &mut Files) {
    if let Some(mode) = on_rx9000::asked("BUNT_TIGHT_COMPUTE_SHADERS") {
        attach(dir, files, &mode);
        return;
    }
    let free = on_rx9000::asked("BUNT_FAST_COMPUTE_SHADERS").is_none();
    wait(dir, files, free, std::env::var_os("BUNT_SHADER_REPLACE").is_some());
}

/// The programs the folder has a tight form of, whatever it was made for.
fn hashes(folder: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|base| std::fs::read_dir(base.path()).ok())
        .flatten()
        .flatten()
        .filter_map(|file| super::key(file.file_name().to_str()?, ".dxil"))
        .filter_map(|(hash, stage, _)| (stage == "compute").then_some(hash))
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Whether `tight` can run in place of `today`.
fn fits(today: &File, tight: &File) -> Result<(), String> {
    if tight.digest_set {
        return Err("its container has a wrong digest".to_owned());
    }
    if tight.bindings != today.bindings {
        return Err("it does not bind what the program in use binds".to_owned());
    }
    if tight.bytes == today.bytes {
        return Err("it is the program in use".to_owned());
    }
    Ok(())
}

/// The tight form of `base`, the program in use for `hash`.
fn variant(dir: &Path, hash: &str, base: &File) -> Result<File, String> {
    let name = format!("{hash}.compute.dxil");
    if base.path != dir.join(&name) && base.path != dir.join("fast-cs").join(&name) {
        return Err(format!("another switch has chosen {}", base.path.display()));
    }
    let digest = blake3::hash(&base.bytes).to_hex();
    let path = dir.join(DIR).join(&digest[..16]).join(&name);
    if !path.is_file() {
        return Err(format!("it was not made for the program in use, {} ({})", base.path.display(), &digest[..16]));
    }
    let (_, mut tight) = load(&path)?;
    fits(base, &tight)?;
    tight.views.clone_from(&base.views);
    tight.heap = base.heap;
    tight.interface.clone_from(&base.interface);
    Ok(tight)
}

/// Puts beside each program in use the tight form `mode` asks for. Which were taken, and why others were not.
/// Nothing is done with the switch off.
pub(super) fn attach(dir: &Path, files: &mut Files, mode: &FastComputeMode) -> (Vec<String>, Vec<String>) {
    let (mut taken, mut refused) = (Vec::new(), Vec::new());
    let folder = dir.join(DIR);
    let asked = match mode {
        FastComputeMode::Off => return (taken, refused),
        FastComputeMode::All => hashes(&folder),
        FastComputeMode::Only(asked) => asked.clone(),
    };
    let there = hashes(&folder);
    for hash in asked {
        let made = if !there.contains(&hash) {
            Err("the folder has none".to_owned())
        } else if let Some(base) = files.get_mut(&(hash.clone(), "compute")) {
            variant(dir, &hash, base)
                .map(|file| base.tight = Tight::of(file, false))
        } else {
            Err("no replacement is in use for it".to_owned())
        };
        match made {
            Ok(()) => taken.push(hash),
            Err(why) => refused.push(format!("{hash}: {why}")),
        }
    }
    tracing::info!(
        folder = %folder.display(),
        taken = taken.len(),
        programs = %taken.join(" "),
        refused = %refused.join("; "),
        "tight compute shaders, as asked (BUNT_TIGHT_COMPUTE_SHADERS)"
    );
    (taken, refused)
}

/// Lays the measured ones aside for an RX 9000. Which, and why not the others.
///
/// The launchers ask for the programs of `fast-cs` on every RDNA card, and the tight form waits beside each. The engine
/// alone has no word about those (`free`), and runs the translation or an older replacement. There an RX 9000 gets the
/// program of `fast-cs` too, as its tight form was compared with that one. What another switch has chosen stays, and in
/// a folder the player names (`own`) so does every file of its own.
fn wait(dir: &Path, files: &mut Files, free: bool, own: bool) -> (Vec<String>, Vec<String>) {
    let (mut waiting, mut refused) = (Vec::new(), Vec::new());
    for hash in on_rx9000::TIGHT {
        let today = files.get_mut(&(hash.to_owned(), "compute"));
        let made = match today {
            Some(today) => match variant(dir, hash, today) {
                Ok(file) => {
                    today.tight = Tight::of(file, true);
                    Ok(())
                }
                Err(_) if free && !own && today.path == dir.join(format!("{hash}.compute.dxil")) => {
                    with_base(dir, hash, Some(today)).map(|file| _ = files.insert((hash.to_owned(), on_rx9000::STAGE), file))
                }
                Err(why) => Err(why),
            },
            None if free => with_base(dir, hash, None).map(|file| _ = files.insert((hash.to_owned(), on_rx9000::STAGE), file)),
            None => Err("no replacement is in use for it".to_owned()),
        };
        match made {
            Ok(()) => waiting.push(hash.to_owned()),
            Err(why) => refused.push(format!("{hash}: {why}")),
        }
    }
    tracing::info!(
        waiting = waiting.len(),
        programs = %waiting.join(" "),
        refused = %refused.join("; "),
        "tight compute shaders: an RX 9000 takes these, no other card (BUNT_TIGHT_COMPUTE_SHADERS)"
    );
    (waiting, refused)
}

/// The program of `fast-cs` for `hash` with its tight form beside it. Its views are those of `today`, the file in use.
fn with_base(dir: &Path, hash: &str, today: Option<&File>) -> Result<File, String> {
    let (_, mut base) = load(&dir.join("fast-cs").join(format!("{hash}.compute.dxil")))?;
    if let Some(today) = today {
        base.views.clone_from(&today.views);
        base.heap = today.heap;
        base.interface.clone_from(&today.interface);
    }
    base.tight = Tight::of(variant(dir, hash, &base)?, true);
    Ok(base)
}

/// The variant of `tight` with the guard `folder`. None if it is the plain form or its variant with other guards:
/// then a guard does nothing in it.
fn with_guard(hash: &str, today: &File, tight: &File, folder: &str) -> Option<File> {
    let file = ray_variant(tight, folder)?;
    let others = [(true, false), (false, true), (true, true)].map(|(guard, limit)| guard_folder(hash, guard, guard, limit));
    let twin = others
        .into_iter()
        .flatten()
        .filter(|other| *other != folder)
        .any(|other| ray_variant(tight, other).is_some_and(|other| other.bytes == file.bytes));
    (!twin && fits(today, &file).is_ok()).then_some(file)
}

/// What runs for `hash`: the tight form of `base`, or `today`, which is `base` or its variant with the guard
/// `guard`. `checked`: `BUNT_RAY_SOUND` is on, and a program that traces keeps its variant for that. `both_waves`:
/// the card is a Radeon with waves of 32 and of 64.
pub(super) fn chosen<'a>(
    hash: &str,
    base: &'a File,
    today: &'a File,
    guard: Option<&str>,
    checked: bool,
    both_waves: bool,
) -> &'a File {
    let Some(tight) = base.tight.as_deref().filter(|tight| !tight.waits || on_rx9000::here()) else {
        return today;
    };
    let traces = !base.views.is_empty() || base.heap;
    let other_waves = tight.file.lanes[0] > today.lanes[0] || tight.file.lanes[1] < today.lanes[1];
    let file = match guard {
        _ if today.ray_miss || (checked && traces) => Err("its rays are checked or miss (BUNT_RAY_SOUND, no ray tracing)"),
        _ if other_waves && !both_waves => Err("this card does not have its waves"),
        None => Ok(&tight.file),
        // Never the tight form without the guard: the guards keep these programs from hanging the card.
        Some(folder) => tight
            .guarded
            .get_or_init(|| with_guard(hash, today, &tight.file, folder))
            .as_ref()
            .ok_or("it has no variant of its own with the ray guard in use"),
    };
    file.unwrap_or_else(|why| {
        let guard = guard.unwrap_or("none");
        tracing::warn!(hash, guard, file = %today.path.display(), "tight shader not used: {why}. Keeping today's");
        today
    })
}

#[cfg(test)]
mod tests {
    use super::super::{Binding, HostShader, PROBE_TRACE, RAY_BINNING, View, parse_fast_compute_mode, views};
    use super::*;
    use std::path::PathBuf;

    const PLAIN: &str = "a25ed0e3d4d521ba";
    const TABLES: [u32; 5] = [4, 1, 252, 252, 11];
    const SHIFTS: [u32; 5] = [4, 1, 253, 253, 11];

    /// The smallest compute container [`load`] takes: `code` is its program, `lanes` its wave sizes.
    fn container(code: &[u8; 4], lanes: [u32; 2], resources: &[[u32; 5]]) -> Vec<u8> {
        let words = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let mut dxil = words(&[5 << 16 | 0x66, 8]);
        dxil.extend(b"DXIL");
        dxil.extend(words(&[0x106, 16, 8]));
        dxil.extend([0x42, 0x43, 0xC0, 0xDE]);
        dxil.extend(code);
        let mut psv = words(&[24, 0, 0, 0, 0, lanes[0], lanes[1], resources.len() as u32, 24]);
        for r in resources {
            psv.extend(words(r));
            psv.extend([0; 4]);
        }
        let parts = [(b"DXIL", dxil), (b"PSV0", psv)];
        let mut at = 32 + 4 * parts.len();
        let (mut table, mut body) = (Vec::new(), Vec::new());
        for (name, data) in &parts {
            table.extend((at as u32).to_le_bytes());
            body.extend(*name);
            body.extend((data.len() as u32).to_le_bytes());
            body.extend(data);
            at += 8 + data.len();
        }
        let mut out = b"DXBC".to_vec();
        out.extend([0; 16]);
        out.extend(words(&[1, at as u32, parts.len() as u32]));
        out.extend(table);
        out.extend(body);
        let digest = bunt_shader::emit::container_digest(&out);
        out[4..20].copy_from_slice(&digest);
        out
    }

    /// A shader pack in the temporary folder, taken away at the end.
    struct Pack(PathBuf);

    impl Drop for Pack {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Pack {
        fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("bunt-tight-{test}-{}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, folder: &str, hash: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(folder).join(format!("{hash}.compute.dxil"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
            path
        }

        fn files(&self, paths: &[PathBuf]) -> Files {
            paths.iter().map(|path| load(path).unwrap()).collect()
        }
    }

    fn key(bytes: &[u8]) -> String {
        blake3::hash(bytes).to_hex()[..16].to_owned()
    }

    #[test]
    fn tight_shaders_stay_off_without_the_switch_and_leave_the_program_in_use() {
        let pack = Pack::new("off");
        let base = container(b"base", [32, 32], &[TABLES]);
        let path = pack.write("fast-cs", PLAIN, &base);
        let made = pack.write(&format!("tight/{}", key(&base)), PLAIN, &container(b"fast", [32, 32], &[TABLES]));
        let id = (PLAIN.to_owned(), "compute");
        let mut files = pack.files(std::slice::from_ref(&path));
        for off in [None, Some(""), Some("0"), Some("off")] {
            let (taken, refused) = attach(&pack.0, &mut files, &parse_fast_compute_mode(off));
            assert!(taken.is_empty() && refused.is_empty());
            let file = &files[&id];
            assert!(file.tight.is_none());
            assert_eq!((&file.path, &file.bytes), (&path, &base));
            assert!(std::ptr::eq(chosen(PLAIN, file, file, None, false, true), file));
        }
        for on in ["1", "all", PLAIN] {
            let mut files = pack.files(std::slice::from_ref(&path));
            assert_eq!(attach(&pack.0, &mut files, &parse_fast_compute_mode(Some(on))).0, [PLAIN]);
            // The program in use is still there for all that looks for its variants.
            let file = &files[&id];
            assert_eq!((&file.path, &file.bytes), (&path, &base));
            assert_eq!(chosen(PLAIN, file, file, None, false, false).path, made);
            // The ray check is no concern of a program that does not trace.
            assert_eq!(chosen(PLAIN, file, file, None, true, false).path, made);
        }
    }

    #[test]
    fn a_tight_shader_with_waves_of_its_own_needs_a_card_that_has_both() {
        for (base, tight, other) in [
            ([32, 32], [32, 32], false),
            ([32, 32], [64, 64], true),
            ([32, 64], [32, 32], true),
            ([0, u32::MAX], [64, 64], true),
            ([32, 32], [32, 64], false),
            ([64, 64], [0, u32::MAX], false),
        ] {
            let pack = Pack::new(&format!("waves-{}-{}", base[0] + base[1] / 2, tight[0] + tight[1] / 2));
            let bytes = container(b"base", base, &[TABLES]);
            let path = pack.write("fast-cs", PLAIN, &bytes);
            let made = pack.write(&format!("tight/{}", key(&bytes)), PLAIN, &container(b"fast", tight, &[TABLES]));
            let mut files = pack.files(&[path]);
            assert_eq!(attach(&pack.0, &mut files, &FastComputeMode::All).0, [PLAIN]);
            let file = &files[&(PLAIN.to_owned(), "compute")];
            assert_eq!(chosen(PLAIN, file, file, None, false, true).path, made);
            let narrow = chosen(PLAIN, file, file, None, false, false);
            assert_eq!(std::ptr::eq(narrow, file), other, "{base:?} {tight:?}");
        }
    }

    #[test]
    fn a_list_takes_the_programs_named_and_tells_why_it_takes_no_other() {
        let pack = Pack::new("list");
        let (fast, top, alone) = ("2dc364df5d3278b8", "f0c91b4d2578f5bf", "940c2635dc1312f4");
        let base = container(b"base", [32, 32], &[TABLES]);
        let tight = container(b"fast", [32, 32], &[TABLES]);
        let paths = [pack.write("fast-cs", fast, &base), pack.write("", top, &base)];
        for hash in [fast, top, alone] {
            pack.write(&format!("tight/{}", key(&base)), hash, &tight);
        }
        assert_eq!(hashes(&pack.0.join(DIR)), [fast, alone, top]);
        assert!(hashes(&pack.0.join("none")).is_empty());
        let mut files = pack.files(&paths);
        let asked = format!("{top},{alone},{PLAIN}");
        let (taken, refused) = attach(&pack.0, &mut files, &parse_fast_compute_mode(Some(&asked)));
        assert_eq!(taken, [top]);
        assert_eq!(refused, [
            format!("{alone}: no replacement is in use for it"),
            format!("{PLAIN}: the folder has none"),
        ]);
        assert!(files[&(fast.to_owned(), "compute")].tight.is_none());
        assert!(!files.contains_key(&(alone.to_owned(), "compute")));
        assert_eq!(attach(&pack.0, &mut files, &FastComputeMode::All).0, [fast, top]);
        // A pack from before has no such folder.
        let (taken, refused) = attach(&pack.0.join("old"), &mut Files::new(), &FastComputeMode::All);
        assert!(taken.is_empty() && refused.is_empty());
    }

    #[test]
    fn a_tight_shader_needs_the_very_program_it_was_compared_with() {
        let pack = Pack::new("match");
        let base = container(b"base", [32, 64], &[TABLES, SHIFTS]);
        let path = pack.write("fast-cs", PLAIN, &base);
        let folder = format!("tight/{}", key(&base));
        let why = |file: &File| variant(&pack.0, PLAIN, file).err().unwrap();
        let read = || load(&path).unwrap().1;
        pack.write(&folder, PLAIN, &container(b"fast", [32, 64], &[TABLES, SHIFTS]));
        assert!(variant(&pack.0, PLAIN, &read()).is_ok());
        // Another program in the same place, and the same program chosen from elsewhere.
        let other = pack.write("fast-cs", PLAIN, &container(b"mine", [32, 64], &[TABLES, SHIFTS]));
        assert!(why(&load(&other).unwrap().1).contains("not made for the program in use"));
        pack.write("fast-cs", PLAIN, &base);
        let lighting = pack.write("radeon-lighting/lighting-history", PLAIN, &base);
        assert!(why(&load(&lighting).unwrap().1).contains("another switch has chosen"));
        for (bad, part) in [
            (container(b"fast", [32, 64], &[TABLES]), "does not bind"),
            (container(b"fast", [32, 64], &[TABLES, SHIFTS, TABLES]), "does not bind"),
            (base.clone(), "it is the program in use"),
            (b"DXBC".to_vec(), "its container does not parse"),
        ] {
            pack.write(&folder, PLAIN, &bad);
            assert!(why(&read()).contains(part), "{}", why(&read()));
        }
        let mut unsigned = container(b"fast", [32, 64], &[TABLES, SHIFTS]);
        unsigned[4] ^= 1;
        pack.write(&folder, PLAIN, &unsigned);
        assert!(why(&read()).contains("digest"));
    }

    #[test]
    fn a_ray_program_never_runs_tight_without_the_guard_todays_has() {
        let structures = [[4, 1, 248, 248, 16], TABLES];
        let folders = |hash| [(true, false), (false, true), (true, true)]
            .map(|(guard, limit)| guard_folder(hash, guard, guard, limit).unwrap());
        for hash in [RAY_BINNING, PROBE_TRACE] {
            for folder in folders(hash) {
                let pack = Pack::new(&format!("guard-{hash}-{folder}"));
                let base = container(b"base", [32, 32], &structures);
                let tight = container(b"fast", [32, 32], &structures);
                let path = pack.write("", hash, &base);
                pack.write(&format!("{folder}/{}", key(&base)), hash, &container(b"bgrd", [32, 32], &structures));
                let plain = pack.write(&format!("tight/{}", key(&base)), hash, &tight);
                let select = || {
                    let mut files = pack.files(std::slice::from_ref(&path));
                    let id = (hash.to_owned(), "compute");
                    let file = files.get_mut(&id).unwrap();
                    file.views = vec![View { k: 0, slot: 1, dword: 8, positions: false }];
                    file.heap = true;
                    assert_eq!(attach(&pack.0, &mut files, &FastComputeMode::All).0, [hash]);
                    files.remove(&id).unwrap()
                };
                let file = select();
                let today = ray_variant(&file, folder).unwrap();
                // Without a guard to keep, the tight form itself. Its structure views are the base's.
                let used = chosen(hash, &file, &file, None, false, false);
                assert_eq!(used.path, plain);
                assert_eq!((&used.views, used.heap), (&file.views, true));
                // No tight form with this guard: today's guarded program stays.
                assert!(std::ptr::eq(chosen(hash, &file, &today, Some(folder), false, false), &today));
                // One that says to have the guard but is the tight form without it is none.
                let guarded = format!("tight/{}/{folder}/{}", key(&base), key(&tight));
                pack.write(&guarded, hash, &tight);
                assert!(std::ptr::eq(chosen(hash, &select(), &today, Some(folder), false, false), &today));
                // With it, that variant runs, and traces the same structures.
                let with = pack.write(&guarded, hash, &container(b"fgrd", [32, 32], &structures));
                let file = select();
                let used = chosen(hash, &file, &today, Some(folder), false, false);
                assert_eq!(used.path, with);
                assert_eq!((&used.views, used.heap), (&file.views, true));
                // The same program with other guards: one of the guards does nothing, so today's stays.
                let other = folders(hash).into_iter().find(|other| *other != folder).unwrap();
                let twin = pack.write(&format!("tight/{}/{other}/{}", key(&base), key(&tight)), hash, &container(b"fgrd", [32, 32], &structures));
                assert!(std::ptr::eq(chosen(hash, &select(), &today, Some(folder), false, false), &today));
                std::fs::write(twin, container(b"ogrd", [32, 32], &structures)).unwrap();
                assert_eq!(chosen(hash, &select(), &today, Some(folder), false, false).path, with);
                // `BUNT_RAY_SOUND` and a ray that always misses keep today's.
                assert!(std::ptr::eq(chosen(hash, &file, &today, Some(folder), true, false), &today));
                assert!(std::ptr::eq(chosen(hash, &file, &file, None, true, false), &file));
                let mut miss = ray_variant(&file, folder).unwrap();
                miss.ray_miss = true;
                assert!(std::ptr::eq(chosen(hash, &file, &miss, None, false, false), &miss));
            }
        }
    }

    /// From the switch to the code the pipeline gets, on what an RX 9070 XT asks for. Each case is a process of its
    /// own: the pack and the card are read once.
    #[test]
    fn the_switch_reaches_the_pipelines_code_and_keeps_the_guards_of_an_rx_9070_xt() {
        const CASE: &str = "BUNT_TEST_TIGHT_CASE";
        let structures = [[4, 1, 248, 248, 16], TABLES];
        let code = |name: &[u8; 4], hash: &str| {
            container(name, [32, 32], if hash == PLAIN { &[TABLES] } else { &structures })
        };
        let guards = [(RAY_BINNING, "ray-binning-limit"), (PROBE_TRACE, "probe-finite-limit")];
        let Ok(case) = std::env::var(CASE) else {
            let pack = Pack::new("switch");
            pack.write("fast-cs", PLAIN, &code(b"base", PLAIN));
            pack.write(&format!("tight/{}", key(&code(b"base", PLAIN))), PLAIN, &code(b"fast", PLAIN));
            for (hash, folder) in guards {
                let (base, tight) = (code(b"base", hash), code(b"fast", hash));
                let path = pack.write("", hash, &base);
                std::fs::write(path.with_extension("views"), "0 1 8\nheap\n").unwrap();
                pack.write(&format!("{folder}/{}", key(&base)), hash, &code(b"bgrd", hash));
                pack.write(&format!("tight/{}", key(&base)), hash, &tight);
                // The probe trace has no tight variant with its guard.
                if hash == RAY_BINNING {
                    pack.write(&format!("tight/{}/{folder}/{}", key(&base), key(&tight)), hash, &code(b"fgrd", hash));
                }
            }
            for (case, switch) in [("off", None), ("off", Some("0")), ("on", Some("1")), ("water", Some(PLAIN))] {
                let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                child
                    .args(["--exact", std::thread::current().name().unwrap()])
                    .env(CASE, case)
                    .env("BUNT_SHADER_REPLACE", &pack.0)
                    .env("BUNT_FAST_COMPUTE_SHADERS", "1")
                    .env("BUNT_RAY_BINNING_GUARD", "1");
                for name in ["BUNT_TIGHT_COMPUTE_SHADERS", "BUNT_RDNA4", "BUNT_RAY_SOUND", "BUNT_MOTION_DENOISE", "BUNT_RT"] {
                    child.env_remove(name);
                }
                if let Some(value) = switch {
                    child.env("BUNT_TIGHT_COMPUTE_SHADERS", value);
                }
                assert!(child.status().unwrap().success(), "{switch:?}");
            }
            return;
        };
        super::super::open().unwrap();
        bunt_shader::emit::rdna4::configure(0x1002, 0x7550, false);
        super::super::set_adapter(0x1002, 0x7550);
        let runs = |hash: &str| {
            let mut host = host_shader();
            let path = super::super::apply(hash, "compute", &mut host).expect(hash);
            assert_eq!(host.dxil, std::fs::read(path).unwrap(), "{hash}");
            assert_eq!(super::super::heap_structures(hash), hash != PLAIN);
            host.dxil
        };
        let water = if case == "off" { b"base" } else { b"fast" };
        let rays = if case == "on" { b"fgrd" } else { b"bgrd" };
        assert_eq!(runs(PLAIN), code(water, PLAIN));
        assert_eq!(runs(RAY_BINNING), code(rays, RAY_BINNING));
        assert_eq!(runs(PROBE_TRACE), code(b"bgrd", PROBE_TRACE));
    }

    /// A translation that hands over the table lists alone.
    fn host_shader() -> HostShader {
        HostShader {
            stage: bunt_shader::HwStage::Cs,
            dxil: Vec::new(),
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: vec![bunt_shader::emit::SLOT_TABLES],
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            mesh_emu: None,
        }
    }

    #[test]
    #[ignore = "requires cargo build -p bunt-engine and BUNT_TEST_SHADER_PACK pointing to target"]
    fn every_tight_shader_of_the_build_fits_its_program() {
        let dir = PathBuf::from(std::env::var_os("BUNT_TEST_SHADER_PACK").unwrap()).join("shader-replace");
        let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace/tight");
        let mut texts: Vec<String> = std::fs::read_dir(sources)
            .unwrap()
            .filter_map(|e| e.unwrap().file_name().to_str()?.strip_suffix(".compute.hlsl").map(str::to_owned))
            .collect();
        texts.sort();
        assert_eq!(hashes(&dir.join(DIR)), texts, "build again: cargo build -p bunt-engine");
        for hash in &texts {
            let name = format!("{hash}.compute.dxil");
            let fast = dir.join("fast-cs").join(&name);
            let path = if fast.is_file() { fast } else { dir.join(&name) };
            let (_, mut base) = load(&path).unwrap();
            let declared = dir.join(format!("{hash}.compute.views"));
            if declared.is_file() {
                (base.views, base.heap) = views(&declared).unwrap();
            }
            let tight = variant(&dir, hash, &base).unwrap_or_else(|why| panic!("{hash}: {why}"));
            assert_eq!(tight.bindings, base.bindings, "{hash}");
            assert_ne!(tight.bytes, base.bytes, "{hash}");
            assert_eq!((&tight.views, tight.heap), (&base.views, base.heap), "{hash}");
            base.bytes[20] ^= 1;
            assert!(variant(&dir, hash, &base).is_err(), "{hash}: another base");
            base.bytes[20] ^= 1;
            for (guard, limit) in [(true, false), (false, true), (true, true)] {
                let Some(folder) = guard_folder(hash, guard, guard, limit) else { continue };
                let today = ray_variant(&base, folder).unwrap_or_else(|| panic!("{hash} {folder}: today's"));
                let guarded = ray_variant(&tight, folder).unwrap_or_else(|| panic!("{hash} {folder}: tight"));
                fits(&today, &guarded).unwrap_or_else(|why| panic!("{hash} {folder}: {why}"));
                assert_eq!(guarded.views, base.views, "{hash} {folder}");
            }
        }
        println!("{} tight shaders", texts.len());
    }

    #[test]
    fn the_test_container_reads_back_as_written() {
        let pack = Pack::new("container");
        let (_, file) = load(&pack.write("", PLAIN, &container(b"code", [32, 64], &[TABLES]))).unwrap();
        assert!(!file.digest_set && file.allows_wave64);
        let expected = Binding { kind: 4, space: 1, lower: 252, upper: 252, structure: false };
        assert_eq!(file.bindings, [expected]);
    }
}
