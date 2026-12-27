# Empty quad experiment for #64

Offline BUNT emitter patch and a separate Vulkan software raster test. No Windows, game capture, device timing or change to the live branch. **Do not install this patch on the PC.** It has no production opt-in or device gate. AMD Windows is particularly risky because upstream #353 implicated quad helper tests and early exits in device removals. See `emit/mod.rs` near `kills_go_on`. Passing software tests offers no evidence of driver safety.

## Finding

BUNT’s `draw.rs::masked_out` can skip draws with all mask bits zero and no first-stage stores. Its `emit/shader.rs::kill_by_quad_mask` discards masked lanes of other draws. Those lanes may still run as derivative helpers. A nonzero checkerboard mask alone leaves at least one survivor in every fully covered 2×2 quad. Only sparse coverage can offer this experiment any benefit.

The patch tests whether every lane was a raster helper or is about to be masked. Two horizontal and vertical pair reductions with `QuadReadAcrossX/Y` produce the same answer for all four lanes. The original discard stays in place. If any pixel survives, its entire quad executes the original body. Otherwise the shader branches past that body. A separate per-lane return would invalidate derivatives. Wave-wide voting alone does not reliably supply a value to helpers.

The experiment only considers the emitter's quad-mask path after optimization. It requires a single block with a return, color-only outputs, one discard and at least 64 instructions after that discard. Unsupported calls, additional wave ops, early depth, ordered views, stencil reference, ray tracing and UAV writes fail closed. The limited call list intentionally skips many bindless and complex shaders. The experiment removes one stale source-key alias because the text changed. Start with separate cold caches. There is no evidence yet of a single eligible city shader.

## Results

* `dxil.csv` covers 48 synthetic GFX10 pixel shader A/B pairs emitted by BUNT at commit `0e05f5872ae26daaf54e76509b9ea7339f777eec` and that commit plus `empty.patch`. Inputs span two guest wave declarations, three lengths, masked and plain, and four optimization masks. Cases repeat identical bytecode across settings. All 96 containers passed DXV. The 16 long masked cases gained the branch. All 32 controls stayed byte identical. The checker verifies unchanged original discard and a verbatim surviving body after SSA renumbering.
* The separate patched jaxe-shader library tests passed 185 with 8 ignored. See `unit.log`.
* With optimizer masks 16712191 and 16716287 the 48-pair and 192-pair arithmetic fixtures grew from 118 to 128 and from 406 to 416 DXIL statements. The conditional bypasses 100 or 388 original statements respectively. An empty path executes 27 statements by inspection. With the optimization switch unset, both arms have one more statement. Disabling optimization entirely changes the tails to 248 and 968. For the optimized arms, a unit-cost scalar model breaks even above 10/101 or 10/389 empty paths, about 9.9% or 2.6%. This model ignores actual ISA cost, branching, hardware masking and wave packing. A mixed wave can still issue every instruction. Dense coverage can regress and an existing driver optimization can erase the opportunity.
* `check_model.py` enumerates 6,144 combinations including all raster masks, guest masks and lane permutations. The decision agreed in every case. A top-row-only shortcut incorrectly rejected 1,512 combinations. Dropping every dead lane separately would remove possible derivative neighbors in 4,176 combinations.
* `raster.log` records 80 A/B cases at 128×128, five geometries × 16 masks. The separate HLSL analogue ran as SPIR-V on Vulkan 1.3 Mesa llvmpipe with validation enabled. Exact integer color bits containing fine derivatives, depth and stencil matched in every case. A deliberately broken top-row-only variant changed 49 cases. This did not run BUNT DXIL on D3D12. DXC warned that gradient operations are not affected by wave-sensitive data or control flow in the HLSL variant. See `shaders.log`. It deserves driver and image checks.
* The raster test inferred empty screen quads from full-mask stencil, never from GPU counters. With masks 1, 5, 9 and 7 respectively, a fullscreen triangle lost 0 of 4,096 quads. A grid of 256 one-pixel triangles lost 192, 128, 128 and 64 quads. Counts in overlapping geometry are not per-primitive execution counts. These shapes give no estimate of real city coverage, shader time, FPS or end-to-end gains.

## Reproduce

Use a fresh Linux scratch directory containing this kit outside the source checkout. Provide a pinned #64 checkout in `BASE`, a Rust toolchain with cached dependencies, cc, Python 3, DXC and DXV. Use regular Python with assertions enabled and no spaces in the scratch path. No game assets are required.

```sh
set -eu
mkdir -p trial/crates
cp "$BASE"/Cargo.toml "$BASE"/Cargo.lock trial/
cp -r "$BASE"/crates/jaxe-shader "$BASE"/crates/jaxe-tracy trial/crates/
(cd trial && patch -p1 < ../empty.patch)
python3 -B emit.py "$BASE" A
python3 -B emit.py "$PWD/trial" B
python3 -B check_dxil.py > actual.csv
cmp actual.csv dxil.csv
python3 -B check_model.py
```

For the independent software experiment install the Vulkan SDK headers, validation layer, loader, Mesa llvmpipe, SPIRV-Tools and a DXC build with SPIR-V support. Set `VK_DRIVER_FILES` to the Mesa lavapipe ICD manifest, so the sole available device is the CPU. The program requires validation, dynamic rendering, quad operations, helper demotion and depth/stencil support.

```sh
bash shaders.sh
c++ -std=c++17 -O2 raster.cpp -o raster -l:libvulkan.so.1
./raster
```

## Decision

Keep on hold. First count eligible masked PSOs, GPU-weighted draw time and sparse coverage from authorized local captures. Stop at zero eligible work. Before any driver run, restrict to isolated opt-in tests preserving the existing AMD policy, pin the cache key, rule out partial MSAA or sample-frequency interactions, review derivative and helper behavior on the target compiler, and independently compare images and device stability. Only then consider alternating paired city and quiet-route runs with fixed settings, separate warm caches and a prespecified noise threshold. See `plan.txt`.
