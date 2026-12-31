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
//!
//! The texts under `v2026.12.31.5` stand in for changes that only touch the
//! programs `emit::rules_for` keys apart, all of them on NVIDIA cards.
//! That was read in each change and tested on small programs
//! (`emit/by_hash/made_up_tests.rs` has the digests of some hundred). The
//! title's own were not at hand to translate.
//!
//! A new number for a file here says somebody checked that no translation
//! changed. It is not the way to turn a failing test green.

/// A file's upstream text, kept for the key while the file is `ours`.
struct Kept {
    path: &'static str,
    ours: u64,
    upstream: &'static str,
    /// FNV-1a 64 of `upstream` (checked by the tests).
    #[cfg_attr(not(test), allow(dead_code))]
    upstream_fnv: u64,
}

// The texts checked, for the files both tables name.
const LIB: u64 = 0xc1d6_4edb_4617_76ed;
const NATIVE: u64 = 0x5c4d_bd50_910e_93ec;
const LOWER: u64 = 0x2ef5_25dd_6127_0789;
const MOD: u64 = 0xa406_31f9_8b6d_e359;
const ROAD: u64 = 0x1d6e_f6b8_a5bc_ee5f;
const OPT: u64 = 0x0283_602e_c721_7a1d;
const BY_HASH: u64 = 0x7ec6_bbee_42f4_f06e;
// And of their texts in v2026.12.31.5.
const LIB_31_5: u64 = 0xdafa_47f0_acad_a5c1;
const NATIVE_31_5: u64 = 0x338e_e8da_13e3_03e3;
const LOWER_31_5: u64 = 0x7b91_ebff_bf08_b726;
const MOD_31_5: u64 = 0xf209_1972_7212_e2bb;
const ROAD_31_5: u64 = 0x69a2_506e_b276_1387;
const OPT_31_5: u64 = 0xf05c_75ad_3efd_9df8;
const BY_HASH_31_5: u64 = 0x702e_76cf_7a4e_56dc;

const KEPT: &[Kept] = &[
    // The key's own code: which texts [`crate::compute_sources`] takes for the compatibility
    // backend. No translation follows from it.
    Kept {
        path: "lib.rs",
        ours: LIB,
        upstream: include_str!("../key-sources/v2026.12.31.5/lib.rs.txt"),
        upstream_fnv: LIB_31_5,
    },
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
        // Rows of user data plus the zero of an NVIDIA host: only with that mend on (native.rs).
        ours: OPT,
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
        // The mends of NVIDIA cards (`native::nvidia`) are off on every other card and key the
        // programs they change through rules_for.
        ours: NATIVE,
        upstream: include_str!("../key-sources/v2026.12.18.7/native.rs.txt"),
        upstream_fnv: 0xb95622a16e5d0c34,
    },
    // NVIDIA cards use the existing per-program keys for lane pairing, stripped
    // halves and feed_code. Neither the host selector nor tests alter other programs.
    // RX 6000 quad edges and glass optimization: rules_for includes each
    // trial's source only for selected programs.
    Kept {
        // feed_code keys both sun tile edits when JAXE_SUN_TILE_PACK is active.
        // It keys the two words of by_hash/tile_balance.rs too, unless they are switched off.
        path: "emit/by_hash.rs",
        // rules_for tags WaveWide for both SSR prepasses at every quality.
        // The mesh program made as compute keys emit/lower.rs as this table has it.
        ours: BY_HASH,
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
    // The mends of NVIDIA cards, each behind its bit of `native::nvidia` and keyed by rules_for:
    // the zero added to user-data rows (emit/lower.rs `user_at`, emit/mod.rs `quad_mask_ps`), the
    // loops of split programs (`fold_limits`), the multiply-adds of one (`fused`).
    Kept {
        path: "emit/lower.rs",
        ours: LOWER,
        upstream: include_str!("../key-sources/v2026.12.31.5/emit/lower.rs.txt"),
        upstream_fnv: LOWER_31_5,
    },
    Kept {
        path: "emit/mod.rs",
        ours: MOD,
        upstream: include_str!("../key-sources/v2026.12.31.5/emit/mod.rs.txt"),
        upstream_fnv: MOD_31_5,
    },
    // The test of JAXE_RAY_SOUND is only made with the switch on, and rules_for then
    // keys every program with a ray query site.
    Kept {
        path: "emit/rayquery.rs",
        ours: 0x043ef40d9475d849,
        upstream: include_str!("../key-sources/8175d28a/emit/rayquery.rs.txt"),
        upstream_fnv: 0x1c361ff49b7b5aea,
    },
];

