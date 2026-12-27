# Independent pixel compiler review

**Decision.** Leave all masks and overlapping loads unchanged for now. Investigate a typed pair only if the real city census finds many co-accessed slots and a second measurement shows measurable time in those loads. These are compiler results on three Mesa RADV null targets, plus CPU Vulkan checks. No Windows gaming result or GPU frame time was measured.

## Main findings

- For both `7c649c422f6208e4` replacements on BUNT #64 (`0e05f5872ae26daaf54e76509b9ea7339f777eec`), I independently reduced the width of eight loads and confirmed 13 fewer static DXIL dwords requested. The checker requires every changed load to be consumed exclusively by retained component extracts. dxil-spirv 5544e408 produced **bit-identical SPIR-V** in all four comparisons covering both replacements and both raw descriptor mappings. All 12 paired AMD pixel machine-code digests matched, including unchanged memory opcodes, VGPR counts and code sizes. The normal shader in SSBO mode on GFX1201 had 2,005 static instructions either way. Moving one consumed constant by 16 bytes changed every one of the 12 control digests. Similar masks elsewhere might compile differently. No evidence connects these replacement pixels to the city sample.
- The other lab's overlap patch reduced two literal host-table DXIL reads to one, yet the 18 machine-code comparisons covering the three affected fixtures, two mappings and three targets all matched byte-for-byte. The original SSBO fixture on GFX1201 already used a single 128-bit scalar buffer load. The texel variant used three single-component formatted reads in both arms. No runtime change recommended.
- I ran the overlap replay from clean scratch. All 185 Rust tests passed with eight ignored. The 18 embedded hazard cases, all three Python tests, DXV and recorded CSV checks passed. The added independent set-union oracle agreed across 768 generated static patterns, with 24 eligible. The intended constraints are immutable bounded 32-bit raw SRVs, identical literal handles and operations, supported extraction lanes, one block, and no intervening effects. The rewriter benefits from the existing BUNT root-table immutability contract and should never depend on concurrently updated slots.
- Treat the census as a filter only. A matching offset in a single block can still be separated by calls, barriers or effects. The dual-table screen counts operand equality and does not check visibility, aliasing or simultaneous execution. Its set discards repeated occurrences of one side before the other, so it can also undercount dynamic opportunities. An aggregate hit does not authorize fusion. Match A and B on the actual compiler input and refuse unsupported profiles.

## New candidate for paired metadata

The synthetic pixel query takes a flat slot, clamps it to 2²¹−1, and fetches two 32-bit values. The test reuses the companion metadata fixture and independently compiles a typed `Buffer<uint2>` at t1 space8. A 16 MiB interleaved, read-only view replaces the two logical loads in this experiment. For a D3D12 trial, typed buffers require a descriptor table or heap descriptor using `DXGI_FORMAT_R32G32_UINT`. They cannot use an untyped root buffer address. Reserve an independent binding, preserve the original ABI and keep snapshots immutable through the referencing queue fence. A 64-bit load alone cannot establish publication ordering. Snapshot construction, descriptor churn and synchronization could outweigh any saving.

| Static pixel instructions | NAVI21 | NAVI31 | GFX1201 |
|---|---:|---:|---:|
| Original split tables, both mappings | 15 | 21 | 21 |
| Raw pair, SSBO | 13 | 20 | 20 |
| Raw pair, texel | 15 | 22 | 22 |
| Packed word with sentinel, both mappings | 18 | 26 | 26 |
| Typed uint2 pair | 11 | 17 | 17 |

All six typed comparisons use one `buffer_load_format_xy`. The two mapping settings send typed data through the same format, so those results repeat the three targets. VGPRs remain 8/12/12. The two words still contain eight bytes. No bandwidth reduction or D3D12 ISA benefit is established. The packed word is tested only for instruction cost under its narrower input contract.

A separate llvmpipe compute analogue uses the actual `VK_FORMAT_R32G32_UINT` view over two successive complete snapshots. It tests full-width words, the acceleration-structure marker, 64 extra clamped slots per epoch including UINT_MAX, and comparisons against the original host arrays. Each of the split, interleaved raw and typed variants matched all 4,194,432 queries. A deliberate lane swap failed 3,866,688 queries. Queue idle between snapshots prevents races in the harness. Real concurrent publication remains untested.

## Reproduce

Use the companion pixel overlap replay and the dxil-spirv build from the typed mesh compiler kit. Work in a fresh external copy of this directory on Linux. We used DXC/DXV 1.10.2611.19, SPIRV-Tools 2025.1, dxil-spirv 5544e408, Vulkan loader 1.4.309, Khronos validation 1.4.363 for null compilation, Mesa 25.0.7 and Python 3.12. Provide C++17 and Vulkan headers. The RADV harness accepts null targets only, compiles graphics pipelines with synthetic mesh partners, checks both machine-code digests and never draws. Only the separate compute harness executes on CPU Vulkan. No title files are required.

```sh
export BASE=/absolute/path/to/clean/BUNT64
export FIXTURES=/absolute/path/to/completed/overlap/kit
export DXIL_SPIRV=/absolute/path/to/dxil-spirv
export DXIL_BUILT=/absolute/path/to/typed-mesh-compiler/cb
export RADV_ICD=/absolute/path/to/radeon_icd.json
export LVP_ICD=/absolute/path/to/lvp_icd.json
bash replay.sh
```

Compiler checks assume the exact tool versions and layout. The driver digest covers all machine words parsed from the stage listing and checked against reported byte counts. `results.csv` has 36 linked pipelines for the original, narrowed and deliberate bad-address control. `tables.csv` adds 60 pipelines for overlap and metadata. Descriptor slots are for compilation only. Never run these synthetic pipeline layouts as actual game draws. Remove the scratch builds for rollback. The device harness, remapper and CPU test adapt BUNT and the other lab's sources under the repository license.
