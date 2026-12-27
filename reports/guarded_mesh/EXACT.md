# Exact mesh counts and shifted guest leaders

Compare against [#60](https://github.com/sak0a/BUNT/pull/60) at `ee78f251fa5d9321ff837451a46a9fa2f976cc9a`. This prototype recovers 16 of 30 width exclusions in ordinary exact mode and removes the private exchange for the mixed-read fixture. It changes no launcher switch. Existing AMD launch paths can request Wave32, so the fixed-mode optimization can already be active. **Hold for real shader, driver and visual testing.**

## What changed

* Under restored full execution, suppose the first guest lane's value is `x & m` for every lane's own value `x`. For an unsigned logical shift by constant `k < 32`, the new mask is `m >> k`. Apply that identity to the exact SSA producer of each read. For example, the two values `(flat | 3) >> 1` and `(flat | 7) >> 1` have different masks. In the wave starting at 32 they must give 17 and 19. Existing partial-execution, instruction-form and liveness checks still apply.
* The existing masked allocation proof verifies a single sender, one group-uniform root request and canonical export masks. For the new shifted results with no remaining exchange, exact mode reuses the direct count prologue. Clamp both 12-bit fields to group size, set primitive count to zero when vertex count is zero, and retain position bounds on every corner. This also works when guest storage fills the 28 KiB limit. Keep the guest store and its barrier in that full-storage case. Fixed and guarded fallbacks keep the previous admission limit to avoid exposing previously blocked draws without exact corner bounds.
* An ordinary, non-atomic guest write indexed by the local lane can overlap between waves. Remove it only when the closed three-block matcher proves the exact store site and no guest reads, other memory operations or remaining exchange. Remove the now-unused storage and synchronization. A reader, offset change or unsupported side effect defeats this proof.
* For ordinals `(wave << s) | lane` with `s = 5, 6, 7`, count the occupied part of every run below threshold `t` as `32 * (t >> s) + min(t & ((1 << s) - 1), 32)`. Convert the threshold before intersecting it with the requested count. The new stride 128 relies on BUNT's existing synthesis of merged wave information. Confirm bits 17–23 in real guest inputs. For a flat ordinal, a vertex threshold of `word & 0x80000000` is unsigned. The high bit enables all or no writers independently of the low request field.
* When there is exactly one guest wave, local lane zero selects a unique sender. Keep multi-wave sender inference restricted to the existing diagnostic mode. The final WaveSize checks are unchanged.

## Exclusions in ordinary exact mode

The counts below refer to the same 186 position-complete synthetic meshes as #60. Two compute controls and three deliberately incomplete position outputs are separate.

| #60 exclusion | Newly accepted | Still blocked | Decision |
|---|---:|---:|---|
| `pair_unproved`, `two_exchange` | 6 | 0 | Separate masks and direct allocation |
| `aliased_store` | 3 | 0 | Proved write-only guest storage |
| `high_shift`, `other_mask` | 6 | 0 | Bound allocation to the actual prefix |
| `multi_writer` | 1 | 2 | Only the 32-thread group has one sender |
| `no_writer`, `branch_nz` | 0 | 6 | Missing sender or request reached under empty EXEC |
| `late` | 0 | 3 | `flat > V` and `flat < min(V, threads)` cannot both hold |
| `uninit_index` | 0 | 3 | No guest definition for the primitive index register |

A real repeated allocation across waves needs evidence of guest ordering and duplicate semantics. In `branch_nz` a 32-thread group can skip the request altogether even though the old per-lane translation emits 31 stores. Inferring from the final masks can invent geometry. In `late` with word `0x1003` a triangle can reference three unwritten positions. Zero-filling a missing index can hide a triangle. Keep these cases excluded. A validator pass alone cannot decide the intended guest behavior.

## Results in Linux cloud scratch

At each of masks `16716287`, unset and `0`, ordinary exact with the request enabled improved from 156 to **172 of 186** accepted. Fixed and guarded remained at 174. Diagnostic recovery rose from 165 to 180 and stays out of gameplay. Of 4,584 configuration pairs, 4,419 matched byte for byte including all 2,292 unrequested and every configuration of the remaining 14 exclusions. Of the 165 changed pairs, 93 cleared a width diagnostic and 72 replaced a previously valid exchange. Configurations repeat shaders.

| Mixed read, 64 threads | #60 static DXIL | Candidate | Group barriers |
|---|---:|---:|---:|
| Fixed or guarded, 16716287 | 38 | 32 | 1 → 0 |
| Fixed or guarded, unset | 49 | 43 | 1 → 0 |
| Fixed or guarded, 0 | 79 | 70 | 1 → 0 |
| Exact, 16716287 | 75 | 33 | 2 → 0 |
| Exact, unset | 84 | 35 | 3 → 0 |
| Exact, 0 | 107 | 72 | 3 → 0 |

Counts use the printed DXIL entry body including terminators. Of the changed listings, 153 shrank. The other twelve are `pair_unproved` at masks 16716287 and 0, where a bounded exact allocation costs two more instructions than the rejected fixed fallback. Six containers grew. No measured GPU-time, CPU-time, frame-rate, memory or image result is available.

The model checked 240 leader listings, 3,360 groups and 286,720 lanes at each mask. The primary mask also checked 57 prefix cases over 150,528 lanes and rejected 572 injected leader faults. Independent checks of emitted DXIL covered 21 count listings with arbitrary root words, 18 write-only storage cases, and 234 supplemental comparisons including live guest reads, two unproved leaders and nondegenerate triangles. The fixtures and models do not establish real workload coverage.

## Reproduce

Use a clean Linux checkout, Rust 2024 with cached dependencies, Python 3.10+, a C compiler, libz3 and Microsoft's DXC and dxv on PATH. The runs used Rust 1.98.1 and libdxcompiler 1.10.2611.19. Use external scratch without spaces.

```sh
t=$(mktemp -d)
git worktree add --detach "$t/parent" ee78f251fa5d9321ff837451a46a9fa2f976cc9a
for m in 16716287 unset 0; do
  python3 -B reports/guarded_mesh/wavecheck.py "$t/parent" "$t/output-$m" --mask "$m" || exit 1
done
```

Run the private shader corpus and real pipeline creation at the actual launcher settings first. Block any mode with a required shader rejection. Check color, depth, shadows, winding, edges, empty counts, motion, and the 31/32, 63/64 and 95/96 boundaries. Score only equivalent visible output after confirming affected draws in the city. Separate cold preparation and warm timing. Compare matched ABBA blocks, quiet controls, frame tails, memory and device health. Restore #60 and its separate matching cache on regression.