/// The same for the compatibility backend (Polaris and the other cards without mesh shaders or
/// waves of 64), which has none of [`KEPT`]'s older texts: its shaders were made from every file
/// as it was in v2026.12.31.5, so these are that release's. A file changed since then stands here
/// only while the change leaves the backend's translations as they were, or keys the programs it
/// changes on their own (`emit::rules_for`).
const COMPAT_KEPT: &[Kept] = &[
    Kept {
        path: "lib.rs",
        ours: LIB,
        upstream: include_str!("../key-sources/v2026.12.31.5/lib.rs.txt"),
        upstream_fnv: LIB_31_5,
    },
    Kept {
        path: "emit/by_hash.rs",
        ours: BY_HASH,
        upstream: include_str!("../key-sources/v2026.12.31.5/emit/by_hash.rs.txt"),
        upstream_fnv: BY_HASH_31_5,
    },
    Kept {
        path: "native.rs",
        ours: NATIVE,
        upstream: include_str!("../key-sources/v2026.12.31.5/native.rs.txt"),
        upstream_fnv: NATIVE_31_5,
    },
    Kept {
        path: "emit/lower.rs",
        ours: LOWER,
        upstream: include_str!("../key-sources/v2026.12.31.5/emit/lower.rs.txt"),
        upstream_fnv: LOWER_31_5,
    },
    Kept {
        path: "emit/mod.rs",
        ours: MOD,
        upstream: include_str!("../key-sources/v2026.12.31.5/emit/mod.rs.txt"),
        upstream_fnv: MOD_31_5,
    },
    Kept {
        path: "emit/bitcode/opt.rs",
        ours: OPT,
        upstream: include_str!("../key-sources/v2026.12.31.5/emit/bitcode/opt.rs.txt"),
        upstream_fnv: OPT_31_5,
    },
];

/// The same for the optimized compute kernels (`JAXE_SHADER_WORK`), of the files they key as
/// they are ([`WORK_FILES`]).
const WORK_KEPT: &[Kept] = &[Kept {
    path: "emit/bitcode/opt.rs",
    ours: OPT,
    upstream: include_str!("../key-sources/v2026.12.31.5/emit/bitcode/opt.rs.txt"),
    upstream_fnv: OPT_31_5,
}];

/// The same for files that are not among the sources, whose text is in the keys of the programs
/// they are for (`emit::rules_for`).
const PROGRAM_KEPT: &[Kept] = &[
    // The row it looks for has a zero added on NVIDIA, where the program has a mark of its own.
    Kept {
        path: "emit/bitcode/opt/road.rs",
        ours: ROAD,
        upstream: include_str!("../key-sources/v2026.12.31.5/emit/bitcode/opt/road.rs.txt"),
        upstream_fnv: ROAD_31_5,
    },
];

