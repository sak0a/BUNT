# Wave64 mesh translation

## Current candidate G

Use the packed-only revision B as the control for this branch. G combines redundant-clear removal with direct recognition of the scalar operation sequence observed in all 32 sampled city meshes. D and F are intermediate experiments. E is a separate, inactive experiment.

The guest extracts four bits at offset 24 from the merged wave information, shifts the result left by six, then adds a lane number built with full low and high masks and a zero initial seed. The source of merged information in this translator is `(flat >> 6) << 24`. With at most 128 threads the wave number is 0 or 1. Any nonempty unsigned field beginning at bit 24 contains that number. The matching packed operation returns `((flat >> 6) << 6) + (flat & 63)`, exactly the flattened thread ID.

G tracks the *original* emitted values of the extraction and the two counts. Rewriting the final add requires their exact operand identities and shift six. Other users of the count and extraction keep the original code. An intervening conditional write produces a new select and blocks the identity match. The scalar extraction can appear between the two count operations. No instruction assumes a chosen physical host wave width.

From G, with the Linux prerequisites below, run the scalar and ordering checks in fresh scratch.

```bash
set -e
trial=$(mktemp -d)
git worktree add --detach "$trial/B" cd79d5d80627b0d8b839c181e5dfc46fb5c93786
python3 -B reports/wave64/matrix.py "$trial/B" "$trial/field" --scalar
python3 -B reports/wave64/order.py "$trial/B" "$PWD" "$trial/order" --offline
python3 -B reports/wave64/pixel/test_pixel_reads.py
```

The scalar matrix uses a four-bit field and deliberately separates the two count instructions. The order test retains the older vector pattern as a negative control for the scalar fold. The historical A/B and A/B/C/D tests below must use their pinned checkouts.

### Why the original forecast changed

In the first synthetic fixture C folded a vector shift and OR. Replaying a private historical subset showed all 32 meshes used the scalar extract and shifted addition instead. C changed the bytes but left the executable instruction listings unchanged. The separate one-write proposal required an end block where real shaders jumped to a join. It was inactive. Removing the initial clear without proving what happens on bypass paths can expose stale geometry.

Keep promotion blocked on matched runtime checks. Changing even a few instructions can change the physical wave layout selected by the driver. Cross-lane values need independent review, especially when first-lane reads consume nonuniform inputs. Standard pipeline creation does not exercise every original state or execute the shader.

### Offline evidence for G

| Check | Result | Interpretation |
|---|---|---|
| B → G scalar fixture | 1,920 changed Wave64 and 1,056 unchanged Wave32 | All Wave64 inputs deliberately reconstruct a flat ID. All changed programs passed dxv and had fewer static instructions. |
| B → G older vector fixture | 144 changed out of 2,976 | Only the fixed redundant-clear cases changed. The unrelated arithmetic did not change. |
| Independent operand checks | 22 variants across four settings and both count modes | 236,544 modeled lanes including biased counts, partial masks, modified operands and divergent writes. |
| Private historical subset | 32 of 32 city meshes changed vs main | 16 saved 16 static instructions, 16 saved 18. All retained two index sites and zero group barriers. |
| Device-side offline checks | 71 SDK validations, 49 standard pipeline creation tests passed | 39 byte-identical pixel controls. No game execution or original full-state replay. |
| Matched pixel inputs | 2,026 ordinary plus 1,281 alternate raw reads | Zero matches under the conservative same-block [pixel read screen](pixel/README.md). |

The replay used the matched fixed-count profile with heap-first-lane disabled and effective mask 16712191. The total static mesh DXIL count fell from 72,036 to 71,492. The broader scalar version F and the narrower G have identical executable listings for those 32 programs. G restores the original prefix-count computation when the full identity is absent. This trades the earlier vector-OR optimization for fewer changes to unrelated shaders. The two most expensive pairs retain thread-dependent first-lane producers. Across the set, 49 first-lane sites remain in 30 meshes. The 49 pipeline checks cover 25 ordinary pairs, 16 alternate pairs and eight with a stub pixel stage. They cannot establish actual game-state acceptance, visual equivalence or a reduction in GPU time.

