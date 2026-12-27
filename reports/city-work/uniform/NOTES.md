# Typed city broadcast experiment

This kit targets BUNT #64 at `0e05f5872ae26daaf54e76509b9ea7339f777eec`. Use a scratch copy. Both patches are experiments and apply directly to #64. Never stack them. They have no new runtime toggle. Remove the patch or rebuild #64 with its own shader cache for rollback. Keep the existing Windows benchmark isolated.

- **typed-city.patch** is the recommended candidate for further offline validation. It requires a native Wave64 mesh with a matching decoded width, 128 threads, 128 maximum vertices, 128 maximum primitives and triangles. It skips exact requests and exact lowering, relay, probes, lane pairing and emulation.
- **typed.patch** preserves the first experiment. It can affect other native Wave64 mesh sizes and exact counts. The paired matrix covers 128-thread meshes. Keep this arm for research only.

Both require the NEW and FOLD passes. They are scoped to a producer shape, so unrelated meshes matching the same shape may also change. Before testing games, inspect the complete translated pack and classify every changed shader. No title assets or binaries are included.

## Reproduce

Use Python 3, Git, a C compiler, Cargo with the #64 dependencies already cached, dxc and dxv on Linux. Use absolute paths without spaces, outside all repositories, for fresh scratch directories. The scripts use the existing #64 reports/wave64 harness to copy only the needed crates and link the Linux test stub. They never need to launch a game.

```sh
python3 -B matrix.py --city "$SOURCE64" "$SCRATCH/narrow"
python3 -B matrix.py "$SOURCE64" "$SCRATCH/broad"
python3 -B scope.py "$SOURCE64" "$SCRATCH/scope"
python3 -B oracle.py
```

The matrix emits guest Wave32 and Wave64 meshes at 128 threads, fixed and exact counts, and shader masks 16712191, 16716287, 0 and unset. Each process starts without inherited JAXE variables. WaveSize remains unpinned. The body comparator removes one first-lane call, substitutes its input, renumbers SSA values and labels, then requires all remaining instructions and block labels to match. Controls must match as complete DXIL containers.

## Offline evidence

The 192 pairs for each patch all passed dxv. The broad patch changed 12 pairs and left 180 byte-identical. The narrow patch changed six pairs and left 186 byte-identical, including all 96 exact-count pairs. A shared #64 baseline was used. The two high masks gave the same deltas.

| Generated Wave64 shape | Fixed, either patch | Exact, broad only | Exact, narrow |
| --- | --- | --- | --- |
| Packed root word, direct result | 39 → 38 | 75 → 74 | 75 → 75 |
| Packed plus dependent raw SRV read | 70 → 69 | 106 → 105 | 106 → 106 |
| Root-mask branch, low 16-bit phi, dependent raw SRV read | 76 → 75 | 112 → 111 | 112 → 112 |

Numbers count static DXIL entry instructions. Every changed body loses one WaveReadLaneFirst and retains the typed load, its guard, dependent accesses and output logic. No GPU execution time, correctness on actual content, or number of matching city meshes has been measured. Hardware gains may be zero or negative if the driver already folds the operation or loses scalarization. The candidate does not eliminate memory traffic explicitly.

The additional fixed-count scope check covers six Wave64 branch fixtures under mask 16712191. Groups of 32 and 64 threads, and groups of 128 with one maximum changed to 64 or 256, all stayed byte-identical with the narrow patch. All twelve modules passed dxv.

Each candidate also passed the full isolated jaxe-shader library suite with 185 tests passing and eight ignored. To reproduce, start in a fresh copy of the #64 crates-only workspace with the original emit/mod.rs and shaders/replace present. Apply only the chosen patch, compile the #64 reports/wave64/linux.c test stub as linux.o and run the following command.

```sh
RUSTFLAGS="-Clink-arg=$PWD/linux.o" cargo test --offline --locked --config 'profile.dev.package."*".opt-level=0' -p jaxe-shader --lib
```

## Proof boundary

The synthetic source uses a root CB word to choose a heap slot from bits 0–9. Its typed element is `((word >> 6) & 0x1ffff0) + (GroupID.x & 0x1ffffff)`. A masked CB branch can skip the load. The first float component is bitcast to a 32-bit word. In the branch shape the low 16 bits meet the skipped path in a phi and guide a raw SRV load at byte offset `16 * low16 + 12`.

The patch checks both the heap slot and element SSA before optimization. A false non-uniform flag alone is insufficient. A bounded walk accepts constants, known root user-data CB words, group X in the element expression, limited integer operations and preexisting broadcasts whose inputs also prove uniform. It rejects intervening phis or selects, unknown shifts, lane-dependent producers, unexpected handles, UAV declarations or detected writes, and guarded first-lane operations. The later phi is a consumer, never part of the proof. A skipped branch still issues no typed load. The patch changes neither descriptor handling nor control flow directly.

Uniform addresses imply equal values only if the descriptor and resource stay stable for the whole draw and the typed conversion produces identical bits in every active lane. The proof cannot certify concurrent writes through external aliases or the actual descriptor format. Float NaN payload differences could change the low 16 bits and the subsequent address. The integer oracle checks packed arithmetic and skipped-path behavior over 8,192 generated cases with 61,771 modeled active reads. It also demonstrates two failures when bits vary. It cannot certify GPU typed-format behavior.

## Promotion requirements

1. Confirm root layout, resource lifetime, input format, hazards and the actual per-shader pre-optimization paths. Inventory every changed module. A post-optimization listing alone cannot establish that the earlier matcher fires.
2. Validate every changed container. Confirm the only intended instruction change is the missing broadcast. Check per-driver compiled code, scalar versus vector addresses, register pressure and stalls.
3. On a separate authorized hardware session, compare the affected raw-address stream and output bit patterns with a diagnostic build. Include masked-off blocks, split host waves, special FP payloads, and representative city captures. Stop on any difference or instability.
4. Only after parity, measure independent warm-cache ABBA blocks with matched contents, settings and conditions. Check city GPU time, frame tails, memory, hitches and image parity. Keep the candidate isolated if gains do not exceed baseline variance.
