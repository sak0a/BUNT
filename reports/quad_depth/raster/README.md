# Masked early depth on llvmpipe

**Forcing early depth changed precise occlusion queries even with depth writes off.** The read-only color and depth images matched. Keep this path out of draws with observable queries. The fragment invocation counters showed no reduction, including in the fully hidden view.

This Linux experiment uses synthetic HLSL and software Vulkan. The [native translation test](../run.py) exercises the Rust emitter separately. Neither executes a game or installs a pipeline override.

## Reproduce

Use Python 3.9+, G++ with C++17, Vulkan 1.3 headers and loader, the Khronos validation layer, DXC with SPIR-V support, dxv, spirv-val and spirv-dis. Mesa Lavapipe must support mesh shaders, dynamic rendering, helper demotion, precise occlusion and pipeline statistics. Choose a fresh external location and adjust the ICD path for the local Mesa installation. Run from the checkout root.

```sh
out=$(mktemp -d)/raster
python3 -B reports/quad_depth/raster/run.py "$out" --icd /usr/share/vulkan/icd.d/lvp_icd.json
python3 -B reports/quad_depth/raster/run.py "$out" --check-only
```

[run.py](run.py) compiles and validates DXIL and SPIR-V. It checks both early-depth flags, the two fine derivatives and the number of discards. Paired SPIR-V disassemblies must agree after removing the early-test execution mode. Only SPIR-V executes. [raster.cpp](raster.cpp) refuses hardware and enables Khronos synchronization validation.

The first command saves shaders, `validation.log`, `queries.csv`, `planes.bin` and `summary.json`. The second rechecks the saved CSV and planes. Each row has one tightly packed RGBA8 plane followed by D32 and, for names ending in `_w`, S8. View numbers 0–3 mean open, mixed, hidden and equal respectively. Only rows with `queried=1` have counts. The checker repeats all arms except the deliberately broken helper shader without queries and requires identical images.

## What runs

