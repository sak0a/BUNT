# Skip triangles with no winning pixels during material replay

The [earlier visibility test](../replay/README.md) replayed every triangle and used one 8-bit token per draw. This offline experiment uses 512 primitive IDs across 64 draws, with eight triangles in each mesh group. It tests whether the final owner image can also remove geometry from the second pass.

In the eight-layer occlusion case the mesh query on CPU Vulkan counts 512 replay primitives before compaction and 64 afterward. **Indirect replay** requests eight live groups instead of 64. Both variants use one replay command. Counting both passes gives 1,024 versus 576 triangles. Direct rendering uses 512. The extra visibility pass matters, especially when every triangle wins.

## Pipeline

[scene.hlsl](scene.hlsl) supplies five paths. [tiles.cpp](tiles.cpp) records all stages of each path into one command buffer with one submission.

1. The direct reference draws all geometry once with coverage, material and depth writes, using 64 single-group commands. Its batched control uses one direct command with 64 groups. Every following pass also uses one mesh command.
2. Full replay writes depth and an R32_UINT owner plane, then draws all geometry with read-only EQUAL testing. The material runs after the owner check. Both fine gradients are taken before that branch.
3. Compact replay inserts one 8×8 workgroup per 8×8 tile between the same two passes. Each nonzero winner atomically sets a bit in a global set and a separate diagnostic tile set. The mesh stage reads the global set. A group declares exactly three vertices and one primitive per live bit, including zero outputs for an empty mask. The number of lower live bits gives the compacted slot. The token retains the **original** index `1 + 8*draw + local`. Zero is reserved for untouched depth.
4. Indirect replay adds one 64-thread compute group after marking. Each thread tests the eight live bits of its original draw. Two 32-bit shared words record all nonempty draws. After a group barrier each live thread counts the lower live draws and writes its original ID at that rank. Thread zero writes `{n,1,1}` with the population count. A single `vkCmdDrawMeshTasksIndirectEXT` consumes the packet. A flag selects `SV_GroupID.x` lookup through the draw list in the same compact mesh binary. All later accesses use the restored draw ID.

The owner attachment transitions from color writes to compute and fragment reads. Depth is preserved across rendering instances. A transfer fill clears the storage before compute. A compute barrier separates marking from gathering. A final barrier makes transfer and compute writes visible to both indirect-command fetch and mesh shader reads. Only after rendering does the harness copy the evidence for host inspection. No readback influences a draw. A mesh-primitives-generated query covers each rendering instance. No prior frame or title data supply visibility hints.

### Why pruning is valid here

Each originally winning triangle is submitted with the same positions, attributes, token and winding. The synthetic vertices are private to each triangle. Its geometric coverage and helper lanes are regenerated even where the owner test will fail. Removing a triangle with no winning pixel cannot remove a color write from correctly gated full replay. This argument requires that a removed primitive cannot affect the work of a retained primitive. Both compact variants preserve the resolved depth and the ordering of surviving primitives.

The fixture assumes single-sample opaque replacement, immutable inputs, monotone depth writes, pure coverage and material work, and private vertices. It excludes blending, stencil, shader depth exports, application-visible queries, side effects, sample masks, primitive renumbering visible to other consumers, subgroup dependencies, interleaved draws and implicit gradients after a divergent test. The fixture can combine groups because each draw uses the same pipeline, descriptors and constants except for the draw ID. Distinct state or constants would need a proved lookup or separate batches. No title shader or pipeline is declared eligible. Real shared vertices, skinning, resource lifetimes, clipping precision and any occupancy cost need separate proof.

## Reproduce

Use Linux, little-endian, Python 3.10+, g++ with C++17, Vulkan 1.3 headers and loader, Khronos synchronization validation, and a Mesa lavapipe ICD with mesh shaders, mesh queries and a graphics/compute queue. Supply DXC, dxv and SPIR-V Tools on PATH. Run from the repository root with the local software ICD manifest.

```sh
out="$(mktemp -d)/tiles"
LP_NUM_THREADS=3 VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json python3 -B reports/city/tiles/run.py "$out"
```

[run.py](run.py) builds against the [shared Vulkan harness](../replay/device.h) adapted from BUNT `8f3f97696cf5607648c63cbb4c5c2fc8f9475ffe`. The tiles layout enables R32 tokens, storage descriptors and mesh queries. The harness refuses a physical device. Inspect `run.log`, `validation.log` and `summary.csv`. Each `.map` contains 4,096 little-endian owner words. Compact runs append 65 sets of 16 words each, global first and then tiles in row-major order. Indirect runs append 64 draw IDs with a zero-filled unused tail, followed by the three 32-bit command words. The `.r32` and `.d32` files contain raw color and depth planes.

## Evidence

The table sums 12 configurations per scene across three phases and four comparisons (strict or inclusive, conventional or reversed depth). Full, compact and indirect primitive counts are checked against Vulkan mesh-primitives-generated queries. Both compact paths produced the same counts. Nonempty groups are checked against the actual indirect command and draw map. The other columns come from the pixel oracle and visibility maps. A tile pair counts a distinct winning primitive in one tile. A primitive spanning two tiles contributes twice.

