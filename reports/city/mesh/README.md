# One final triangle-index write per lane

This Linux experiment tests whether a native mesh shader can avoid writing a primitive's indices twice. In the 128-lane straight-line fixture the emitted DXIL goes from 256 logical `emitIndices` calls per group to 128. With a guest EXEC mask that enables only the first 32 lanes, it goes from 160 to 128. The output reservation stays at 128 primitives. Neither number measures device traffic or frame time.

The baseline is BUNT `703aff4925589195a9a1145e29b9709be2002028`. This directory has no connection to the runtime, pipeline cache or shader cache. [run.py](run.py) copies two crates into a new scratch workspace and attaches a test-only hook after `single_latches` in [shader.rs](../../../crates/jaxe-shader/src/emit/shader.rs). The Linux harness and small GFX10 input are adapted from `reports/frontier/corners` at BUNT `7a10c955b1a3a17fc5a39c17cae9b2e0a0d71ae0`. Neither the packed guard nor output-row pruning is applied.

## Why the clear can move

[lower.rs](../../../crates/jaxe-shader/src/emit/lower.rs) emits a zero-area triangle for every declared slot in `mesh_prologue`. A later `emit_indices` can overwrite that slot after masking each corner, testing the cull bit and checking vertex bounds. Simply deleting the clear would leave an uninitialized triangle for a skipped export or early return.

[merge.rs](merge.rs) walks the final emitter graph in reverse postorder. It requires native one-dimensional triangle groups, 1–128 lanes, matching constant counts in the entry, and exactly as many primitives as lanes. Every write must use the *same SSA value* from the entry's flat thread ID. Its first write must unconditionally assign three zeros in the entry. Thus every lane owns one slot, and no other lane can change it.

For each lane, the entry's clear supplies a defined triple. A local write replaces the triple. A block with no local write inherits its predecessor's triple, using a PHI for each component that differs across a two-way join. By induction over the acyclic graph, the triple at every return is exactly the last one written on the path taken. The pass removes the earlier writes and emits that triple once at each return. It preserves existing predicates, corner arithmetic, vertex stores, counts and branches. It never evaluates a guarded expression on the skipped path.

All refusal checks precede edits. The test excludes exact-count mode and shared memory before calling the pass. The pass also refuses cycles, unreachable or unfinished blocks, repeated edges, joins wider than two, more returns than index sites, globals, nonzero fast-math flags, stores, atomics and calls outside a short allowlist. This subset cannot cover arbitrary game shaders. Unknown effects, barriers, lane remapping and writes beyond the group would need separate proofs.

## Reproduction

Use Linux, a Rust toolchain compatible with the checkout, Cargo's cached dependencies, Python 3.10+ and Linux `dxv` and `dxc` on PATH. From the checkout root run

```sh
python3 -B reports/city/mesh/run.py "$(mktemp -d)/fixture"
```

The runner uses offline Cargo tests and launches new processes for the two edge-flag settings and for the real `JAXE_MESH_COUNTS=exact` switch. [fixture.rs](fixture.rs) constructs a small GFX10 program, from decode through `lower`, with the packed corners supplied by a root constant. Its Linux-only Win32 loader stubs abort if called. [shapes.rs](shapes.rs) injects extra paths equally in both arms. The test consumes a per-case marker and checks the expected pass result, so a skipped hook cannot satisfy the refusal tests.

[check.py](check.py) validates each container with `dxv`, saves `dxc -dumpbin` output next to it in `edges-{0,1}`, and interprets the small instruction subset in those dumps. It checks the binding, annotation, root word, counts, position stores and original index-write sequence against an independent model. For the rewrite, it expects just the last tuple including its slot. Refusals must preserve the full sequence and the exact container bytes. A mutation of an inactive PHI in a separate dump copy checks that a missing zero is observable.

## Observations and limits

Linux Cargo 1.98.1 and libdxcompiler 1.10.2611.19 produced 68 validated DXIL containers. The replay passed 455,680 lane comparisons per edge setting (911,360 total). Across both edge settings, 18 pairs changed and the 16 refused pairs remained byte-identical. All eight straight-line baselines matched the corresponding original containers from the corners harness byte for byte.

The unmodified and rewritten dumps have the following static call sites. The last column counts logical calls executed per 128-lane group, with `k` lanes active at the final conditional export.

| Path | Index sites | New PHIs | Calls per group |
| --- | ---: | ---: | ---: |
| Native straight-line | 2 → 1 | 0 | 256 → 128 |
| Native first wave only | 2 → 1 | 3 | 160 → 128 |
| Synthetic conditional export | 2 → 1 | 3 | 128 + k → 128 |
| Synthetic alternate winding | 3 → 1 | 2 | 256 → 128 |
| Synthetic early return | 2 → 2 | 0 | 128 + k → 128 |
| Synthetic overwrite then conditional export | 3 → 1 | 2 | 256 + k → 128 |

The sweep covers each possible 10-bit field in each position with all four high-flag combinations, random packed words, in-range triples and 256 repeated 8-lane masks. The native straight-line layouts use (max vertices, lanes) of (64,64), (96,128), (128,128) and (192,128). The wave case uses native `v_cmpx` against the wave ID after position output. Other branch shapes are constructed directly in the emitter graph.

Refusals cover an actual backedge, a different slot expression, a missing clear, 96 and 192 primitive slots with 128 lanes, a three-way join, three returns for two writes and exact mode. The exact-mode input lacks an allocation request and checks conservative opt-out even when the emitter uses fixed counts.

The shared-memory gate is checked directly in Rust at 0, 1 and 4096 dwords. An earlier fixture declared LDS but never accessed it. The baseline failed validation due to a PSV mismatch, and adding an unused global also failed. Those invalid fixtures were discarded. No claim about executing an LDS shader follows from the guard test.

This tests the emitter's intended last-write semantics. The fixtures have identical vertex positions, and the interpreter does not model rasterization, compiler scheduling or driver behavior. Hardware may already eliminate redundant exports. The [separate RADV compiler check](compiler/README.md) examines this possibility on analogous synthetic shaders. PHIs can increase live ranges or spills, and masked lanes that never overwrite save no calls.

No title binaries, native device execution, performance measurements or city draw coverage are included. The next gate is to measure eligibility on actual city shaders such as the pairs using `8f690b0f5dbbce02` and `9bfc2a16c35cb95b` in [amd_lod.rs](../../../crates/jaxe-shader/tests/amd_lod.rs). Stop if none qualify. Before considering a runtime change, compare native primitive coverage and winding with nondegenerate geometry and mixed masks, check debug-layer messages, then measure device counters and matched city draws with the original shaders as controls. The runtime and any cache-version changes remain out of scope.