/// The text a program's key takes for such a file at `path`, whose text is `text`.
pub(crate) fn of_programs(path: &str, text: &'static str) -> &'static str {
    kept(PROGRAM_KEPT, path, text)
}

/// The text the compatibility backend's key takes for the file at `path`, whose text is `text`.
pub(crate) fn for_compatibility(path: &str, text: &'static str) -> &'static str {
    kept(COMPAT_KEPT, path, text)
}

// These remaining native translator changes are guarded by shader_work().
// Keep the older, byte-checked aliases only for the original path. Never
// hide an edit to a file participating in the optimized program's identity
// but one that WORK_KEPT names, which leaves those kernels as they were.
const WORK_FILES: &[&str] = &[
    "emit/bitcode/opt.rs",
    "structure.rs",
];

pub(crate) fn for_shader_work(path: &str, text: &'static str, work: bool) -> &'static str {
    if work && WORK_FILES.contains(&path) {
        kept(WORK_KEPT, path, text)
    } else {
        keyed(path, text)
    }
}

/// The text the key takes for the file at `path` (under `src`), whose text
/// is `text`.
pub(crate) fn keyed(path: &str, text: &'static str) -> &'static str {
    kept(KEPT, path, text)
}

fn kept(table: &[Kept], path: &str, text: &'static str) -> &'static str {
    table
        .iter()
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
        for k in KEPT.iter().chain(COMPAT_KEPT).chain(WORK_KEPT) {
            let text = crate::OWN_SOURCES
                .iter()
                .find(|(path, _)| *path == k.path)
                .map(|&(_, text)| text);
            let text = text.unwrap_or_else(|| panic!("{}: not among the key's sources", k.path));
            assert_eq!(
                fnv(text),
                k.ours,
                "{}: changed since it was checked; drop its entry (see the module's notes)",
                k.path
            );
        }
        for k in KEPT {
            assert_eq!(keyed(k.path, source(k.path)), k.upstream);
        }
        for k in COMPAT_KEPT {
            assert_eq!(for_compatibility(k.path, source(k.path)), k.upstream);
        }
        let road = include_str!("emit/bitcode/opt/road.rs");
        let [k] = PROGRAM_KEPT else { panic!("the road's alone") };
        assert_eq!((k.path, fnv(road)), ("emit/bitcode/opt/road.rs", k.ours));
        assert_eq!(of_programs(k.path, road), k.upstream);
        assert_eq!(of_programs(k.path, "future edit"), "future edit");
    }

    /// The text of the file at `path` as it is.
    fn source(path: &str) -> &'static str {
        crate::OWN_SOURCES.iter().find(|&&(p, _)| p == path).unwrap().1
    }

    #[test]
    fn original_sources_keep_their_keys_and_work_passes_key_current_sources() {
        for &path in WORK_FILES {
            let item = KEPT.iter().find(|k| k.path == path).unwrap();
            let &(_, text) = crate::OWN_SOURCES.iter().find(|&&(p, _)| p == path).unwrap();
            assert_eq!(for_shader_work(path, text, false), item.upstream);
            let release = WORK_KEPT.iter().find(|k| k.path == path).map_or(text, |k| k.upstream);
            assert_eq!(for_shader_work(path, text, true), release);
            assert_eq!(for_shader_work(path, "future edit", false), "future edit");
            assert_eq!(for_shader_work(path, "future edit", true), "future edit");
        }
    }

    /// The kept texts are whole (a damaged copy would change the key).
    #[test]
    fn upstream_texts_are_whole() {
        for k in KEPT.iter().chain(COMPAT_KEPT).chain(WORK_KEPT).chain(PROGRAM_KEPT) {
            assert_eq!(fnv(k.upstream), k.upstream_fnv, "{}", k.path);
            assert!(!k.upstream.contains('\r'), "{}: line ends changed", k.path);
        }
    }

    /// The next change to a kept file keys every translation by the file's own text again, until
    /// it is checked: the choice of the compatibility mode (lib.rs, emit/mod.rs) and all else.
    #[test]
    fn a_kept_file_changed_after_its_check_keys_by_its_own_text() {
        for k in KEPT {
            for work in [false, true] {
                assert_eq!(for_shader_work(k.path, "future edit", work), "future edit");
            }
        }
        for k in COMPAT_KEPT {
            assert_eq!(for_compatibility(k.path, "future edit"), "future edit");
        }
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
    fn native_and_polaris_keys_each_take_their_own_texts() {
        let native = crate::compute_sources(false, false);
        let polaris = crate::compute_sources(true, false);
        assert_eq!(native.len(), crate::OWN_SOURCES.len());
        assert_eq!(polaris.len(), crate::OWN_SOURCES.len() + 2);
        assert_eq!(polaris[crate::OWN_SOURCES.len()], include_str!("emit/mesh_emu.rs"));
        assert_eq!(*polaris.last().unwrap(), include_str!("emit/bary.rs"));

        for path in ["emit/host.rs", "structure.rs"] {
            let idx = crate::OWN_SOURCES.iter().position(|(p, _)| *p == path).unwrap();
            let raw = crate::OWN_SOURCES[idx].1;
            let k = KEPT.iter().find(|k| k.path == path).unwrap();
            assert_eq!(native[idx], k.upstream, "native must keep pre-Polaris alias for {path}");
            assert_eq!(polaris[idx], raw, "polaris must hash current source for {path}");
        }

        // Every other file as it is, or as the release named in the table had it.
        for (idx, &(path, raw)) in crate::OWN_SOURCES.iter().enumerate() {
            let at = COMPAT_KEPT.iter().find(|k| k.path == path);
            assert_eq!(polaris[idx], at.map_or(raw, |k| k.upstream), "polaris: {path}");
        }
    }

    /// What a player's shaders of v2026.12.31.5 were made with: the texts the key takes for the
    /// native translator, for the same with `JAXE_SHADER_WORK`, and for the compatibility
    /// backend. While these digests hold, an update asks nobody to have all shaders prepared
    /// again. A change meant to make every shader anew takes the new digests here, and its
    /// commit says so.
    #[test]
    fn shaders_prepared_by_v2026_12_31_5_stay_good() {
        let digest = |polaris, work| {
            let mut h = blake3::Hasher::new();
            for text in crate::compute_sources(polaris, work) {
                h.update(&(text.len() as u64).to_le_bytes());
                h.update(text.as_bytes());
            }
            h.finalize().to_hex()[..16].to_owned()
        };
        let now = [(false, false), (false, true), (true, false), (true, true)].map(|(p, w)| digest(p, w));
        let (native, work, compat) = ("f95b3bcc8cfe5336", "0ba6bd0732e2ae58", "4c2221b291b7b9d4");
        assert_eq!(now, [native, work, compat, compat]);
        // And the texts in the keys of single programs: the mesh program an RX 7000 runs as compute,
        // the road, the skinned people, the head gathers, the glass, its edges and the probes.
        use crate::emit::by_hash::{mesh_compute_texts, road_text};
        let mut h = blake3::Hasher::new();
        let own = [
            road_text(),
            include_str!("emit/bitcode/opt/ped_search.rs"),
            include_str!("emit/by_hash/gather_opt.rs"),
            include_str!("emit/by_hash/glass_opt.rs"),
            include_str!("emit/by_hash/quad_edges.rs"),
        ];
        for text in mesh_compute_texts().into_iter().chain(own).chain(crate::PROBE_SOURCES.iter().map(|p| p.1)) {
            h.update(&(text.len() as u64).to_le_bytes());
            h.update(text.as_bytes());
        }
        assert_eq!(&h.finalize().to_hex()[..16], "1f8a6fbee6324355");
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
