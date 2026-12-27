# Does removing the broadcast survive AMD compilation?

**Hold for evidence.** The 36 synthetic configurations in which BUNT removed a first-lane instruction from DXIL produced byte-identical mesh machine code on Mesa RADV 25.0.7. No drop in shader cost was demonstrated by the removal. A separate storage-buffer experiment changed the machine code even when retaining guest first-lane semantics. Its required resource guarantees are unproven for every real draw.

## Method and result

The input comes from BUNT’s native GFX10 mesh translator at #64 (`0e05f5872ae26daaf54e76509b9ea7339f777eec`) and the narrow `typed-city.patch` (SHA-256 `0cacccbaa6aa4ff51c9a677affd57f60621ea200190f178862ac4a69ca7211c0`). These are synthetic inputs from the companion uniform kit with Wave64 guests, 128 threads, fixed counts and optimizer mask 16712191. No game asset, actual city shader, D3D12 driver or hardware is involved.

We feed the resulting DXIL through Hans-Kristian Arntzen’s [dxil-spirv](https://github.com/HansKristian-Work/dxil-spirv/tree/5544e4080ad9d13863be6c2809b627a183d99c6e) C API with our descriptor mapper. The CB maps to set 0 binding 0. The typed heap maps to a Vulkan uniform texel buffer array. The raw heap and t252–255 in space 1 use either storage buffers (`ssbo`) or uniform texel buffers (`texel`). The SPIR-V checker confirms the changed pairs differ only in the relevant BroadcastFirst after ID normalization. Two additional constant broadcasts from the conversion of mesh counts stay in both arms. The guarded variant still has its typed image fetch before the low-16 phi, which feeds the dependent raw access.

The compile-only Vulkan harness requires a RADV null device, enables Khronos validation, creates linked mesh and pixel pipelines and never draws. DXV, spirv-val, pipeline validation and the disassembly length check passed. The linked pixel shader reads position Z. We used NAVI21, NAVI31 and GFX1201, both the default geometry mode and `RADV_PERFTEST=gewave32`. Disassembly must show the expected 64-bit EXEC or 32-bit EXEC_LO writes. Every pipeline has an individual digest over machine words checked against reported byte counts in `digests.txt`. See `summary.txt` for #64/candidate comparisons.

- 36 changed pairs across packed, dependent and guarded inputs, two raw binding choices, three families and two host widths produced identical mesh bytes. Modes repeat some schedules. This is coverage, not 36 distinct shader samples.
- 12 lane-dependent controls stayed identical from DXIL through machine code. A deliberate bad mutation removing their broadcast in SPIR-V changed the machine code in all 12. It must never be used for play.
- The six guarded storage-buffer cases have two additional arms, one retaining the first-lane operation and one removing it. Both emitted the same code within each configuration. No comparison changed the pixel code. Total 120 linked compile checks, including controls and mutations.

## A different route worth screening

On the guarded storage-buffer path, replace only the first typed fetch and bitcast with a raw 32-bit load from a separate descriptor at binding 7. Keep the same slot, branch, physical data assumption, first component and downstream lookup. A 16-byte element uses word index `4 * element`. This is a second, explicitly hypothetical SPIR-V transformation. It requires a real second descriptor or an alternative binding strategy. It does not modify a BUNT binary. The compiler shifted one formatted vector fetch to a scalar buffer load, dropping one `v_readfirstlane_b32`. The number of logical fetches stayed the same. No transfer or latency reduction was measured.

| RADV target | Host 64 instructions | Host 32 instructions | SGPR, VGPR, LDS, scratch or subgroup limit change |
| --- | ---: | ---: | --- |
| NAVI21 | 180 → 179 | 173 → 172 | None |
| NAVI31 | 125 → 124 | 117 → 116 | None |
| GFX1201 | 132 → 129 | 124 → 121 | None |

For instance, on NAVI31 the baseline and typed candidate both used `buffer_load_format_x`, a vector wait and `v_readfirstlane_b32`. The separate alias with the guest broadcast retained used `s_buffer_load_b32` and a scalar wait. The shift required for byte addressing changed too. Keeping the guest broadcast preserves intent at no extra instruction cost on these tests. The follow-up `strides.txt` covers 24 additional compiles with first-component addressing at four known strides. The six 16-byte cases reproduce the prior arm. The 4, 8 and 12-byte cases produce the same instruction-count deltas with distinct addressing. These checks do not prove any alias is legal.

**Do not infer byte stride or bit identity from DXIL property (10,1033).** At #64, `emit/lower.rs` emits that declared return type on multiple typed paths. `descriptor/host.rs::typeless_as_float` alone handles four channel counts. Verify actual bound descriptor, stride, base offset, swizzle, raw-view support, residency, alias and lifetime, robust out-of-bounds and null behavior, and special FP payloads before any live implementation. The model tests 16,384 finite FP32 examples under strict assumptions. Different offsets, strides, UNORM conversion or NaN canonicalization can break them. Descriptor overhead can swamp such small changes. Require exact native output and address-stream parity, production ISA or counters and independent matched timing before any promotion. No FPS or milliseconds estimate follows from these compiler tests.

## Reproduce

Use a fresh scratch copy of this directory on Linux. Run the companion `matrix.py --city` first. Set `CITY` to its output directory containing `a/fixed/16712191` and `b/fixed/16712191`. Use CMake, GCC, Python 3, Vulkan 1.3 headers, loader and validation layers, RADV with null targets and disassembly, DXC/DXV 1.10.2611.19 and SPIRV-Tools 2025.1. Set `ICD` to the absolute path of Mesa’s radeon_icd.json. Keep dxil-spirv outside the source checkout. All generated files remain local.

```sh
set -eu
git clone --no-checkout https://github.com/HansKristian-Work/dxil-spirv.git dxil-spirv
export DXIL_SPIRV="$PWD/dxil-spirv"
git -C "$DXIL_SPIRV" checkout --detach 5544e4080ad9d13863be6c2809b627a183d99c6e
git -C "$DXIL_SPIRV" submodule update --init --recursive
sh build.sh
python3 -B probe.py "$CITY" "$ICD" > actual.txt
python3 -B verify.py > actual-digests.txt
python3 -B strides.py "$ICD" > actual-strides.txt
cmp actual.txt summary.txt
cmp actual-digests.txt digests.txt
cmp actual-strides.txt strides.txt
```

The scripts leave full disassemblies, pairwise diffs and stats.json in the scratch copy. Actual-digest checks assume identical tools. Re-audit on any version change. For other synthetic meshes, `./convert input.dxil name.spv ssbo` and `spirv-val --target-env vulkan1.3 name.spv` produce a Vulkan mesh module for `./probe name ssbo` with the environment used by `driver` in `probe.py`. Only the bindings listed here are supported. Replace control.spv with a matching consumer when varying outputs matter. Driver adapted from [BUNT frontier raster](https://github.com/sak0a/BUNT/blob/02edc55f7b4288223b85c4ab58ae2ffcfa7991c3/reports/frontier/raster/raster.cpp) and parser from [BUNT mesh compiler](https://github.com/sak0a/BUNT/blob/861ba6e85dd75d79d2e2e3db7187e033428ad8f9/reports/city/mesh/compiler/compare.py). BUNT license applies.
