//! The title's culling on the card never runs without its pipelines
//! (`JAXE_CULL_FIRST`, on; `=0` as before). Ported from DILIH's
//! `DILIH_CULL_FIRST` (`cullwatch`), by way of Gimzzy larp 2.0.0.
//!
//! Each frame the title builds a depth pyramid (`CS_InitDepthPyramid3x3`,
//! `CS_DepthPyramid2`/`4`, `PS_DownsampleMinDepth`), resets its counts
//! (`CS_InitBatchCullDispatchArgs`, `CS_BatchCullInitArgs`,
//! `CS_InitTotalCulledMeshlets`, `CS_ClearCulledMeshletOffsets`,
//! `CS_AllocBatchCSCullOutput`) and culls (`CS_BatchCullMeshlets` and its
//! forms, `CS_Prop_`/`Tree_`/`Grass_`/`Slod_`/`Simple_BatchCull`,
//! `CS_Visibility`, `CS_CullMaskPass`, and for the lit windows far away
//! `CS_DistanceWindowEmissivesCulling`) into the counts its indirect mesh
//! dispatches and draws read. One of them dropped leaves those draws with another
//! frame's counts: trees and objects flicker in and out. So a pipeline with
//! one of these programs is waited for however long it takes to make (as
//! every pipeline is where the title's watchdog is fed,
//! `crate::pipeline::make`), and `JAXE_SKIP_PIPELINES` does not skip it.

use std::sync::OnceLock;

/// The program name a shader container carries (`group:Name_hash`, ending
/// in `_Wrapped` in the container), as DILIH reads it.
pub(crate) fn program_name(container: &[u8]) -> Option<&str> {
    const END: &[u8] = b"_Wrapped";
    let at = container.windows(END.len()).position(|w| w == END)?;
    let start = container[..at]
        .iter()
        .rposition(|&b| !(b.is_ascii_alphanumeric() || b == b'_' || b == b':'))
        .map_or(0, |i| i + 1);
    (at - start >= 4)
        .then(|| std::str::from_utf8(&container[start..at]).ok())
        .flatten()
}

/// A program name without its group (`group:`) and its hash suffix (`_445ed429`).
fn bare(name: &str) -> &str {
    let name = name.rsplit(':').next().unwrap_or(name);
    match name.rsplit_once('_') {
        Some((head, tail)) if tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_hexdigit()) => {
            head
        }
        _ => name,
    }
}

/// Whether the program named `name` builds the depth pyramid, resets the
/// culling's counts or culls (DILIH's `Role::chain`).
pub(crate) fn in_chain(name: &str) -> bool {
    let n = bare(name);
    let has = |s: &str| n.contains(s);
    has("DepthPyramid")
        || has("DownsampleMinDepth")
        || has("HiZ")
        || has("Hiz")
        || has("BatchCull")
        || has("CullMeshlets")
        || has("CulledMeshlet")
        || has("BatchCSCull")
        || has("BatchNoCull")
        || has("CullMaskPass")
        || n == "CS_Visibility"
        // The list of visible windows and its draws' counts. Named by crsN and
        // Ibn-batutta (Vodka Continued), by way of Gimzzy larp 29b3dae
        // (GPL-3.0-or-later).
        || n == WINDOWS
}

const WINDOWS: &str = "CS_DistanceWindowEmissivesCulling";

/// Whether a `stage` shader with `container` writes the list of visible windows
/// far away and the counts of their indirect draws (`crate::draw::window_order`).
pub(crate) fn culls_windows(stage: &str, container: &[u8]) -> bool {
    stage == "compute" && program_name(container).is_some_and(|name| bare(name) == WINDOWS)
}

/// Whether a `stage` shader with `container` is part of the culling chain
/// (compute and pixel programs only, as DILIH).
pub(crate) fn of_container(stage: &str, container: &[u8]) -> bool {
    matches!(stage, "compute" | "pixel") && program_name(container).is_some_and(in_chain)
}

/// `JAXE_CULL_FIRST` (on; `=0` off).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("JAXE_CULL_FIRST").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        tracing::info!(on, "culling: the title's culling chain waits for its pipelines and is never skipped (JAXE_CULL_FIRST)");
        on
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_culling_of_distant_windows_is_told_from_the_rest() {
        let culls = |stage, container: &[u8]| culls_windows(stage, container);
        assert!(culls("compute", b"\0g:CS_DistanceWindowEmissivesCulling_0123abcd_Wrapped\0"));
        for other in [
            &b"\0g:CS_DistanceWindowEmissivesCullingStats_0123abcd_Wrapped\0"[..],
            b"\0CS_BatchCullMeshlets_0123abcd_Wrapped\0",
            b"no name",
        ] {
            assert!(!culls("compute", other));
        }
        assert!(!culls("pixel", b"\0g:CS_DistanceWindowEmissivesCulling_0123abcd_Wrapped\0"));
    }

    #[test]
    fn names_are_read_from_the_container() {
        assert_eq!(
            program_name(b"\0\x01billboard_nobump:CS_RaytracingResolve_a56bfb9c_Wrapped\0"),
            Some("billboard_nobump:CS_RaytracingResolve_a56bfb9c")
        );
        assert_eq!(program_name(b"nothing here"), None);
    }

    #[test]
    fn the_chain_is_known_by_name() {
        for n in [
            "g:CS_InitDepthPyramid3x3_0123abcd",
            "CS_DepthPyramid4",
            "PS_DownsampleMinDepth",
            "CS_InitBatchCullDispatchArgs",
            "CS_BatchCullInitArgs",
            "CS_InitTotalCulledMeshlets",
            "CS_ClearCulledMeshletOffsets",
            "CS_AllocBatchCSCullOutput",
            "x:CS_BatchCullMeshlets_Prev_deadbeef",
            "CS_Tree_BatchCull",
            "CS_Visibility",
            "CS_CullMaskPass",
            "g:CS_DistanceWindowEmissivesCulling_0123abcd",
        ] {
            assert!(in_chain(n), "{n}");
        }
        for n in [
            "CS_LodBlend",
            "CS_RaytracingResolve",
            "PS_Visibility2",
            "PS_DistantWindowEmissivesDeferred_0123abcd",
            "CS_DistanceWindowEmissivesCullingStats",
            "CS_Tonemap_0123abcd",
        ] {
            assert!(!in_chain(n), "{n}");
        }
        assert!(of_container(
            "compute",
            b"a:CS_Tree_BatchCull_0123abcd_Wrapped"
        ));
        assert!(!of_container(
            "vertex",
            b"a:CS_Tree_BatchCull_0123abcd_Wrapped"
        ));
    }
}
