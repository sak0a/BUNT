# Wave64 joined primitive export experiments

Three independent scratch patches based on BUNT #64 at `0e05f5872ae26daaf54e76509b9ea7339f777eec`. Each one changes the native mesh emitter in a separate experimental build. No cache switch or production default is included. Keep the arms separate. Only synthetic GFX10 input was used.

## Recommendation

Measure actual eligibility and compare native machine code for the packed arm first, then the integer diamond. Use `edge.patch` as a control. It keeps the dynamic work under the original guard. Instead of clearing every primitive before drawing, it moves the zero call into the bypass. The ordinary and skipped paths then each write the output once. This keeps two static DXIL call sites but removes all duplicate logical writes without introducing new arithmetic or speculative loads.

Try `diamond.patch` separately if the hot programs have a tiny integer-only branch and mostly full groups. When a sole branch leads directly to the private reject/unpack sequence or to an empty bypass, the patch masks the already available source word with zero and removes the branch. It rejects any extra instruction in the writer, including loads. The direct join and both arms must be free of PHIs. This variant executes rejection and unpack even on bypass lanes.

The broader `packed.patch` is the strongest candidate for follow-up. Move only the private unpack and output to the first mandatory join. Merge one 32-bit packed word at each join, with zero on alternate predecessors. The previous three-component approach would carry three independent index values. No existing source load or reject test is moved. One PHI survives on these fixtures. This option performs extra unpack work on inactive lanes and extends the packed value's lifetime.

## Proof boundaries

All three require a guest Jump, native Wave64, fixed counts, 128 threads, 128 vertices, 128 primitives, no probe or relay, no paired-lane rewrite or open divergent region, and a dynamic packed writer. The completed graph must have exactly the entry zero call and that writer for the same SSA thread slot. The helper requires a fully connected acyclic graph of at most 512 blocks, no duplicate conditional edges and one exit. It follows at most eight unconditional edges out of the writer, across at most two joins, checking all paths from entry for convergence by reverse topological propagation. These limits are deliberately conservative.

Because the writer chain cannot branch or loop, every alternate predecessor reaching it bypasses the writer. Thus zero is the previous final primitive on that path. The edge variant requires one join with only two predecessors and an unconditional bypass edge. The diamond variant also requires a private integer-only writer and an empty conditional bypass from the same head, with one predecessor per arm. The packed variant preserves the guard and accepts a wider range of bypasses. The old preclear is only removed after all guards succeed. No primitive or vertex count is reduced and no pixel savings are assumed.

## Offline results

Each A/B pair covers 84 synthetic binaries per side, including both edge-mask settings for fixed counts and one for exact. DXV accepted all 168 binaries per comparison. Six changed per variant, namely dynamic, city and select, each under both edge settings. The other 78 were byte-identical. Controls include Wave32, 64-thread groups, exact counts, a live prior writer, an early return, an End terminator and a reduced vertex limit.

Each comparison matched 129,024 paired lanes (6 fixtures × 14 vertex/primitive count combinations × 12 payloads × 128 lanes) against both the baseline and explicit expected counts, position values, final triangle, and per-group write totals. The payloads include invalid corners, cull bits and edge flags. The separate Rust harness runs the literal graph helper from each patch inside a small model. It enumerates 234,256 five-node graphs per arm, fixing entry at 0, writer at 1, return at 4 and enumerating unordered conditional target pairs including identical targets. It checks all 16 branch assignments per accepted graph and adds an extra writer in each block. See graph-results.log. This is bounded evidence, not a proof over all modules.

| Synthetic city, 128 vertices | DXIL instructions | Static index calls | Logical calls | Steps at p=0 | p=64 | p=128 |
|---|---:|---:|---:|---:|---:|---:|
| #64 | 33 | 2 | 128+p | 3200 | 3648 | 4096 |
| Bypass clear | 33 | 2 | 128 | 3200 | 3584 | 3968 |
| Packed join | 33 | 1 | 128 | 3712 | 3904 | 4096 |
| Integer diamond | 30 | 1 | 128 | 3840 | 3840 | 3840 |

