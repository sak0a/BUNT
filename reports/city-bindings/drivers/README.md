# Separate raster and compiler checks

These checks use **synthetic native guest programs** produced by the mesh and pixel kits. They exercise generated DXIL through [dxil-spirv](https://github.com/HansKristian-Work/dxil-spirv/tree/5544e4080ad9d13863be6c2809b627a183d99c6e). No Windows driver, real title captures or GPU measurements were used.

## Reproduce

See the [mesh](../mesh/README.md) and [pixel](../pixel_emit/README.md) kits to populate `$mesh` and `$pixel` with their full output directories. Provide a clean recursive checkout of the above dxil-spirv commit. Use CMake, Git, g++, DXC/DXV, spirv-tools, Vulkan 1.3 headers and loader, Khronos validation, a Mesa RADV ICD with forced family support and a software llvmpipe ICD. The checked-in machine digests target Mesa 25.0.7. Require the same compiler versions for exact byte reproduction. Set absolute paths for `DXIL_SPIRV`, `RADV_ICD` and `LVP_ICD` and run from the checkout.

```sh
kit="$PWD/reports/city-bindings/drivers"
bash "$kit/replay.sh" "$mesh" "$pixel" "$(mktemp -d)/replay"
python3 -B "$kit/summary.py"
```

The replay rebuilds the two existing BUNT probes and the converter, rechecks DXV and SPIR-V, draws only on a CPU Vulkan device and verifies the compiler CSVs. The summary alone checks the saved tables and raster logs. The full compiler runs are separate from the software draws.

## Rendered output

The [raster patch](raster.patch) adapts the [#66 test](../../city-work/pixel/raster.cpp) in scratch. It runs the emitted pixel stages on llvmpipe using a fullscreen triangle, one sample, a float RGBA target, D32/S8 depth and stencil, an SSBO mapping for raw reads, and a typed R32G32_UINT buffer for paired reads. It compares all target bytes against the original. It also checks the fetched word, expected coverage, depth and stencil against a CPU reference. No AMD GPU or mesh stage is executed by this harness.

Six generic and eight guarded Wave64 cases each draw 16 quad masks at slots 0, 1, 2, 5, 7 and 1023. Width duplicates are counted once. Slot 5 uses stride zero and 7 uses the CBV sentinel in guarded cases. Indexed inputs include a high-bit multiplication wrap. There were 1,344 paired draws × 128 × 128 = **22,020,096 pixel comparisons**, zero differences. All 14 intentional channel swaps changed the result. See the [generic](results.log) and [AMD-profile](amd.log) logs.

This raster harness binds only the first 1,024 entries and supplies synthetic data. Wider cases access only this subset. The separate [full table probe](../pixel_host/README.md) checks the entire 2²¹-element domain and additional boundary inputs. The V2 subset is covered by byte equality to the corresponding V1 programs and a separate checked bound. The software renderer does not execute the D3D12 adapter or demonstrate native gameplay image parity.

## Compiler comparison

The two [mesh](../../city-work/radv_probe/README.md) and [pixel](../../city-work/pixel_reviewer/README.md) null-device probes build linked pipelines with a fixed partner shader. Partner code must agree in both arms. Every row of [generic.csv](generic.csv) and [amd.csv](amd.csv) records the shader ISA digest and compiler statistics. Arm 0 is control and 1 is the candidate. Compare like stage, shape, raw mapping, chip **and wave**. The PS wave is compiler-selected. These configurations reuse inputs and are not independent game samples.

| Translation settings | Stage | Shorter | Equal | Longer | Change in static AMD instructions |
|---|---|---:|---:|---:|---:|
| Generic | Mesh | 24 | 0 | 0 | −4 to −1 |
| AMD, view limits applied | Mesh | 22 | 2 | 0 | −4 to 0 |
| Generic | Pixel | 25 | 3 | 8 | −5 to +4 |
| AMD, stride guard retained | Pixel | 44 | 4 | 0 | −8 to 0 |

All 132 pairs kept the same reported VGPRs, SGPRs, LDS and scratch. See [stats.txt](stats.txt) for individual ranges. With the guarded GFX1201 settings, mesh savings ranged from zero to three instructions. For guarded pixels, mapping raw buffers to SSBOs saved zero to four instructions. A texel mapping saved five to eight. The generic SSBO mapping sometimes increased instruction count. The Windows D3D12 mapping is unknown. A folded typed load can have very different latency or cache behavior even if instruction counts fall. Do not convert these numbers to milliseconds.