The first packed change, the direct identity fold, and removal of the repeated clear are enabled on this experiment branch. Changing translator source invalidates the translation cache globally. Roll back with the original build and its own cache. Keep this branch isolated.

## Packed-only experiment B

The baseline computes a cull bit, compares three decoded indices with the vertex limit and selects zero separately for each corner. For a power-of-two limit a single forbidden-bit test works on the packed word. A single select then supplies all three indices. The effective limit is the smaller of the vertex capacity and number of vertex-writing lanes. Bit 30 is ignored, bit 31 always culls, and the edge policy determines whether the top bit of each field is part of the index.

This experiment only changes native guest Wave64 fixed counts. It leaves the pre-clear, order, guards, output counts, barriers and slot ownership alone. Static literals, non-power-of-two limits, exact mode (including fallback), probes and the private compute relay keep the original path. Guest wave width describes the translated program. It does not impose a physical wave size on the host.

### Reproduce A versus B from the B checkout

Use Linux with a C compiler, Python 3.10+, Rust/Cargo (tested with 1.98.1), DXC and dxv (1.10.2611.19) on PATH and Cargo dependencies available offline. Start in the B checkout at <code>cd79d5d</code>. Use fresh scratch paths without spaces. The script copies two crates into each scratch workspace, adds synthetic guest programs in test code only and links aborting stubs for Windows-only loader functions. It validates outputs externally. No game files or GPU are needed.

```sh
scratch=$(mktemp -d)
git worktree add --detach "$scratch/base" 703aff4925589195a9a1145e29b9709be2002028
python3 -B reports/wave64/matrix.py "$scratch/base" "$scratch/results"
```

An empty Cargo cache can be primed first with `python3 -B reports/wave64/run.py "$scratch/base" "$scratch/prime"`. Run the matrix against the packed-only commit. It writes `changes.csv` and keeps all inputs and outputs in scratch. The counts are non-comment lines in the DXIL entry body, including terminators. They are static compiler diagnostics.

| Synthetic fixed guest Wave64, 128 threads, effective mask 16712191 | Baseline | Packed |
|---|---:|---:|
| Dynamic triangle | 44 | 37 |
| Earlier literal cull then dynamic triangle | 49 | 42 |
| Reversed-bit cull and later conditional triangle | 50 | 43 |
| Index word supplied through shared memory | 49 | 42 |

The matrix checks program widths, 32/64/128 threads, both edge policies, two count modes, width request present/absent and four optimization settings. 288 of 2,976 pairs changed, all smaller. The other 2,688 were byte-identical. Every changed output passed dxv. There is a pre-existing validation error on the explicit Wave32 guest width controls. The harness requires that specific diagnostic in both arms. Never use these controls as a runnable profile.

## Promotion criteria

Keep separate cache roots. The translation source key changes globally. Budget for cold retranslation, warm each arm separately and verify identical inputs, effective flags, resolution and route. Establish activation and PSO acceptance on the target shaders before timing. Require matching primitive counts, ordered geometry, depth, motion and color at the same camera. Compare two warmed ABBA blocks on dense and quiet routes, interleaving a repeated baseline to estimate noise. Measure whole-frame GPU and CPU time, tails, affected draw timings and submission stalls separately. Reject device loss, visual differences, new diagnostics, tail regressions or a whole-frame improvement below noise. A working promotion threshold is 0.1 ms/frame beyond the repeatability band in both blocks. A shorter shader can still be throughput-neutral. Roll back using the baseline executable and its own cache.

## Archived A/B/C/D comparison

Run the four-way test with the historical translator D as the final source argument. Run the commands from the current checkout. No special environment switches are needed beyond the Linux prerequisites above.