- [BUNT's single-sample classification](../../../crates/jaxe-gpu/src/draw.rs#L3611) takes bit zero of each of four 16-bit fields. The fixture sets every unused bit to one and sweeps all 16 resulting masks. All-off and all-on are controls. The engine may skip a draw or use the original pipeline for those masks.
- The [pixel shader](pixel.hlsl) reads a push constant corresponding to [USER_QUAD_MASK](../../../crates/jaxe-shader/src/emit/shader.rs#L941). It tests bit `(x & 1) | ((y & 1) << 1)` at the window pixel center. The ordinary and flag-only versions retain this discard. The stencil-only shader omits the mask binding and its discard. Cutout versions also reject `(x + 3*y) % 5 == 0`. The early version adds `[earlydepthstencil]`.
- A [mesh shader](mesh.hlsl) emits one triangle at Z = 0.375 in a positive-height 64 × 64 viewport. The covered centers satisfy `x >= 1`, `y >= 1`, `x+y <= 63` in integer pixel coordinates. Strict LESS uses background 1 and blocker 0.125. Strict GREATER uses background 0 and blocker 0.75. Mixed blocks a 22 × 20 rectangle at (9, 7) across quad boundaries. Hidden blocks every sample. Equal sets all initial depths to 0.375.
- Read-only draws use D32, no stencil and disabled depth writes. The writable experiment uses a **private** D32S8 attachment. One transfer before the sweep initializes tags 0, 5, 6 and 3 in each quad. Tagged draws use five fixed read-mask and comparison combinations on both faces. Only the reference varies within a pipeline. See [the selection proof](../README.md#five-fixed-stencil-states). Every stencil operation keeps the value and the write mask is zero. Each draw clears depth independently and the oracle checks every stencil byte.
- The CPU oracle reconstructs depth, coverage, cuts and color. Red and green encode the two fine gradients. Blue follows seven iterations of binary32 arithmetic. The helper control zeroes UVs on rejected lanes and helpers. A compiler or rasterizer with different precision may fail the exact color check. Investigate any discrepancy before interpreting the counters.

## Synthetic results

Mesa llvmpipe with LLVM 19.1.7 ran 2,944 draws under validation. Each comparison spans 128 cases across 16 masks, two comparisons and four views. The table uses one queried draw per case per arm. Changes count differing texels summed across cases. The sample totals are precise occlusion results.

| Baseline → candidate | Changed RGBA | Changed D32 | Samples before → after | Cases with unequal samples | Fragment invocations before → after |
|---|---:|---:|---:|---:|---:|
| Read-only, entry mask | 0 | 0 | 55,456 → 110,912 | 60 | 55,456 → 55,456 |
| Read-only, entry mask and cutout | 0 | 0 | 44,352 → 110,912 | 64 | 44,352 → 44,352 |
| Writable, entry mask and correct tags | 0 | 0 | 55,456 → 55,456 | 0 | 55,456 → 55,456 |
| Writable, stencil only | 0 | 0 | 55,456 → 55,456 | 0 | 55,456 → 55,456 |
| Writable, no stencil test | 0 | 55,456 | 55,456 → 110,912 | 60 | 55,456 → 55,456 |
| Writable, correct tags plus cutout | 0 | 11,104 | 44,352 → 55,456 | 60 | 44,352 → 44,352 |
| Writable, flipped pattern bit | 13,120 | 26,240 | 55,456 → 55,456 | 64 | 55,456 → 42,336 |

A flipped pattern bit preserves the aggregate occlusion total while changing individual draws. The checker compares each draw. The helper control changed 43,392 visible gradients.

For an open LESS draw with mask 5, precise occlusion went from 961 to 1,953 samples with read-only early depth. Early testing counted depth-passing samples that the shader subsequently discarded. With depth writes enabled those samples also received depth. Correct stencil tags removed only the entry-mask holes. They could not predict the extra material cutout.

The tagged path requires a private, initialized stencil plane with no guest stencil use. This fixture tests one sample, fixed positions, no blending, no shader side effects and no shader depth, coverage or stencil outputs. It cannot establish D3D12 behavior, resource compatibility, active query safety in a game, material eligibility, hardware execution cost or speedup. A successful check requires reproducing the unsafe controls too.

## Optional AMD compiler comparison

Supply a Mesa RADV ICD with null compilation support. Run from the checkout root with the same compiler, Vulkan validation and loader requirements.

```sh
python3 -B reports/quad_depth/raster/isa.py "$(mktemp -d)/isa" \
  --radv /usr/share/vulkan/icd.d/radeon_icd.json
```

[isa.py](isa.py) builds a separate compile-only entry in raster.cpp. It refuses devices without the RADV null designation. It creates a LESS pipeline for each arm and each fixed stencil configuration, 15 per target. It checks final PS word counts against code size and counts fourteen fractional operations from the seven two-channel iterations. Only the original shaders and the test harness are needed. No graphics commands are submitted.

| RADV target | Late entry mask | Early entry mask | Tagged early with discard | Stencil only | Code bytes before → stencil only |
|---|---:|---:|---:|---:|---:|
| Navi 21 | 119 | 119 | 119 | 107 | 544 → 476 |
| Navi 31 | 154 | 154 | 154 | 135 | 692 → 604 |
| GFX1201 | 155 | 155 | 155 | 135 | 696 → 604 |

These are static PS instructions from the synthetic Vulkan fixture. All five keys in each tagged arm produced identical PS words on a given target. Keeping the discard produced identical pixel code for late, early and tagged variants. The depth and stencil state can still change scheduling and tests. The stencil-only path removed the reported branch. The four columns used 24 VGPRs and reported no spills. Retaining a second material cutout gave 129, 166 and 167 instructions with either flag setting. Those materials are excluded from **all** tagged variants.

The RADV inputs matched the software raster SPIR-V files byte for byte. This does not establish the Windows driver's machine code, occupancy, sample count, elapsed time or the total cost of stencil storage and extra pipeline variants.
