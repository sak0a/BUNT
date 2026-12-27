# Fixed mesh position coverage

> Historical comparison. Run these commands at #55 (`61bd23e354d3e3135757f49e7411b83e5a780582`). The current [comparison](COST.md) uses that revision as its parent.

This draft targets [BUNT #51](https://github.com/sak0a/BUNT/pull/51) at `af76d6111c164ad216b4a7aef3197980fc2e1afe`. It changes native fixed mesh output, including fixed fallback when guarded counts decline. It can affect the default path. No new switch or dependency is required.

## Reproduction and scope

With fixed declarations, validating each index against the vertex capacity and thread count cannot prove the lane wrote its position. For example, in `v_hole-64` at root word `0x1100` no position is stored. The parent still exports a live `(0,1,2)`. The correction emits the existing degenerate `(0,0,0)`. When all corners have positions, even at `0x40003` with 64 primitive writes and only three vertices, the valid writes stay intact.

The proof follows the actual position predicate through SSA. It requires a single full pos0 before the primitive in a reconverged terminal block, an unambiguous SV_Position row and an ordinary unsigned comparison against a masked uniform root value. It checks definitions, operand forms, input identity, unmodified destinations and the original and final signatures. Another parameter writing the same row can fill holes even outside the pos0 mask, so that case must decline.

For a corner index `j`, the accepted ordinal is zero, `j & 31`, flat `j`, or `((j >> 5) << shift) | (j & 31)`. The last expression follows the guest Wave32 merged-wave input. Each mapped ordinal must be below the guest threshold. For constants, map **before** taking the largest ordinal. With a local threshold of one, `(0,32,64)` can be live and `(0,1,32)` cannot. For dynamic corners, check all three. Keep the existing edge masks, explicit cull bit, capacity bounds, slot identity, winding, pre-clears, position values, count declarations and any earlier intentional cull.

No GPU readback, extra barrier, group storage or output stream is introduced. Unproved shapes continue through the old lowering. In particular, this is not a general solution for arbitrary predication, multiple position writes, guest Wave64, emulated meshes, relay or exchange paths. Existing exact and active guarded-count proofs stay separate. A degenerate triple does not initialize vertex zero when the entire position mask is empty. This fixes live references in the proved subset. The driver's treatment of unwritten slots and raster output still needs hardware evidence.

## Offline checks

Run the [Linux setup](README.md#reproduce-in-linux-scratch) with cached dependencies, DXC and dxv 1.10.2611.19, Rust 1.98.1, Python 3.12 and libz3. Use a clean checkout of this draft and a fresh scratch location outside it.

```sh
scratch=$(mktemp -d)
git worktree add --detach "$scratch/parent" af76d6111c164ad216b4a7aef3197980fc2e1afe
for mask in 16716287 unset 0
do
    python3 -B reports/guarded_mesh/wavecheck.py "$scratch/parent" "$scratch/wave-$mask" --mask "$mask" || exit 1
done
```

The runner uses identical fixtures and fresh compiler processes. Per revision there are 119 modules per combination of three masks, three count modes and two wave settings. It compares all 2,142 pairs, checks PSV limits and runs dxv once per unique container. All 714 exact pairs must be byte-identical. The original 15 guarded positive cases and all three complementary-row cases must retain their bytes. The parent also reproduces all 1,602 modules from the earlier #51 comparison.

| Per mask with the Wave32 request | Accepted meshes | Width-only failures | Missing position controls | Unchanged compute |
| --- | ---: | ---: | ---: | ---: |
| Fixed | 99 | 15 | 3 | 2 |
| Guarded | 99 | 15 | 3 | 2 |
| Exact | 21 | 93 | 3 | 2 |

The three malformed exact controls also retain their width diagnostic. These counts include deliberately unsupported cases. A successful comparison still prints **HOLD**.

At mask `16716287`, `positions.py` interprets the parent and candidate listings for 27 masked shapes at 32, 64 and 128 threads with 32 payload pairs. It derives coverage from the position writes in the parent and compares every primitive write, including the initial cull. In 2,592 groups and 193,536 lanes it requires 5,994 changed nonzero triples and 71,293 preserved triples with three distinct, backed indices. It separately checks that the complementary parameter export keeps all positions and the first triangle even when the pos0 threshold is zero.

Independent review found the potential row alias and verified the exclusion. A second DXIL interpreter checked the first 116 modules separately from the row-alias cases. On the validator-accepted fixed and guarded subset it modeled 377 distinct combinations of binary and fixture semantics with 8,100 input pairs each. In those 3,053,700 synthetic groups, it preserved 123,828,159 backed distinct triples and converted 13,289,538 unbacked distinct triples to degenerates. These inputs deliberately stress holes and aliasing. They do not measure eligible draws, visible pixels or game prevalence.

The last three fixtures exercise the alternate writer at row zero. All 54 comparisons retained the parent's bytes. Without the alias exclusion, the fixed shader dropped the valid first triangle at thresholds zero, one and two in all three group sizes. The final candidate preserved it. A separate bit-vector check of constant and variable owner mapping proved 44 identities and rejected five incorrect alternatives. These checks cover arithmetic and the modeled fixtures, not arbitrary SSA graphs.

## Cost and decision

Static nonblank indented lines in DXC's `main` listing at 64 threads, fixed counts, mask `16716287`, wave request absent. These are counts before driver compilation.

| Shape | Parent | Candidate |
| --- | ---: | ---: |
| masked | 26 | 29 |
| triangle | 30 | 33 |
| dynamic | 39 | 45 |
| local_dynamic | 40 | 49 |
| spaced_dynamic | 40 | 58 |

Confidence is high for the exercised outputs. Real coverage, visual fidelity, stability and frame cost are unverified. The proof adds translation work and some programs grow, especially sparse dynamic indices. A scratch application of only the emitter patch to #54 at `8e5a3c0f0d643b8147c1365357b35c7793df059e` preserved PSV width and validator outcomes for 137 fixtures in each of four count modes with the request on at mask `16716287`. Six binaries in each exact mode changed because `derived_full` and `shifted_full` fall back to fixed declarations there. Reconcile the test harness and rerun the combined comparison before stacking those branches.

Hold for private-corpus replay and native validation. Require no lost draws, unexpected validation failures, device loss, geometry differences on valid draws, depth or motion regressions. Confirm actual affected draws before measuring two matched ABBA blocks in the city and warm drive. Compare both wave settings and include unaffected controls. Use separate disposable caches because the source fingerprint changes. Restore the parent build and its matching cache to roll back.
