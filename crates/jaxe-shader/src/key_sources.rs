//! Upstream texts that the translation cache key ([`crate::sources`]) keeps
//! for translator files changed here in ways that leave every translation
//! as it was, so that the translations a jaxe v2026.12.07.1 release
//! cached stay good and nobody's cache is translated again for them.
//!
//! An entry stands in for its file only while the file is, byte for byte,
//! the version that was checked (`ours`, FNV-1a 64 of its text). Any other
//! change to the file, here or in a later upstream release, keys
//! translations by the file's own text again, as upstream does; an entry
//! left behind then does nothing, and `entries_match_their_files` fails
//! to say it can go.
//!
//! Checked 2026-12-06 for upstream 17f7c2f, 2c7209f, 841b670, 5da0942 and
//! 5ed69ae (CPU time of the translator) on v2026.12.06.15: every program
//! of the title's `shaders.rpf` (26,084) translated by the release and by
//! this build (`jaxe translate` with `JAXE_EMIT_DUMP`), the 25,692 files
//! emitted byte-identical. `lib.rs`: only [`crate::sources`] changed.
//!
//! Checked again 2026-12-07 after the rebase to v2026.12.07.1, with the
//! min/max bits (1024, 2048) of `JAXE_SHADER_OPT` added: with the variable
//! unset, the release and this build translated `shaders.rpf` to the same
//! 25,692 files, byte for byte.
//!
//! Rechecked the emit/mod.rs and emit/lower.rs translation input reuse
//! against 0761896. All 25,692 emitted files were byte identical.

/// A file's upstream text, kept for the key while the file is `ours`.
struct Kept {
    path: &'static str,
    ours: u64,
    upstream: &'static str,
    /// FNV-1a 64 of `upstream` (checked by the tests).
    #[cfg_attr(not(test), allow(dead_code))]
    upstream_fnv: u64,
}

