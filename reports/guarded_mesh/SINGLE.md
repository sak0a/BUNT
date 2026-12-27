# One final index write for a terminal literal triangle

Reference [BUNT #58](https://github.com/sak0a/BUNT/pull/58) at `74b87626e4cd850ec44844b7b89e472264fdf710`. This affects the default fixed path and guarded fallback in a narrow case. Keep this experiment separate from width changes. Hardware validation is pending.

## What is observable

The parent clears each declared slot to `(0,0,0)`. For a lane passing the primitive guard it then overwrites that slot, using the literal triple if every referenced position is present and zeros otherwise. When all position ordinals are zero, position coverage is uniform and equivalent to `count > 0`. Keep the actual primitive guard. It may differ across lanes.

The candidate writes one triple unconditionally at the terminal site. Use the original ordered corners only when the guard and coverage both pass. Otherwise write zeros, including for a lane that fails the primitive guard. This preserves final slots and intentionally changes the sequence of writes. A skipped write would leave a hole.

Require the existing fixed-position proof, one position and one terminal primitive export, no primitive attributes, a common acyclic join in both control-flow graphs, one slot per thread with matching actual caps, 32, 64 or 128 threads, no guest shared memory, no exchange, no partition or relay and no probe. Accept only an in-range literal triple under the current edge mask and reject an explicit cull bit. Leave all other pre-clears intact.

## Static cost

DXC 1.10.2611.19, mask `16716287`, fixed, sizes 32, 64 and 128. Counts include the instructions in the printed entry function.

| Case | #58 | Candidate | Index write sites |
|---|---:|---:|---|
| alias | 24 | 21 | 2 → 1 |
| zero_triangle | 33 | 30 | 2 → 1 |
| zero_reverse | 33 | 30 | 2 → 1 |

The #58 follow-up predicate experiment reached 23 on alias. Splitting the branch to eliminate both selects while keeping the ordered write trace also needed 23 instructions in an independent DXIL experiment. The chosen prototype keeps both selects and removes enough surrounding work to reach the original 21-instruction budget with the position check intact. It can execute more instructions on inactive paths. A listing count gives no estimate of frame time.

## Offline evidence

The comparison uses 140 synthetic inputs, three count modes, two width settings and three optimizer masks. Of 2,520 pairs, 2,412 stayed byte-identical including all 840 exact pairs. Exactly 108 changed. They saved three instructions at mask `16716287` and unset, twelve at mask 0. No barrier or width classification changed. The previous width and incomplete-position diagnostics remain expected negative controls.

The primary fixed comparison modeled 2,592 groups and 193,536 lanes plus 192 groups and 14,336 lanes for two new visible triangles. The alias case alone has coincident positions, so the two new cases use nondegenerate XY positions and opposite winding. The checker verifies final slot ownership, positions, corner order, degenerate output and the expected write sequence separately on each side.

A separate symbolic check of the 27 distinct changed binary pairs compared final slots, positions, counts and non-code metadata for all valid lanes and 32-bit root words in the fixture model. It rejected 162 deliberate corruptions. Supplemental checks exercised a lane-varying primitive guard and an edge-flag literal. All 27 changed supplemental pairs passed the same checks. Nine out-of-range controls stayed identical.

A separate synthetic diagnostic using mesh probe slot 12 exposed an existing `Flags must match usage` failure in dxv on **both** revisions. All 18 probe pairs retained the same bytes and atomic reporting. The declared flags exceeded the reported usage by `0x10`. This is outside the 140-input comparison and remains unresolved in this branch. Do not rely on an unvalidated probe for coverage.

## Reproduce

From this checkout on Linux use Rust 2024 with cached dependencies, a C compiler, Python 3.10+, libz3 and Microsoft's DXC and dxv on PATH. The runs used Rust 1.98.1 and libdxcompiler 1.10.2611.19. Use scratch outside either checkout. Both sides receive the same test fixture in scratch.

```sh
t=$(mktemp -d)
git worktree add --detach "$t/parent" 74b87626e4cd850ec44844b7b89e472264fdf710
for m in 16716287 unset 0; do
  python3 -B reports/guarded_mesh/wavecheck.py "$t/parent" "$t/output-$m" --mask "$m" || exit 1
  python3 -B reports/guarded_mesh/cost.py "$t/output-$m" --mask "$m" > "$t/cost-$m.csv" || exit 1
done
```

Before deployment match real shader keys to city draws. Check the real PSOs and color, depth, winding, shadows and motion, especially with no active positions or primitives. A driver could handle output writes differently. Verify quiet and busy frames, primitive activity, compilation cost, memory, frame tails and device health. Stop for any missing draw, diagnostic regression or mismatch. Restore the pinned #58 build with its matching isolated cache to roll back.
