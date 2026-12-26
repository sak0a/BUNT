# Current mesh depth ranges without a CPU round trip

These offline experiments extend [the depth-ordering and replay control](../replay/README.md) at BUNT `8f3f976`. That control supplies synthetic ranges from the host. Here the producer and consumer share device-local buffers. The host chooses only the fixture, depth convention and experiment arm. No engine paths, caches or settings change.

## Two on-device range sources

1. **Transformed vertices.** A synthetic compute producer generates four final clip positions per mesh. Four threads reduce positive projected z/w values to an interval in shared memory. The same stored float4 positions feed the mesh stage. No duplicate transformation or prior frame is needed. This is a transform-once architecture with an explicit position buffer.
2. **Covered samples.** An optional first raster pass reads those positions, runs the same cutout mask, and reduces the float bit patterns of covered SV_Position.z samples using two integer atomics per hit. Depth testing and writes are disabled in this pass so even hidden geometry contributes. This can tighten loose ranges but adds another pass, an attachment, contention and synchronization. It is an upper bound on the quality of coverage evidence in this fixture, with no speed claim.

One compute group performs twelve alternating adjacent-pair phases. A pair moves only for strictly separated valid ranges. Missing ranges and overlaps block exchanges. A clipped mesh stays fixed even in the sample arm. The mesh shader looks up the original mesh ID for each of twelve fixed draw slots. It restores positions, UVs and the ID used for coverage and shading. Within each mesh both triangles keep their original winding. Forward and reversed Z use opposite strict tests. No draw is dropped.

[resident.cpp](resident.cpp) records generation, optional measurement, scheduling and consumption into one command buffer. The compute-to-compute and compute-to-mesh barriers publish records. Measurement also orders prior mesh reads, fragment writes and attachment reuse. The `--resident-only` mode runs both implementations without an output buffer, query commands, copy, or map. The queue wait is at teardown of each test. A distinct audit run exports evidence after consumption. The CPU never reads an interval, order or geometry to decide what to submit.

## What precise means here

The model uses a single viewport with depth range [0,1], D32, one sample, no bias, no custom depth, no stencil or blending, full target replacement, stable inputs, no shader side effects in the material, and no externally observed queries or ordering. Positions and depth steps are dyadic. Moving and stripe cases use w in {1,2,4,8}, two triangles per mesh, nonconstant affine depth and linear UVs. Reversed projection and strict and inclusive tests are all covered. The clipped control is deliberately ineligible. A coverage mask can leave an empty interval.

