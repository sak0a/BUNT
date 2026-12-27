# Fixed Wave64 mesh exports

The baseline computes a cull bit, compares three decoded indices with the vertex limit and selects zero separately for each corner. For a power-of-two limit a single forbidden-bit test works on the packed word. A single select then supplies all three indices. The effective limit is the smaller of the vertex capacity and number of vertex-writing lanes. Bit 30 is ignored, bit 31 always culls, and the edge policy determines whether the top bit of each field is part of the index.

This experiment only changes native guest Wave64 fixed counts. It leaves the pre-clear, order, guards, output counts, barriers and slot ownership alone. Static literals, non-power-of-two limits, exact mode (including fallback), probes and the private compute relay keep the original path. Guest wave width describes the translated program. It does not impose a physical wave size on the host.

## Reproduce the synthetic comparison

Use Linux with a C compiler, Python 3.10+, Rust/Cargo (tested with 1.98.1), DXC and dxv (1.10.2611.19) on PATH and Cargo dependencies available offline. Start in the candidate checkout. Use fresh scratch paths without spaces. The script copies two crates into each scratch workspace, adds synthetic guest programs in test code only and links aborting stubs for Windows-only loader functions. It validates outputs externally. No game files or GPU are needed.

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

## Thread ID and primitive order experiments

The stacked branch keeps the packed test above at B. Run the single-change matrix from B only. From D run the four-way test below. No special environment switches are needed beyond the Linux prerequisites above.

| Step | Revision | New behavior |
|---|---|---|
| A | `703aff4925589195a9a1145e29b9709be2002028` | Original translator |
| B | `cd79d5d80627b0d8b839c181e5dfc46fb5c93786` | Packed fixed rejection |
| C | `4f3903d0342116a52ec7e623fcd017f19778426f` | Recover the mesh thread ID for both count modes |
| D | `8cf5f9625ad26b47dfaeebf82ccefa134309f11d` | Remove a redundant fixed clear only where safe |

Later test-only commits leave the D translator unchanged.

```bash
set -e
tmp=$(mktemp -d)
git worktree add --detach "$tmp/A" 703aff4925589195a9a1145e29b9709be2002028
git worktree add --detach "$tmp/B" cd79d5d80627b0d8b839c181e5dfc46fb5c93786
git worktree add --detach "$tmp/C" 4f3903d0342116a52ec7e623fcd017f19778426f
python3 -B reports/wave64/ladder.py "$tmp/A" "$tmp/B" "$tmp/C" "$PWD" "$tmp/matrix"
python3 -B reports/wave64/order.py "$tmp/C" "$PWD" "$tmp/order" --offline
python3 -B reports/wave64/pixel/test_pixel_reads.py
```

The instrumented scratch copy deliberately adds a test module. Use a separate, unchanged source tree for the full crate tests and cache-key checks. The ladder records all 2,976 rows in `ladder.csv`. The order test separately checks 96 pairs, including preceding live triangles in an earlier block or the same block, and reversal of a high-bit-set source into a legal triangle. Only six eligible fixed Wave64 pairs lose an index call. Every output in the order test passes dxv.

### Why these transformations are narrow

In a native Wave64 mesh the guest lane is `flat & 63`. With all-one masks the two bit counts are `min(lane, 32)` and `max(lane - 32, 0)`, plus the seed. Only the exact result of a zero-seeded low count is recognized for the lane shortcut. OR with the matching shifted merged wave information recovers `flat`. The identities follow emitted values, so an intervening write or conditional select loses a match. This does not assign a physical host wave width. The mesh relay and probe retain their own paths.

Each fixed slot starts with three zero indices. A later zero is removable only when no other guest primitive writer can reach it. This includes both branch successors and loop backedges. Same-block peers and unknown successors conservatively veto removal. A literal or a bit reversal of a literal must prove a zero or cull. Dynamic selects retain their actual payload. Exact counts retain the original clearing behavior. The search costs up to a graph walk per eligible constant export at translation time.

### What the offline comparison showed

| Fixed Wave64, 128 threads, mask 16712191 | A | B | C | D |
|---|---:|---:|---:|---:|
| Conditional triangle | 50 | 43 | 38 | 34 |
| Earlier literal cull | 49 | 42 | 37 | 32 |
| Dynamic triangle | 44 | 37 | 32 | 32 |
| Non-power-of-two bound | 46 | 46 | 41 | 41 |

All 1,920 guest Wave64 pairs had fewer static entry instructions on D. All fixtures reconstruct the thread ID by design. Of those containers 1,840 shrank, 60 retained their size and 20 exact-mode controls grew by four bytes. All 1,056 guest Wave32 controls were byte-identical. The suite retained existing barriers and shared-memory sizes. A shorter listing does not establish a hardware gain. A clear inside a single-lane branch may save only one invocation per group.

The synthetic first-lane test depends on host wave layout. Simulating width 32 on the unpinned 128-thread case produces a different Z from guest Wave64 in 64 lanes in both A and D. Inspect actual host wave operations before promotion. The static [pixel survey](pixel/README.md) can separately screen the unchanged pixel controls for redundant reads. It changes no shader code.
