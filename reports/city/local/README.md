# Stable ordering inside one mesh group

This isolated fixture asks whether a mesh shader can use its own final clip positions to reorder overlapping primitives without another geometry pass. It has no game inputs, external buffers or cross-group communication.

The [mesh shader](local.hlsl) generates 24 vertices and eight triangle records. A record packs the ordered corner indices and a one-based source ID in four bytes. Every phase compares adjacent pairs, alternating between starting slots zero and one. A pair swaps only when the second triangle is strictly nearer and both have known depth. Ties retain their relative order. Unknowns stay in their slots and nothing crosses them. Each lane emits its chosen tuple with the original ID as a flat primitive attribute. No vertex moves.

| Scene | Input | Expected effect after eight phases |
|---|---|---|
| 0 | Far first | Reverse the eight records |
| 1–2 | Near first or tied | Preserve all slots |
| 3 | Degenerate hole | Keep ID 3 fixed |
| 4 | ID 2 shares a vertex with ID 1, giving ID 2 a slope | Keep ID 2 fixed |
| 5–8 | Mixed signs of w, clipped x, off-grid depth or slope | Keep ID 3 fixed |

## Scope and cost

The generator supplies finite in-range indices and dyadic coordinates. A key requires distinct indices, positive w in {1, 2, 4}, in-frustum clip coordinates, and a single z/w value on the 1/16 grid across all three vertices. The scale to sixteenths is a power of two. The scalar model uses exact rational values and assumes D32 float with viewport depth [0, 1], one sample, ordinary depth testing and writes, and opaque replacement. At a covered sample, the nearest passing depth wins. Preserving ties also preserves the winner under strict or inclusive comparisons. This argument requires stable coverage and no observable side effects.

The shader declares 384 bytes of shared positions and 64 bytes of shared records, excluding output storage and registers. All 32 lanes synchronize once per phase. Eight lanes maintain the two alternating banks. Both lanes evaluate each pair independently, rereading up to six positions apiece. One phase handles four pairs. Eight phases handle 28 pairs and require eight barriers. Even the zero-phase variant of this runtime switch includes setup. It cannot measure overhead against an untouched shader.

## Reproduce

Run in this directory. Python 3 alone runs the scalar tests. The compiler check additionally needs DXC, dxv and spirv-val. The [raster check](render.py) builds its own shaders and requires a C++17 compiler, Vulkan headers and loader, the validation layer and a CPU Vulkan implementation with mesh shaders. Select that ICD before running.

```sh
python3 -B -m unittest -v test_model
work=$(mktemp -d)
python3 -B compile_local.py "$work"
python3 -B render.py "$work/raster"
```

The tests compare the full sweep with stable sorting of each known run for all 6,561 eight-slot strings over two depths and an unknown, in each direction. They also test every coverage mask on three input sequences with multiple incoming depths, both comparison directions and strict or inclusive ties. Deliberately reversing tied records changes the winner.

On one fully covered far-first sample with the incoming depth beyond all layers, the model counts 8, 4 and 1 passing writes at 0, 1 and 8 phases. With the raster fixture's initial depth equal to the first layer, strict comparisons give 7, 4 and 1. Inclusive comparisons still give 8, 4 and 1. The raster harness checks color and depth against the zero-phase image. A separate diagnostic draws the entire packed record in its own column, including holes. It checks every source ID and the order of the three vertex indices. The regular image includes a front-face bit. The first test incorrectly expected front faces on clockwise triangles with a positive-height viewport. The check now requires back faces in scenes 0–4 with counterclockwise front faces. A separate fault reverses the second and third corners and checks that every visible front-face bit flips without changing depth. Its fragment invocation queries are implementation-specific and do not establish GPU time.

Real meshlets can share many vertices and have little projected overlap. Native adoption would require proving export validity, convergence, scratch capacity, tie behavior after rasterization, and freedom from observable primitive order. Bias, blending, stencil, partial writes, shader depth, arbitrary clipping or depth precision, and actual material work are outside the proof. Measure useful overlap and cost before considering an engine change.


## Reusing vertex depth keys

The second build encodes an integer depth key or an unknown sentinel in each vertex lane before the first barrier. Each pair can read six integer keys instead of rechecking six full positions. Declared shared storage falls from 448 to 160 bytes per eight-triangle group. In both builds 216 CPU Vulkan renders covered 72 comparisons to original order plus 108 diagnostic images, each with eight packed records. Every cached image and depth plane matched the corresponding full-position build exactly.

[The compiler check](../bounds/compiler.py) also specializes phase count at compile time. On Mesa RADV null the following are reported **static mesh instruction counts** on synthetic shaders including diagnostic logic. The dynamic-switch binaries above are used for rendering.

| Target | Zero phases | One, full positions | One, cached | Eight, full positions | Eight, cached |
|---|---:|---:|---:|---:|---:|
| NAVI21 | 120 | 380 | 221 | 401 | 743 |
| NAVI31 | 160 | 493 | 296 | 515 | 1,000 |
| GFX1201 | 162 | 497 | 298 | 540 | 977 |

On GFX1201 the one-phase cached build also cut VGPRs from 36 to 24. Zero phases used 12. The eight-phase cached build grew considerably in static code size. The cached eight-phase variant was unrolled on all three targets while the full-position variant retained a loop. The static counts do not measure executed instructions. Keep one phase as the first candidate for a future cost test. Even that variant can cost more than it saves on low overlap or cheap pixels. No native performance or production eligibility was measured.
