# Does an explicit quad vote skip more pixel shading?

**Keep this offline.** All three AMD compilation targets retained a branch around the procedural shading loop. The baseline already has a branch around the same loop and both derivative calculations. The vote adds 12–16 static instructions and moves derivative work ahead of its branch. It reduces register allocation in some cases. This fixture provides no evidence of extra shading skipped or of a speedup.

## Why try it?

On BUNT `703aff4925589195a9a1145e29b9709be2002028`, [two mesh and pixel pairs](../../../crates/jaxe-shader/tests/amd_lod.rs#L7) use pixel programs `6590393ed93ff071` and `271a87c54ac648a5`. The [LOD rules](../../../crates/jaxe-shader/src/emit/by_hash.rs#L83) identify fade tests at offset 0xd4. The automatic fix is gated on RDNA 3. On other AMD Windows adapters, the [usual continuation policy](../../../crates/jaxe-shader/src/emit/mod.rs#L1291) can keep rejected lanes running to preserve texture derivatives. [Lowering](../../../crates/jaxe-shader/src/emit/lower.rs#L8600) takes the quad condition as true in that mode. Actual shader selection, eligible blocks and rejection frequency require independent evidence.

The [older exit path](../../../crates/jaxe-shader/src/emit/mod.rs#L1162) caused AMD Windows device loss. This experiment uses synthetic shaders, software rasterization and offline compilation only. It does not change the translator, cache or shipped programs. **Do not run this experiment in the title or on a physical device.**

## Decision and controls

[The pixel shader](pixel.hlsl) keeps the entry mask discard and the final fade or alpha discard. It makes no early return and requests no early depth tests. Both fine derivatives are evaluated before the vote. Only pure arithmetic is conditional. The paths rejoin before the existing discard.

At source level, assume that all four invocations of a complete 2 × 2 quad reach both exchanges together. Each surviving covered pixel supplies one bit. Horizontal OR followed by vertical OR gives all four invocations the same decision. The emitted SPIR-V requests neither `QuadDerivativesKHR` nor `RequireFullQuadsKHR`. The fixture makes no portable guarantee of complete quads or of uniform control flow across a primitive. Keeping derivatives outside the branch avoids relying on the vote for derivative uniformity.

This requires complete quads at the vote, a known final rejection condition and a region with no observable effects beyond the rejected outputs. Exclude wave-dependent calculations, atomics, writes, uncertain resource accesses and intervening divergent exits. Do not infer eligibility from the shader hash.

[The scalar check](run.py) passed all 4,096 combinations of coverage, mask and final keep bits. A deliberately incomplete horizontal-only vote failed 1,470. The table counts 2 × 2 screen blocks for the open triangle. Of 528 blocks with any covered pixel, the last three columns count those with a survivor after the listed tests, those with only one to three survivors and the total pixels written.

| Case | After entry mask | After all tests | Partial | Pixels |
|---|---:|---:|---:|---:|
| No fade | 528 | 528 | 93 | 1,953 |
| Low rejection | 528 | 527 | 251 | 1,775 |
| High rejection | 496 | 86 | 86 | 133 |
| Checkerboard edge | 526 | 508 | 508 | 769 |

Low rejection removes every eleventh value of `x + 3y`. High rejection selects even columns and one of four tile classes on an 8 × 8 tile grid. Edge selects pixels of equal X and Y parity. High and edge also remove every fifth value of `x + 3y`. The [raster check](../raster) covers primitive boundaries, prior depth and deliberate corruption of neighbor inputs. Eight baseline and candidate pairs matched color and depth on llvmpipe. This uses arithmetic with real fine derivatives. Texture filtering, motion and the game's own shaders remain untested.

## What the driver emitted

DXC 1.10 compiled one mesh and twelve pixel shaders. All thirteen DXIL containers and thirteen SPIR-V modules validated. The no-fade control omits the optimization, yielding identical binaries and identical final pixel machine code in each comparison.

RADV null compiled 24 mesh and pixel pipelines. Each cell below lists baseline → vote for static instruction count, followed by allocated vector registers. No spills were reported.

| Case | NAVI21 | NAVI31 | GFX1201 |
|---|---|---|---|
| No fade | 107 → 107, 24 → 24 | 135 → 135, 24 → 24 | 135 → 135, 24 → 24 |
| Low | 121 → 133, 24 → 24 | 156 → 170, 24 → 24 | 156 → 170, 24 → 24 |
| High | 135 → 149, 32 → 24 | 173 → 188, 36 → 24 | 173 → 188, 36 → 24 |
| Edge | 129 → 143, 24 → 24 | 166 → 182, 36 → 24 | 166 → 182, 36 → 24 |

For each affected pair the checker finds the last `s_cbranch_execz` before the first of fourteen `v_fract_f32` instructions and verifies that the destination lies beyond all fourteen. This avoids counting an entry-mask branch by itself. The baseline uses `s_wqm_b64` before that jump. The checker requires the X and Y permutation patterns on exactly two derivative subtractions. Both lie between the jump and its target in the baseline and before the jump in the candidate.

The candidate’s two `v_or_b32_dpp` exchanges feed a compare. The checker requires restoration of the saved execution mask followed by a vote AND as the last write to EXEC before the jump. In the NAVI31 high-rejection case this restores exact execution after the derivatives. Helpers can supply gradients and then drop out of the arithmetic loop. On GFX1201 the reported subgroups per SIMD rise from 24 to 32 for high and edge. This is a compiler resource estimate.

A quad without survivors can be masked while other quads in the same wave still execute the arithmetic. **The jump skips the instructions only when the wave execution mask is empty.** The table of screen blocks gives no count of empty waves. No driver timing or hardware occupancy was measured. The baseline's existing bypass is a reason to stop here.

## Reproduce on Linux

Use Python 3.9+, DXC with SPIR-V support, dxv, spirv-val and spirv-dis. The optional RADV check needs G++ with C++17, Vulkan 1.3 headers and loader, and Mesa RADV with null targets for the three named families. From the checkout root run

```sh
out=$(mktemp -d)
python3 -B reports/city/quad/run.py "$out/compiler" --radv /usr/share/vulkan/icd.d/radeon_icd.json
```

Use `--build-only` in place of `--radv PATH` for just the scalar and shader checks. Each run creates a fresh child directory with binaries, disassembly and `quad.json`. The full run also keeps driver logs and builds the [adjacent harness](../raster/raster.cpp) for pipeline creation only. The disassembly checks are specific to these compiler patterns. Review a changed pattern before drawing conclusions. Run the [separate raster command](../raster/README.md#reproduction) for execution on CPU Vulkan.