| Step | Revision | New behavior |
|---|---|---|
| A | `703aff4925589195a9a1145e29b9709be2002028` | Original translator |
| B | `cd79d5d80627b0d8b839c181e5dfc46fb5c93786` | Packed fixed rejection |
| C | `4f3903d0342116a52ec7e623fcd017f19778426f` | Recover the mesh thread ID for both count modes |
| D | `8cf5f9625ad26b47dfaeebf82ccefa134309f11d` | Remove a redundant fixed clear only where safe |

Revisions through 2ab46cc keep D unchanged. Revision 7dc33ff adds the scalar path (F). Revision cda6947 removes the broad count rewrite and vector pattern (G).

```bash
set -e
tmp=$(mktemp -d)
git worktree add --detach "$tmp/A" 703aff4925589195a9a1145e29b9709be2002028
git worktree add --detach "$tmp/B" cd79d5d80627b0d8b839c181e5dfc46fb5c93786
git worktree add --detach "$tmp/C" 4f3903d0342116a52ec7e623fcd017f19778426f
git worktree add --detach "$tmp/D" 8cf5f9625ad26b47dfaeebf82ccefa134309f11d
python3 -B reports/wave64/ladder.py "$tmp/A" "$tmp/B" "$tmp/C" "$tmp/D" "$tmp/matrix"
python3 -B reports/wave64/order.py "$tmp/C" "$tmp/D" "$tmp/order" --offline
python3 -B reports/wave64/pixel/test_pixel_reads.py
```

The instrumented scratch copy deliberately adds a test module. Use a separate, unchanged source tree for the full crate tests and cache-key checks. The ladder records all 2,976 rows in `ladder.csv`. The order test separately checks 96 pairs, including preceding live triangles in an earlier block or the same block, and reversal of a high-bit-set source into a legal triangle. Only six eligible fixed Wave64 pairs lose an index call. Every output in the order test passes dxv.

### Scope of the earlier D experiments

In a native Wave64 mesh the guest lane is `flat & 63`. With all-one masks the two bit counts are `min(lane, 32)` and `max(lane - 32, 0)`, plus the seed. C and D recognize only the exact result of a zero-seeded low count for the lane shortcut. OR with the matching shifted merged wave information recovers `flat`. The identities follow emitted values, so an intervening write or conditional select loses a match. This does not assign a physical host wave width. The mesh relay and probe retain their own paths.

Each fixed slot starts with three zero indices. A later zero is removable only when no other guest primitive writer can reach it. This includes both branch successors and loop backedges. Same-block peers and unknown successors conservatively veto removal. A literal or a bit reversal of a literal must prove a zero or cull. Dynamic selects retain their actual payload. Exact counts retain the original clearing behavior. The search costs up to a graph walk per eligible constant export at translation time.

### Archived vector fixture results

| Fixed Wave64, 128 threads, mask 16712191 | A | B | C | D |
|---|---:|---:|---:|---:|
| Conditional triangle | 50 | 43 | 38 | 34 |
| Earlier literal cull | 49 | 42 | 37 | 32 |
| Dynamic triangle | 44 | 37 | 32 | 32 |
| Non-power-of-two bound | 46 | 46 | 41 | 41 |

All 1,920 guest Wave64 pairs had fewer static entry instructions on D. All fixtures reconstruct the thread ID by design. Of those containers 1,840 shrank, 60 retained their size and 20 exact-mode controls grew by four bytes. All 1,056 guest Wave32 controls were byte-identical. The suite retained existing barriers and shared-memory sizes. A shorter listing does not establish a hardware gain. A clear inside a single-lane branch may save only one invocation per group.

The synthetic first-lane test depends on host wave layout. Simulating width 32 on the unpinned 128-thread case produces a different Z from guest Wave64 in 64 lanes in both A and D. Inspect actual host wave operations before promotion. The static [pixel survey](pixel/README.md) can separately screen the unchanged pixel controls for redundant reads. It changes no shader code.
