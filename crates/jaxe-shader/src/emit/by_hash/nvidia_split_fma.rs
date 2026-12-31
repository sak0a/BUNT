// After DropItLikeItsHot 1.4 (`LARP_FMA_SPLIT`) and vodka PR #1225 (0999d634, Jaerin), by way of Jaxe 9327d52c, GPL-3.0-or-later.
// The entries of `by_hash::NVIDIA_SPLIT_FMA`: data only. On an NVIDIA host the fused multiply-adds of
// these programs are a multiply and an add, not DXIL `FMad`, which leaves it to the driver whether to
// fuse. ab5455fc rebuilds a surface's normal from differences of near-equal fused products; under
// `FMad` it came out wrong on NVIDIA, and sunlit surfaces shadowed themselves in 16 x 16-pixel squares
// (the step at the tiles' edges went from +59.7 to -2.3 of 255). The console fuses, so to split rounds
// once more than it: a program is listed only where somebody measured that it helps. The 17 others of
// its family that those two list as well were not measured.
&[
    0xab54_55fc_6abb_804f, // CS_ShadowRenderTiledCascadesAlpha
]
