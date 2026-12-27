# One private depth surface across passes

This follow-up to [#41](https://github.com/sak0a/BUNT/pull/41) implements a single-queue recorder and a rendering experiment. It runs on Linux llvmpipe with real Vulkan commands and the [#38 test shaders](../raster/README.md). Nothing is linked into BUNT. No game capture, D3D12 execution or GPU timing was used.

## Reproduce

Use the [raster prerequisites](../raster/README.md), Python 3.10+, C++17, mesh queries, Vulkan 1.3, the Khronos validation layer and `VK_EXT_shader_stencil_export`. From the repository root, select the Lavapipe ICD manifest in `LVP_ICD`.

```sh
out=$(mktemp -d)
python3 -B reports/quad_depth/resident/run.py "$out/life" --icd "$LVP_ICD"
python3 -B reports/quad_depth/setup/run.py "$out/old" --icd "$LVP_ICD" --width 131 --height 73 --blocks 3
python3 -B reports/quad_depth/setup/paired.py "$out/pairs" --icd "$LVP_ICD"
for part in setup census; do
  python3 -B -m unittest discover -s "reports/quad_depth/$part" || exit 1
done
```

The runner uses the pinned raster fixture to build the device helper, mask selection and reference shaders outside the checkout. It validates DXIL with dxv and SPIR-V with spirv-val, checks stencil export, and refuses hardware execution. A successful run writes `lifetimes.csv`, `validation.log` and `summary.json`. A CSV alone cannot certify image agreement. Rerun the executable to check it.

## Lifetime rules

[Owner](owner.hpp) admits a private D32S8 allocation only when the entire D32 lifetime has been proved exclusive, from a defining clear through discard. The fixture supplies these facts for known synthetic traces. They are **not inferred from a captured pass**. Unknown facts select ordinary D32 before recording. This design cannot promote an arbitrary live D32 surface or escape to another D32 resource midway.

1. Choose one authoritative image for each allocation generation. In a real allocator the identity must include allocation, alias generation, format, dimensions, subresource and sample count. Allocate no second depth surface in the candidate. Never borrow guest stencil.
2. Keep the stencil undefined logically until an eligible draw. The test poisons it with 255. A [full-screen triangle](cover.hlsl) and a [pixel shader](tag.hlsl) export tag values 0, 5, 6, 3 in pixel parity order using stencil REPLACE, with color and depth writes disabled. This replaces #41's preuploaded tag buffer. The five existing stencil comparisons select all 14 partial masks. Use KEEP and zero stencil write mask during shading.
3. Preserve tags across passes, lists and depth-only clears. A known stencil-only overwrite explicitly invalidates tags and the next eligible draw refreshes them. Any unproved alias, import, depth read by another path, queue transfer or load of old contents excludes the lifetime up front. Losing depth cannot be handled by refreshing tags.
4. A cutout, query, unavailable variant or other failed draw gate uses the [ordinary pipeline](pipeline.hpp) on the same depth image with stencil disabled. The fixture's missing variant flag models availability of the **optimized** pipeline only. It still has the original masked shader. A pending guest mask that would execute unmasked must retain the real guest fallback.
5. The single recorder checks snapshot generation, owner and serial before submitting and publishes state only after queue submission succeeds. A discarded recording cannot initialize the next one. Release waits for the last submitted fence. Parallel recording, recovery from device loss and external consumers are out of scope.

The CPU checks cover all 2,048 lifetime flag combinations, all 128 draw flag combinations at masks 0 through 16 and invalid lifecycle transitions. [live.cpp](live.cpp) sends four ordered submissions per lifetime without an intermediate CPU wait. Broad barriers prioritize validation. Host reads occur after the final fence for comparison only. Detailed runs insert copies and precise queries after or around guest draws. Terminal runs copy only the final images and omit queries. No command reads a result to plan a draw.

## Results and falsification

On llvmpipe LLVM 19.1.7, synchronization validation produced no warnings or errors. All 17 paired lifetimes completed. Each arm ran 391 application draws. Each 23-draw lifetime had seven ordinary fallbacks and 16 stencil-tested draws on the candidate. Nine intact lifetimes seeded once and eight damaged lifetimes seeded twice. That is **25 full-surface seeds and 247 reuses** across 272 tagged draws, with no depth import or return. This is the constructed mix. The real eligible fraction is unknown.

- 64×64 and 65×47 cover strict LESS and GREATER, lost and retained tags, detailed and terminal runs. The 1920×1080 case is terminal LESS with no loss. The 193 image pairs agreed byte for byte on color and depth. Every checked stencil byte matched parity or the poison value. All 184 per-draw occlusion results agreed. The smaller terminal outputs also matched the corresponding detailed final images.
- Four negative cases skip initialization, accidentally clear stencil together with depth, incorrectly accept a second discard, or corrupt tagged alpha. All failed the expected comparison. An independent reviewer demonstrated that constant color alone could hide a missing write. The revised test stamps a distinct alpha per event through blend constants, preserves the shader RGB, and clears color before the first tagged list. The reviewer's separate suppressed-write mutant failed on the first tagged draw with equal sample counts. The alpha stamp is diagnostic only.
- The [paired controls](../setup/README.md) still matched all 120 epochs. The 168 instrumented warmup draws still yielded 19,468 fragment invocations on each arm. These controls provide **no evidence of less shading**.
- 1080p depth allocation rose from 8,294,400 to 16,588,800 bytes on this implementation. The extra 7.91 MiB lasts for the whole lifetime. At this resolution one 32-bit depth plane is 7.91 MiB. Avoiding two logical plane transfers per bridged epoch removes 15.82 MiB of payload. #41's bridge uses staging and device-local copies. Payload is neither physical traffic nor a PCIe measurement. The true baseline is ordinary D32, which needs no bridge.

High confidence in the fixture's single-queue results. Low confidence in a net hardware gain. This is a high-complexity resource and shader change. A full-screen stencil export, wider depth format, extra PSOs or loss of depth compression may cost more than any shading avoided.

## Conditions for a D3D12 trial

- First inspect complete lifetimes in the [#41 census](../census/README.md) plus independent alias and consumer tracking. An event list cannot establish exclusivity. Exclude guest stencil, sampled depth, UAV [twins](../../../crates/jaxe-gpu/src/resource.rs#L365-L395), external copies, readback, resolves, aliasing and unknown use. Preserve original D32 for all excluded owners. If no material share survives, stop.
- Require format support and [PSSpecifiedStencilRefSupported](https://learn.microsoft.com/en-us/windows/win32/api/d3d12/ns-d3d12-d3d12_feature_data_d3d12_options) for the seed. Key all ordinary and specialized PSOs by the actual [DSV format](../../../crates/jaxe-gpu/src/pipeline/host.rs#L1194), depth state, mask class and shader identity. Review the [two-plane read-only flags](../../../crates/jaxe-gpu/src/draw.rs#L10511). Use explicit depth-only clears. Restore [cached stencil reference](../../../crates/jaxe-gpu/src/draw.rs#L3973), attachment, PSO, descriptors and dynamic state, including on failure. A private implementation must keep guest format semantics unchanged.
- Compare ordinary D32, ordinary D32S8, seeded D32S8 with the ordinary shader, and the complete tagged arm. Measure setup, restores, depth traffic, invocation counts, PSO activity and both full-pass and frame time on the same retained draws. Break even only if shading saved exceeds format premium plus all seeds, state switches and synchronization. Never charge the ordinary control for a bridge it does not perform.
- Use the city 600–1200 m and quiet 3000–3600 m windows from [#43](https://github.com/sak0a/BUNT/pull/43), then separate fast streaming, memory pressure and uninstrumented full drives. Run two balanced ABBA blocks after warming both populations. Reject a visual, depth, motion, query, stability or tail regression, memory pressure failure, or savings within control variation. Leave this offline until those conditions are met.
