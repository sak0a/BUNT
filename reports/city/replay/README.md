# Can an opaque pass do less work behind cutouts?

This is a synthetic, offline comparison of two ways to reduce overdraw. Both keep every submitted primitive and the same pixel grid. The [tree and water shader pairs](../../../crates/jaxe-shader/tests/amd_lod.rs#L7) have [material-specific fades](../../../crates/jaxe-shader/src/emit/by_hash.rs#L84). The water mesh also feeds a different alpha-clipped material. The [entry mask](../../../crates/jaxe-shader/src/emit/shader.rs#L946) can discard pixels while preserving neighbors for derivatives. These observations motivate the stress cases. Whether either material actually meets the experiment's constraints is unknown.

## Two implementations

**Stable front-to-back order.** [order.h](order.h) takes conservative post-quantization depth intervals from fixture metadata. It swaps neighbors only when every possible depth of the later one is strictly nearer. Overlap, touching intervals and missing bounds prevent a swap. This is a sequence of proven exchanges, not a general sort. For each pixel, if neither or just one fragment covers it, the exchange has no effect. If both cover it, the nearer one wins or the incoming depth wins, regardless of which compare wins ties. The proof requires the shading and coverage of each fragment to be independent of draw order. It retains original parameters and uses the original pipeline.

**Visibility then material.** The first pass computes only coverage and writes a nonzero R8 token while preserving normal depth testing and writes. Zero means the destination was untouched. The second pass replays geometry in its original order, reads the final depth with EQUAL and writes no depth. It computes the fine gradients before testing the token and runs the pure material calculation only for a matching owner in the shader source. The token must identify an individual primitive, not merely its draw. This fixture has one triangle per draw. Equal depth by itself cannot distinguish a rejected coplanar fragment from the winner or from prior depth.

Both approaches require single sampling, complete unblended color replacement, monotone depth comparison and depth writes. No stencil, arbitrary depth or sample exports, alpha to coverage, UAV or other shader side effects, interleaved clears, changing resources, occlusion/statistics queries consumed by the application, frame-buffer reads, implicit synchronization changes or wave-dependent shading. Preserve every active target, all constants and mask variants. Reject any unproved dependence. The synthetic scene has an explicit owner-map load but no sampled material textures, temporal filtering or blending. Incoming color and depth are uniform clears. Arbitrary preexisting attachments remain untested. A real shader with implicit gradients inside the owner branch would require a separate proof or rejection.

## Reproduce

Use Python 3.10+, Linux, g++ 14, Vulkan 1.3 headers and loader, the Khronos validation layer, a mesh-capable CPU Mesa lavapipe ICD with pipeline statistics, DXC 1.10.2611.19, dxv and SPIR-V Tools. Set the actual manifest paths for your system. Run from the checkout root.

```sh
out="$(mktemp -d)/scene"
icds=/usr/share/vulkan/icd.d
VK_DRIVER_FILES="$icds/lvp_icd.json" python3 -B reports/city/replay/run.py "$out"
# Optional compilation only with Mesa RADV null
python3 -B reports/city/replay/compiler.py "$out" "$icds/radeon_icd.json"
```

All files stay under the new directory. Inspect summary.csv and validation.log. The optional command runs the locally built harness from that output directory. It verifies the null target and reported code size and saves compiler.json. The rendering harness refuses physical devices. The [recipe screen](../screen) is an independent way to reject unsuitable saved pipeline descriptions. It never grants eligibility.

## Software Vulkan results

The 64×64 fixture uses a moving pattern of fade decisions, independent cutouts, a quad mask and an incoming color and depth. The material output is an R32 fingerprint including the primitive identity, UVs and two gradients with distinct scales. The independent Python oracle computes triangle coverage at quarter-pixel precision, the final color and exact D32 depth. The token check includes every untouched pixel. Three positions or pattern phases and four depth comparisons (strict/inclusive, forward/reversed) give twelve configurations per scene.

| Scene | Original depth updates | Reordered depth updates | Visibility pass updates | Winner pixels |
|---|---:|---:|---:|---:|
| One layer | 32,156 | 32,156 | 32,156 | 32,156 |
| Twelve layers, far first | 289,632 | 49,152 | 289,632 | 49,152 |
| Coplanar after first layer | 169,392 | 157,334 | 169,392 | 49,152 |
| Twelve layers, near first | 49,152 | 49,152 | 49,152 | 49,152 |
| Tied with incoming depth | 144,816 | 144,816 | 144,816 | 24,576 |
| Moving edges with overlapping bounds | 108,888 | 34,940 | 108,888 | 30,440 |

These are oracle totals over the twelve configurations. An update is a covered fragment passing the comparison, including an equal-value write under inclusive testing. The recorded llvmpipe fragment query totals tracked these counts for the first passes and tracked winner pixels on resolve. They do not measure executed ALU, helper invocations, bandwidth or GPU time. An early fixture assumed the query was always positive. The fully rejected incoming-depth case legitimately returned zero. The final test requires the corresponding empty image instead.

- Both candidates matched the reference color and depth exactly in 72 comparisons each. All 84 intermediate token images, including the deliberately incorrect resolve controls, matched the reference winner map. All 240 renders ran with Khronos synchronization validation. Five DXIL and five SPIR-V modules validated. The optional compiler screen is separate.
- Omitting ownership and repeating the coverage test on equal depth changed 49,152 pixels across twelve cases. Reversing coplanar order changed 49,152 across another twelve. Both faults preserved depth. The order tests also checked 13,122 lists, including invalid and touching ranges, and 10,004 exchanged pairs. The oracle verifies the actual submitted order. Seven injected readback and order faults were detected.
- The affine fixture cannot by itself distinguish fine and coarse derivatives. The compiler checks both fine operations and their position relative to the branch in DXIL and SPIR-V. Matching fingerprints do not prove full production image fidelity.

## Compiler check

The separate RADV null screen produced the following static instruction counts. The ordered path uses the original pipeline. Replay runs the visibility and resolve pipelines in succession. Wave behavior, early rejection and the number of active invocations differ between stages. Adding or multiplying these numbers would not predict execution time.

| Target | Original mesh / pixel | Visibility mesh / pixel | Resolve mesh / pixel |
|---|---:|---:|---:|
| NAVI21 | 107 / 95 | 98 / 43 | 107 / 74 |
| NAVI31 | 136 / 123 | 121 / 53 | 136 / 97 |
| GFX1201 | 137 / 125 | 122 / 54 | 137 / 100 |

In particular the GFX1201 baseline already has a conditional jump ahead of the repeated integer multiplies. The resolve contains an image load and two branches. The material pass still executes gradient work. Fewer surviving fragments need not translate to proportionally fewer wave instructions.

## What could make it worthwhile?

Ordering removes depth updates without doubling geometry, but only with conservative ranges available before recording. Dynamic bias, clipping, viewport precision, depth format and floating-point rounding must be included. Stale depths or bounds from a previous frame are unsafe. There is no demonstrated source of sufficiently tight bounds in these game materials. Measure eligibility and range overlap first. Abandon the idea if metadata requires a GPU round trip, changes observable ordering or most intervals overlap.

Replay still does every first-pass update and issues the geometry twice. Its extra R8 image alone needs roughly 1.96 MiB at 1920×1072 before alignment. Its eight-bit IDs accommodate at most 255 distinct nonzero tokens before a reset. Generalizing to many triangles needs wider IDs or a proved grouping strategy. Extra transitions, depth loads, geometry, derivative work, identifier reads and helper lanes could erase any material savings. The single-layer and already-near-first controls offer no depth-update reduction. A driver may already suppress most of the work. Neither approach has a measured speedup.

Only revisit after native capture confirms expensive overlapping opaque draws, reusable immutable inputs and real shading work behind the winners. Compare against identical untouched draws, including coplanar edges, moving foliage, all render targets, depth and motion. Retain the original path on uncertainty. No live draw path or cache key changes here.
