# Full-EXEC Wave32 leader reads

> Reproduce this earlier comparison at [60c9bce0](https://github.com/sak0a/BUNT/tree/60c9bce094ce0a1c2d281f2983451e3b4c527c10). See [Repeated and unused first-lane reads](READS.md) for this branch.

This experiment targets [#54](https://github.com/sak0a/BUNT/pull/54) at `8e5a3c0f0d643b8147c1365357b35c7793df059e`. The optimized cases require a Wave32 request, which a launcher may already make. No launcher change is included.

## What changes

A read of the first active lane under **restored full EXEC** takes its value from the start of the guest 32-lane group. A host wave can cover multiple such groups. A single host first-lane read would then give the wrong answer for some threads.

The existing proof follows one SSA producer and one scalar destination. Keep the existing full-mask, entry, storage, output and instruction-form checks. Verify that a root parameter or conflicting input tag cannot override the merged wave register. Extend the mask calculation for two exact expression forms.

* For `x = flat >> k` with a literal or inline unsigned shift in 0 through 31, `x & !(31 >> k)` equals `(flat & !31) >> k`. The complement is 32-bit.
* For `x = local | K`, the first local lane is zero. `x & K` recovers `K`, including high literal bits.

These cases need no exchange between threads. Other eligible sources keep their existing private exchange where storage allows. The full guest storage case can now preserve all 28 KiB and its barrier without asking for more storage. Removing the width request remains conditional on the existing final operation checks.

## Offline results

The expanded suite has 161 inputs per setting. It includes two compute controls and three deliberately malformed position outputs. The table counts only 156 position-complete mesh fixtures at optimizer mask `16716287` with the width request enabled. It counts width diagnostics separately from the malformed controls.

| Mode | #54 width exclusions | Candidate exclusions | Candidate accepted |
|---|---:|---:|---:|
| Fixed | 12 | 9 | 147 |
| Guarded | 12 | 9 | 147 |
| Exact | 33 | 30 | 126 |
| Diagnostic recovery | 24 | 21 | 135 |

The additional accepted shape is `shifted_full` at 32, 64 and 128 threads. The other changes reduce the cost of cases that already validated. Across three masks, four modes and two requests, 3,540 of 3,864 pairs were byte-identical, including all 1,932 without the request. Of 324 changed listings, 288 saved 7–9 static DXIL instructions, a group barrier and 4–16 bytes of private storage. The other 36 lost the width diagnostic with unchanged static instruction, barrier and storage counts. Repeated settings share programs. This is a count of synthetic configurations, with no measured draw coverage, GPU time or image comparison.

## What stays excluded

* `late` executes with partial EXEC. For `flat > 2` the first active lane in the first group is three. Masking to zero fails. `aliased_store` maps multiple waves to the same guest addresses. Retain the storage exclusion.
* `twice` has two scalar destinations. The proof describes only one. Before extending it, verify both uses under unchanged EXEC and add a case where **both** destinations reach visible outputs.
* Without optimizer passes, `dead` can retain a width-sensitive operation, adding three fixed and guarded exclusions. Exact mode also retains `dead`, `high_shift`, `other_mask` and `uninit_index`. A mask identity alone does not establish a safe allocation or complete output coverage.
* Ordinary exact also excludes `branch_nz`, `multi_writer` and `no_writer`. Ambiguous or absent allocation senders cannot establish an output count. Do not select `exact-recovery` for play or scoring. Its presence here is a negative control for separation of the two modes.

The fixed-output changes in [#55](https://github.com/sak0a/BUNT/pull/55) are on a separate branch. This comparison does not fix outstanding geometry issues in the parent. Passing the validator alone says nothing about whether a particular vertex was written.

## Reproduce

From the repository root with Rust 1.98.1, cached Cargo dependencies, Python 3.12, libz3, DXC and dxv 1.10.2611.19, use fresh external directories. The same expanded fixtures are injected in both scratch copies.

```sh
p=reports/guarded_mesh
t=$(mktemp -d)
git worktree add --detach "$t/parent" 8e5a3c0f0d643b8147c1365357b35c7793df059e
python3 -B "$p/maskproof.py"
for m in 16716287 unset 0; do
  python3 -B "$p/wavecheck.py" "$t/parent" "$t/out-$m" --mask "$m"
done
```

`maskproof.py` checks 34 bit-vector identities and five intentionally incorrect claims. Per mask, `wavecheck.py` checks 144 leader listings over 2,016 groups and 172,032 modeled lanes. It rejects 336 mutations at the primary mask and checks the existing exact prefix controls. Inspect `leaders-*.json` for per-listing costs. The modeled fixtures cannot establish actual hardware wave mapping or visual parity.

**Hold for hardware.** Replay a private mesh corpus at the real effective settings first. Correlate changes with shader and pipeline hashes on the expensive draws. Record actual driver, width support and width selection where observable. Check validation, PSO linkage, exports and depth in motion across group boundaries, then compare barrier stalls, occupancy and GPU time on matched warm builds. Exclude unsupported modes. Rebuild #54 with its own cache to roll back.