| Scene | Full replay | Compact or indirect replay | Winning pixels | Nonempty groups | Tile pairs |
| --- | ---: | ---: | ---: | ---: | ---: |
| All visible | 6,144 | 6,144 | 49,152 | 768 | 6,144 |
| Eight layers far to near | 6,144 | 768 | 49,152 | 96 | 1,536 |
| Equal depth across draws | 6,144 | 768 | 49,152 | 96 | 1,536 |
| Moving cutouts and viewport clipping | 6,144 | 4,128 | 48,548 | 688 | 9,400 |
| Nonuniform incoming depth and color | 6,144 | 192 | 12,288 | 24 | 384 |
| Coplanar cutouts within a draw | 6,144 | 4,538 | 45,688 | 768 | 4,538 |
| Only one pixel of primitive 512 | 6,144 | 12 | 12 | 12 | 12 |

The incoming surface uses separate color and depth clears over the left half. Its right half has a depth tie, so strict comparisons replay zero triangles and inclusive comparisons replay 32. The singleton exercises the high bit of the last mask word, with one group mapped to draw 63. The all-visible case exercises every bit and requests all 64 groups. The eight-layer case restores draws 56–63. The fully blocked case has a valid zero-group packet `{0,1,1}`. Intra-draw cutouts reduce primitive count even though every group remains nonempty.

### Validation and intentional failures

Linux llvmpipe (Mesa 25.0.7, LLVM 19.1.7) ran 606 renders with an empty Khronos synchronization-validation log. DXC 1.10.2611.19 produced seven validated DXIL modules and seven validated SPIR-V modules. Only SPIR-V was executed. [oracle.py](oracle.py) reconstructs pixel-center coverage with integer edge tests, including ownership of the shared diagonal, cutout phases, exact D32 values and the full packed color. It compares every owner word and every bit of the global and tile sets, every original draw ID, unused tail word and all three indirect arguments. In separate reviewer checks, nine additional in-memory faults in the owner plane, global bits, tile bits, draw ID, three argument words, color and depth each triggered the expected byte mismatch.

- The 84 configurations each passed direct, batched direct, full, compact and indirect rendering. No color or depth differences were accepted.
- The nonlinear expression `uv.x * uv.y` gives horizontal fine differences of `uv.y` and vertical ones of `uv.x`. The packed output uses separate six-bit half-step codes for those differences. An early oracle check exposed a truncation error on clipped edges. For example, primitive 464 encoded 26 instead of 27. The final shader rounds to the nearest half step. The direct and compact renders had agreed even with the earlier encoding.
- An additional 144 renders across moving and intra-draw cutouts return each derivative's raw float bits. All 48 reference/compact/indirect triples matched byte for byte. The oracle also requires variation inside same-primitive quads on both axes. The compiler check requires fine derivatives before the owner branch and material integer multiplication after it.
- Six deliberate low-eight-bit owner comparisons changed 24,576 pixels where separate draws tied at equal depth. Twelve deliberate substitutions of compacted rank for the original local ID changed 45,688 pixels within draws. In 24 further controls, using the group index directly in place of the saved draw ID eliminated all replay triangles and changed 49,164 pixels. The oracle predicted all erroneous colors and confirmed unchanged depth and owner maps.

### Costs and limits

Across the 84 configurations the replay query fell from 43,008 to 16,550 primitives. The visibility pass still emitted another 43,008. Full and direct compact replay each issued 84 commands requesting 5,376 mesh groups. Indirect replay issued 84 commands requesting 2,452 groups. The visibility pass in each case issued another 84 commands requesting 5,376 groups. In total the indirect path requested 7,828 groups and emitted 59,558 triangles, versus 5,376 groups and 43,008 triangles for the batched direct control. Each indirect run adds two compute dispatches. The all-visible case gains no group reduction. These are command and packet counts. The query measures emitted primitives. The weighted mix of synthetic scenes has no established relation to game workloads.

At 64×64, R32 ownership occupies 16,384 logical bytes versus 4,096 for R8. The global set adds 64 bytes, and the diagnostic tile sets add 4,096. The draw list and command add 268 bytes. Both compact variants clear the whole 4,428-byte allocation. Each reads 4,096 owner words in compute and performs two atomic ORs per winning pixel. Geometry consumes the global set and, for indirect replay, the draw list. The second compute dispatch reads the global set and uses two group barriers and shared-memory atomics. There are also owner attachment stores, rasterization and depth traffic in two passes, final owner tests, barriers and diagnostic copies. Allocation padding, compression, cache behavior and physical bandwidth were not measured. A 1920×1072 R32 plane alone would occupy 8,232,960 logical bytes. Dense per-tile sets scale with both tile and primitive counts and should remain a diagnostic.

No speed claim follows from generated triangle counts. Before considering a runtime implementation, establish an eligible title pass, prove stable per-primitive IDs and side-effect freedom, and measure surviving group density. Stop if the extra passes, synchronization or storage dominate. Native checks would need the original direct draws as a control, identical visible outputs and motion, full-scene matched measurements and memory budgets. Omitting the experiment leaves the engine, default settings and caches unchanged.
