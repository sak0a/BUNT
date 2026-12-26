# Does removing a mesh output survive pipeline linking?

A mesh producer can feed more than one pixel program. The [existing translator](../../../crates/jaxe-shader/src/emit/mod.rs#L2214) has targeted output handling and a [size limit](../../../crates/jaxe-shader/src/emit/lower.rs#L8209). This synthetic test asks whether specializing a smaller producer for its exact consumer saves any work after the driver links the stages.

## Reproduce

Use Python 3.10+, Linux, DXC and dxv, SPIR-V Tools, g++ with Vulkan headers and loader, a mesh-capable Mesa lavapipe ICD and the Khronos validation layer. The optional RADV comparison needs Mesa with null target support and the same disassembly format. Run from the checkout root with the manifests for your installation.

```sh
out="$(mktemp -d)/mesh"
icds=/usr/share/vulkan/icd.d
VK_DRIVER_FILES="$icds/lvp_icd.json" python3 -B reports/frontier/pairs/run.py "$out" --radv "$icds/radeon_icd.json"
```

Omit the last two arguments to skip RADV. The raster harness accepts a CPU device for rendering or a RADV null device for pipeline creation only. The optional check compares the emitted instruction bytes for each stage against the reported code size and fails on a stage difference. Inspect both logs before interpreting a different compiler result.

## Measurements of the fixture

With DXC 1.10.2611.19, SPIR-V Tools 2025.1 and g++ 14.2, five DXIL and five Vulkan 1.3 modules validated. Ten [scanner tests](../link) passed. Two meshes implement the same geometry with and without a final TEXCOORD1. A third has the full signature but deliberately corrupts that varying.

| Pair | Signature screen | Consumer check |
|---|---|---|
| Full or corrupt with color | One row absent from pixel inputs | Full and reduced color compared at every pixel |
| Reduced with color | No candidate | Exact RGBA8 and D32 match to full |
| Full or corrupt with water | Both rows required | Corrupt data changed all 3,277 visible pixels |
| Reduced with water | Refused for missing input | Never submitted |

The reduced version has eight vertex output store sites instead of twelve and declares 4,096 instead of 6,144 bytes at a maximum of 128 vertices. Only three are live. On llvmpipe with LLVM 19.1.7 and synchronization validation, all four 64×64 images matched a pixel-center reference within one UNORM code. Depth, the 819 discarded pixels and equality between full and reduced color are checked exactly.

| Null target | Linked mesh code bytes, both versions | Pixel code bytes, both versions |
|---|---:|---:|
| NAVI21 | 404 | 108 |
| NAVI31 | 476 | 192 |
| GFX1201 | 496 | 192 |

Each stage matched byte for byte within its target. **Stop here for this fixture.** Specialization would add variants with no demonstrated instruction benefit. Declared output capacity does not quantify traffic. RADV consumes the SPIR-V version, and this result cannot predict a Windows DXIL driver or other materials.

## What could reopen the idea

Use the read-only scanner on validated pairs with known draw counts. Include each pixel variant and keep refusal counts. Only investigate a real pair if output pressure is material and final code or resource allocation changes. Preserve attribute packing, discard, depth, derivatives and mesh side effects. Include the exact consumer in any specialization key and retain a full fallback. Check cold and warm pipeline creation, visual motion and matched frame times before considering integration. No engine setting, runtime cache or shipped shader changes here.
