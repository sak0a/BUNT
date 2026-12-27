# Native mesh output coverage and Wave32 leader cost

> Historical comparison. Run these commands at #54 (`8e5a3c0f0d643b8147c1365357b35c7793df059e`). The current [comparison](LEADERS.md) uses that revision as its parent.

**Hold for real shader and device checks.** This experiment builds on [BUNT #53](https://github.com/sak0a/BUNT/pull/53) at `8071dbcfcc8f17db297c3461dcef493fac2ebab2`. It changes no launcher defaults. The existing AMD launch path can already request `JAXE_MESH_WAVE32=1`. That request enables the leader optimization even with fixed counts.

## What passed

The 45 failures in [the prior report](GUEST32.md) are 15 synthetic programs at three thread counts. They have no known mapping to 45 title shaders, draws or milliseconds. With the Wave32 request enabled, the original 84 otherwise-valid fixtures gave the same results at optimization masks 16716287, unset and 0.

| Counts | #53 accepted by dxv | This revision | Outstanding failures in the 84 |
|---|---:|---:|---:|
| Fixed | 84 | 84 | 0 |
| Guarded | 84 | 84 | 0 |
| Exact | 39 | 75 | 9 |
| Exact with experimental sender recovery | — | 84 | 0 |

**Use ordinary `exact` for any subsequent investigation of the bounded path.** Leave `exact-recovery` out of gameplay. It exists to test an explicit inference. When a request is missing, inverted or issued by multiple guest waves, the allocation intended by the guest is uncertain. With 32 threads and word `0x1003`, `no_writer` and `branch_nz` can issue zero requests. The two final export masks still cover three positions and one triangle. Recovery uses those masks. It may invent geometry. Ordinary exact keeps #53's rejection for these nine fixtures. Never ignore a failed validator or skip a draw.

## How the proof works

Only retry a rejected native Wave32 legacy exact allocation with a constant root layout, no guest shared memory, no probe or relay, a known request region and a single reconverged join. Require 32, 64 or 128 threads, position only, triangle topology and a single final primitive exporter. Identify the request, operands, masks, restored EXEC and outputs by their actual SSA definitions. Preserve the final compare instructions and all guards. The existing final module and wave checks still apply.

* Read the uniform 12-bit vertex and primitive requests independently. For each, cap the declared count by the group size and the length of the contiguous prefix with actual writers. Declare zero primitives if there are no vertices. Retain the corner guard that degenerates a triangle referencing any vertex outside the declared range. A primitive count greater than the vertex count is legal.
* For a spaced guest ordinal `64 * wave + lane`, a threshold `t` covers `32 * (t >> 6) + min(t & 63, 32)` consecutive output slots. Convert the export threshold **before** intersecting with the request. At 64 threads, `(33 << 12) | 3` and a primitive shift of 11 give 33 requested and 34 available slots. Converting the smaller raw input would incorrectly emit 32. The suite also combines the spacing with a second root word.
* The direct prologue replaces the private count and flag, their publication and the early all-culled initialization. No CPU readback. Two identical sends collapse to one request. A prior done-marked primitive is suppressed only in the verified allocation region with a literal cull bit and a complete final replacement for every declared primitive. Repeated sends and early exports still need guest comparison.
* Only `JAXE_MESH_COUNTS=exact-recovery` permits an ambiguous sender, and only with canonical flat masks from the same word and no extra request-side effects. This mode is separately keyed by the existing environment switch. The request-absent control retains the old exact behavior.

| #53 families | Cases | Handling |
|---|---:|---|
| `duplicate`, `repeat`, `early`, `request_export` | 12 | Identical messages or an overwritten literal cull |
| `wide`, `wave_shift`, `other_word`, `v_hole`, `p_hole`, `bad_shift` | 18 | Intersect request with available outputs independently |
| `wrong_lane`, `alias` | 6 | Local lane or literal zero never exceeds flat. Require canonical thresholds. Preserve the translator's zero-filled non-hardware position input only in the matched alias pattern. |
| `branch_nz`, `no_writer`, `multi_writer` | 9 | Separate opt-in recovery only |

A fixed declaration alone can reference unwritten positions. In `v_hole-64` with word `0x1100`, the fixed and guarded fallbacks still emit indices 0, 1, 2 with no written positions. Bounded exact emits counts (0, 0). Validation alone misses this inherited fallback problem. The prototype does not change the fixed or guarded allocation rules.

## Removing the extra exchange

For exactly one live, full-EXEC first-lane read whose source is the proven SSA value `a = flat | k` with a literal or inline constant, use `a & (~31 | k)`. The high bits come from the already computed value and the low five bits come from `k`. This equals `(flat & ~31) | k` for every 32-bit input, independent of host lane ordering. The rule cannot be transferred to a partial EXEC mask, a different SSA definition or arbitrary arithmetic.

At mask 16716287 the 128-thread listings gave these static entry counts, including terminators.

| Fixture | Fixed or guarded | Exact | Additional leader barriers after | Private leader bytes after |
|---|---:|---:|---:|---:|
| `derived` and `high_or` | 36 → 29 | 73 → 65 | 0 | 0 |
| `derived_shared` | 40 → 32 | 75 → 67 | 0 | 0 |
| `readfirst` | 28 → 28 | 64 → 64 | 0 | 0 |
| `shifted` and `foreign_or` | 36 → 36 | 73 → 73 | 1 | 16 |

Across three modes, three sizes, three masks and three previously broadcast OR shapes, 81 comparisons each lost one group barrier and 4, 8 or 16 bytes of shared storage. Static instructions fell by 7 in 24, 8 in 30 and 9 in 27. The 27 full-storage OR cases now validate without increasing the 28 KiB guest segment. Guest synchronization and independent count publication remain where required. No GPU time or occupancy data was collected.

## Reproduce

Use the [Linux prerequisites](README.md#reproduce-in-linux-scratch) and local objects for #53. Run from this revision with separate empty scratch paths. The original reports describe their own historical checkouts.

```sh
scratch=$(mktemp -d)
git worktree add --detach "$scratch/parent" 8071dbcfcc8f17db297c3461dcef493fac2ebab2
for mask in 16716287 unset 0
do
    python3 -B reports/guarded_mesh/wavecheck.py "$scratch/parent" "$scratch/wave-$mask" --mask "$mask" || exit 1
done
```

* The harness attaches the same synthetic GFX10 inputs to two scratch copies, emits fresh processes, reads the PSV part and runs dxv on distinct bytes. This run used Rust 1.98.1 and DXC/dxv 1.10.2611.19. All 1,980 original #53 outputs reproduced. All 1,233 request-absent outputs across the three existing modes matched the parent. Recovery with the request absent matched ordinary exact on another 411 comparisons. With the request enabled, only the nine designated cases per mask differed between exact modes.
* Each 137-file arm includes compute controls, invalid positions and excluded shapes. The positive table above uses only the original 84. The JSON label `recovery_only` means ordinary exact is **still rejected**. Negative controls include partial masks, two reads, aliased storage, a non-foldable source with exhausted storage, uninitialized primitive indices and unrecognized bitfields. A successful comparison still prints HOLD.
* [prefix.py](prefix.py) independently enumerates the guest predicates for the 45 cases plus six combined controls. It checks declared counts, positions, triangle values and owners on 121,856 interpreted lanes at 16716287. [leader.py](leader.py) checks 63 listings, 882 groups and 75,264 interpreted lanes per configuration. All 174 primary-mask leader mutations were detected. Independent review caught the spaced threshold ordering error and an overbroad uninitialized input exception. Both have regression controls.
* The Linux shader suite passed 185 with eight ignored. Shader tests also type-checked on Linux for `x86_64-pc-windows-msvc` with `blake3/pure`. No driver, title assets or hardware timing participated.

## Decision and next checks

Confidence is high for the listed synthetic bounds and instruction counts. Actual coverage, guest parity, device stability and frame-time effects are unknown. The synthetic positions can form degenerate geometry. Compare private captured translations by reference and paid draw before a route. Separate the OR change under fixed counts from the exact change. Validate the final DXIL, linked PSO, declared counts, every referenced vertex, winding, clips and motion. Stop on inferred senders, invalid modules, missing geometry or unmatched inputs. Only after parity, measure barrier stalls and shader time in a separate trace and run matched warm city and quiet controls. Retain the original executable and matching cache snapshot for rollback. Keyed source changes can invalidate previous cache entries.
