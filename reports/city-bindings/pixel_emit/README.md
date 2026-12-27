# Native pixel metadata pairing

Offline patch for #66 at `64b4941d913584ec617fcde1d2009a884c8c5450`. It changes only the scratch translator. The repository runtime, normal compile requests and Windows benchmark flow stay on the original bindings.

## Reproduce

From the repository root on Linux, use Rust 1.98.1 with the locked dependencies already cached, cc, Git, Python 3.10+ and DXC with DXV (tested DXC 1.10.2611.19).

```sh
out="$(mktemp -d)/pixel"
python3 -B reports/city-bindings/pixel_emit/run.py "$PWD" "$out" --suite
diff -u reports/city-bindings/pixel_emit/results.csv "$out/results.csv"
diff -u reports/city-bindings/pixel_emit/amd-results.csv "$out/amd/results.csv"
diff -u reports/city-bindings/pixel_emit/rdna2-results.csv "$out/rdna2/results.csv"
python3 -B reports/city-bindings/pixel_host/check.py "$PWD" "$out/amd/paired/w32-plain-0.abi" --profile amd
```

The runner uses the #66 fixture's optimization mask 16712191, Linux link stubs and a fresh isolated copy. It translates native GFX10 PS instructions through the decoder, IR, resource tracker, pixel lowering, bitcode writer and DXIL container. The optional `--suite` runs the shader library tests after removing the temporary fixture and mutation hooks. The uninstrumented patch passed 185 with 8 ignored. Source-key checks run against this clean copy because fixture injection itself changes keyed files.

## Contract

The sole experimental entry point is `lower::lower_request(&parts, false, Some(lower::PAIR_ABI))`. The usual entry point passes no ABI. The result is a lowered program and an optional manifest. Only the exact request plus a proven pair produces a manifest. The host must associate it with the matching shader digest and a distinct PSO, cache namespace, root signature and immutable metadata generation. Never insert an experimental result in the ordinary cache. Keep original bindings available. A missing host contract or stale generation requires the original shader and bindings.

The runner writes `control/*.dxil`, `paired/*.dxil`, `paired/SHA256SUMS` and only for admitted shaders `paired/*.abi`. The manifest is ASCII with one trailing LF.

```text
BUNT_PIXEL_METADATA_V1 t1 space8 R32G32_UINT 2097152 stride shift
```

This SRV needs a descriptor table exposing 2,097,152 elements. X preserves raw stride bits from t255 space1, Y preserves shift bits from t253 space1. Both must come from the same frozen snapshot as the legacy buffers. An additional full table costs 16 MiB per live copy.

## Evidence and limits

The post-optimization pass recognizes a straight-line shader or a three-block AMD stride guard. For the latter, the two loads must be in the entry block. The check requires the existing stride comparisons against zero and the CBV sentinel, the conditional skip, the payload block and its join. No access crosses a branch. No removed chain or address may be used in a later block, phi or terminator. It proves exact binding ranges, one use at each step from each binding to its scalar bitcast, identical SSA byte addresses, a shift by two and an unsigned bound below 2²¹. A clamped guest address keeps its original UMin. Opaque uses, ambiguous chains, writes, status reads, intervening effects and unproved bounds decline. Require exactly three raw float loads so the intrinsic retains one payload user. This restricts coverage for larger shaders. The payload read remains untouched. Existing roots remain declared. The patch also emits the typed vector declaration, resource metadata and PSV binding.

Each guest width (32 and 64) runs with and without quad masking. Shape 0 uses a 10-bit slot, 1 uses an offset-only fetch, 2 uses the full 21-bit range and 3 uses a 22-bit source explicitly clamped by the original lowerer. Width variants produce matching bytes within each profile. The profiles are translation settings only. There are eight distinct fixture shapes per profile and no city coverage estimate.

* The generic profile keeps the original unconfigured settings. Its offset-only fetch has no stride lookup.
* The AMD profile sets AMD and RDNA flags, maximum hardware wave 64, RDNA2 disabled and the portable heap and title limits 999,999 and 606,782. These match the relevant Windows translation switches. Even the offset-only fetch reads the stride for its null/CBV protection. The original straight-line pass declined **all 16** of these fixtures. The guarded variant pairs all 16 and retains that protection.
* RDNA2 simulation enables its additional first-lane workaround. All 16 decline unchanged. Do not remove this workaround to qualify a shader.

* DXV accepted all 96 control/request containers. Of 48 requests, 12 generic and 16 AMD paired. The four generic offset-only cases and all 16 RDNA2 cases declined byte-identically. The patched default and wrong-ABI paths match the unpatched control. The scratch harness mutates the optimized input to challenge each proof, including inverted guard predicates, swapped successors and phi consumers, and restores it before emission.
* The runner checks resource reflection, load counts, branch edges, joins and SSA expressions for all outputs and discards after representing equivalent metadata values symbolically. This assumes the host contract. It does not execute the generated DXIL or establish image parity.
* Accepted fixtures save six DXIL body operations each, including one fewer load. The CSV counts instructions including return, excluding declarations. Both representations request eight payload bytes per pair. See [the driver comparison](../drivers/README.md) for static RADV code and software raster tests. Native Windows cache traffic, register pressure and GPU time remain unknown.

Confidence is high for this narrow structural rewrite and low for net frame-time benefit. Before a runtime trial, measure actual eligible city shaders and weighted draw cost. Validate descriptor lifetimes, partial updates, fallback, root budget, PSO identity, full-frame parity and native ISA. Compare matched warm A/B and B/A runs including upload/transition costs and tail latency. Reject any visual mismatch. Require the gain to exceed both the noise margin and the threshold in [the plan](plan.md).