Here p is the number of lanes executing the dynamic export, including lanes rejected to zero. One interpreter step is a single lane visiting one DXIL statement, including branch, PHI or return. The synthetic city fixture takes 3200+7p steps in #64, 3200+6p with the bypass clear, 3712+3p for the packed arm, and 3840 for the diamond. Diamond falls below #64 at 92 active lanes, and below bypass clear at 107. These are arithmetic crossovers in a scalar listing model. Warp issue, register allocation, predication, export coalescing and hardware scheduling can substantially change the ranking. The selected payload fixture goes from 35 to 32 static instructions in the diamond and retains 35 in the other two. Further details are in costs.log and the per-arm results logs.

## Reproduce

Use a fresh external copy of this folder outside BUNT, with a path free of spaces. Linux requires Python 3.10+, C compiler, patch, Rust/Cargo with cached #64 dependencies, dxc and dxv. Configure PATH and the DXC library directory. Run

    python3 -B replay.py /absolute/path/to/BUNT-at-0e05f587

The script copies just the shader/tracy crates, includes an isolated Rust fixture, links the same abort stubs as the existing Linux wave64 harness, invokes the actual translator, validates outputs, restores source files before each arm, and compares all reports. The dedicated payload is generated, never drawn from a game capture. The first six changed binaries are not evidence that any particular city shader qualifies.

## Separate AMD compiler screen

The compiler directory uses hand-written HLSL analogues with a varying packed word, an active-lane threshold, a 128-vertex reject mask and the same three structures. DXC compiled to SPIR-V, then Mesa RADV compiled linked mesh and pixel pipelines in null mode. This screen does not consume any BUNT DXIL. Each target produced one static primitive export per variant, identical pixel code across arms, unchanged VGPRs, LDS and scratch, and the same backend branch counts. Compiler instruction counts follow.

| RADV target | Baseline | Bypass clear | Packed | Diamond |
|---|---:|---:|---:|---:|
| Navi21 | 146 | 146 | 144 | 143 |
| Navi31 | 95 | 95 | 93 | 93 |
| GFX1201 | 99 | 99 | 97 | 97 |

Every bypass-clear mesh matched baseline machine bytes exactly. This argues against prioritizing a reduction in logical calls by itself. The packed and diamond analogues saved a few machine instructions. The diamond retained one extra conditional mask relative to packed. Confirm applicability on the native driver before crediting savings.

For the optional screen use a fresh copy of the compiler folder, a C++17 compiler, Vulkan headers and loader, Mesa RADV with null targets and disassembly, DXC, spirv-val and spirv-dis. The parser is adapted from BUNT 861ba6e8 reports/city/mesh/compiler and compile.cpp from the sibling pixel harness. No command buffer is submitted.

    cd compiler
    bash build.sh
    python3 -B compare.py /path/to/radeon_icd.json > trial.log
    cmp summary.log trial.log
    cmp observed.json stats.json

Compiler output depends on toolchain versions. Each disassembly digest covers the exact reported code size. The checker verifies primitive output slots, expected zero stores, branch and PHI structure, and the pixel binary. A compiler-only result cannot establish equivalence of physical rendering.

## Hardware gate

First establish the counts of actual qualifying hashes, PSOs, dispatches and active lanes in authorized local traces. Measure only after the standalone #64 comparison. Use separate build/cache identities, warmed randomized or ABBA repetitions, dense and sparse scenes, actual device ISA/register counts, indexed geometry timing and whole-frame GPU/CPU timing. Confirm frame color, depth, motion and geometry parity and no validator or device failures. Reject regressions and noise-level gains. Return to untouched #64 and its cache to roll back. No hardware time or FPS claim is made.
