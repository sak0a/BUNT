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
/// those of programs [`crate::emit::rules_for`] keys apart. The key takes the file as it was
/// without them, so that nobody's translations are made again for a switch nobody has on.
/// Whatever else changes in the file, or in these lines, is in the key as ever.
struct Dormant {
    path: &'static str,
    now: &'static str,
    before: &'static str,
}

/// `JAXE_MESH_ONCE` (`emit/bitcode/mesh_once.rs` and `mesh_counts.rs`, which are in the key of the mesh programs).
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
    // `JAXE_ARMS_ONCE` (`emit/bitcode/opt/arms.rs`, which is in the key of the programs it is on for).
    Dormant {
        path: "emit/bitcode/opt.rs",
        now: "pub(in crate::emit) mod arms;\n",
        before: "",
    },
    Dormant {
        path: "emit/mod.rs",
        now: "pub use bitcode::opt::arms::made as arms_made;\n",
        before: "",
    },
    Dormant {
        path: "emit/shader.rs",
        now: "            // `JAXE_ARMS_ONCE` (`bitcode/opt/arms.rs`).
            if super::bitcode::opt::arms::on(super::by_hash::current_hash()) && !super::split_joins() {
                self.m.write_arms_once(passes);
            }
            #[cfg(test)]
            self.m.count_rules(self.wave_size);\n",
        before: "",
    },
    Dormant {
        path: "emit/by_hash.rs",
        now: "    if super::bitcode::opt::arms::on(h) {
        f.0.update(include_bytes!(\"bitcode/opt/arms.rs\"));
        any = true;
    }\n",
        before: "",
    },
    Dormant {
        path: "lib.rs",
        now: "        \"JAXE_ARMS_ONCE\",\n",
        before: "",
    },
    Dormant {
        path: "lib.rs",
        now: "        \"JAXE_TEST_ARMS_ONCE_OUT\",\n",
        before: "",
    },
    // `JAXE_DIRECT_VIEWS` (`emit/direct_views.rs`, in the key of the programs it is on for).
    Dormant {
        path: "emit/by_hash.rs",
        now: "    if super::direct_views::on_for(h) {
        f.0.update(include_bytes!(\"direct_views.rs\"));
        any = true;
    }\n",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "    /// How many words the host is asked for, where the program is handed its views (`super::direct_views`).
    view_words: u32,\n",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "            view_words: 0,\n",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "                let index = match self.handed(*load, *first) {
                    Some(entry) if !sampler && props == (11, 0) => self.view_word(super::shader::USER_VIEW_SLOT, entry),
                    _ => {
                        let index = self.heap_index(*load, *first, sampler)?;
                        self.listed(src, index, sampler, props)
                    }
                };\n",
        before: "                let index = self.heap_index(*load, *first, sampler)?;
                let index = self.listed(src, index, sampler, props);\n",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "                if let Some(entry) = self.handed(*load, *first) {
                    let slot = self.view_word(super::shader::USER_VIEW_SLOT, entry);
                    let at = self.view_word(super::shader::USER_CONSTANTS_AT, entry);
                    let h = self.s.heap_handle(self.cur, slot, false, false, (11, 0));
                    self.constants.insert(key, (h, at));
                    return Ok(Some((h, at)));
                }\n",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "                let v = match self.handed(*load, *first) {
                    Some(entry) => self.view_word(super::shader::USER_VIEW_BYTES, entry),
                    None => {
                        let index = self.heap_index(*load, *first, false)?;
                        self.listed_shift(src, index)
                    }
                };\n",
        before: "                let index = self.heap_index(*load, *first, false)?;
                let v = self.listed_shift(src, index);\n",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "        if let Some(entry) = self.handed(load, first).filter(|_| !sampler) {
            return Ok(self.view_word(super::shader::USER_VIEW_WORD, entry));
        }\n",
        before: "",
    },
    Dormant {
        path: "emit/lower.rs",
        now: "    /// The table entry (root parameter, entry) that dword `first` of the load at `load` is the descriptor of, where the code
    /// fixes the place and the program is handed its views ([`super::direct_views`]).
    fn handed(&self, load: Site, first: u8) -> Option<(u8, u32)> {
        if !super::direct_views::here() {
            return None;
        }
        let a = self.scalar.get(&load)?;
        let fixed = a.dynamic.is_none() && !self.x.res.waterfall.loads.contains(&load) && !self.helper_address(load);
        let param = self.x.native.layout.get(a.param)?;
        let dword = a.offset / 4 + u32::from(first);
        let whole = a.offset.is_multiple_of(4) && dword.is_multiple_of(8);
        (fixed && whole && param.root == RootType::Table).then_some((param.slot, dword / 8))
    }

    /// What the host says of a table's entry (`kind`, see [`super::shader::SLOT_VIEW_WORDS`]), read in the current block.
    fn view_word(&mut self, kind: u32, (slot, entry): (u8, u32)) -> V {
        let root = RootType::Other(kind);
        let known = self.user_reads.values().find(|u| u.root == root && u.slot == slot && u.dword == entry).map(|u| u.index);
        let index = known.unwrap_or_else(|| {
            let index = super::shader::VIEW_WORDS + self.view_words;
            self.view_words += 1;
            self.user_reads.insert(index, UserData { index, slot, root, dword: entry });
            index
        });
        let h = self.s.root_cbv_handle(super::shader::SLOT_VIEW_WORDS);
        let n = index - super::shader::VIEW_WORDS;
        let (c, row, ret) = (self.cur, self.s.m.i32(n / 4), self.s.t.cbuf_ret);
        let r = self.s.op(c, \"cbufferLoadLegacy.i32\", Attr::ReadOnly, ret, 59, &[h, row]);
        self.s.m.extract(c, r, n % 4)
    }
\n",
        before: "",
    },
    Dormant {
        path: "emit/mod.rs",
        now: "pub use shader::{SLOT_VIEW_WORDS, USER_CONSTANTS_AT, USER_VIEW_BYTES, USER_VIEW_SLOT, USER_VIEW_WORD, VIEW_WORDS};\n",
        before: "",
    },
    Dormant {
        path: "emit/mod.rs",
        now: "mod direct_views;\n",
        before: "",
    },
    Dormant {
        path: "emit/mod.rs",
        now: "            .map(|u| if u.index < VIEW_WORDS { u.index + 1 } else { 0 })\n",
        before: "            .map(|u| u.index + 1)\n",
    },
    Dormant {
        path: "emit/shader.rs",
        now: "/// The root constant buffer `b<SLOT_VIEW_WORDS>` in [`ROOT_CBV_SPACE`] of a program that is handed its views
/// (`emit/direct_views.rs`): a dword for each entry of [`super::HostShader::user_data`] from index [`VIEW_WORDS`] on, which says
/// of entry `dword` of the table at root parameter `slot`, by its `root`: what its list has there ([`USER_VIEW_WORD`]), the heap
/// slot to read it through ([`USER_VIEW_SLOT`]: the list's word, or [`heap_view_slot`] where that names bytes in the heap view),
/// the byte at which a raw buffer begins in that view ([`USER_VIEW_BYTES`]: its offset in the heap view, or the slot's shift, see
/// [`SLOT_SHIFTS`]), and the same of constants ([`USER_CONSTANTS_AT`]: 0 outside the heap view).
pub const SLOT_VIEW_WORDS: u8 = 251;
/// The index of the first of them, past every dword of user data.
pub const VIEW_WORDS: u32 = 1 << 16;
/// `RootType::Other` codes, see [`SLOT_VIEW_WORDS`].
pub const USER_VIEW_WORD: u32 = 0x110;
pub const USER_VIEW_SLOT: u32 = 0x111;
pub const USER_VIEW_BYTES: u32 = 0x112;
pub const USER_CONSTANTS_AT: u32 = 0x113;
\n",
        before: "",
    },
    Dormant {
        path: "lib.rs",
        now: "        \"JAXE_DIRECT_VIEWS\",\n",
        before: "",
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
            assert!(["mesh_once", "mesh_counts;", "mesh_asked", "JAXE_MESH_ONCE", "arms::", "mod arms", "JAXE_ARMS_ONCE", "direct_views", "view_word", "VIEW_WORD", "JAXE_DIRECT_VIEWS"].iter().all(|w| !taken.contains(w)), "{path}");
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
            || f.starts_with("emit/bitcode/opt/arms") // in the key of the programs it is on for
            || f.starts_with("emit/direct_views") // the same
            || f == "emit/bitcode/opt/atoms_census.rs" // a count, made for tests alone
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