const KEPT: &[Kept] = &[
    // Fog reconstruction changes only four code rules (feed_code). Packed
    // coordinates key the writer and both readers via fog_fix::feed. The
    // unchanged unsigned-view list carries their slots through the cache.
    // JAXE_AMD_LOD_FIX selects exact code ranges in emit/by_hash.rs.
    // feed_code keys those ranges for both normal and quad-mask translations.
    // emit/mod.rs re-exports the log query, lib.rs adds the switch to a test.
    // The probe variants key their sources and selected passes in
    // rules_for. Ordinary translations retain the v2026.12.20.1 fingerprint.
    Kept {
        path: "emit/bitcode/opt.rs",
        ours: 0xf05c75ad3efd9df8,
        upstream: include_str!("../key-sources/v2026.12.20.1/emit/bitcode/opt.rs.txt"),
        upstream_fnv: 0x04338ce8b84ce098,
    },
    Kept {
        path: "emit/bitcode/tree.rs",
        ours: 0x14df2f42f603f7fc,
        upstream: include_str!("../key-sources/v2026.12.20.1/emit/bitcode/tree.rs.txt"),
        upstream_fnv: 0x048e83602944f66f,
    },
    // Preserve the RX 6000 guard in the v2026.12.22.3 baseline below.
    Kept {
        path: "emit/bitcode/pairs.rs",
        ours: 0x4ec22beaaec11e20,
        upstream: include_str!("../key-sources/v2026.12.14.1/emit/bitcode/pairs.rs.txt"),
        upstream_fnv: 0xcdf1daf6711d467d,
    },
    // 2026-12-18: heat haze off (`JAXE_HEAT_HAZE=0`, `native::heathaze`). With the switch unset no program's
    // code changes; with it set, only the patched programs key apart (`by_hash::rules_for`). So every player's
    // cache stays good across the update.
    // 2026-12-20: full-size reflections use the same per-program key. rules_for
    // includes the selected code, LDS sizes and wave rules. Normal mode is unchanged.
    // The local shadow atlas selection only changes the stores named in LIT_SHADOW_BYTES.
    // Tag 20 includes those offsets when enabled. The original RX pack keeps its old keys.
    Kept {
        path: "native.rs",
        ours: 0x338ee8da13e303e3,
        upstream: include_str!("../key-sources/v2026.12.18.7/native.rs.txt"),
        upstream_fnv: 0xb95622a16e5d0c34,
    },
    // NVIDIA 4 GB uses the existing per-program keys for lane pairing, stripped
    // halves and feed_code. Neither the host selector nor tests alter other programs.
    // RX 6000 quad edges and glass optimization: rules_for includes each
    // trial's source only for selected programs.
    Kept {
        // feed_code keys both sun tile edits when JAXE_SUN_TILE_PACK is active.
        // It keys the two words of by_hash/tile_balance.rs too, unless they are switched off.
        path: "emit/by_hash.rs",
        // rules_for tags WaveWide for both SSR prepasses at every quality.
        ours: 0x702e76cf7a4e56dc,
        upstream: include_str!("../key-sources/v2026.12.18.7/emit/by_hash.rs.txt"),
        upstream_fnv: 0xab75c522e3a21219,
    },
    // Keep the original key for unchanged translations after DexterZoo's jump fix.
    Kept {
        path: "structure.rs",
        ours: 0x967c4ddac6157362,
        upstream: include_str!("../key-sources/v2026.12.22.2/structure.rs.txt"),
        upstream_fnv: 0xf00508108f8f8273,
    },
    // Compatibility uses the full texts plus mesh_emu.rs and bary.rs in sources().
    // Keep the native path's pre-Polaris inputs for unchanged translations.
    Kept {
        path: "emit/host.rs",
        ours: 0x3e4cc27f9d0ca136,
        upstream: include_str!("../key-sources/ea616ed/emit/host.rs.txt"),
        upstream_fnv: 0x234e6c087f14262f,
    },
    // Cube bypass changes both lower.rs and lib.rs. Use their current texts.
    // The test of JAXE_RAY_SOUND is only made with the switch on, and rules_for then
    // keys every program with a ray query site.
    Kept {
        path: "emit/rayquery.rs",
        ours: 0x043ef40d9475d849,
        upstream: include_str!("../key-sources/8175d28a/emit/rayquery.rs.txt"),
        upstream_fnv: 0x1c361ff49b7b5aea,
    },
];

// These remaining native translator changes are guarded by shader_work().
// Keep the existing, byte-checked aliases only for the original path. Never
// hide an edit to a file participating in the optimized program's identity.
const WORK_FILES: &[&str] = &[
    "emit/bitcode/opt.rs",
    "structure.rs",
];

/// Lines of a translator file that change no translation until a switch is on, and then only
/// those of programs [`crate::emit::rules_for`] keys apart, or that change those of such programs
/// alone. The key takes the file as it was without them, so that nobody's translations are made
/// again for a switch nobody has on, and all others are not for the one program.
/// Whatever else changes in the file, or in these lines, is in the key as ever.
struct Dormant {
    path: &'static str,
    now: &'static str,
    before: &'static str,
}

