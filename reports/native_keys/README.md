# Caching clip depth in BUNT's native mesh emitter

An isolated follow-up to [#32](https://github.com/sak0a/BUNT/pull/32), [#34](https://github.com/sak0a/BUNT/pull/34) and [#35](https://github.com/sak0a/BUNT/pull/35) on BUNT 703aff4. This experiment takes synthetic GFX10 mesh programs through the native Rust decoder, structured IR, resource and I/O analysis, lowering and DXIL writer. It can change primitive order within a single thread group. It leaves draw calls, group count, primitive count and vertex positions alone.

**Keep this offline.** The compiler has no proof of draw state, sample behavior or pixel shader purity. No gameplay, GPU timing, field coverage or visual parity claim follows from these tests.

## How to reproduce

Use Linux with a C compiler, Python 3.10+, Rust matching the checkout and the locked dependencies of jaxe-shader and jaxe-tracy already available to Cargo. Put Microsoft's Linux dxc and dxv on PATH with their libraries accessible. Tested with Cargo 1.98.1 and libdxcompiler 1.10.2611.19. Run from the repository root.

```sh
out=$(mktemp -d)
python3 -B reports/native_keys/run.py "$out/proof"
python3 -B reports/native_keys/summary.py "$out/proof"
python3 -B -m unittest discover -s reports/native_keys/reach -v
```

[run.py](run.py) requires a new output directory outside the checkout, without spaces. It copies two crates, reduces the workspace member list, checks the two emitter source hashes and attaches the [Rust pass](../../crates/jaxe-shader/tests/mesh_keys/pass.rs) in the scratch copy. The two test hooks run after single_latches and before bitcode serialization. Leaving those edits in src would change cache identity even inside a test gate. In particular Polaris hashes raw translator sources. No production source, translation rule, launcher setting or stored pipeline changes. Ordinary cargo test does not discover this nested fixture. The Linux object supplies abort-only symbols for the unused Win32 loader. Every emitted file is validated separately by dxv and disassembled by dxc.

Each setting runs in a fresh process. The output contains synthetic DXIL, dumps, hashes, per-program counts and probe results. It never needs a game file. The Rust [fixture](../../crates/jaxe-shader/tests/mesh_keys/fixture.rs) supplies the position-only output signature directly. The unmodified arm uses the same native lowering and writer with the experiment disabled.

## What executes

1. Inspect the final shader before changing any IR. Accept only one returning block with fixed equal thread, vertex and primitive counts of 32, 64 or 128. Require one flat lane owner, the original zero initialization and exactly one final triangle write. Require all four position components once. Refuse existing shared storage, fast flags, exact-count mode, primitive or extra outputs, unknown calls, control flow and memory effects outside the narrow allowlist.
2. Store one key for each vertex in thread-group shared memory. For finite in-frustum positions accept only w in {1, 2, 4, 8} and z/w exactly k/16 for k from 1 through 16. The positive IEEE-754 bits sort as unsigned integers. Subtract the exponent bias for w, bound the result and test the discarded significand bits. Mask the shift count even on invalid lanes. Zero means unknown. Compared with #35 this includes w=8 and excludes zero depth.
3. Pack the three final decoded indices into one word in a separate bank. Repeated or out-of-range indices get a zero word. Keep the unmodified tuple for fallback. The cache uses 8 bytes per lane, 256 to 1,024 bytes per group, with no transfer to the host. There is no reuse between groups or frames.
4. After one unconditional group barrier each lane reads its adjacent partner's word and six cached keys. Require equal nonzero keys at all three corners of each primitive. A shared vertex therefore prevents a swap. Use opposite strict tests by lane parity and reverse both for GREATER. Both lanes either exchange whole triples or leave them alone. Preserve the initial clear and replace only the final index export. Distinct indices can still describe a triangle of zero area.
5. The late arm publishes the key in the epilogue. The early arm publishes immediately after the final position store, before loading the root word used to prepare primitive indices. All original instructions remain in order. This scheduling test was prompted by [qfv's mesh output placement](https://github.com/lewisdoesstuff/qfv/blob/72f5484969f27368f367fdb7564ebb40e36271f6/crates/victory-vk/src/shader/mesh_hoist.rs#L1-L37). Here only the new key computation and store move. Review of [LMB's common-exit checks](https://git.gtahub.st/larp-more-better/larp-more-better/src/commit/8e9044a022072158ce0f7ff0b7ecd2151727cf10/crates/larp-shader/src/emit/bitcode/mesh_fold.rs#L13-L37) and [Jaxe's loop-limit behavior](https://github.com/Dexterzoo/Jaxe/commit/3a4c7ff6600f72afcff6c7cfd377c61fa08faa32) reinforced the one-block restriction. A generated exit can bypass a newly inserted barrier even if the guest had none.

## Evidence and limits

[check.py](check.py) interprets the disassembled straight-line subset and rejects unknown instructions. It compares all four position bit patterns, slot ownership, original clears, exact ordered triples, winding, culls, shared addresses and values against independent arithmetic. Inputs exercise whole-word carries, both corner masks, reversed winding, culls, repeated indices, out-of-range indices, slopes and ties. For each ordering variant the checker also substitutes the same 512 hypothetical positions at the key bitcasts. The exact rational reference accepts 137 and rejects 375. These substitutions are model tests.

[pixels.py](pixels.py) uses four points strictly inside the four sectors of the fixture square. It tests depth and the winning original ordered triple after **every pair**, including slopes, under strict LESS and GREATER with no culling or bias. Each group starts with a clear depth. Controls include reversing a tie, repeated geometry already occluded and different indices at the same projected position. The model omits actual raster precision, derivatives and driver scheduling.

| Edge flags | Depth test | Adjacent pairs | Exchanged | Of which zero area | Exchanges saving a probe write | Writes before | Writes after |
|---|---|---:|---:|---:|---:|---:|---:|
| 0 | LESS | 13,824 | 1,020 | 12 | 49 | 368 | 270 |
| 0 | GREATER | 13,824 | 648 | 24 | 30 | 326 | 266 |
| 1 | LESS | 13,824 | 2,588 | 12 | 91 | 554 | 372 |
| 1 | GREATER | 13,824 | 648 | 24 | 30 | 440 | 380 |

Each row uses the same 369 deliberately constructed mixed-depth group inputs, including invalid primitives. A separate 369 tie inputs per policy keep every slot unchanged. Do not pool policies, schedules or depth directions. One group can contain many exchanges with no change to depth traffic. Nothing here measures real pixel shader work.

### What the compiler added

Eight combinations of two corner policies and four modes produce 264 validated files including repeated controls. Each policy produces 12 rewritten modules per schedule. Short primitive counts and guarded execution account for 40 unchanged candidate comparisons across both schedules and both policies. Exact counts and fast math account for another 88 unchanged comparisons. All refusals are byte-identical to their corresponding unmodified arms.

| 128 lanes, mixed depth, default corner policy | DXIL bytes | Entry instructions | Peak live SSA names | Sum of live names over instruction steps |
|---|---:|---:|---:|---:|
| Unchanged | 2,688 | 57 | 6 | 213 |
| Late key | 3,380 | 163 | 14 | 1,238 |
| Early key | 3,376 | 163 | 13 | 1,119 |

Both directions produce the same static counts here. The runner checks the order of the actual stores relative to the constant-buffer load. It counts instructions in the straight-line disassembly including the return. A backwards walk counts numeric SSA names needed before each instruction, treating each value as one name regardless of type or width. The earlier store shortens lifetimes, but both versions add 106 instructions, two shared stores, seven shared loads and a barrier compared to the unmodified shader. The memory operations and barrier are included in those 106 instructions. The driver may remove or reschedule operations. Only compiled machine code can establish register use, and only measurement can establish a win.

## How many draws could qualify?

The [pass-index reader](reach/README.md) counts observed command records for two full mesh/pixel pairs and keeps alternate water separate. It requires the actual submission index and independently verified frame labels. Timing stretches cannot supply those counts. A command record, a group, an adjacent pair and a sample passing the depth test are different units.

To screen the two mesh IDs from [amd_lod.rs](../../crates/jaxe-shader/tests/amd_lod.rs) without emitting a candidate for either, add `--cache "$PRIVATE_CACHE"` to run.py with a fresh output directory. The optional [observer](../../crates/jaxe-shader/tests/mesh_keys/screen.rs) reads an owned VICPSHD1 file, rejects partial records and records larger than 64 MiB, and compares ordinary and observed DXIL byte for byte. It uses RX 9070 XT model selection, wave limit 64, mesh wave32, native half and mask 16716287 with default counts. This approximates a translation profile only. Missing programs, failed translation and ambiguous finalizations remain unknown. Keep inputs and results private. The private-cache path has only been exercised on empty and synthetic framing controls.

A structural failure excludes that mesh for this version and profile. A structural pass only warrants further measurement. Require the exact bound pixel variant, ordinary D32 depth testing and writes, matching viewport, stable inputs, unblended opaque replacement, no primitive identity use, shader depth output, stencil changes, coverage changes, side effects or ordering dependencies. Reject uncertain clipping, precision and ties. The grid and signature are intentionally restrictive. Ordinary perspective geometry may produce no keys at all.

Before any rollout, measure actual candidates, visible overlap and avoidable sample work in a diagnostic run. Then remove diagnostics and compare ordinary, late and early variants separately with matched caches and the same route. Inspect native ISA, occupancy, LDS traffic, spills, depth and color planes, motion, masks, frame-time tails, stability and device loss. Any visual difference or stability regression stops the trial. A barrier and extra memory operations can make the candidate slower even with fewer depth writes.