For positive w, the ratio of convex combinations of clip z and w is a weighted average of vertex ratios with nonnegative weights. In exact arithmetic a projected vertex interval therefore encloses the polygon. See Vulkan [clipping](https://docs.vulkan.org/spec/latest/chapters/vertexpostproc.html#vertexpostproc-clipping), [viewport transform](https://docs.vulkan.org/spec/latest/chapters/vertexpostproc.html#vertexpostproc-viewport) and [polygon interpolation](https://docs.vulkan.org/spec/latest/chapters/primsrast.html#primsrast-polygons-basic). The [precision rules](https://docs.vulkan.org/spec/latest/chapters/fundamentals.html#fundamentals-floating-point) do not supply a universal one-ULP envelope for the combined operations. This is a restricted generator and a byte-exact check on a software rasterizer. The shader guard alone cannot certify arbitrary inputs. No general equivalence of a fragment depth value and the final quantized depth is assumed for other devices.

[envelope.py](envelope.py) checks 2,048 positive-w inputs with rational clipping, plus counterexamples. Mixed-sign w can produce a surviving depth of 1/12 below a naive minimum of 1/4. Different ratios can quantize to the same float. A narrowed viewport can introduce another tie. Illustrative rounded interpolation and clipping formulas can move a flat depth even when the real-valued formula is constant. These are arithmetic examples, independent of any particular driver.

## Results and falsification

Each row sums twelve runs of a 64×64 synthetic scene. Updates count covered samples passing the material pass depth test, including equal writes on inclusive tests. The last column also tells how many successful cutout tests in the separate measurement pass perform a pair of atomics. The extra pass still rasterizes all the geometry.

| Scene | Original updates | Vertex ranges | Covered ranges | Measurement hits |
|---|---:|---:|---:|---:|
| Far first | 289,632 | 49,152 | 49,152 | 289,632 |
| Near first | 49,152 | 49,152 | 49,152 | 289,632 |
| Coplanar | 169,392 | 169,392 | 169,392 | 289,632 |
| Moving with changing depth order | 57,208 | 31,420 | 31,420 | 72,504 |
| Clipped blocker | 286,700 | 119,480 | 119,480 | 286,700 |
| Incoming depth tie | 144,816 | 144,816 | 144,816 | 289,632 |
| Cutout stripe | 72,392 | 72,392 | 12,288 | 72,392 |
| Intersecting surfaces | 127,882 | 127,882 | 127,882 | 289,632 |
| One fully masked mesh | 265,524 | 49,152 | 98,304 | 265,524 |

- The integer oracle checked all transformed vertices, vertex intervals, sample extrema, schedule entries, R32 material fingerprints including UVs and gradients, and every D32 word. Both arms matched original color and depth in all 108 comparisons each. Twelve deliberately reversed coplanar runs changed 49,152 colors without changing depth. Seven evidence mutations were detected.
- Another 216 renders expose the consumed mesh IDs in separate regions. All 2,592 slots matched, including hidden meshes. These diagnostic views use the same mapping with an alternate position and color output. The original arms still shade the original geometry.
- The tested llvmpipe fragment query agreed with the independent passing-write model. The script checks this version-specific convention and stops on a discrepancy. A different implementation can count differently. These values cannot predict executed shader work, bandwidth or device time.
- The vertex path is cheaper in pass count. The stripe is a case where covered bounds unlock exchanges, while the empty mask actually blocks the covered path. In the fixed window the record buffer is 1,152 bytes for positions, intervals and remap entries. Another 96 bytes hold sample ranges. Both are allocated even on the vertex-only control. Full attributes, dynamic counts and larger windows would change storage and cost.

## Reproduce

Use Linux with Python 3.10+, g++ 14, Vulkan 1.3, a graphics and compute queue on Mesa lavapipe with mesh shaders and fragment atomics, Khronos synchronization validation, DXC 1.10.2611.19, dxv and SPIR-V Tools. Tested with Mesa 25.0.7 and LLVM 19.1.7. Run at the checkout root with fresh output directories. The scripts refuse physical devices for rendering. Use the actual local ICD paths.

```sh
out=$(mktemp -d)
icds=/usr/share/vulkan/icd.d
export VK_DRIVER_FILES="$icds/lvp_icd.json" LP_NUM_THREADS=3
python3 -B reports/city/bounds/envelope.py
python3 -B reports/city/bounds/run.py "$out/bounds"
python3 -B -m unittest discover -s reports/city/local -v
python3 -B reports/city/local/render.py "$out/local"
python3 -B reports/city/tiles/run.py "$out/tiles"
# Optional compile-only checks on RADV null for three targets
python3 -B reports/city/bounds/compiler.py "$out/bounds" "$out/local" "$icds/radeon_icd.json"
```

[The within-group experiment](../local/README.md) skips the cross-mesh producer by comparing triangle records in a single mesh shader. [The replay experiment](../tiles/README.md) uses actual winners to compact a material pass and generate indirect launch arguments. Each can run separately. The optional compiler check uses trusted scratch binaries produced above and requires new phase subdirectories. It verifies disassembly byte counts including repeated instruction lines and writes compiler.json in the bounds output.

## Can this go into BUNT?

The [native position exports](../../../crates/jaxe-shader/src/emit/lower.rs#L16866) occur inside a mesh shader. An ordinary group cannot consume the final transformed vertices of all other groups during that same launch. [Culling](../../../crates/jaxe-gpu/src/cullfirst.rs) supplies counts. No reusable source of final deformed native positions was established. A geometry buffer created only to do this sort could easily cost more than it saves.

The [emulated mesh path](../../../crates/jaxe-gpu/src/draw.rs#L7108) already stages data between production and [vertex consumption](../../../crates/jaxe-shader/src/emit/mesh_emu.rs#L195). A compatible future test could order within a chunk after production and map the original group and primitive before unpacking. Native mesh might instead reuse a convergent group-local epilogue. Neither is implemented in the engine.

Reject unknown inputs, side effects, dependent resources, wave-sensitive materials, unstable primitive IDs, application-visible queries, partial writes and any uncertain coverage or depth precision. A native trial needs evidence of frequent overlapping, disjoint-depth, incorrectly ordered groups and accessible positions. Check all targets, motion, coverage, device health and matched direct controls first. Do not copy a GPU stream back to find eligibility. Omitting these tests leaves the runtime unchanged.
