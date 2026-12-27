# Independent primitive culling and empty-quad review

BUNT #64 at `0e05f5872ae26daaf54e76509b9ea7339f777eec`, with each lab patch tested separately. The cases use synthetic guest programs emitted by BUNT. No game, private capture, Windows driver, or physical GPU was used.

## Pixel verdict

**Hold the empty-quad patch.** On the two arithmetic workloads the baseline compiler already tests for an empty execution mask before the first multiply. In every RADV null baseline the `s_cbranch_execz` target follows the final arithmetic instruction. The experiment adds a second such branch plus quad operations, even when the arithmetic tail size changes. Every tested pixel variant linked against the same unmodified mesh, with identical mesh machine words in each pair. The two-pair short control kept the same machine words for both stages.

| Arithmetic pairs in the pixel fixture | Navi21 instructions | Navi31 instructions | GFX1201 instructions |
|---|---:|---:|---:|
| 2 | 23 → 23 | 32 → 32 | 32 → 32 |
| 48 | 115 → 131 | 170 → 189 | 170 → 190 |
| 192 | 403 → 419 | 602 → 621 | 602 → 622 |

These results strengthen the case against this change on simple arithmetic shaders. They are static instruction totals in Mesa RADV 25.0.7 with null devices. No branch frequency, actual city coverage, shader duration or native Windows performance follows from them. The modeled break-even ratios in the original kit assume each skipped quad saves an entire tail. Here an empty wave already skips the tail with the baseline, and other quads can keep a mixed wave executing.

### New raster test

I converted the actual synthetic baseline and candidate BUNT DXIL via dxil-spirv, mapped the one root buffer to four Vulkan push-constant words, and passed the resulting fragment programs to the llvmpipe raster harness with a 32-bit floating-point RGBA target. Vulkan validation was enabled. The harness compared every bit of the color, depth and stencil attachments at 128 × 128 for 2 guest wave declarations × 2 arithmetic lengths × 5 geometries × 16 masks. All **320 comparisons matched**. In the paired negative control, omitting the guest mask changed 288 results. Each full-mask reference had nonzero coverage. The baseline also had to meet a separate coverage, stencil and depth oracle per pixel.

The two generated raster inputs for different guest widths can compile identically. These tests use arithmetic and no textures. The companion HLSL analogue separately tests fine derivatives. Neither validates a real BUNT material with mipmapping, gradients in divergent paths, MSAA or sample-frequency shading. The coverage oracle checks the final image and does not instrument helpers. No AMD driver ran here.

### Production blockers

* The empty-quad code runs after optimization when the mask flag is set. Its allowlist excludes heap handles, raw reads, wave instructions, ordered views, early depth, multiple blocks, UAV operations and many real shaders. Confirm the final retained bodies on the private corpus before estimating eligibility.
* The guest kill remains in place. The quad-wide branch preserves four neighbors when any masked pixel survives. The independent all-mask arithmetic and raster controls agree. Helper behavior near viewport and primitive edges, including helper coordinates outside the unsigned conversion domain, still deserves measurement on real MSAA and gradient-heavy materials.
* There is no host or driver exclusion in this lab patch. BUNT already documents AMD Windows device removal in `crates/jaxe-shader/src/emit/mod.rs` near `NoLiveQuads` and `kills_go_on` (#353 and #430). The new implementation has a different reduction, but it reintroduces helper reads, quad communication, discard and an early exit. Never put this in the normal test build without a separate, default-off, host-aware path and explicit driver qualification.

## Primitive verdict

**The old SPIR-V diagnostic is a validator bug, with high confidence.** The same unmodified modules were checked by two tool versions. SPIRV-Tools v2025.1 rejected all 34 modified modules with `VUID-CullPrimitiveEXT-CullPrimitiveEXT-07036`, even though the built-in was an array of 128 booleans. The unmodified 34 controls passed. Direct DXC compilation of an independent HLSL cull fixture produced the same failure without dxil-spirv. Khronos [fixed array-of-bool checking in #6155](https://github.com/KhronosGroup/SPIRV-Tools/pull/6155), recorded in v2025.3. SPIRV-Tools v2026.5 at `ce1291d6b94ff29a7421c8bb9a67c3c2bc224f79` accepted all 68 modules and the HLSL control. Deliberately changing the HLSL array size to 127 while retaining the 128-primitive execution mode failed with VUID 10589. Older Vulkan validation layers can still bundle older tools.

The flag mirrors each remaining primitive write, including the initial clear. The unallocated kind-30 output has no row for other guest attributes to address. The existing constant-zero optimization in `emit_indices` can omit a literal zero before a live primitive has been written, so its initial cull flag stays true. A legal dynamic packed zero can instead retain a false flag. Both produce the original (0,0,0) indices. They cannot be treated as universally interchangeable for coverage or queries. The patch also tests the maxima after `mesh_prologue` can shrink them, so its 128 check concerns the lowered host layout. Eligibility based on guest maxima alone is insufficient.

The 512-byte charge follows the current output accounting, but actual allocation and primitive throughput are unknown. The shader translator cannot see all PSO state. Conservative rasterization is explicitly handled in `crates/jaxe-gpu/src/pipeline/host.rs` and the selected raster state reaches `mesh_pipeline`. Restrict future testing to verified ordinary solid rasterization and exclude primitive statistics, alternate fills, conservative coverage and any observable degenerate behavior until proven. Recheck full-state PSO compatibility, cache separation, motion, color and depth. No measured improvement on the target hardware has been established for either patch.

## Reproduce

Use a fresh scratch copy of this directory. First run the companion geometry, pixel and dxil-spirv kits so that the following absolute paths point to scratch outputs. `GEO` contains the geometry kit with A and B. `PIX` contains the pixel kit with A and B. `TOOL` contains the RADV kit's `convert`, `cb/`, `convert.cpp`, `compile.cpp` and `probe.py`. `DXIL_SPIRV` points to the pinned dxil-spirv source tree with submodules initialized. Have v2025.1 spirv-val, spirv-as, spirv-dis, DXC, DXV, CMake, GCC, Vulkan headers, Mesa 25.0.7 and the Khronos validation layer available. Export each path and use standard Python 3.

```bash
set -eu
deps="$DXIL_SPIRV/third_party"
git -C "$deps/SPIRV-Tools" rev-parse HEAD
git -C "$deps/spirv-headers" rev-parse HEAD
cmake -S "$deps/SPIRV-Tools" -B current \
  -DSPIRV-Headers_SOURCE_DIR="$deps/spirv-headers" -DSPIRV_SKIP_TESTS=ON \
  -DSPIRV_WERROR=OFF -DCMAKE_CXX_FLAGS=-O0 -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_CXX_FLAGS_RELEASE=-DNDEBUG
cmake --build current -j2 --target spirv-val
export NEW_VAL="$PWD/current/tools/spirv-val"
bash cull.sh
VK_DRIVER_FILES="$LVP_ICD" VK_ICD_FILENAMES="$LVP_ICD" bash pixel.sh
VK_DRIVER_FILES="$RADV_ICD" VK_ICD_FILENAMES="$RADV_ICD" python3 -B codegen.py > predicted.csv
cmp codegen.csv predicted.csv
```

The SPIRV-Headers commit used was `f6f78c717057ac7f5f3ea021f3f962aaf9d4da7e`. `LVP_ICD` and `RADV_ICD` are the local ICD manifest paths. The raster harness requires a CPU device. The compile-only harness refuses any device other than RADV null. Newer compilers can produce different machine hashes and statistics. Keep all setup and shader files in the disposable scratch directory.
