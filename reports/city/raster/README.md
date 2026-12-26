# Raster check for the quad vote

[The shader fixture](../quad) shades all fragments in the baseline. In the candidate, a quad with a surviving lane keeps its neighbors for fine derivatives. The no-fade control omits the vote in both shaders. A third shader deliberately zeros the UVs of helpers and rejected neighbors. That corruption must change a visible gradient while preserving coverage and depth.

[The Vulkan harness](raster.cpp), adapted from [BUNT #29](https://github.com/sak0a/BUNT/pull/29), draws one triangle on a 64 × 64 RGBA8 UNORM target with D32 depth, one sample, depth writes and a less-than test. The triangle crosses quad boundaries. In the second view a 22 × 20 rectangle at (9, 7) starts at depth 0.125, closer than the triangle at 0.375. The rest starts at 1. Each submission completes before readback and resource retirement.

[The checker](run.py) compares all color and depth bytes between baseline and candidate, then independently reconstructs the expected result. It evaluates coverage at pixel centers, both cutouts, the mask and incoming depth. The red and green channels encode scaled fine derivatives. The blue reference rounds each step of the seven shader iterations to binary32. The negative control must change red or green somewhere in each view. A different compiler or interpolation precision could affect the exact blue reference. Investigate any difference before interpreting a run.

## Linux result

All 24 renders passed on Mesa llvmpipe (LLVM 19.1.7, subgroup size 8) under Khronos synchronization validation. All eight comparisons matched at every pixel, including both no-fade controls. No validation warnings or errors appeared. Counts below give open / partially occluded pixels.

| Case | Visible | Visible gradients changed by corruption |
|---|---:|---:|
| No fade | 1,953 / 1,513 | 183 / 267 |
| Low rejection | 1,775 / 1,375 | 490 / 470 |
| High rejection | 133 / 75 | 133 / 75 |
| Checkerboard edge | 769 / 593 | 769 / 593 |

These checks cover synthetic SPIR-V on software Vulkan. Output equality cannot establish whether a compiler actually bypassed shading. The check does not exercise the game, AMD driver execution, D3D12, texture sampling, temporal stability or performance.

## Reproduction

From the repository root, use Python 3.9+, G++ with C++17, Vulkan 1.3 headers and loader, the Khronos validation layer, Mesa Lavapipe with mesh shaders, fragment quad operations and demotion, DXC with SPIR-V support, dxv, spirv-val and spirv-dis. Choose a fresh directory outside the checkout.

```sh
out=$(mktemp -d)/quad
python3 -B reports/city/raster/run.py "$out" --icd /usr/share/vulkan/icd.d/lvp_icd.json
```

The command builds the adjacent shaders, renders on llvmpipe and saves each plane along with `validation.log` and `readback.json`. The separate `raster --compile-only mesh high_vote` interface accepts only a RADV null device and never submits work. Its arguments name SPIR-V files in the working directory without extensions.
