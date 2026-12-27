# Early depth for quad-masked city draws

See [persistent private stencil](resident/README.md) for a single-owner follow-up with GPU initialization, lifetime checks and multiple submissions.

For the follow-up, see [measuring eligible city shading](census/README.md) and [the Vulkan setup and paired draw experiments](setup/README.md). The counter reader and timing importer are offline prototypes. No runtime path is enabled.

**Offline prototype, no runtime changes.** Built on BUNT 703aff4, following [#33](https://github.com/sak0a/BUNT/pull/33) and the masked-material exclusion in [#37](https://github.com/sak0a/BUNT/pull/37). The exclusion stays in place. This study changes pixel depth ordering independently of mesh order.

An ordinary early-depth override on a writable depth buffer corrupted **55,456 depth texels** across the software test matrix. The immediate color images still matched. Two alternatives preserved all tested color and depth values. A read-only path still changed 60 of 128 precise occlusion results. A private stencil path preserved occlusion counts too, provided there was no other material discard. The [raster results](raster/README.md) include all control cases and compiler comparisons. None of the viable paths reduced measured fragment invocations on llvmpipe.

## Why this needs its own draw state

[The classifier](../../crates/jaxe-gpu/src/draw.rs#L3573-L3685) reads four 16-bit fields. At one sample, bit zero of each field defines a 2×2 pixel pattern. A matching pipeline mask takes the whole path. An empty draw without prior side effects may be dropped. A pending quad variant can run an unmasked fallback. Shader names or requested bits alone cannot identify what executed.

[The quad translator](../../crates/jaxe-shader/src/emit/lower.rs#L3664-L3690) adds position input if needed, retains [the entry discard](../../crates/jaxe-shader/src/emit/shader.rs#L941-L972) and suppresses ForceEarlyDepthStencil. The stock [early-depth check](../../crates/jaxe-shader/src/emit/lower.rs#L3565-L3588) requires guest DB_SHADER_CONTROL bit 12, no depth, stencil or mask export bits and compatible outputs. The [host quad pipeline](../../crates/jaxe-gpu/src/pipeline/host.rs#L1536-L1540) replaces the pipeline sample mask with all samples enabled. The [cache](../../crates/jaxe-gpu/src/shader_cache.rs#L255-L264) keeps one masked translation per ordinary translation identity. A global edit to that translation would affect unrelated PSOs.

[Microsoft's earlydepthstencil reference](https://learn.microsoft.com/en-us/windows/win32/direct3dhlsl/sm5-attributes-earlydepthstencil) permits implementations to schedule tests early without an explicit request in eligible shaders. A forced test can account for fragments before discard. The extra flag alone has no guaranteed throughput benefit.

## Experiments

1. **Read-only depth.** Retain the original mask discard, helper behavior and optional material cutout. Require verified disabled depth writes, no guest stencil operations and no active or unresolved query. Use only a stable strict LESS or GREATER depth test. An app-visible result can change even with a read-only attachment.
2. **Private stencil, writable depth.** Establish the quad pattern before depth writes. Compare tagged pixels in fixed function and retain the original mask discard as a redundant guard. Reject this path for any later discard, coverage change or shader depth output. An excluded fragment must never acquire depth.
3. **Stencil only.** With identical preconditions, remove the redundant mask load and discard in the synthetic HLSL pixel shader. This removes one branch and 12–20 static pixel instructions in [offline RADV compilation](raster/README.md#optional-amd-compiler-comparison). The native Rust test keeps the masked entry for both guarded paths. The no-discard alternative exists only in the separate HLSL/Vulkan harness.

### Five fixed stencil states

A literal one-hot implementation can vary the stencil read mask dynamically in Vulkan. In [D3D12](https://learn.microsoft.com/en-us/windows/win32/api/d3d12/ns-d3d12-d3d12_depth_stencil_desc) the mask is PSO state. Instead encode X parity, Y parity and their XOR in the bottom three bits of each private stencil byte. In window order 00, 10, 01, 11 these tags are 0, 5, 6, 3. Both faces use KEEP on every outcome and a zero write mask. Only [the stencil reference](https://learn.microsoft.com/en-us/windows/win32/api/d3d12/nf-d3d12-id3d12graphicscommandlist-omsetstencilref) changes within a PSO.

| Enabled pixels as a four-bit integer | Stencil comparison | Read mask | Reference |
|---|---|---:|---|
| 5 or 10 | EQUAL | 1 | 0 or 1 |
| 3 or 12 | EQUAL | 2 | 0 or 2 |
| 9 or 6 | EQUAL | 4 | 0 or 4 |
| 1, 2, 4 or 8 | EQUAL | 7 | Tag of the selected pixel |
| 14, 13, 11 or 7 | NOT_EQUAL | 7 | Tag of the excluded pixel |

This covers all 14 partial masks with at most five variants **per otherwise identical PSO**. All-on and all-off are controls using an unused tag in the raster sweep. The [Rust selector](../../crates/jaxe-shader/tests/quad_depth/probe.rs) returns stock for those two. The raster harness independently enumerates the key and reference combinations. [model.py](model.py) checks all coverage, mask, extra-keep and per-lane nearer/equal/farther combinations in both directions. All 663,552 read-only color predicates and 41,472 tagged cases without a later cut matched. Unguarded early writes changed which samples a subsequent equal-depth opaque probe could draw in 274,590 cases. These synthetic distributions do not estimate how often the game uses a mask.

## Reproduce in Linux scratch space

Use Python 3.10+, C, Rust and the locked dependencies of jaxe-shader and jaxe-tracy already available offline. Use dxc and dxv on PATH with their shared libraries. The test used Cargo 1.98.1 and libdxcompiler 1.10.2611.19. See [the software raster prerequisites](raster/README.md#reproduce) for Vulkan and the optional RADV null backend. Run from the checkout root and choose a new output directory outside the checkout with no spaces.

```sh
out=$(mktemp -d)
python3 -B reports/quad_depth/model.py
python3 -B reports/quad_depth/run.py "$out/native"
python3 -B reports/quad_depth/raster/run.py "$out/raster" --icd "$LVP_ICD"
python3 -B reports/quad_depth/audit.py "$out/native" "$out/raster"
# Optional compiler-only study
python3 -B reports/quad_depth/raster/isa.py "$out/isa" --radv "$RADV_ICD"
python3 -B reports/quad_depth/audit.py "$out/native" "$out/raster" --isa "$out/isa"
```

[run.py](run.py) pins and extracts the real draw classifier and attaches a test-only hook to a disposable copy of the Rust lowering module. It keeps both translation caches and the production source hashes intact. A Linux object aborts on unexpected use of the Windows validator loader. External dxv validates the synthetic DXIL. A GFX10 pixel program goes through decoding, IR, structuring, resource and I/O analysis, lowering and serialization. Its supplied color signature is synthetic. The test checks the actual mask binding, masked and unmasked outputs, fallback bytes, and guard violations.

Thirty-six DXIL files cover two guest wave sizes, six depth controls and three paths. The 12 masked entry bodies must remain unchanged, with the early flag added to two and ten byte-identical refusals. [audit.py](audit.py) interprets the compiled predicate and cross-checks the resulting mask against 1,280 measured alpha planes. It deliberately corrupts Y selection to verify sensitivity. This links the two tests at the coverage predicate. The software renderer executes SPIR-V, not native DXIL.

For an optional local compiler screen only, add `--cache "$PRIVATE_CACHE"` to run.py with a fresh output directory. The [screen](../../crates/jaxe-shader/tests/quad_depth/materials.rs) reads an owned VICPSHD1 file in memory and checks the two primary pixel programs from [amd_lod.rs](../../crates/jaxe-shader/tests/amd_lod.rs) and the alternate water cutout under a modeled RX 9070 XT profile. A changed translation with matching host metadata is a lead only. The screen does not validate private DXIL, prove purity, see actual pipeline or depth state or establish eligibility. The unrelated synthetic cache gave three missing results. Keep inputs and diagnostics private.

## Decision and remaining risks

Leave both experiments disabled. High confidence in the fixture failure and the parity table. Low confidence in the size of any game benefit without hardware and actual draw-state observations.

- **First measure eligibility.** In an authorized separate diagnostic run, count actually bound masked PS and MS variants, strict depth comparisons, effective PSO write mask, bound DSV flags and format, mask distribution and state transitions. Require one sample, ordinary full-rate raster, supported depth state, opaque outputs and a reviewed material. Veto UAV or bindless side effects, guest stencil, alpha-to-coverage, depth, coverage and stencil exports, unresolved predication, wave or helper dependence and uncertain derivative behavior. Check [open queries](../../crates/jaxe-gpu/src/query.rs#L197-L212) on the current list before each draw. The fixture supplies these facts. It does not inspect a live PSO.
- **Preserve guest state.** An ordinary D32 buffer has no stencil plane. Require genuinely private, initialized and stable tags through every clear, resize, alias, barrier, list change and pass boundary. Never overwrite guest stencil. A new D32S8 resource may require depth copies, different compression, descriptor and residency changes. At 1080p, four additional nominal bytes per pixel are about 7.9 MiB per full-size surface before allocation details. Measure total traffic. On a PSO miss, stale tags, unresolved state or unexpected resource use take the original masked path. Restore the original PSO, root bindings, DSV and [memoized guest stencil reference](../../crates/jaxe-gpu/src/draw.rs#L3974) on every exit. Keep the quad PSO's all-enabled sample mask even if the shader reads no mask. Any future cached variant needs its own PSO and translation identity.
- **Test quality before speed.** Compare per-event color, depth, motion, masks, stencil and query results for city trees, water and quiet controls. Check later draws, camera movement, streaming, fade transitions, cold and warm caches, old cache fallback and stability. A single unexplained mismatch, device loss or skipped draw stops the experiment. Keep diagnostic replay separate from scoring. Only after parity run matched A/B/B/A blocks with native frames and all instrumentation removed. Measure whole-pass time, pipeline waits, memory and frame tails. Roll back by discarding the isolated builds.