/// `JAXE_MESH_ONCE` (`emit/bitcode/mesh_once.rs` and `mesh_counts.rs`, which are in the key of the mesh programs).
/// `JAXE_RTX50_CORNERS` (`emit/by_hash/held_corners.rs`, which is in the key of the one program it is on for).
/// `JAXE_QUAD_GRADIENTS` (`emit/bitcode/opt/quad_gradients.rs`, in the key of pixel programs with a read it may change, where
/// it is on) and the arrays of cubes of other cards than a Radeon (`emit/cubes.rs`, in the key of the programs it finds some in).
const DORMANT: &[Dormant] = &[
    Dormant {
        path: "emit/bitcode.rs",
        now: "pub(super) mod mesh_counts;\npub(super) mod mesh_once;\n",
        before: "",
    },
    Dormant {
        path: "emit/bitcode.rs",
        now: "    /// Mesh: what its first lane asks for, where it does (`mesh_counts`).
    pub(super) mesh_asked: Vec<V>,\n",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "        if super::bitcode::mesh_once::named().is_some() && self.mesh_counts.is_none() {
            let asked = self.i32_of(inst.read(Reg::S(crate::ir::M0)).ok_or(\"M0\")?)?;
            self.s.m.mesh_asked.push(asked);
        }\n",
        before: "",
    },
    Dormant {
        path: "emit/mod.rs",
        now: "pub use bitcode::mesh_once::{made as mesh_outputs_made, on as mesh_outputs_once};\n",
        before: "",
    },
    Dormant {
        path: "emit/shader.rs",
        now: "        // `JAXE_MESH_ONCE` (`bitcode/mesh_once.rs`).
        if let (Some(mesh), Some([lanes, ..])) = (self.mesh, self.threads)
            && super::bitcode::mesh_once::on()
            && let Some(once) = self.m.write_mesh_outputs_once(mesh, lanes)
        {
            self.mesh = Some(once);
        }\n",
        before: "",
    },
    Dormant {
        path: "emit/by_hash.rs",
        now: "        if program.stage == crate::native::HwStage::Ms && super::mesh_outputs_once() {
            f.0.update(include_bytes!(\"bitcode/mesh_once.rs\"));
            if let Some(named) = super::bitcode::mesh_once::named() {
                f.0.update(include_bytes!(\"bitcode/mesh_counts.rs\"));
                f.u32(named as u32);
            }
            any = true;
        }\n",
        before: "",
    },
    Dormant {
        path: "lib.rs",
        now: "        \"JAXE_MESH_ONCE\",\n",
        before: "",
    },
    Dormant {
        path: "lib.rs",
        now: "        \"JAXE_TEST_MESH_ONCE_OUT\",\n        \"JAXE_TEST_SHADER_CACHE\",\n",
        before: "",
    },
    Dormant {
        path: "emit/by_hash.rs",
        now: "pub(super) mod held_corners;\n#[cfg(test)]\nmod held_corners_tests;\n",
        before: "",
    },
    Dormant {
        path: "emit/by_hash.rs",
        now: "    any |= held_corners::feed(h, &mut f);\n",
        before: "",
    },
    Dormant {
        path: "emit/mod.rs",
        now: "pub use by_hash::held_corners::{PROGRAM as HELD_CORNERS, on as corners_held, set_on as hold_corners};\n",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "        // (`by_hash/held_corners.rs`)
        let held = match e.values {
            [Some(x), Some(y), Some(z), Some(w)]
                if mesh && matches!(e.target, Target::Position(0)) && super::by_hash::held_corners::here() =>
            {
                let corner = [self.i32_of(x)?, self.i32_of(y)?, self.i32_of(z)?, self.i32_of(w)?];
                let corner = super::by_hash::held_corners::within(&mut self.s.m, self.cur, corner);
                Some(corner.map(|part| self.as_float(part)))
            }
            _ => None,
        };\n",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "            let x = held.map_or(x, |corner| corner[usize::from(col)]);\n",
        before: "",
    },
    Dormant {
        path: "lib.rs",
        now: "        \"JAXE_RTX50_CORNERS\",\n",
        before: "",
    },
    Dormant {
        path: "emit/bitcode/opt.rs",
        now: "pub(in crate::emit) mod quad_gradients;\n",
        before: "",
    },
    Dormant {
        path: "emit/shader.rs",
        now: "            // `JAXE_QUAD_GRADIENTS` (`bitcode/opt/quad_gradients.rs`).
            if self.pixel && super::bitcode::opt::quad_gradients::on() {
                let flat: Vec<bool> = self.inputs.iter().map(|e| e.interp == 1).collect();
                if self.m.read_by_gradients(&flat) > 0 {
                    self.flags |= flags::WAVE_OPS;
                }
            }\n",
        before: "",
    },
    Dormant {
        path: "emit/by_hash.rs",
        now: "        if program.stage == crate::native::HwStage::Ps
            && super::bitcode::opt::quad_gradients::on()
            && super::bitcode::opt::quad_gradients::may_change(&program.code)
        {
            f.0.update(include_bytes!(\"bitcode/opt/quad_gradients.rs\"));
            any = true;
        }\n",
        before: "",
    },
    Dormant {
        path: "emit/by_hash.rs",
        now: "    if super::cubes::has(&c) {
        f.0.update(include_bytes!(\"cubes.rs\"));
        any = true;
    }\n",
        before: "",
    },
    Dormant {
        path: "emit/by_hash.rs",
        now: "/// Whether its entry of [`CUBE_ARRAYS`] says where this program samples an array of cubes, or the switch says none may.
pub(super) fn names_its_cubes(h: u64) -> bool {
    !cube_arrays_on() || CUBE_ARRAYS.iter().any(|e| e.0 == h)
}
\n",
        before: "",
    },
    Dormant {
        path: "emit/mod.rs",
        now: "mod cubes;\n",
        before: "",
    },
    Dormant {
        path: "emit/mod.rs",
        now: "pub use bitcode::opt::quad_gradients::{made as quad_gradients_made, set_host_nvidia};\n",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "                        5 => super::cubes::kind(array_kind(ui), ui, used),\n",
        before: "                        5 => array_kind(ui),\n",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "            5 => {
                let used = self.descriptors.get(&(site, false)).and_then(|src| self.used_kind(src));
                (super::cubes::kind(array_kind(inst), inst, used), 3)
            }\n",
        before: "            5 => (array_kind(inst), 3),\n",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "            let grads = if cube { 2 } else { spatial };\n",
        before: "            let grads = if kind == 5 { 2 } else { spatial };\n",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "                    for k in 0..if cube { 3 } else { spatial } {\n",
        before: "                    for k in 0..if kind == 5 { 3 } else { spatial } {\n",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "                63 if cube => {\n",
        before: "                63 if kind == 5 => {\n",
    },
    Dormant {
        path: "lib.rs",
        now: "        \"JAXE_QUAD_GRADIENTS\",\n",
        before: "",
    },
    Dormant {
        path: "emit/mod.rs",
        now: "    let _cubes = cubes::of_program(c);\n",
        before: "",
    },
    // `JAXE_NIGHT_WINDOWS` (`emit/by_hash/night_windows.rs`, which is in the key of the three programs it is for).
    Dormant {
        path: "emit/by_hash.rs",
        now: "pub(super) mod night_windows;\n#[cfg(test)]\nmod night_windows_tests;\n",
        before: "",
    },
    Dormant {
        path: "emit/by_hash.rs",
        now: "    any |= night_windows::feed(h, &mut f);\n",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "                // (`by_hash/night_windows.rs`)
                if super::by_hash::night_windows::here()
                    && super::by_hash::night_windows::reads_material(inst, |v| {
                        let &block = self.def_block.get(&v)?;
                        self.x.p.blocks[block].insts.iter().find(|i| i.writes.iter().any(|w| w.1 == v))
                    })
                {
                    let half = self.s.m.f32(0.5f32.to_bits());
                    a = self.s.m.bin(c, Bin::Add, a, half);
                }\n",
        before: "",
    },
    Dormant {
        path: "lib.rs",
        now: "        \"JAXE_NIGHT_WINDOWS\",\n",
        before: "",
    },
    // `emit/by_hash/light_words.rs`, which is in the key of the one program it is for.
    Dormant {
        path: "emit/lower.rs",
        now: "    /// The number of a cell's highest light, and what it is held to (`by_hash/light_words.rs`).
    last_light: Option<(Value, u32)>,
",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "            last_light: super::by_hash::light_words::last_light(p),
",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "    /// Holds the number of a cell's highest light to the last one (`by_hash/light_words.rs`) where
    /// instruction `i` of block `b`, lowered just now, made it.
    fn hold_last_light(&mut self, b: usize, i: usize) {
        let Some((light, last)) = self.last_light else { return };
        if self.x.p.blocks[b].insts[i].writes.iter().all(|w| w.1 != light) {
            return;
        }
        if let Some(&Val::I32(x)) = self.vals.get(&light) {
            let last = self.s.m.i32(last);
            let past = self.s.m.cmp(self.cur, pred::IULT, last, x);
            let held = self.s.m.select(self.cur, past, last, x);
            self.vals.insert(light, Val::I32(held));
            #[cfg(test)]
            super::by_hash::light_words_tests::HELD.set(super::by_hash::light_words_tests::HELD.get() + 1);
        }
    }

",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "                self.hold_last_light(b, i);
",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "                        self.hold_last_light(b, j);
",
        before: "",
    },
    Dormant {
        path: "emit/by_hash.rs",
        now: "pub(super) mod light_words;
#[cfg(test)]
pub(super) mod light_words_tests;
",
        before: "",
    },
    Dormant {
        path: "emit/by_hash.rs",
        now: "    any |= light_words::feed(h, &mut f);
",
        before: "",
    },
    Dormant {
        path: "emit/by_hash.rs",
        now: "[crate::key_sources::awake(\"emit/lower.rs\", include_str!(\"lower.rs\")), ",
        before: "[include_str!(\"lower.rs\"), ",
    },
    // (The call that takes these lines out, for the emulated cards.)
    Dormant {
        path: "lib.rs",
        now: ".map(|&(path, text)| key_sources::awake(path, text))",
        before: ".map(|&(_, text)| text)",
    },
];

/// The text of the file at `path` without its [`Dormant`] lines: `text` itself where it has none.
pub(crate) fn awake(path: &str, text: &'static str) -> &'static str {
    static TEXTS: std::sync::OnceLock<Vec<(&'static str, String)>> = std::sync::OnceLock::new();
    let texts = TEXTS.get_or_init(|| {
        let mut texts: Vec<(&'static str, String)> = Vec::new();
        for d in DORMANT {
            if !texts.iter().any(|(path, _)| *path == d.path)
                && let Some(&(path, text)) = crate::OWN_SOURCES.iter().find(|(p, _)| *p == d.path)
            {
                texts.push((path, text.to_owned()));
            }
            if let Some((_, text)) = texts.iter_mut().find(|(path, _)| *path == d.path) {
                *text = text.replacen(d.now, d.before, 1);
            }
        }
        texts
    });
    let own = crate::OWN_SOURCES.iter().any(|&(p, t)| p == path && t == text);
    match texts.iter().find(|(p, _)| own && *p == path) {
        Some((_, without)) => without,
        None => text,
    }
}

pub(crate) fn for_shader_work(path: &str, text: &'static str, work: bool) -> &'static str {
    let text = awake(path, text);
    if work && WORK_FILES.contains(&path) {
        text
    } else {
        keyed(path, text)
    }
}

/// The text the key takes for the file at `path` (under `src`), whose text
/// is `text`.
pub(crate) fn keyed(path: &str, text: &'static str) -> &'static str {
    KEPT.iter()
        .find(|k| k.path == path && fnv(text) == k.ours)
        .map_or(text, |k| k.upstream)
}

/// FNV-1a, 64 bits.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each entry's file is one of the key's, and is the version checked.
    #[test]
    fn entries_match_their_files() {
        for k in KEPT {
            let text = crate::OWN_SOURCES
                .iter()
                .find(|(path, _)| *path == k.path)
                .map(|&(_, text)| text);
            let text = text.unwrap_or_else(|| panic!("{}: not among the key's sources", k.path));
            let text = awake(k.path, text);
            assert_eq!(
                fnv(text),
                k.ours,
                "{}: changed since it was checked; drop its entry (see the module's notes)",
                k.path
            );
            assert_eq!(keyed(k.path, text), k.upstream);
        }
    }

    #[test]
    fn original_sources_keep_their_keys_and_work_passes_key_current_sources() {
        for &path in WORK_FILES {
            let item = KEPT.iter().find(|k| k.path == path).unwrap();
            let &(_, text) = crate::OWN_SOURCES.iter().find(|&&(p, _)| p == path).unwrap();
            assert_eq!(for_shader_work(path, text, false), item.upstream);
            assert_eq!(for_shader_work(path, text, true), awake(path, text));
            assert_eq!(for_shader_work(path, "future edit", false), "future edit");
            assert_eq!(for_shader_work(path, "future edit", true), "future edit");
        }
    }

    /// The kept texts are whole (a damaged copy would change the key).
    #[test]
    fn upstream_texts_are_whole() {
        for k in KEPT {
            assert_eq!(fnv(k.upstream), k.upstream_fnv, "{}", k.path);
            if k.path != "emit/lower.rs" {
                assert!(!k.upstream.contains('\r'), "{}: line ends changed", k.path);
            }
        }
    }

    #[test]
    fn compatibility_mode_selection_always_keys_current_sources() {
        for path in ["lib.rs", "emit/mod.rs"] {
            let &(_, text) = crate::OWN_SOURCES.iter().find(|&&(p, _)| p == path).unwrap();
            let text = awake(path, text);
            for work in [false, true] {
                assert!(std::ptr::eq(for_shader_work(path, text, work), text));
            }
        }
    }

    /// Every dormant line stands once in its file and is gone from what the key takes, and nothing
    /// else is. A line edited, or left here after it went from its file, fails.
    #[test]
    fn dormant_lines_are_out_of_the_key_and_nothing_else_is() {
        for (path, text) in crate::OWN_SOURCES {
            let lines: Vec<_> = DORMANT.iter().filter(|d| d.path == *path).collect();
            let taken = awake(path, text);
            if lines.is_empty() {
                assert!(std::ptr::eq(taken, *text), "{path}");
                continue;
            }
            for d in &lines {
                assert_eq!(text.matches(d.now).count(), 1, "{path}: {:?}", d.now);
                assert!(!taken.contains(d.now), "{path}: {:?}", d.now);
            }
            let of = |part: fn(&Dormant) -> &'static str| lines.iter().map(|d| part(d).len()).sum::<usize>();
            assert_eq!(taken.len() + of(|d| d.now), text.len() + of(|d| d.before), "{path}");
            assert!(["mesh_once", "mesh_counts;", "mesh_asked", "JAXE_MESH_ONCE", "held_corners", "JAXE_RTX50_CORNERS", "quad_gradients", "cubes::", "JAXE_QUAD_GRADIENTS", "night_windows", "JAXE_NIGHT_WINDOWS", "light_words", "last_light"].iter().all(|w| !taken.contains(w)), "{path}");
        }
        assert!(DORMANT.iter().all(|d| crate::OWN_SOURCES.iter().any(|(p, _)| *p == d.path)));
        assert_eq!(awake("emit/lower.rs", "a later edit"), "a later edit");
    }

    /// A file that is not its entry's version keys by its own text.
    #[test]
    fn another_version_keys_by_its_own_text() {
        assert_eq!(keyed("ir.rs", "fn x() {}"), "fn x() {}");
        assert_eq!(
            keyed("bvh.rs", crate::OWN_SOURCES[0].1),
            crate::OWN_SOURCES[0].1
        );
    }

    #[test]
    fn native_and_polaris_keys_preserve_polaris_entries_and_update_lower_and_lib() {
        let native = crate::compute_sources(false, false);
        let polaris = crate::compute_sources(true, false);
        assert_eq!(native.len(), crate::OWN_SOURCES.len());
        assert_eq!(polaris.len(), crate::OWN_SOURCES.len() + 2);
        assert_eq!(polaris[crate::OWN_SOURCES.len()], include_str!("emit/mesh_emu.rs"));
        assert_eq!(*polaris.last().unwrap(), include_str!("emit/bary.rs"));

        for path in ["emit/host.rs", "structure.rs"] {
            let idx = crate::OWN_SOURCES.iter().position(|(p, _)| *p == path).unwrap();
            let raw = awake(path, crate::OWN_SOURCES[idx].1);
            let k = KEPT.iter().find(|k| k.path == path).unwrap();
            assert_eq!(native[idx], k.upstream, "native must keep pre-Polaris alias for {path}");
            assert_eq!(polaris[idx], raw, "polaris must hash current source for {path}");
        }

        for path in ["emit/lower.rs", "lib.rs"] {
            let idx = crate::OWN_SOURCES.iter().position(|(p, _)| *p == path).unwrap();
            let raw = awake(path, crate::OWN_SOURCES[idx].1);
            assert!(KEPT.iter().all(|k| k.path != path), "{path} must not remain in KEPT");
            assert_eq!(native[idx], raw, "native must key updated {path}");
            assert_eq!(polaris[idx], raw, "polaris must key updated {path}");
        }
    }

    /// With `JAXE_KEY_SOURCES_DUMP=<file>`: writes what the key hashes of
    /// the sources (each text's length, little-endian u64, then the text,
    /// as `jaxe-gpu` `shader_cache` hashes them), to compare with the
    /// upstream release's files.
    #[test]
    #[ignore]
    fn dump_keyed_sources() {
        let Some(path) = std::env::var_os("JAXE_KEY_SOURCES_DUMP") else {
            return;
        };
        let mut out = Vec::new();
        for text in crate::sources() {
            out.extend_from_slice(&(text.len() as u64).to_le_bytes());
            out.extend_from_slice(text.as_bytes());
        }
        std::fs::write(path, out).unwrap();
    }
}

#[cfg(test)]
mod every_translator_file {
    /// Every file of the translator is in the cache key ([`crate::sources`]): a translator
    /// file left out would serve stale translations after a change to it. Not listed, and
    /// keyed otherwise: `key_sources.rs` (it makes the key), and the data tables by program
    /// hash under `emit/by_hash/` and `emit/sites/`, plus the probe-specific sources in each program's own key
    /// ([`crate::emit::rules_for`]).
    #[test]
    fn every_translator_file_is_keyed() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        let mut dirs = vec![src.clone()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    files.push(
                        path.strip_prefix(&src)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        // The road pass is included directly in the road program's rules_for hash.
        let tables = |f: &str| f.starts_with("emit/by_hash/") || f.starts_with("emit/sites/")
            || f == "emit/bitcode/opt/ped_search.rs"
            || f == "emit/bitcode/opt/road.rs"
            || f.starts_with("emit/bitcode/mesh_once") // in the key of the mesh programs, while it is on
            || f == "emit/bitcode/mesh_counts.rs" // the same
            || f.starts_with("emit/bitcode/opt/quad_gradients") // in the key of the pixel programs it may change, where it is on
            || f == "emit/cubes.rs" // in the key of the programs it finds some in
            || matches!(f, "emit/mesh_emu.rs" | "emit/bary.rs"); // Emulation-only inputs in sources()
        let missing: Vec<_> = files
            .iter()
            .filter(|f| {
                f.as_str() != "key_sources.rs"
                    && !tables(f)
                    && !crate::OWN_SOURCES
                        .iter()
                        .chain(crate::PROBE_SOURCES)
                        .any(|(p, _)| p == f)
            })
            .collect();
        assert!(
            missing.is_empty(),
            "translator files not in the cache key (OWN_SOURCES): {missing:?}"
        );
    }
}
