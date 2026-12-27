# Independent review of grouped vertex stores and primitive joins

**Recommendation.** Keep all four transformations experimental. Test the packed join first if the actual fixed-count city shaders qualify. The grouped vertex guard and bypass clear disappear as advantages on all three AMD compiler targets checked here. A change to the number of branches or logical index writes alone is weak evidence for any hardware gain.

Reviewed BUNT #64 at `0e05f5872ae26daaf54e76509b9ea7339f777eec`, using each patch separately. This was an offline review with no PC changes or live measurements.

| Input | SHA-256 |
| --- | --- |
| group.patch | a255efa9fce66b5858d488608416cb6a0baa1161e5a15c3f6ebe443d6afcd959 |
| packed.patch | b1a26c995c2ebf37098a481cc9afb89a8527276f7ac89be9569115777d23ed4c |
| diamond.patch | 3dcb6dd4eb4ccf4c1105a8880c03e89b3cd2117387ea2e44798a6391bad4941a |
| edge.patch | a5902de23258e72971b3c427b70c610d49317ce8c64a5d244568b5eef87c08ff |

## Grouped exports

The two adjacent branches must use the very same comparison value. On valid IR with a defined guard, each lane either takes both stores or neither. Both arms can contain only void vertex stores. The midpoint has no instructions or joins, so no value consumed by the second arm can have been defined inside the first arm or midpoint. The operands therefore dominate the new sites. The two removed blocks have no other incoming edges. The following block retains two predecessors and rejects PHIs, so there is no edge to rename there. Every surviving block keeps its predecessor count, which makes the saved counts usable when the pass extends a chain. A later branch with a different comparison ends that chain.

The real Rust helper passed 2,040 synthetic CFGs with 2–9 successive guard diamonds, all placements of boundaries between distinct guards, and 1–4 stores per arm. Of those, 2,008 changed and 32 remained identical. For all 78,720 assignments of the symbolic comparison results, the sequence of executed instruction IDs matched. All instruction records stayed identical and a second pass left every graph unchanged. Another 25 mutations were rejected, including a different SSA comparison, reversed edges, early returns, added incoming edges, PHIs, a cycle, wrong calls, intervening arithmetic and an intervening store. The negative fixtures include intentionally malformed IR. The tests inspect compiler data structures directly and do not submit shaders.

**Scope and risks.** The helper runs after optimization with NEW enabled on triangle meshes with 128 threads, 128 maximum vertices and 128 maximum primitives. The code does not limit this to guest Wave64, fixed counts or city shaders. It changes the cache key and scans a growing list of stores repeatedly when a chain is long. It relies on ordinary defined SSA values. Passing these tests cannot certify the handling of an undefined comparison, performance of the Windows compiler, all input shaders or device stability.

## Primitive joins

I found no concrete control-flow failure for the current callers. The single-exit, acyclic, fully reachable graph check and the unbranched path from the writer to a mandatory join ensure each bypass lacks the dynamic write. The packed PHI at each intermediate join forwards the previously selected value exactly on the chain edge, and zero otherwise. The bypass-only patch requires one join and an unconditional alternative predecessor, so the sunk clear runs only on skipped paths. The diamond requires two direct single-entry arms and a PHI-free target. Its integer source must dominate the head because the writer has only that predecessor and the only writer instructions are the checked integer sequence. It preserves rejection by masking before unpacking.

The packed transformation implicitly depends on the six unpack SSA values being private. The current `emit_indices` creates them solely for the adjacent `emitIndices` call and does not expose them. A later use before the mandatory join would break dominance after moving those definitions. If this becomes a general pass, explicitly reject additional uses, including PHI inputs and terminators. Similarly, keep the current one-slot-per-thread constraint and the fixed count restriction. The packed arm can extend live ranges and run more operations on sparse paths. The integer diamond also speculates integer work. No memory load is speculated.

## Additional AMD compiler checks

These are synthetic DXC → SPIR-V → Mesa RADV 25.0.7 null-pipeline analogues. No GPU dispatch occurs. No BUNT DXIL is consumed by this compiler probe.

* **Grouping.** The mesh has one position and six generic float4 rows, all six consumed by the linked pixel shader. Starting from a single DXC body, the generator puts all common value and pointer computations before both alternatives. It creates seven branches using the same condition, or one branch containing the same seven stores in order. SPIR-V tools validated both variants with ordinary and DontFlatten selection controls. All six target/control pairs produced byte-identical mesh and pixel machine code. Instruction counts were 167/109/114 with ordinary control and 152/109/114 with DontFlatten on Navi21/Navi31/GFX1201 respectively. Relative to its own control, grouping saved zero instructions in every case. See `exports.txt`.
* **Primitive writes.** The original compiler analogue uses 9-bit fields and rejection mask 0x98060180, corresponding to JAXE_MESH_EDGE_FLAGS=1. I reproduced its disassembly digests and repeated it with the default 10-bit fields and mask 0xb80e0380, then with an alternate input expression. All 36 mesh/pixel pipelines compiled. The bypass clear matched baseline bytes, packed saved 2 static machine instructions, and diamond saved 3/2/2 on Navi21/Navi31/GFX1201. Register counts and branch counts were unchanged within a target and test. See `default.txt` and `mixed.txt`.

Confidence is high for the finite test results and low for any projected Windows savings. First verify real activation, pipeline creation, ISA and registers. Keep variants separate with independent caches. Require equivalent color, depth, motion and geometry and controlled repeated device timings above noise before promotion. Roll back to untouched #64 and its cache.

## Reproduce

Run in a fresh external Linux directory with Git, Rust and cached dependencies, cc, C++17, Vulkan headers/loader, Mesa RADV null support, DXC, SPIR-V tools and Python 3 with assertions enabled. Use absolute paths without spaces. Set BASE to #64, GROUP to the supplied group.patch, COMPILER to the rejoin kit's compiler directory, and ICD to the Radeon Vulkan manifest. The Rust script copies two crates into a temporary workspace. Cargo trims the workspace lockfile offline. Run these from the directory containing this review.

```sh
set -eu
out=$(mktemp -d)
bash run.sh "$BASE" "$GROUP" "$out/rust"
bash check-compiler.sh "$COMPILER" "$ICD" "$out/indices"
cmp default.txt "$out/indices/default/trial.log"
cmp mixed.txt "$out/indices/mixed/trial.log"
python3 -B check-exports.py "$COMPILER" "$ICD" "$out/guards" > "$out/exports.txt"
cmp exports.txt "$out/exports.txt"
```

Compiler results and DXC disassembly patterns are version-dependent. A changed toolchain may require reinspection. The source helpers reject unexpected shapes rather than silently counting a different shader.
